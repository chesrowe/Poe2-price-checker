//! GGG's account API, as Path of Building uses it to import a character:
//! the sign-in (OAuth with PKCE, PoB's public client), the token it gives,
//! the account's characters and which one a build is of.
//!
//! GGG registers no new API clients (its developer docs, December 2026), so
//! the app signs in as Path of Building does, with PoB's public client id;
//! the user chose this for a personal-use tool (2026-12-15). The character
//! answer is handed to PoB's own import code unread ([`read_character`]
//! only checks its shape).

use serde::{Deserialize, Serialize};

/// Path of Building's public OAuth client.
pub const CLIENT_ID: &str = "pob";
/// What the sign-in asks for: the account's name and its characters (the
/// import), and trade: the Trader's weighted searches, which the trade site
/// refuses to anyone not signed in, go with the sign-in as PoB's own
/// Trader's do (the user chose this on 2026-12-16). PoB asks for its
/// leagues too; nothing here needs them.
pub const SCOPES: &str = "account:profile account:characters account:trade";
/// The scope the Trader's searches need.
pub const TRADE_SCOPE: &str = "account:trade";
/// The redirect ports registered for PoB's client
/// (`http://localhost:<port>`), tried in order.
pub const REDIRECT_PORTS: [u16; 3] = [49082, 49083, 49084];
/// The realm of PoE2's characters (`/character/poe2`).
pub const REALM: &str = "poe2";
/// GGG's website (the sign-in) and its API.
pub const WWW_URL: &str = "https://www.pathofexile.com";
pub const API_URL: &str = "https://api.pathofexile.com";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AccountError {
    #[error("the sign-in was refused: {0}")]
    Refused(String),
    #[error("the sign-in answered for another request (its state differs): try again")]
    StateMismatch,
    #[error("the sign-in sent no code")]
    NoCode,
    #[error("GGG's answer wasn't what was expected: {0}")]
    Unexpected(String),
    #[error("no character named {0} on the account")]
    NoSuchCharacter(String),
    #[error(
        "which character? The build names none the account has, and none is marked as last played: press Import now while playing, or name one with `pob-import --character`"
    )]
    NoCharacterChosen,
}

/// The sign-in page's address.
pub fn authorize_url(www: &str, state: &str, challenge: &str, port: u16) -> String {
    format!(
        "{}/oauth/authorize?client_id={CLIENT_ID}&response_type=code&scope={}&state={}&redirect_uri={}&code_challenge={}&code_challenge_method=S256",
        www.trim_end_matches('/'),
        encode(SCOPES),
        encode(state),
        encode(&redirect_uri(port)),
        encode(challenge),
    )
}

/// `http://localhost:<port>`, as registered for PoB's client.
pub fn redirect_uri(port: u16) -> String {
    format!("http://localhost:{port}")
}

/// The form that trades the sign-in's code for a token.
pub fn code_form(code: &str, verifier: &str, port: u16) -> String {
    format!(
        "client_id={CLIENT_ID}&grant_type=authorization_code&code={}&redirect_uri={}&scope={}&code_verifier={}",
        encode(code),
        encode(&redirect_uri(port)),
        encode(SCOPES),
        encode(verifier),
    )
}

/// The form that trades a refresh token for a new token.
pub fn refresh_form(refresh_token: &str) -> String {
    format!(
        "client_id={CLIENT_ID}&grant_type=refresh_token&refresh_token={}",
        encode(refresh_token)
    )
}

