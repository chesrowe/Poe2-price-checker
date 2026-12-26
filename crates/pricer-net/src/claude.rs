//! The chat with Claude: Anthropic's Messages API, with the app's own
//! commands as Claude's tools.
//!
//! One question can take several requests: Claude answers "run this tool",
//! the app runs it here on the player's PC and sends back what it said, and
//! so on until Claude has its answer. The loop is written out rather than
//! left to a helper because some tools wait for the player's yes.
//!
//! The API key is the player's own (Ches, 2026-12-26: each person uses
//! theirs, and never does it go in the repository, a log or a bug report).
//! It lives in [`Key`], which can't be printed, and in the SDK's client; it
//! goes to Anthropic and nowhere else.
//!
//! The conversation only ever grows at its end. The API ties Claude's
//! thinking to the exact messages before it and refuses a request whose
//! earlier part was edited; it also charges a twentieth for what it has read
//! before, which holds only while that part stays the same.

use std::time::Duration;

use anthropic::Client;
use anthropic::error::ApiErrorKind;
use anthropic::types::beta::messages::{
    BetaCacheControl, BetaContentBlock, BetaEffortLevel, BetaFallbacksParam,
    BetaIterationsUsageItem, BetaMessage, BetaMessageParam, BetaMessageStreamEvent,
    BetaOutputConfig, BetaStopReason, BetaTextBlockParam, BetaTool, BetaToolInputSchema,
    BetaToolUnion, MessageCreateParams, MessageCreateSystem,
};
use pricer_core::ask::cost::{Brain, Usage};
use pricer_core::ask::{self, Step};

/// The API's own address; `POE2_PRICER_CLAUDE_URL` points tests elsewhere.
pub const API: &str = "https://api.anthropic.com";

/// The most requests one question may take. A question that needs more is
/// going round in circles, and each one is the player's money.
const MOST_STEPS: usize = 20;

/// The most Claude may write in one go, its thinking included: far over
/// what any answer here needs, so an answer cut off by it is a fault.
const MOST_WRITTEN: i64 = 16_000;

/// How long to wait for the API to say anything more. It sends a sign of
/// life every few seconds even while Claude thinks.
const SILENCE: Duration = Duration::from_secs(90);

/// Lets the API hand a question its safety checks wrongly stopped to
/// another model instead of giving up on it.
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

/// An Anthropic API key. Its `Debug` shows nothing of it, so that no log
/// line or test failure can.
#[derive(Clone, PartialEq, Eq)]
pub struct Key(String);

impl Key {
    /// `None` for text that is plainly not one (a web address, an email, a
    /// password), so that the mistake is caught before it is sent anywhere.
    pub fn new(text: &str) -> Option<Key> {
        let text = text.trim();
        let ok = text.starts_with("sk-ant-")
            && text.len() >= 20
            && text.len() <= 400
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        ok.then(|| Key(text.to_owned()))
    }

    /// The key itself, to encrypt it or to send it to Anthropic.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(hidden)")
    }
}

/// Why a question has no answer, in words for the player.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClaudeError {
    #[error("Set your contact email in Settings first: every request the app sends names it.")]
    NoContact,
    #[error("Anthropic didn't accept your API key. It may have been deleted, or not copied whole.")]
    BadKey,
    #[error(
        "Your Anthropic account is out of credit. Add some in the Anthropic Console, then try again."
    )]
    NoCredit,
    #[error(
        "Your API key isn't allowed to use this model. Try the other one, or check the key's workspace."
    )]
    NotAllowed,
    #[error("Claude is busy right now. Try again in a minute.")]
    Busy,
    #[error("You've reached your Anthropic account's limit for now. Try again in a few minutes.")]
    Limited,
    #[error("Couldn't reach Anthropic. Check your internet connection and try again.")]
    Offline,
    #[error("Claude can't help with that one. Try asking it another way.")]
    Refused,
    #[error("This chat has got too long. Start a new one.")]
    TooLong,
    #[error("The answer got too long and was cut off. Try a smaller question.")]
    CutOff,
    #[error(
        "This is taking a lot of steps. Press Try again to let Claude carry on, or ask something smaller."
    )]
    ManySteps,
    #[error("Anthropic answered with an error: {0}")]
    Other(String),
}

