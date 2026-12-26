//! "Travel to Hideout": the trade site's own button on an instant-buyout
//! listing, pressed from the app. The site takes the player's character
//! (in the running game, on the same account) to the seller's hideout,
//! where the item is bought from the seller's shop. Nothing is typed into
//! the game and no key is sent (rule 1): the site does it through the
//! player's game session.
//!
//! How the site does it (seen in other tools that press this button: PoE
//! Overlay II, Exiled Exchange 2's short-lived travel button, MrW Overlay's
//! `internal/trade/hideout.go`, and poe2-oracle's `whisper.rs`):
//!
//! 1. A fetch made with the user's session (POESESSID) carries
//!    `listing.hideout_token` on an instant-buyout listing. An anonymous
//!    fetch carries none: checked on Ches's PC on 2026-12-19, five
//!    instant-buyout listings fetched anonymously, no token on any.
//! 2. `POST /api/trade2/whisper` with `{"token": ...}` and the same session
//!    answers `{"success": true}` when the site sent the character.
//! 3. When the listing is in demand, the site answers without success and
//!    its own page asks "Teleport anyway?"; a second press sends
//!    `{"token": ..., "continue": true}`. The app asks the same question
//!    and sends `continue` only when the user presses again: never by
//!    itself (rule 4: nothing is retried).
//!
//! The token is a JSON Web Token that lapses five minutes after the fetch,
//! so the app fetches the listing again on each press rather than keeping
//! tokens from the search (whose fetches stay anonymous, rule 7).
//!
//! Ches allowed the POESESSID for this on 2026-12-19 (CLAUDE.md rule 7).

use serde::Deserialize;

use crate::trade::FetchResult;

/// Whether the site offers "Travel to Hideout" on this listing: an instant
/// buyout, which is a listing with a gold fee (EE2's rule, as the price
/// summary's `instant`).
pub fn can_travel(result: &FetchResult) -> bool {
    result.listing.fee.is_some()
}

/// The body of the whisper endpoint's request: the listing's token, and
/// `continue` only on the second press of a listing in demand.
pub fn request_body(token: &str, anyway: bool) -> String {
    let mut body = serde_json::json!({ "token": token });
    if anyway {
        body["continue"] = serde_json::json!(true);
    }
    body.to_string()
}

/// What the site made of a press it took (an HTTP 2xx).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// `"success": true`: the character is on its way.
    Done,
    /// Anything else: the site took the request but didn't act. On a first
    /// press that means the listing is in demand ("Teleport anyway?"); on
    /// the second, that the site won't (the item sold, the seller left).
    NotDone,
}

/// Reads the whisper endpoint's answer. Lenient: any body that doesn't say
/// `"success": true` is [`Answer::NotDone`].
pub fn read_answer(body: &str) -> Answer {
    #[derive(Deserialize)]
    struct Body {
        #[serde(default)]
        success: bool,
    }
    match serde_json::from_str::<Body>(body) {
        Ok(Body { success: true }) => Answer::Done,
        _ => Answer::NotDone,
    }
}

/// What looking a listing up again, with the session, came to.
///
/// Three answers, not an optional token: "not found" and "found, but no
/// token" were one at first, so a lapsed POESESSID told Ches that every
/// listing had sold (2026-12-22). The site doesn't refuse a session it no
/// longer takes; it answers as to anyone not signed in, without the token.
#[derive(Clone, PartialEq, Eq)]
pub enum Lookup {
    /// The listing's hideout token.
    Token(String),
    /// The listing is there, but came without a token.
    NoToken,
    /// The search no longer finds the listing.
    Gone,
}

// By hand: a token acts for the user's account while it lasts.
impl std::fmt::Debug for Lookup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Lookup::Token(_) => "Token(hidden)",
            Lookup::NoToken => "NoToken",
            Lookup::Gone => "Gone",
        })
    }
}

/// What a press came to, for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The site sent the character to the seller's hideout.
    Done,
    /// The first press wasn't acted on: the listing is in demand. The site's
    /// own page asks "Teleport anyway?"; so does the app.
    InDemand,
    /// The site won't do it for this listing any more (sold, delisted, the
    /// seller left).
    Gone,
    /// The listing is there but the site gave no token for it, so nothing
    /// was pressed: it didn't take the session ([`Lookup::NoToken`]).
    NoToken,
}