/// Percent-encoding for a query or form value (RFC 3986's unreserved
/// characters kept).
pub fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A query value decoded (`+` is a space).
pub fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = |c: u8| (c as char).to_digit(16);
                match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                    (Some(h), Some(l)) => {
                        out.push((h * 16 + l) as u8);
                        i += 2;
                    }
                    _ => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Base64url without padding (PKCE's challenge, random strings).
pub fn base64url(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(chunk.get(1).copied().unwrap_or(0)) << 8)
            | u32::from(chunk.get(2).copied().unwrap_or(0));
        let chars = chunk.len() + 1;
        for i in 0..chars {
            out.push(ABC[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

/// What the browser was sent back with: the request line the sign-in's
/// redirect makes (`GET /?code=...&state=... HTTP/1.1`). The code, once the
/// state is checked; the error GGG gives otherwise.
pub fn read_redirect(request_line: &str, state: &str) -> Result<String, AccountError> {
    let target = request_line.split_whitespace().nth(1).unwrap_or_default();
    let query = target.split_once('?').map(|(_, q)| q).unwrap_or_default();
    let mut code = None;
    let mut got_state = None;
    let mut error = None;
    let mut error_text = None;
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        match k {
            "code" => code = Some(decode(v)),
            "state" => got_state = Some(decode(v)),
            "error" => error = Some(decode(v)),
            "error_description" => error_text = Some(decode(v)),
            _ => {}
        }
    }
    // The state first, for an error too: GGG sends it back with either,
    // and a request without it isn't the sign-in's. (Audit: any page could
    // end a sign-in under way with a request to `localhost:<port>/?error=x`,
    // and a stray `/?` request with no state ended it too; the app now
    // keeps waiting for the sign-in's own answer.)
    if got_state.as_deref() != Some(state) {
        return Err(AccountError::StateMismatch);
    }
    if let Some(e) = error {
        return Err(AccountError::Refused(error_text.unwrap_or(e)));
    }
    code.filter(|c| !c.is_empty()).ok_or(AccountError::NoCode)
}

/// A sign-in: kept (encrypted) between runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Token {
    pub access_token: String,
    pub refresh_token: Option<String>,
    /// When the access token ends, in unix seconds.
    pub expires_at: u64,
    /// The account's name, when GGG says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// What GGG granted (`account:profile account:trade`...); none on a
    /// sign-in kept from before the app asked for trade.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

impl Token {
    /// Whether the sign-in may search the trade site (a sign-in from
    /// before the app asked for trade may not: sign in again).
    pub fn can_trade(&self) -> bool {
        self.scope
            .as_deref()
            .is_some_and(|s| s.split_whitespace().any(|x| x == TRADE_SCOPE))
    }

    /// Whether the access token can still be used (a minute to spare).
    pub fn fresh(&self, now_unix: u64) -> bool {
        now_unix + 60 < self.expires_at
    }
}

#[derive(Deserialize)]
struct TokenAnswer {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    scope: Option<String>,
}

/// The token endpoint's answer, at `now_unix`. A refresh that sends no new
/// refresh token keeps `old_refresh`; one with no lifetime lasts an hour.
pub fn read_token(
    json: &str,
    now_unix: u64,
    old_refresh: Option<&str>,
) -> Result<Token, AccountError> {
    let a: TokenAnswer =
        serde_json::from_str(json).map_err(|e| AccountError::Unexpected(e.to_string()))?;
    if a.access_token.is_empty() {
        return Err(AccountError::Unexpected("an empty token".into()));
    }
    Ok(Token {
        access_token: a.access_token,
        refresh_token: a.refresh_token.or_else(|| old_refresh.map(str::to_owned)),
        expires_at: now_unix + a.expires_in.unwrap_or(3600),
        account: a.username,
        scope: a.scope,
    })
}

/// One of the account's characters, from `/character/poe2`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct CharacterSummary {
    pub name: String,
    #[serde(default)]
    pub class: String,
    #[serde(default)]
    pub league: Option<String>,
    #[serde(default)]
    pub level: u32,
    /// The last one played.
    #[serde(default)]
    pub current: bool,
}

/// The account's characters.
pub fn read_characters(json: &str) -> Result<Vec<CharacterSummary>, AccountError> {
    #[derive(Deserialize)]
    struct List {
        characters: Vec<CharacterSummary>,
    }
    serde_json::from_str::<List>(json)
        .map(|l| l.characters)
        .map_err(|e| AccountError::Unexpected(e.to_string()))
}

/// The character to import: the one named (`wanted`, any case), else the
/// one the build was last imported from (`build_hash`, PoB's SHA-1 of its
/// name; `sha1_hex` computes it), else the last one played.
pub fn choose<'a>(
    list: &'a [CharacterSummary],
    wanted: &str,
    build_hash: Option<&str>,
    sha1_hex: impl Fn(&str) -> String,
) -> Result<&'a CharacterSummary, AccountError> {
    let wanted = wanted.trim();
    if !wanted.is_empty() {
        return list
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(wanted))
            .ok_or_else(|| AccountError::NoSuchCharacter(wanted.to_owned()));
    }
    if let Some(hash) = build_hash
        && let Some(c) = list
            .iter()
            .find(|c| sha1_hex(&c.name).eq_ignore_ascii_case(hash))
    {
        return Ok(c);
    }
    list.iter()
        .find(|c| c.current)
        .ok_or(AccountError::NoCharacterChosen)
}