/// What happens while a question is answered.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Claude starts writing again (a new message of the same answer).
    Reply,
    /// More of its words.
    Text(String),
    /// It uses a tool.
    Tool(String),
    /// The tool is done; whether it worked.
    ToolDone { tool: String, ok: bool },
    /// What the chat has cost so far, in dollars.
    Spent(f64),
}

/// The app's side of a tool: runs it, or asks the player.
pub trait Hands {
    /// What Claude is told: the tool's answer, or (`Err`) what went wrong.
    fn take(&mut self, step: Step) -> impl Future<Output = Result<String, String>> + Send;
}

/// A chat so far. Lives in memory only: closing the app forgets it.
#[derive(Default)]
pub struct Chat {
    messages: Vec<BetaMessageParam>,
    /// Where the question being answered starts in `messages`.
    question: usize,
    /// Dollars, all questions together.
    pub spent: f64,
    /// Tokens Claude last had to read.
    pub read: u64,
}

impl Chat {
    /// Whether a question is still waiting for its answer (it was stopped,
    /// or something failed): [`Claude::answer`] with no new question goes
    /// on from there.
    pub fn unanswered(&self) -> bool {
        matches!(self.messages.last(), Some(BetaMessageParam::User(_)))
    }

    /// A new chat would cost noticeably less per question.
    pub fn long(&self) -> bool {
        self.read > ask::cost::LONG_CHAT
    }
}

pub struct Claude {
    client: Client,
}

impl Claude {
    /// `url`: [`API`], or a stand-in's.
    pub fn new(key: &Key, contact_email: &str, url: &str) -> Result<Claude, ClaudeError> {
        let agent = crate::user_agent(contact_email).map_err(|_| ClaudeError::NoContact)?;
        crate::http::install_crypto();
        // Built by hand, not from the environment: a developer's own
        // ANTHROPIC_* variables must not change where a player's key goes.
        let client = Client::builder()
            .api_key(key.expose())
            .base_url(url)
            .default_header("user-agent", agent)
            .read_timeout(SILENCE)
            // A redirect would take the key and the chat somewhere else.
            .max_redirects(0)
            .build()
            .map_err(|e| ClaudeError::Other(e.to_string()))?;
        Ok(Claude { client })
    }

    /// Answers `question`, or with `None` goes on with the last one.
    ///
    /// Dropping the future stops it at any moment and leaves the chat fit
    /// to go on: a message of Claude's is kept only together with the
    /// answers of the tools it asked for (the API refuses one without the
    /// other).
    pub async fn answer(
        &self,
        chat: &mut Chat,
        question: Option<&str>,
        brain: Brain,
        hands: &mut impl Hands,
        mut tell: impl FnMut(Event),
    ) -> Result<(), ClaudeError> {
        if let Some(q) = question {
            chat.question = chat.messages.len();
            chat.messages.push(BetaMessageParam::user(q));
        }
        for _ in 0..MOST_STEPS {
            let reply = self.request(chat, brain, &mut tell).await?;
            match reply.stop_reason {
                Some(BetaStopReason::Refusal) => {
                    // Kept, the refused question would have every later one
                    // refused too.
                    chat.messages.truncate(chat.question);
                    return Err(ClaudeError::Refused);
                }
                Some(BetaStopReason::MaxTokens) => return Err(ClaudeError::CutOff),
                Some(BetaStopReason::ModelContextWindowExceeded) => {
                    return Err(ClaudeError::TooLong);
                }
                Some(BetaStopReason::SchemaEnforcementFailed) => return Err(ClaudeError::Busy),
                _ => {}
            }
            // Only this reason promises that every tool call is whole.
            let calls = reply.stop_reason == Some(BetaStopReason::ToolUse);
            let reply = sendable(reply);
            let mut results = Vec::new();
            for block in &reply.content {
                let BetaContentBlock::ToolUse(call) = block else {
                    continue;
                };
                if !calls {
                    continue;
                }
                tell(Event::Tool(call.name.clone()));
                // One at a time: PoB's calculations fill a core each, and
                // the trade site's limits are shared.
                let done = match ask::step(&call.name, &call.input) {
                    Ok(step) => hands.take(step).await,
                    Err(why) => Err(why),
                };
                tell(Event::ToolDone {
                    tool: call.name.clone(),
                    ok: done.is_ok(),
                });
                results.push(match done {
                    Ok(text) => call.result(said(text)),
                    Err(text) => call.error_result(said(text)),
                });
            }
            if reply.content.is_empty() {
                return Err(ClaudeError::Busy);
            }
            chat.messages.push(reply.into());
            if results.is_empty() {
                return Ok(());
            }
            chat.messages.push(BetaMessageParam::user(results));
        }
        Err(ClaudeError::ManySteps)
    }