impl Outcome {
    /// What `answer` comes to, for a press made with `anyway` (the second
    /// press of one in demand) or not.
    pub fn of(answer: Answer, anyway: bool) -> Outcome {
        match (answer, anyway) {
            (Answer::Done, _) => Outcome::Done,
            (Answer::NotDone, false) => Outcome::InDemand,
            (Answer::NotDone, true) => Outcome::Gone,
        }
    }
}

/// The listing `id` among the ids a search for it found
/// (`trader::listing_search`): none when it's no longer listed as it was
/// (sold, repriced, taken down), so no other listing is ever travelled to.
pub fn find_listing<'a>(ids: &'a [String], id: &str) -> Option<&'a String> {
    ids.iter().find(|candidate| candidate.as_str() == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(json: &str) -> FetchResult {
        serde_json::from_str(json).expect("a fetch result")
    }

    #[test]
    fn only_instant_buyouts_offer_travel() {
        let instant = listing(
            r#"{"id":"a","listing":{"fee":12,"price":{"type":"~b/o","amount":1,"currency":"exalted"}},
                "item":{"typeLine":"Sapphire Ring"}}"#,
        );
        let in_person = listing(
            r#"{"id":"b","listing":{"price":{"type":"~price","amount":1,"currency":"exalted"}},
                "item":{"typeLine":"Sapphire Ring"}}"#,
        );
        assert!(can_travel(&instant));
        assert!(!can_travel(&in_person));
    }

    #[test]
    fn a_signed_in_fetch_carries_the_token_and_an_anonymous_one_none() {
        let signed_in =
            listing(r#"{"id":"a","listing":{"fee":12,"hideout_token":"aaa.bbb.ccc"},"item":{}}"#);
        assert_eq!(
            signed_in.listing.hideout_token.as_deref(),
            Some("aaa.bbb.ccc")
        );
        let anonymous = listing(r#"{"id":"a","listing":{"fee":12},"item":{}}"#);
        assert_eq!(anonymous.listing.hideout_token, None);
    }

    #[test]
    fn the_token_is_never_written_out() {
        // A fetch result goes into the harness's state dumps and the
        // optimizer's saved results: the token (it acts for the user's
        // account for five minutes) must not.
        let signed_in =
            listing(r#"{"id":"a","listing":{"fee":12,"hideout_token":"aaa.bbb.ccc"},"item":{}}"#);
        let written = serde_json::to_string(&signed_in).unwrap();
        assert!(!written.contains("aaa.bbb.ccc"), "{written}");
    }

    #[test]
    fn continue_goes_only_with_the_second_press() {
        // Compared as JSON: the order of the keys means nothing to the site,
        // and is another one when a crate built beside this turns on
        // serde_json's `preserve_order` (the anthropic one does).
        let body = |anyway| -> serde_json::Value {
            serde_json::from_str(&request_body("t", anyway)).unwrap()
        };
        assert_eq!(body(false), serde_json::json!({ "token": "t" }));
        assert_eq!(
            body(true),
            serde_json::json!({ "token": "t", "continue": true })
        );
    }

    #[test]
    fn answers_are_read_leniently() {
        assert_eq!(read_answer(r#"{"success":true}"#), Answer::Done);
        assert_eq!(read_answer(r#"{"success":false}"#), Answer::NotDone);
        assert_eq!(read_answer("{}"), Answer::NotDone);
        assert_eq!(read_answer("not json"), Answer::NotDone);
    }

    #[test]
    fn a_first_refusal_asks_and_a_second_gives_up() {
        assert_eq!(Outcome::of(Answer::Done, false), Outcome::Done);
        assert_eq!(Outcome::of(Answer::Done, true), Outcome::Done);
        assert_eq!(Outcome::of(Answer::NotDone, false), Outcome::InDemand);
        assert_eq!(Outcome::of(Answer::NotDone, true), Outcome::Gone);
    }

    #[test]
    fn the_listing_is_found_by_its_id_only() {
        let ids = vec!["x".to_owned(), "y".to_owned()];
        assert_eq!(find_listing(&ids, "y").map(String::as_str), Some("y"));
        assert_eq!(find_listing(&ids, "z"), None);
    }
}