/// `/character/poe2/<name>`'s character, for PoB's import: checked to have
/// the parts PoB reads (its equipment, skills and passives), else refused.
pub fn read_character(json: &str) -> Result<serde_json::Value, AccountError> {
    let mut v: serde_json::Value =
        serde_json::from_str(json).map_err(|e| AccountError::Unexpected(e.to_string()))?;
    let c = v
        .get_mut("character")
        .map(serde_json::Value::take)
        .ok_or_else(|| AccountError::Unexpected("no character".into()))?;
    for part in ["name", "equipment"] {
        if c.get(part).is_none() {
            return Err(AccountError::Unexpected(format!(
                "the character has no {part}"
            )));
        }
    }
    Ok(c)
}

/// The path of one character's API answer.
pub fn character_path(name: &str) -> String {
    format!("/character/{REALM}/{}", encode(name))
}

/// How many support sockets a skill gem of the character has for the
/// build's supports. Path of
/// Building's build keeps the gems but not the sockets, so an empty one
/// can't be told from the build; the import notes them for the optimizer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GemSockets {
    pub name: String,
    pub sockets: u32,
    /// What its supports the import left out need (see [`gem_sockets`]).
    /// Not in files kept before 2026-12-25.
    #[serde(default, skip_serializing_if = "Needs::is_none")]
    pub unknown_needs: Needs,
}

/// Attributes that support gems need. The game adds up what every support
/// socketed needs, each attribute apart, and wants the total.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Needs {
    pub str: u32,
    pub dex: u32,
    pub int: u32,
}

impl Needs {
    pub fn is_none(&self) -> bool {
        *self == Needs::default()
    }

    /// What one support adds, as GGG's `supportGemRequirements` says it:
    /// `"+5 [Dexterity|Dex]"`, a line an attribute (read from characters
    /// on poe.ninja, 2026-12-25). Any other line is left out.
    fn of_support(gem: &serde_json::Value) -> Needs {
        let mut needs = Needs::default();
        for line in gem["supportGemRequirements"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let name = line["name"].as_str().unwrap_or_default();
            let digits: String = name
                .chars()
                .skip_while(|c| !c.is_ascii_digit())
                .take_while(char::is_ascii_digit)
                .collect();
            let amount = digits.parse().unwrap_or(0);
            for (word, into) in [
                ("Strength", &mut needs.str),
                ("Dexterity", &mut needs.dex),
                ("Intelligence", &mut needs.int),
            ] {
                if name.contains(word) {
                    *into += amount;
                }
            }
        }
        needs
    }
}

impl std::iter::Sum for Needs {
    fn sum<I: Iterator<Item = Needs>>(all: I) -> Needs {
        all.fold(Needs::default(), |a, b| Needs {
            str: a.str + b.str,
            dex: a.dex + b.dex,
            int: a.int + b.int,
        })
    }
}

