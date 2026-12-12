//! Live search alerts: what the trade site's live-search socket says. It
//! first says whether the session was accepted (`{"auth": true}`), then
//! sends new listings as they are made: as item ids (`{"new": [...]}`, the
//! older form) or as a fetch token each (`{"result": "<token>"}`, with a
//! `count` beside it, as PoE2's site was seen sending in 2026). Either is
//! then fetched like a search's results. Pure: no I/O.

use serde::Deserialize;

/// One message from the live socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// Whether the session was accepted.
    Auth(bool),
    /// New listings: what to fetch, and whether each is a token (fetched
    /// one at a time) rather than an item id (fetched ten at a time).
    New { ids: Vec<String>, tokens: bool },
    /// Anything else (a keep-alive): nothing to do.
    Other,
}

#[derive(Deserialize)]
struct Raw {
    auth: Option<bool>,
    new: Option<Vec<String>>,
    result: Option<serde_json::Value>,
}

/// Reads one text frame.
pub fn parse(text: &str) -> Message {
    let Ok(raw) = serde_json::from_str::<Raw>(text) else {
        return Message::Other;
    };
    if let Some(auth) = raw.auth {
        return Message::Auth(auth);
    }
    if let Some(ids) = raw.new.filter(|ids| !ids.is_empty()) {
        return Message::New { ids, tokens: false };
    }
    let ids: Vec<String> = match raw.result {
        Some(serde_json::Value::String(token)) if !token.is_empty() => vec![token],
        Some(serde_json::Value::Array(all)) => all
            .into_iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .filter(|t| !t.is_empty())
            .collect(),
        _ => Vec::new(),
    };
    if ids.is_empty() {
        Message::Other
    } else {
        Message::New { ids, tokens: true }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_socket_s_messages_are_read() {
        assert_eq!(parse(r#"{"auth":true}"#), Message::Auth(true));
        assert_eq!(parse(r#"{"auth":false}"#), Message::Auth(false));
        assert_eq!(
            parse(r#"{"new":["a1","a2"]}"#),
            Message::New {
                ids: vec!["a1".into(), "a2".into()],
                tokens: false
            }
        );
        assert_eq!(
            parse(r#"{"count":1,"result":"eyJ0.eyJ1.sig"}"#),
            Message::New {
                ids: vec!["eyJ0.eyJ1.sig".into()],
                tokens: true
            }
        );
        assert_eq!(parse(r#"{"new":[]}"#), Message::Other);
        assert_eq!(parse("ping"), Message::Other);
        assert_eq!(parse(r#"{"result":""}"#), Message::Other);
    }

    #[test]
    fn odd_messages_are_read_leniently() {
        // Several tokens at once; anything not a token is skipped.
        assert_eq!(
            parse(r#"{"count":3,"result":["t1",7,"","t2"]}"#),
            Message::New {
                ids: vec!["t1".into(), "t2".into()],
                tokens: true
            }
        );
        // Ids win over a result beside them; auth wins over both.
        assert_eq!(
            parse(r#"{"new":["a"],"result":"t"}"#),
            Message::New {
                ids: vec!["a".into()],
                tokens: false
            }
        );
        assert_eq!(parse(r#"{"auth":true,"new":["a"]}"#), Message::Auth(true));
        // Not what's expected: nothing to do, never a crash.
        for text in ["", "{", "[]", "null", r#"{"new":"a"}"#, r#"{"result":{}}"#] {
            assert_eq!(parse(text), Message::Other, "{text}");
        }
    }
}