    async fn request(
        &self,
        chat: &mut Chat,
        brain: Brain,
        tell: &mut impl FnMut(Event),
    ) -> Result<BetaMessage, ClaudeError> {
        let mut stream = self
            .client
            .beta()
            .messages()
            .create_stream(params(&chat.messages, brain))
            .accumulate()
            .await
            .map_err(|e| in_words(&e.into()))?;
        let before = chat.spent;
        let mut speaking = false;
        while let Some(event) = stream.try_next().await.map_err(|e| in_words(&e.into()))? {
            // Counted as soon as it is known: what was read is paid for
            // even if the player stops the answer half way.
            if let BetaMessageStreamEvent::MessageStart(start) = &event {
                chat.spent = before + dollars(&start.message);
                tell(Event::Spent(chat.spent));
            }
            if let Some(text) = event.text_delta()
                && !text.is_empty()
            {
                if !speaking {
                    speaking = true;
                    tell(Event::Reply);
                }
                tell(Event::Text(text.to_owned()));
            }
        }
        let reply = stream
            .final_message()
            .await
            .map_err(|e| in_words(&e.into()))?;
        chat.spent = before + dollars(&reply);
        chat.read = usages(&reply).iter().map(Usage::read).max().unwrap_or(0);
        tell(Event::Spent(chat.spent));
        Ok(reply)
    }
}

/// The API refuses an empty tool answer's text.
fn said(text: String) -> String {
    if text.trim().is_empty() {
        "(nothing)".into()
    } else {
        text
    }
}

fn params(messages: &[BetaMessageParam], brain: Brain) -> MessageCreateParams {
    let tools: Vec<BetaToolUnion> = ask::tools()
        .into_iter()
        .map(|t| {
            BetaTool::new(t.name, BetaToolInputSchema::from_raw(t.schema))
                .description(t.description.to_owned())
                .into()
        })
        .collect();
    let mut params =
        MessageCreateParams::new(brain.model(), messages.iter().cloned(), MOST_WRITTEN)
            // Marked for the cache here: the tools and instructions come
            // first and are the same for every chat, so a new chat within
            // minutes of the last starts at a twentieth of the price...
            .system(MessageCreateSystem::Blocks(vec![
                BetaTextBlockParam::new(ask::INSTRUCTIONS)
                    .cache_control(BetaCacheControl::ephemeral()),
            ]))
            // ...and at the end, for everything said so far.
            .cache_control(BetaCacheControl::ephemeral())
            .output_config(BetaOutputConfig::new().effort(BetaEffortLevel::Medium))
            .fallbacks(BetaFallbacksParam::Default)
            .add_beta(FALLBACK_BETA);
    params = params.tools(tools);
    params
}