/// Each skill gem's sockets, from the character's answer: GGG's
/// `gemSockets`, one `"W"` a socket, full or empty (its API reference:
/// "PoE2 only; string is always W"). A gem without the list, or with fewer
/// sockets than gems in them (then it doesn't mean what's thought), is
/// left out: its sockets are unknown, and none is taken for empty.
///
/// `skipped` names the gems the import left out of the build because Path
/// of Building doesn't know them. The socket of such a support isn't
/// counted: it's full in the game, though nothing in the build says so, and
/// the optimizer would put another gem in it. What such a support needs is
/// noted too: the game counts it, and nothing in the build does. Under a
/// skill gem that was itself left out, that is every support: the import
/// drops them with it (and names the skill `"X (and 2 socketed supports)"`).
pub fn gem_sockets(character: &serde_json::Value, skipped: &[String]) -> Vec<GemSockets> {
    let length = |v: &serde_json::Value| v.as_array().map(Vec::len);
    character["skills"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|skill| {
            let sockets = length(&skill["gemSockets"])?;
            let filled = length(&skill["socketedItems"]).unwrap_or(0);
            let name = ["typeLine", "baseType"]
                .iter()
                .find_map(|k| skill[*k].as_str().filter(|n| !n.is_empty()))?;
            let was_skipped = |name: &str| skipped.iter().any(|s| s == name);
            let skill_skipped = skipped.iter().any(|s| {
                s.strip_prefix(name)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(" (and "))
            });
            let gems = || skill["socketedItems"].as_array().into_iter().flatten();
            let unknown = gems()
                .filter(|gem| gem["typeLine"].as_str().is_some_and(was_skipped))
                .count();
            let unknown_needs = gems()
                .filter(|gem| skill_skipped || gem["typeLine"].as_str().is_some_and(was_skipped))
                .map(Needs::of_support)
                .sum();
            (sockets >= filled).then(|| GemSockets {
                name: name.to_owned(),
                sockets: (sockets - unknown) as u32,
                unknown_needs,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sign_in_url_asks_as_pob_with_pkce() {
        let url = authorize_url(
            "https://www.pathofexile.com/",
            "st4te",
            "chal-lenge_",
            49083,
        );
        assert_eq!(
            url,
            "https://www.pathofexile.com/oauth/authorize?client_id=pob&response_type=code\
             &scope=account%3Aprofile%20account%3Acharacters%20account%3Atrade&state=st4te\
             &redirect_uri=http%3A%2F%2Flocalhost%3A49083&code_challenge=chal-lenge_\
             &code_challenge_method=S256"
        );
    }

    #[test]
    fn forms_carry_the_code_and_the_refresh_token() {
        assert_eq!(
            code_form("a/b", "v", 49082),
            "client_id=pob&grant_type=authorization_code&code=a%2Fb\
             &redirect_uri=http%3A%2F%2Flocalhost%3A49082\
             &scope=account%3Aprofile%20account%3Acharacters%20account%3Atrade&code_verifier=v"
        );
        assert_eq!(
            refresh_form("r+1"),
            "client_id=pob&grant_type=refresh_token&refresh_token=r%2B1"
        );
    }

    #[test]
    fn base64url_matches_rfc_4648_without_padding() {
        assert_eq!(base64url(b""), "");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
        assert_eq!(base64url(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
    }

    #[test]
    fn the_redirect_gives_the_code_once_the_state_matches() {
        let line = "GET /?code=abc%2F123&state=s1 HTTP/1.1";
        assert_eq!(read_redirect(line, "s1").unwrap(), "abc/123");
        assert_eq!(read_redirect(line, "s2"), Err(AccountError::StateMismatch));
        assert_eq!(
            read_redirect("GET /?state=s1 HTTP/1.1", "s1"),
            Err(AccountError::NoCode)
        );
        assert_eq!(
            read_redirect(
                "GET /?error=access_denied&error_description=The+user+said+no&state=s1 HTTP/1.1",
                "s1"
            ),
            Err(AccountError::Refused("The user said no".into()))
        );
        // Not the sign-in's: no state, or another one.
        assert_eq!(
            read_redirect("GET /?error=access_denied HTTP/1.1", "s1"),
            Err(AccountError::StateMismatch)
        );
    }

    #[test]
    fn decode_leaves_a_broken_escape_alone() {
        assert_eq!(decode("a%2"), "a%2");
        assert_eq!(decode("a%zz"), "a%zz");
        assert_eq!(decode("%41+b"), "A b");
    }

    #[test]
    fn a_token_answer_gets_its_end_and_keeps_the_old_refresh_token() {
        let t = read_token(
            r#"{"access_token":"at","expires_in":36000,"token_type":"bearer","username":"ches#1"}"#,
            1000,
            Some("old"),
        )
        .unwrap();
        assert_eq!(t.expires_at, 37000);
        assert_eq!(t.refresh_token.as_deref(), Some("old"));
        assert_eq!(t.account.as_deref(), Some("ches#1"));
        assert!(t.fresh(36000));
        assert!(!t.fresh(36941));
        assert!(!t.can_trade());
        let traded = read_token(
            r#"{"access_token":"at","scope":"account:profile account:characters account:trade"}"#,
            0,
            None,
        )
        .unwrap();
        assert!(traded.can_trade());
        assert!(read_token(r#"{"access_token":""}"#, 0, None).is_err());
        assert!(read_token("<html>", 0, None).is_err());
    }

    fn list() -> Vec<CharacterSummary> {
        read_characters(
            r#"{"characters":[
                {"id":"1","name":"OldOne","realm":"poe2","class":"Witch","league":"Standard","level":40},
                {"id":"2","name":"PoisonShadow","realm":"poe2","class":"Pathfinder","league":"Fate of the Vaal","level":92,"current":true},
                {"id":"3","name":"Alt","realm":"poe2","class":"Monk","level":12}
            ]}"#,
        )
        .unwrap()
    }

    fn fake_sha(name: &str) -> String {
        format!("hash-of-{}", name.to_lowercase())
    }

    #[test]
    fn the_named_character_comes_first() {
        let l = list();
        assert_eq!(
            choose(&l, "alt", Some("hash-of-oldone"), fake_sha)
                .unwrap()
                .name,
            "Alt"
        );
        assert_eq!(
            choose(&l, "Nobody", None, fake_sha),
            Err(AccountError::NoSuchCharacter("Nobody".into()))
        );
    }

    #[test]
    fn then_the_builds_character_then_the_last_played() {
        let l = list();
        assert_eq!(
            choose(&l, "", Some("HASH-OF-OLDONE"), fake_sha)
                .unwrap()
                .name,
            "OldOne"
        );
        assert_eq!(
            choose(&l, " ", Some("hash-of-gone"), fake_sha)
                .unwrap()
                .name,
            "PoisonShadow"
        );
        assert_eq!(choose(&l, "", None, fake_sha).unwrap().name, "PoisonShadow");
        let none_current: Vec<_> = l.into_iter().filter(|c| !c.current).collect();
        assert_eq!(
            choose(&none_current, "", None, fake_sha),
            Err(AccountError::NoCharacterChosen)
        );
    }

    #[test]
    fn a_character_answer_is_checked_and_unwrapped() {
        let c = read_character(
            r#"{"character":{"name":"PoisonShadow","equipment":[],"skills":[],"passives":{}}}"#,
        )
        .unwrap();
        assert_eq!(c["name"], "PoisonShadow");
        assert!(read_character(r#"{"character":{"name":"x"}}"#).is_err());
        assert!(read_character(r#"{"error":{"code":1}}"#).is_err());
    }

    #[test]
    fn a_skill_gems_sockets_are_read_full_and_empty() {
        let c = serde_json::json!({ "skills": [
            { "typeLine": "Viper Strike", "gemSockets": ["W", "W", "W"],
              "socketedItems": [{ "typeLine": "Brutality I" }] },
            // No list, or one that can't be the sockets: unknown.
            { "typeLine": "Shroud", "socketedItems": [] },
            { "typeLine": "Pestilent Volley", "gemSockets": ["W"],
              "socketedItems": [{}, {}] },
        ]});
        assert_eq!(
            gem_sockets(&c, &[]),
            [GemSockets {
                name: "Viper Strike".into(),
                sockets: 3,
                unknown_needs: Needs::default(),
            }]
        );
        assert!(gem_sockets(&serde_json::json!({}), &[]).is_empty());
    }

    /// On Ches's build (2026-12-24) PoB didn't know Toxic Residue: its
    /// socket, full in the game, was taken for an empty one.
    #[test]
    fn a_support_the_import_skipped_still_fills_its_socket() {
        let c = serde_json::json!({ "skills": [
            { "typeLine": "Ghost Dance", "gemSockets": ["W", "W", "W"],
              "socketedItems": [{ "typeLine": "Cooldown Recovery II" },
                                { "typeLine": "Toxic Residue" }] },
            { "typeLine": "Shroud", "gemSockets": ["W", "W"], "socketedItems": [] },
        ]});
        let sockets = gem_sockets(&c, &["Toxic Residue".into()]);
        assert_eq!(sockets[0].sockets, 2);
        assert_eq!(sockets[1].sockets, 2);
    }

    /// Ches, 2026-12-25: 3 Dexterity short in the game, and the app said
    /// every requirement was met. Toxic Residue, which PoB didn't know,
    /// needs 5. The lines are GGG's own (other gems', from poe.ninja).
    #[test]
    fn what_a_skipped_support_needs_is_noted() {
        let gem = |name: &str, needs: &[&str]| {
            let needs: Vec<_> = needs
                .iter()
                .map(|n| serde_json::json!({ "name": n, "values": [["(5)", 0]], "type": 64 }))
                .collect();
            serde_json::json!({ "typeLine": name, "support": true, "supportGemRequirements": needs })
        };
        let c = serde_json::json!({ "skills": [
            { "typeLine": "Poison Trap", "gemSockets": ["W", "W"], "socketedItems": [
                gem("Deadly Poison II", &["+5 [Dexterity|Dex]"]),
                gem("Toxic Residue", &["+5 [Dexterity|Dex]"]) ] },
            // A skill left out takes its supports with it.
            { "typeLine": "New Skill", "gemSockets": ["W", "W"], "socketedItems": [
                gem("Brutality II", &["+5 [Strength|Str]"]),
                gem("Chaos Mastery", &["+5 [Intelligence|Int]"]) ] },
        ]});
        let skipped = [
            "Toxic Residue".to_owned(),
            "New Skill (and 2 socketed supports)".to_owned(),
        ];
        let sockets = gem_sockets(&c, &skipped);
        assert_eq!(
            sockets[0].unknown_needs,
            Needs {
                str: 0,
                dex: 5,
                int: 0
            }
        );
        assert_eq!(
            sockets[1].unknown_needs,
            Needs {
                str: 5,
                dex: 0,
                int: 5
            }
        );
        // PoB knows them all: it counts them itself.
        assert!(
            gem_sockets(&c, &[])
                .iter()
                .all(|s| s.unknown_needs.is_none())
        );
        // A file kept by an older version still reads.
        let old: GemSockets = serde_json::from_str(r#"{"name":"Shroud","sockets":2}"#).unwrap();
        assert!(old.unknown_needs.is_none());
    }

    #[test]
    fn a_character_name_is_encoded_in_its_path() {
        assert_eq!(
            character_path("Poison Shadow"),
            "/character/poe2/Poison%20Shadow"
        );
    }
}