/// A reply as it may be sent back. The API refuses empty text, and where
/// another model took over (a `fallback` block), the first one's thinking
/// and tool calls, which nobody answered.
fn sendable(mut reply: BetaMessage) -> BetaMessage {
    let taken_over = reply
        .content
        .iter()
        .rposition(|b| matches!(b, BetaContentBlock::Fallback(_)));
    let mut at = 0;
    reply.content.retain(|block| {
        let abandoned = taken_over.is_some_and(|t| at < t);
        at += 1;
        match block {
            BetaContentBlock::Text(t) => !t.text.trim().is_empty(),
            BetaContentBlock::Thinking(_)
            | BetaContentBlock::RedactedThinking(_)
            | BetaContentBlock::ToolUse(_) => !abandoned,
            _ => true,
        }
    });
    reply
}

fn count(n: i64) -> u64 {
    u64::try_from(n).unwrap_or(0)
}

/// What each model that worked on a reply took: usually one. Where a second
/// took over, the first is charged for too, and only `iterations` says so.
fn usages(reply: &BetaMessage) -> Vec<Usage> {
    let u = &reply.usage;
    let each: Vec<Usage> = u
        .iterations
        .iter()
        .flatten()
        .filter_map(|i| match i {
            BetaIterationsUsageItem::Message(m) => Some(Usage {
                model: m.model.as_ref().unwrap_or(&reply.model).as_str().to_owned(),
                input: count(m.input_tokens),
                cache_write: count(m.cache_creation_input_tokens),
                cache_read: count(m.cache_read_input_tokens),
                output: count(m.output_tokens),
            }),
            BetaIterationsUsageItem::FallbackMessage(m) => Some(Usage {
                model: m.model.as_str().to_owned(),
                input: count(m.input_tokens),
                cache_write: count(m.cache_creation_input_tokens),
                cache_read: count(m.cache_read_input_tokens),
                output: count(m.output_tokens),
            }),
            _ => None,
        })
        .collect();
    if !each.is_empty() {
        return each;
    }
    vec![Usage {
        model: reply.model.as_str().to_owned(),
        input: count(u.input_tokens),
        cache_write: count(u.cache_creation_input_tokens.unwrap_or(0)),
        cache_read: count(u.cache_read_input_tokens.unwrap_or(0)),
        output: count(u.output_tokens),
    }]
}

fn dollars(reply: &BetaMessage) -> f64 {
    usages(reply).iter().map(Usage::dollars).sum()
}

fn in_words(e: &anthropic::Error) -> ClaudeError {
    use anthropic::Error;
    let (kind, message) = match e {
        Error::Api(e) => (e.kind(), e.message()),
        Error::Event(e) => (e.kind(), e.message()),
        Error::Timeout(_) | Error::Connection(_) => return ClaudeError::Offline,
        e => return ClaudeError::Other(first_line(&e.to_string())),
    };
    let says = |words: &str| message.is_some_and(|m| m.to_lowercase().contains(words));
    match kind {
        ApiErrorKind::Authentication => ClaudeError::BadKey,
        ApiErrorKind::PaymentRequired => ClaudeError::NoCredit,
        // How the API has long said it, and still may.
        ApiErrorKind::BadRequest if says("credit balance") => ClaudeError::NoCredit,
        ApiErrorKind::BadRequest if says("prompt is too long") => ClaudeError::TooLong,
        ApiErrorKind::ContentTooLarge => ClaudeError::TooLong,
        ApiErrorKind::PermissionDenied | ApiErrorKind::NotFound => ClaudeError::NotAllowed,
        ApiErrorKind::RateLimit => ClaudeError::Limited,
        ApiErrorKind::Overloaded
        | ApiErrorKind::InternalServerError
        | ApiErrorKind::ServiceUnavailable
        | ApiErrorKind::GatewayTimeout => ClaudeError::Busy,
        _ => ClaudeError::Other(first_line(message.unwrap_or("no reason given"))),
    }
}

/// Enough of a message to act on, without a page of it in the chat. An
/// error can quote the request, so what a report may not have goes here
/// too: the player may copy it.
fn first_line(text: &str) -> String {
    let line: String = text
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(200)
        .collect();
    ask::report::redact(&line, &[])
}

#[cfg(test)]
mod tests {
    use super::*;
    use pricer_core::ask::Proposal;
    use serde_json::{Value, json};
    use std::sync::Mutex;
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    const KEY: &str = "sk-ant-api03-not-a-real-key";

    /// One message of the stand-in Claude's, as the API streams it.
    fn message(content: &[Value], stop: &str) -> String {
        let mut out = String::new();
        let mut event = |v: Value| {
            out.push_str(&format!(
                "event: {}\ndata: {v}\n\n",
                v["type"].as_str().unwrap()
            ));
        };
        event(json!({ "type": "message_start", "message": {
            "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-opus-5-6",
            "content": [], "stop_reason": null, "stop_sequence": null,
            "usage": { "input_tokens": 100_000, "output_tokens": 0 },
        }}));
        for (i, block) in content.iter().enumerate() {
            let (start, delta) = match block["type"].as_str().unwrap() {
                "text" => (
                    json!({ "type": "text", "text": "" }),
                    Some(json!({ "type": "text_delta", "text": block["text"] })),
                ),
                "tool_use" => (
                    json!({ "type": "tool_use", "id": block["id"], "name": block["name"], "input": {} }),
                    Some(
                        json!({ "type": "input_json_delta", "partial_json": block["input"].to_string() }),
                    ),
                ),
                "thinking" => (
                    json!({ "type": "thinking", "thinking": "", "signature": "" }),
                    Some(json!({ "type": "signature_delta", "signature": block["signature"] })),
                ),
                _ => (block.clone(), None),
            };
            event(json!({ "type": "content_block_start", "index": i, "content_block": start }));
            if let Some(delta) = delta {
                event(json!({ "type": "content_block_delta", "index": i, "delta": delta }));
            }
            event(json!({ "type": "content_block_stop", "index": i }));
        }
        event(json!({
            "type": "message_delta",
            "delta": { "stop_reason": stop, "stop_sequence": null },
            "usage": { "output_tokens": 10_000 },
        }));
        event(json!({ "type": "message_stop" }));
        out
    }

    /// Answers with each of these in turn.
    struct InTurn(Mutex<Vec<ResponseTemplate>>);

    impl Respond for InTurn {
        fn respond(&self, _: &Request) -> ResponseTemplate {
            self.0.lock().unwrap().remove(0)
        }
    }

    fn streamed(content: &[Value], stop: &str) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_raw(message(content, stop), "text/event-stream")
    }

    fn refused(status: u16, kind: &str, message: &str) -> ResponseTemplate {
        ResponseTemplate::new(status)
            .insert_header("x-should-retry", "false")
            .set_body_json(
                json!({ "type": "error", "error": { "type": kind, "message": message } }),
            )
    }

    async fn stand_in(answers: Vec<ResponseTemplate>) -> (MockServer, Claude) {
        let server = MockServer::start().await;
        Mock::given(wiremock::matchers::path("/v1/messages"))
            .respond_with(InTurn(Mutex::new(answers)))
            .mount(&server)
            .await;
        let claude = Claude::new(&Key::new(KEY).unwrap(), "me@example.com", &server.uri()).unwrap();
        (server, claude)
    }

    async fn sent(server: &MockServer) -> Vec<Value> {
        let all = server.received_requests().await.unwrap();
        all.iter().map(|r| r.body_json().unwrap()).collect()
    }

    /// Does what it's told and remembers what that was.
    #[derive(Default)]
    struct Fake(Vec<Step>);

    impl Hands for Fake {
        async fn take(&mut self, step: Step) -> Result<String, String> {
            self.0.push(step.clone());
            match step {
                Step::Run(run) if run.args[0] == "checkup" => Ok("{\"findings\":3}".into()),
                Step::Run(_) => Err("no build yet".into()),
                Step::Ask(_) => Ok("The player agreed.".into()),
            }
        }
    }

    fn text(t: &str) -> Value {
        json!({ "type": "text", "text": t })
    }

    fn call(id: &str, name: &str, input: Value) -> Value {
        json!({ "type": "tool_use", "id": id, "name": name, "input": input })
    }

    /// The condition the whole chat stands on: Claude names a tool, the
    /// app runs it, and Claude goes on from what it said.
    #[tokio::test]
    async fn claude_uses_the_apps_tools_and_answers_from_them() {
        let thinking = json!({ "type": "thinking", "signature": "signed" });
        let (server, claude) = stand_in(vec![
            streamed(
                &[
                    thinking.clone(),
                    text("Let me look."),
                    call("t1", "check_up", json!({})),
                    call("t2", "skill_rotation", json!({ "steps": ["Viper Strike"] })),
                ],
                "tool_use",
            ),
            streamed(&[text("Three "), text("things.")], "end_turn"),
        ])
        .await;
        let (mut chat, mut hands, mut told) = (Chat::default(), Fake::default(), Vec::new());
        claude
            .answer(
                &mut chat,
                Some("What's wrong?"),
                Brain::Best,
                &mut hands,
                |e| {
                    told.push(e);
                },
            )
            .await
            .unwrap();
        assert_eq!(hands.0.len(), 2);

        let asked = sent(&server).await;
        assert_eq!(asked.len(), 2);
        let first = &asked[0];
        assert_eq!(first["model"], "claude-opus-5-6");
        assert_eq!(first["fallbacks"], "default");
        assert_eq!(first["tools"].as_array().unwrap().len(), ask::tools().len());
        assert_eq!(first["system"][0]["text"], ask::INSTRUCTIONS);
        let said = asked[1]["messages"].as_array().unwrap();
        assert_eq!(said.len(), 3);
        // What was sent before is sent again as it was: only the end grows.
        assert_eq!(said[0], first["messages"][0]);
        assert_eq!(asked[1]["tools"], first["tools"]);
        assert_eq!(said[1]["content"][0]["signature"], "signed");
        assert_eq!(said[2]["content"][0]["tool_use_id"], "t1");
        assert!(said[2]["content"][0].to_string().contains("findings"));
        assert_eq!(said[2]["content"][1]["is_error"], true);
        assert!(said[2]["content"][1].to_string().contains("no build yet"));

        let words: String = told
            .iter()
            .filter_map(|e| match e {
                Event::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(words, "Let me look.Three things.");
        assert!(told.contains(&Event::ToolDone {
            tool: "check_up".into(),
            ok: true
        }));
        // Two messages of 100,000 read and 10,000 written.
        assert!(
            (chat.spent - 2.0 * (0.4 + 0.2)).abs() < 1e-9,
            "{}",
            chat.spent
        );
        assert!(!chat.unanswered());
    }

    #[tokio::test]
    async fn the_key_goes_only_in_its_own_header() {
        let (server, claude) = stand_in(vec![streamed(&[text("Hi.")], "end_turn")]).await;
        claude
            .answer(
                &mut Chat::default(),
                Some("Hi"),
                Brain::Cheaper,
                &mut Fake::default(),
                |_| {},
            )
            .await
            .unwrap();
        let request = &server.received_requests().await.unwrap()[0];
        let holding: Vec<_> = (request.headers.iter())
            .filter(|(_, v)| v.to_str().is_ok_and(|v| v.contains(KEY)))
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(holding, ["authorization"]);
        assert!(
            request.headers["user-agent"]
                .to_str()
                .unwrap()
                .starts_with("poe2-pricer/")
        );
        assert!(!String::from_utf8_lossy(&request.body).contains("sk-ant"));
        assert_eq!(sent(&server).await[0]["model"], "claude-sonnet-5-6");
        let key = Key::new(KEY).unwrap();
        assert!(!format!("{key:?}").contains("not-a-real"));
    }

    #[test]
    fn what_is_plainly_no_key_is_caught() {
        for not in [
            "",
            "hello",
            "me@example.com",
            "sk-ant-",
            "sk-ant-api03-with a space in it",
        ] {
            assert!(Key::new(not).is_none(), "{not}");
        }
        assert_eq!(Key::new(&format!(" {KEY}\n")).unwrap().expose(), KEY);
        assert!(matches!(
            Claude::new(&Key::new(KEY).unwrap(), "", API),
            Err(ClaudeError::NoContact)
        ));
    }

    /// A tool there isn't, or one asked for wrongly, goes back to Claude as
    /// a mistake to put right, and never reaches the app.
    #[tokio::test]
    async fn a_call_that_makes_no_sense_is_told_to_claude() {
        let (server, claude) = stand_in(vec![
            streamed(&[call("t1", "delete_everything", json!({}))], "tool_use"),
            streamed(&[text("Sorry.")], "end_turn"),
        ])
        .await;
        let mut hands = Fake::default();
        claude
            .answer(
                &mut Chat::default(),
                Some("x"),
                Brain::Best,
                &mut hands,
                |_| {},
            )
            .await
            .unwrap();
        assert!(hands.0.is_empty());
        assert!(
            sent(&server).await[1]["messages"][2]
                .to_string()
                .contains("there is no tool")
        );
    }

    #[tokio::test]
    async fn a_change_is_handed_over_as_a_question() {
        let input = json!({ "why": "x", "changes": [{ "kind": "level", "level": 90 }] });
        let (_server, claude) = stand_in(vec![
            streamed(&[call("t1", "change_build", input)], "tool_use"),
            streamed(&[text("Done.")], "end_turn"),
        ])
        .await;
        let mut hands = Fake::default();
        claude
            .answer(
                &mut Chat::default(),
                Some("x"),
                Brain::Best,
                &mut hands,
                |_| {},
            )
            .await
            .unwrap();
        assert!(matches!(hands.0[..], [Step::Ask(Proposal::Build { .. })]));
    }

    /// Stopped while a tool runs, the chat can go on: the API would refuse
    /// a tool call with no answer after it.
    #[tokio::test]
    async fn a_stopped_question_leaves_the_chat_whole() {
        struct Forever;
        impl Hands for Forever {
            async fn take(&mut self, _: Step) -> Result<String, String> {
                std::future::pending().await
            }
        }
        let (server, claude) = stand_in(vec![
            streamed(&[call("t1", "check_up", json!({}))], "tool_use"),
            streamed(&[text("Fine.")], "end_turn"),
        ])
        .await;
        let mut chat = Chat::default();
        let stopped = tokio::time::timeout(
            Duration::from_millis(700),
            claude.answer(&mut chat, Some("one"), Brain::Best, &mut Forever, |_| {}),
        )
        .await;
        assert!(stopped.is_err());
        assert!(chat.unanswered() && chat.spent > 0.0);
        claude
            .answer(
                &mut chat,
                Some("two"),
                Brain::Best,
                &mut Fake::default(),
                |_| {},
            )
            .await
            .unwrap();
        let said = sent(&server).await[1]["messages"].to_string();
        assert!(said.contains("one") && said.contains("two") && !said.contains("tool_use"));
    }

    #[tokio::test]
    async fn a_refused_question_is_forgotten() {
        let (server, claude) = stand_in(vec![
            streamed(&[], "refusal"),
            streamed(&[text("Hello.")], "end_turn"),
        ])
        .await;
        let mut chat = Chat::default();
        let got = claude
            .answer(
                &mut chat,
                Some("bad"),
                Brain::Best,
                &mut Fake::default(),
                |_| {},
            )
            .await;
        assert_eq!(got, Err(ClaudeError::Refused));
        claude
            .answer(
                &mut chat,
                Some("good"),
                Brain::Best,
                &mut Fake::default(),
                |_| {},
            )
            .await
            .unwrap();
        assert!(
            !sent(&server).await[1]["messages"]
                .to_string()
                .contains("bad")
        );
    }

    #[tokio::test]
    async fn another_model_taking_over_is_sent_back_as_the_api_wants_it() {
        let (server, claude) = stand_in(vec![
            streamed(
                &[
                    json!({ "type": "thinking", "signature": "first" }),
                    call("t0", "character", json!({})),
                    json!({ "type": "fallback", "from": { "model": "claude-opus-5-6" }, "to": { "model": "claude-opus-4-8" }, "trigger": { "type": "refusal", "category": null } }),
                    call("t1", "check_up", json!({})),
                ],
                "tool_use",
            ),
            streamed(&[text("Ok.")], "end_turn"),
        ])
        .await;
        let mut hands = Fake::default();
        claude
            .answer(
                &mut Chat::default(),
                Some("x"),
                Brain::Best,
                &mut hands,
                |_| {},
            )
            .await
            .unwrap();
        assert_eq!(hands.0.len(), 1, "only the second model's call is run");
        let said = sent(&server).await[1]["messages"][1].to_string();
        assert!(!said.contains("first") && !said.contains("t0"), "{said}");
        assert!(said.contains("fallback") && said.contains("t1"), "{said}");
    }

    #[tokio::test]
    async fn what_goes_wrong_is_said_in_plain_words_and_can_be_tried_again() {
        let low = "Your credit balance is too low to access the Anthropic API.";
        let (_server, claude) = stand_in(vec![
            refused(401, "authentication_error", "invalid x-api-key"),
            refused(400, "invalid_request_error", low),
            refused(429, "rate_limit_error", "slow down"),
            refused(529, "overloaded_error", "Overloaded"),
            refused(
                400,
                "invalid_request_error",
                "messages: sk-ant-secret is odd",
            ),
            streamed(&[text("Hello.")], "end_turn"),
        ])
        .await;
        let mut chat = Chat::default();
        let mut question = Some("hi");
        for want in [
            ClaudeError::BadKey,
            ClaudeError::NoCredit,
            ClaudeError::Limited,
            ClaudeError::Busy,
        ] {
            let got = claude
                .answer(
                    &mut chat,
                    question.take(),
                    Brain::Best,
                    &mut Fake::default(),
                    |_| {},
                )
                .await;
            assert_eq!(got, Err(want));
            assert!(chat.unanswered());
        }
        let odd = claude
            .answer(&mut chat, None, Brain::Best, &mut Fake::default(), |_| {})
            .await
            .unwrap_err()
            .to_string();
        assert!(odd.contains("is odd") && !odd.contains("secret"), "{odd}");
        claude
            .answer(&mut chat, None, Brain::Best, &mut Fake::default(), |_| {})
            .await
            .unwrap();
        assert!(!chat.unanswered());
    }

    #[tokio::test]
    async fn a_question_that_goes_round_in_circles_is_stopped() {
        let again = || streamed(&[call("t", "check_up", json!({}))], "tool_use");
        let (_server, claude) = stand_in((0..MOST_STEPS).map(|_| again()).collect()).await;
        let mut chat = Chat::default();
        let got = claude
            .answer(
                &mut chat,
                Some("x"),
                Brain::Best,
                &mut Fake::default(),
                |_| {},
            )
            .await;
        assert_eq!(got, Err(ClaudeError::ManySteps));
        assert!(chat.unanswered(), "Try again goes on from there");
    }
}
