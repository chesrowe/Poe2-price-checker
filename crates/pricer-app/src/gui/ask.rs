//! The "Ask Claude" window: a chat about the character being played, where
//! Claude looks things up with the app's own tools (`crate::ask`).
//!
//! It is mostly for friends of Ches's, who used to ask Ches, who asked
//! Claude in another program and carried the answers back (Ches,
//! 2026-12-26). So it takes for granted that whoever sits here knows neither
//! what an API key is nor what a tool is: a first screen that says where to
//! get a key and what it costs, questions to start from, and otherwise a
//! box to type in.
//!
//! What it never does by itself: change the build or a rotation, or send a
//! bug report. Those show in a box in the chat, in the app's own words and
//! numbers, and wait for a button. Nothing is ever saved from here: a change
//! goes into the build's plan, like one made in any of the build windows.
//!
//! The window asks and shows; talking to Claude is a task on the worker's
//! threads ([`run`]), which speaks to the window through a channel. What
//! only the app can do (change the plan, open a page) is left in
//! [`AskWindow::take_dos`].

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::ask::cost::{Brain, dollars_text};
use pricer_core::ask::report::{LONGEST_BODY, LONGEST_TITLE, redact};
use pricer_core::ask::{self, Piece, Proposal, STARTERS, Step};
use pricer_core::pob::Change;
use pricer_net::claude::{Chat, Claude, ClaudeError, Event, Hands, Key};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::panel::{BAD, MUTED, PRICE};
use crate::ask::{Preview, Tools};

pub const WINDOW_TITLE: &str = "Ask Claude";

/// The bit set in the id of a change this window makes to the plan.
pub const ASK: u64 = 1 << 46;

/// Where a key is made.
const KEY_PAGE: &str = "https://platform.claude.com/settings/keys";

const DECLINED: &str =
    "The player said no. Nothing was changed. Don't propose it again unless they ask.";

/// Where the encrypted key lives: beside the cache folder, as the session
/// (`super::session`) does, never in the config, which people send around.
pub fn key_file(cache_dir: &Path) -> PathBuf {
    cache_dir.parent().unwrap_or(cache_dir).join("claude.dat")
}

fn load_key(file: &Path) -> Option<Key> {
    let sealed = std::fs::read(file).ok()?;
    let plain = super::session::unprotect(&sealed).ok()?;
    Key::new(std::str::from_utf8(&plain).ok()?)
}

fn save_key(file: &Path, key: &Key) -> anyhow::Result<()> {
    let sealed = super::session::protect(key.expose().as_bytes())?;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(file, sealed)?;
    Ok(())
}

/// What the app does for the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Do {
    /// Make a change to the build's plan; its answer comes back through
    /// [`AskWindow::edit_answered`].
    Change(Change),
    /// Add the rotation in this code to the build's own.
    Rotation(String),
    Open(String),
    Copy(String),
    Cheaper(bool),
}

/// A line of the chat.
enum Entry {
    You(String),
    Claude(String),
    /// A tool used: `None` while it runs, then whether it worked.
    Tool(String, Option<bool>),
    /// How a proposal ended, or what went wrong.
    Note {
        text: String,
        bad: bool,
        link: Option<String>,
    },
}

/// What waits for the player's yes.
enum Card {
    Build {
        why: String,
        preview: Preview,
        changes: Vec<Change>,
    },
    Rotation {
        why: String,
        name: String,
        steps: Vec<String>,
        code: String,
    },
    Report {
        title: String,
        body: String,
        /// Said under it: something private was taken out, it failed...
        note: Option<String>,
        sending: bool,
    },
}

struct Asked {
    card: Card,
    /// Claude's answer to its tool: what the player decided.
    reply: oneshot::Sender<Result<String, String>>,
}

/// Changes agreed to and on their way into the plan, one at a time.
struct Applying {
    left: usize,
    failed: Vec<String>,
    reply: oneshot::Sender<Result<String, String>>,
}

/// From the task to the window.
enum Said {
    Event(Event),
    Asked(Asked),
    ReportSent(Result<String, String>),
    Done(Result<(), ClaudeError>),
}

/// The question being answered.
struct Running {
    task: tokio::task::AbortHandle,
    said: Receiver<Said>,
    tell: Sender<Said>,
    /// The build it is about: a yes must not change another character's.
    build: Option<PathBuf>,
}

pub struct AskWindow {
    pub open: bool,
    key_file: PathBuf,
    /// The key may be read and written (not on a scripted run on the
    /// player's own files).
    keep: bool,
    key: Option<Key>,
    /// The key screen is shown though there is a key: to change it.
    changing_key: bool,
    typed_key: String,
    key_problem: Option<String>,

    contact: String,
    tools: Tools,
    /// Words that must not be in a report: characters, the account, the
    /// PC's user.
    names: Vec<String>,
    brain: Brain,

    entries: Vec<Entry>,
    /// The conversation as Claude has it, shared with the task: it stays
    /// when a question is stopped.
    chat: Arc<tokio::sync::Mutex<Chat>>,
    spent: f64,
    long: bool,
    /// The last question has no answer yet and can be tried again.
    can_retry: bool,
    typed: String,
    running: Option<Running>,
    asked: Option<Asked>,
    applying: Option<Applying>,
    dos: Vec<Do>,
    /// The height the part under the chat took last frame.
    footer: f32,
    /// The typing box is to take the keyboard.
    focus: bool,
    runtime: tokio::runtime::Handle,
}

impl AskWindow {
    pub fn new(
        config_file: PathBuf,
        cache_dir: PathBuf,
        keep: bool,
        runtime: tokio::runtime::Handle,
    ) -> AskWindow {
        let key_file = key_file(&cache_dir);
        AskWindow {
            open: false,
            key: keep.then(|| load_key(&key_file)).flatten(),
            key_file,
            keep,
            changing_key: false,
            typed_key: String::new(),
            key_problem: None,
            contact: String::new(),
            tools: Tools {
                config: config_file,
                cache_dir,
                build: None,
            },
            names: Vec::new(),
            brain: Brain::Best,
            entries: Vec::new(),
            chat: Arc::default(),
            spent: 0.0,
            long: false,
            can_retry: false,
            typed: String::new(),
            running: None,
            asked: None,
            applying: None,
            dos: Vec::new(),
            footer: 90.0,
            focus: true,
            runtime,
        }
    }

    pub fn configure(
        &mut self,
        config: &pricer_core::Config,
        build: Option<PathBuf>,
        names: Vec<String>,
    ) {
        self.contact.clone_from(&config.contact_email);
        self.brain = if config.ask_cheaper {
            Brain::Cheaper
        } else {
            Brain::Best
        };
        self.tools.build = build;
        self.names = names;
        if !config.shop_account.trim().is_empty() {
            self.names.push(config.shop_account.trim().to_owned());
        }
        for var in ["USERNAME", "USER"] {
            self.names.extend(std::env::var(var).ok());
        }
    }

    pub fn take_dos(&mut self) -> Vec<Do> {
        std::mem::take(&mut self.dos)
    }

    /// Whether nothing is going on (a harness's "ready"). Waiting for the
    /// player is nothing going on.
    pub fn settled(&self) -> bool {
        let sending =
            matches!(&self.asked, Some(a) if matches!(a.card, Card::Report { sending: true, .. }));
        self.applying.is_none()
            && !sending
            && (self.running.is_none() || self.asked.is_some())
            && self.dos.is_empty()
    }

    /// For the harness. Never the key, only whether there is one.
    pub fn state(&self) -> Value {
        json!({
            "open": self.open,
            "key": self.key.is_some(),
            "running": self.running.is_some(),
            "spent": self.spent,
            "can_retry": self.can_retry,
            "card": self.asked.as_ref().map(|a| match &a.card {
                Card::Build { preview, .. } => json!({ "kind": "build", "lines": preview.lines, "effects": preview.effects }),
                Card::Rotation { name, .. } => json!({ "kind": "rotation", "name": name }),
                Card::Report { title, body, note, .. } => json!({ "kind": "report", "title": title, "body": body, "note": note }),
            }),
            "chat": self.entries.iter().map(|e| match e {
                Entry::You(t) => json!({ "you": t }),
                Entry::Claude(t) => json!({ "claude": t }),
                Entry::Tool(t, ok) => json!({ "tool": t, "ok": ok }),
                Entry::Note { text, bad, link } => json!({ "note": text, "bad": bad, "link": link }),
            }).collect::<Vec<_>>(),
        })
    }

    fn note(&mut self, text: impl Into<String>, bad: bool) {
        self.entries.push(Entry::Note {
            text: text.into(),
            bad,
            link: None,
        });
    }

    /// Asks `question`, or with `None` lets Claude go on with the last.
    fn ask(&mut self, question: Option<String>, ctx: &egui::Context) {
        let Some(key) = self.key.clone() else { return };
        if self.running.is_some() {
            return;
        }
        if let Some(q) = &question {
            self.entries.push(Entry::You(q.clone()));
        }
        self.can_retry = false;
        let (tell, said) = channel();
        let out = Out {
            tell: tell.clone(),
            ctx: ctx.clone(),
        };
        let task = self
            .runtime
            .spawn(run(
                key,
                self.contact.clone(),
                Arc::clone(&self.chat),
                question,
                self.brain,
                Player {
                    tools: self.tools.clone(),
                    names: self.names.clone(),
                    out: out.clone(),
                },
                out,
            ))
            .abort_handle();
        self.running = Some(Running {
            task,
            said,
            tell,
            build: self.tools.build.clone(),
        });
    }

    fn stop(&mut self) {
        if let Some(r) = self.running.take() {
            r.task.abort();
        }
        self.asked = None;
        self.applying = None;
        for e in &mut self.entries {
            if let Entry::Tool(_, ok @ None) = e {
                *ok = Some(false);
            }
        }
        self.can_retry = true;
        self.note("Stopped.", false);
    }

    fn new_chat(&mut self) {
        if let Some(r) = self.running.take() {
            r.task.abort();
        }
        // A chat of its own, not this one emptied: the task just told to
        // stop may still hold it.
        self.chat = Arc::default();
        self.entries.clear();
        self.asked = None;
        self.applying = None;
        self.spent = 0.0;
        self.long = false;
        self.can_retry = false;
        self.focus = true;
    }

    /// What the task has said since the last frame. Called every frame, the
    /// window open or not: an answer goes on while it is closed.
    pub fn listen(&mut self) {
        while let Some(said) = self.running.as_ref().and_then(|r| r.said.try_recv().ok()) {
            match said {
                Said::Event(Event::Reply) => self.entries.push(Entry::Claude(String::new())),
                Said::Event(Event::Text(t)) => {
                    if let Some(Entry::Claude(text)) = self.entries.last_mut() {
                        text.push_str(&t);
                    }
                }
                Said::Event(Event::Tool(t)) => self.entries.push(Entry::Tool(t, None)),
                Said::Event(Event::ToolDone { ok, .. }) => {
                    if let Some(Entry::Tool(_, done)) = self
                        .entries
                        .iter_mut()
                        .rev()
                        .find(|e| matches!(e, Entry::Tool(_, None)))
                    {
                        *done = Some(ok);
                    }
                }
                Said::Event(Event::Spent(dollars)) => self.spent = dollars,
                Said::Asked(asked) => self.asked = Some(asked),
                Said::ReportSent(sent) => self.report_sent(sent),
                Said::Done(done) => {
                    self.running = None;
                    self.focus = true;
                    if let Ok(chat) = self.chat.try_lock() {
                        self.long = chat.long();
                        self.can_retry = done.is_err() && chat.unanswered();
                    }
                    if let Err(e) = done {
                        tracing::warn!(error = %e, "the chat's question has no answer");
                        self.note(e.to_string(), true);
                        // The way out of these two is the key screen.
                        if e == ClaudeError::BadKey {
                            self.changing_key = true;
                            self.key_problem = Some(e.to_string());
                        }
                    }
                }
            }
        }
    }

    /// The player's yes to a change or a rotation.
    fn agree(&mut self) {
        let Some(asked) = self.asked.take() else {
            return;
        };
        let same_build = self
            .running
            .as_ref()
            .is_some_and(|r| r.build == self.tools.build);
        match asked.card {
            Card::Report { .. } => {}
            _ if !same_build => {
                let why = "You're on another character now, so nothing was changed.";
                self.note(why, true);
                let _ = asked.reply.send(Err(
                    "The player changed character meanwhile. Nothing was changed.".into(),
                ));
            }
            Card::Build { changes, .. } => {
                self.applying = Some(Applying {
                    left: changes.len(),
                    failed: Vec::new(),
                    reply: asked.reply,
                });
                self.dos.extend(changes.into_iter().map(Do::Change));
            }
            Card::Rotation { name, code, .. } => {
                self.dos.push(Do::Rotation(code));
                self.note(
                    format!("Added \"{name}\" to your skill rotations. It's in My character, on the Skill rotation tab."),
                    false,
                );
                let _ = asked.reply.send(Ok(
                    "The player agreed: it is added beside their own rotations, and shown on My character's Skill rotation tab.".into(),
                ));
            }
        }
    }

    fn decline(&mut self) {
        if let Some(asked) = self.asked.take() {
            self.note("You said no. Nothing was changed.", false);
            let _ = asked.reply.send(Ok(DECLINED.into()));
        }
    }

    /// PoB made (or refused) one of the changes agreed to.
    pub fn edit_answered(&mut self, failed: Option<String>) {
        let Some(a) = &mut self.applying else { return };
        a.left = a.left.saturating_sub(1);
        a.failed.extend(failed);
        if a.left > 0 {
            return;
        }
        let Some(a) = self.applying.take() else {
            return;
        };
        if a.failed.is_empty() {
            self.note(
                "Added to your build's plan. You can undo, save or drop it in My character.",
                false,
            );
            let _ = a.reply.send(Ok(
                "The player agreed and the changes are in the build's plan, not saved yet: they can undo, save or drop it in My character.".into(),
            ));
        } else {
            let why = a.failed.join("; ");
            self.note(format!("Not all of it could be done: {why}"), true);
            let _ = a.reply.send(Err(format!(
                "The player agreed, but some changes failed: {why}"
            )));
        }
    }

    /// Send pressed: what is sent is what the player sees, so if anything
    /// private was typed in, it is taken out in the box and Send has to be
    /// pressed again.
    fn send_report(&mut self) {
        let names = self.names.clone();
        let contact = self.contact.clone();
        let Some(Asked {
            card:
                Card::Report {
                    title,
                    body,
                    note,
                    sending,
                },
            ..
        }) = &mut self.asked
        else {
            return;
        };
        let clean = |text: &str, most: usize| -> String {
            redact(text.trim(), &names).chars().take(most).collect()
        };
        let (t, b) = (clean(title, LONGEST_TITLE), clean(body, LONGEST_BODY));
        if t.is_empty() || b.is_empty() {
            *note = Some("Write a title and what happened first.".into());
            return;
        }
        if (t.as_str(), b.as_str()) != (title.trim(), body.trim()) {
            (*title, *body) = (t, b);
            *note = Some(
                "Something private was in it (or it was too long). It's taken out: look it over and press Send again.".into(),
            );
            return;
        }
        *sending = true;
        *note = None;
        let Some(tell) = self.running.as_ref().map(|r| r.tell.clone()) else {
            return;
        };
        self.runtime.spawn(async move {
            let sent = pricer_net::report::send(&crate::ask::relay(), &contact, &t, &b).await;
            let _ = tell.send(Said::ReportSent(sent.map_err(|e| e.to_string())));
        });
    }

    fn report_sent(&mut self, sent: Result<String, String>) {
        match sent {
            Ok(url) => {
                tracing::info!(%url, "a bug report sent");
                if let Some(asked) = self.asked.take() {
                    let _ = asked
                        .reply
                        .send(Ok(format!("The player sent the report. It is at {url}")));
                }
                self.entries.push(Entry::Note {
                    text: "Your report was sent. Thank you!".into(),
                    bad: false,
                    link: Some(url),
                });
            }
            Err(e) => {
                tracing::warn!(error = %e, "a bug report not sent");
                if let Some(Asked {
                    card: Card::Report { note, sending, .. },
                    ..
                }) = &mut self.asked
                {
                    *sending = false;
                    *note = Some(format!(
                        "It couldn't be sent: {e}. You can copy it and send it yourself."
                    ));
                }
            }
        }
    }

    fn save_typed_key(&mut self) {
        let Some(key) = Key::new(&self.typed_key) else {
            self.key_problem =
                Some("That isn't an Anthropic key. It starts with sk-ant- and is about 100 characters long: copy all of it.".into());
            return;
        };
        if self.keep
            && let Err(e) = save_key(&self.key_file, &key)
        {
            tracing::warn!(error = %format!("{e:#}"), "the Claude key wasn't kept");
            self.key_problem =
                Some("The key works until the app closes: it couldn't be saved.".into());
        } else {
            self.key_problem = None;
        }
        self.key = Some(key);
        self.typed_key.clear();
        self.changing_key = false;
        self.focus = true;
    }

    fn forget_key(&mut self) {
        if self.keep
            && let Err(e) = std::fs::remove_file(&self.key_file)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            self.key_problem = Some(format!("The key couldn't be deleted: {e}"));
            return;
        }
        self.new_chat();
        self.key = None;
        self.changing_key = false;
        self.key_problem = None;
    }
}

/// The way from the task to the window, which is woken to look.
#[derive(Clone)]
struct Out {
    tell: Sender<Said>,
    ctx: egui::Context,
}

impl Out {
    fn say(&self, said: Said) {
        let _ = self.tell.send(said);
        self.ctx.request_repaint();
    }
}

/// Claude's hands when a player is there: tools run, and what changes
/// anything is put to them.
struct Player {
    tools: Tools,
    names: Vec<String>,
    out: Out,
}

impl Hands for Player {
    async fn take(&mut self, step: Step) -> Result<String, String> {
        let card = match step {
            Step::Run(run) => return self.tools.run(&run).await,
            // Tried first: the player isn't asked about what can't be done.
            Step::Ask(Proposal::Build { why, changes }) => Card::Build {
                preview: self.tools.preview(&changes).await?,
                why,
                changes,
            },
            Step::Ask(Proposal::Rotation { why, rotation }) => Card::Rotation {
                why,
                code: self.tools.run_whole(&rotation.code_command()).await?,
                name: rotation.name,
                steps: rotation.steps,
            },
            Step::Ask(Proposal::Report(report)) => Card::Report {
                title: report.title(&self.names),
                body: report.body(pricer_net::VERSION, &self.names),
                note: None,
                sending: false,
            },
        };
        let (reply, answer) = oneshot::channel();
        self.out.say(Said::Asked(Asked { card, reply }));
        answer
            .await
            .unwrap_or_else(|_| Err("The question was closed without an answer.".into()))
    }
}

async fn run(
    key: Key,
    contact: String,
    chat: Arc<tokio::sync::Mutex<Chat>>,
    question: Option<String>,
    brain: Brain,
    mut player: Player,
    out: Out,
) {
    let done = async {
        let claude = Claude::new(&key, &contact, &crate::ask::url())?;
        let mut chat = chat.lock().await;
        claude
            .answer(&mut chat, question.as_deref(), brain, &mut player, |e| {
                out.say(Said::Event(e));
            })
            .await
    }
    .await;
    // The lock is let go by now: the window reads the chat when told.
    out.say(Said::Done(done));
}

/// The window, over the game. Unlike the build windows it takes the
/// keyboard when clicked, as the Trader's does: it is there to type in.
pub fn window(ctx: &egui::Context, w: &mut AskWindow, fold: &mut super::title_bar::Fold) {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        .with_inner_size([520.0, 680.0])
        .with_min_inner_size(fold.least([360.0, 320.0]));
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("ask claude"),
        builder,
        |ui, _class| {
            let bar = super::title_bar::show(ui, WINDOW_TITLE, fold);
            if bar.closed {
                w.open = false;
                return;
            }
            if bar.folded {
                return;
            }
            egui::CentralPanel::default().show(ui, |ui| {
                super::look::across(ui, |ui| {
                    let height = ui.available_height();
                    contents(ui, w, height);
                })
            });
            super::title_bar::resize_edges(ui);
        },
    );
}

/// The chat, `height` tall in all: in its window, or in the panel for a
/// harness run.
pub fn contents(ui: &mut Ui, w: &mut AskWindow, height: f32) {
    if w.key.is_none() || w.changing_key {
        egui::ScrollArea::vertical()
            .id_salt("ask key")
            .max_height(height)
            .show(ui, |ui| key_screen(ui, w));
        return;
    }
    let mut starter = None;
    // The box and what's under it stay at the bottom; their height is what
    // it was last frame (it changes only as the typed text wraps).
    let room = (height - w.footer).max(80.0);
    egui::ScrollArea::vertical()
        .id_salt("ask chat")
        .max_height(room)
        .min_scrolled_height(room)
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            if w.entries.is_empty() {
                starter = welcome(ui);
            }
            for (i, entry) in w.entries.iter().enumerate() {
                if let Some(url) = show_entry(ui, entry, i) {
                    w.dos.push(Do::Open(url));
                }
            }
            card(ui, w);
            waiting(ui, w);
        });
    let bottom = ui
        .scope(|ui| {
            super::look::separator(ui);
            footer(ui, w);
        })
        .response
        .rect
        .height();
    w.footer = bottom + ui.spacing().item_spacing.y;
    if let Some(q) = starter {
        w.ask(Some(q.to_owned()), &ui.ctx().clone());
    }
}

fn wrapped(ui: &mut Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    ui.add(egui::Label::new(text).wrap())
}

fn key_screen(ui: &mut Ui, w: &mut AskWindow) {
    wrapped(
        ui,
        "Claude is an AI that can look at your character, work out what a change would do and check prices, all with this app's own tools.",
    );
    ui.add_space(8.0);
    wrapped(
        ui,
        "It needs a key of your own from Anthropic, who make Claude. You pay them for what you use: usually a few cents to 25 cents a question. The cost so far is always shown.",
    );
    ui.add_space(12.0);
    ui.label(RichText::new("1. Get a key").strong());
    wrapped(
        ui,
        "Make an account on Anthropic's page, add a little credit ($5 goes a long way), and press Create key.",
    );
    if ui
        .button("Open the key page")
        .on_hover_text(KEY_PAGE)
        .clicked()
    {
        w.dos.push(Do::Open(KEY_PAGE.into()));
    }
    ui.add_space(12.0);
    ui.label(RichText::new("2. Paste it here").strong());
    let typed = ui.add(
        egui::TextEdit::singleline(&mut w.typed_key)
            .password(true)
            .hint_text("sk-ant-...")
            .desired_width(f32::INFINITY),
    );
    let entered = typed.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let mut forget = false;
    ui.horizontal(|ui| {
        let can = !w.typed_key.trim().is_empty();
        if ui.add_enabled(can, egui::Button::new("Save key")).clicked() || (entered && can) {
            w.save_typed_key();
        }
        if w.key.is_some() {
            if ui.button("Cancel").clicked() {
                w.changing_key = false;
                w.key_problem = None;
                w.typed_key.clear();
            }
            forget = ui
                .button("Forget my key")
                .on_hover_text("Deletes the key from this PC")
                .clicked();
        }
    });
    if forget {
        w.forget_key();
    }
    if let Some(p) = &w.key_problem {
        wrapped(ui, RichText::new(p).color(BAD));
    }
    ui.add_space(12.0);
    wrapped(
        ui,
        RichText::new(
            "The key is stored encrypted on this PC and goes only to Anthropic. So do your questions, and what the tools say about your character while answering them.",
        )
        .small()
        .color(MUTED),
    );
}

/// The questions to start from; the one clicked.
fn welcome(ui: &mut Ui) -> Option<&'static str> {
    wrapped(
        ui,
        "Ask anything about your character, an item, a price or the app. For example:",
    );
    ui.add_space(4.0);
    let mut clicked = None;
    for q in STARTERS {
        if ui.button(q).clicked() {
            clicked = Some(q);
        }
    }
    clicked
}

/// One line of the chat; the link clicked in it.
fn show_entry(ui: &mut Ui, entry: &Entry, i: usize) -> Option<String> {
    let mut open = None;
    match entry {
        Entry::You(text) => {
            ui.add_space(8.0);
            egui::Frame::new()
                .fill(Color32::from_white_alpha(14))
                .corner_radius(6.0)
                .inner_margin(egui::Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    wrapped(ui, RichText::new(text).strong());
                });
            ui.add_space(4.0);
        }
        Entry::Claude(text) => {
            ui.push_id(i, |ui| answer(ui, text));
        }
        Entry::Tool(tool, ok) => {
            ui.horizontal(|ui| {
                let doing = ask::doing(tool);
                match ok {
                    None => {
                        ui.add(egui::Spinner::new().size(12.0));
                        ui.label(RichText::new(format!("{doing}...")).small().color(MUTED));
                    }
                    Some(true) => {
                        ui.label(RichText::new(doing).small().color(MUTED));
                    }
                    Some(false) => {
                        ui.label(
                            RichText::new(format!("{doing}: didn't work"))
                                .small()
                                .color(MUTED),
                        );
                    }
                }
            });
        }
        Entry::Note { text, bad, link } => {
            let colour = if *bad { BAD } else { PRICE };
            wrapped(ui, RichText::new(text).color(colour));
            if let Some(url) = link
                && ui.link("See it on the page").on_hover_text(url).clicked()
            {
                open = Some(url.clone());
            }
        }
    }
    open
}

/// An answer's text: lists, bold words, and each skill and debuff with its
/// picture.
fn answer(ui: &mut Ui, text: &str) {
    for line in ask::lines(text) {
        if line.pieces.is_empty() {
            ui.add_space(6.0);
            continue;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if line.bullet {
                ui.label("  •  ");
            }
            for piece in &line.pieces {
                pieces(ui, piece, line.heading);
            }
        });
    }
}

fn pieces(ui: &mut Ui, piece: &Piece, heading: bool) {
    match piece {
        Piece::Text(t) if heading => {
            ui.label(RichText::new(t).strong());
        }
        Piece::Text(t) => {
            ui.label(t);
        }
        Piece::Bold(t) => {
            ui.label(RichText::new(t).strong());
        }
        Piece::Named(name) => {
            use super::gem_icons::{paint_debuff, paint_skill, size_for, skill_texture};
            let size = size_for(ui, egui::TextStyle::Body);
            // Claude marks a name; whether it is a debuff's or a skill's is
            // looked up here. One the game has no picture for stays words.
            if let Some(debuff) = pricer_core::debuffs::named(name) {
                paint_debuff(ui, debuff, size);
                ui.add_space(2.0);
            } else if skill_texture(ui.ctx(), name).is_some() {
                paint_skill(ui, name, size);
                ui.add_space(2.0);
            }
            ui.label(RichText::new(name).strong());
        }
    }
}

enum Press {
    Agree,
    Decline,
    Send,
    Copy(String),
}

/// What waits for the player, if anything does.
fn card(ui: &mut Ui, w: &mut AskWindow) {
    let Some(asked) = &mut w.asked else { return };
    let mut press = None;
    ui.add_space(8.0);
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, PRICE))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            press = match &mut asked.card {
                Card::Build { why, preview, .. } => build_card(ui, why, preview),
                Card::Rotation {
                    why, name, steps, ..
                } => rotation_card(ui, why, name, steps),
                Card::Report {
                    title,
                    body,
                    note,
                    sending,
                } => report_card(ui, title, body, note.as_deref(), *sending),
            };
        });
    match press {
        Some(Press::Agree) => w.agree(),
        Some(Press::Decline) => w.decline(),
        Some(Press::Send) => w.send_report(),
        Some(Press::Copy(text)) => w.dos.push(Do::Copy(text)),
        None => {}
    }
}

fn yes_no(ui: &mut Ui, yes: &str) -> Option<Press> {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if ui.button(RichText::new(yes).strong()).clicked() {
            Some(Press::Agree)
        } else if ui.button("No thanks").clicked() {
            Some(Press::Decline)
        } else {
            None
        }
    })
    .inner
}

fn build_card(ui: &mut Ui, why: &str, preview: &Preview) -> Option<Press> {
    ui.label(RichText::new("Change your build in the app?").strong());
    wrapped(ui, why);
    ui.add_space(4.0);
    for line in &preview.lines {
        answer(ui, &format!("- {line}"));
    }
    ui.add_space(4.0);
    if preview.effects.is_empty() {
        wrapped(
            ui,
            RichText::new("Damage and survival stay about the same.").color(MUTED),
        );
    }
    for effect in &preview.effects {
        wrapped(ui, RichText::new(effect).color(PRICE));
    }
    wrapped(
        ui,
        RichText::new("Goes into the plan, not saved. The game isn't touched.")
            .small()
            .color(MUTED),
    );
    yes_no(ui, "Yes, change it")
}

fn rotation_card(ui: &mut Ui, why: &str, name: &str, steps: &[String]) -> Option<Press> {
    ui.label(RichText::new("Add a skill rotation?").strong());
    wrapped(ui, why);
    ui.add_space(4.0);
    ui.label(RichText::new(name).strong());
    for (i, step) in steps.iter().enumerate() {
        // The skill's name ends where its settings start ("Viper Strike+x3").
        let (skill, settings) = step.split_once('+').unwrap_or((step, ""));
        let more = if settings.is_empty() {
            String::new()
        } else {
            format!(" ({})", settings.replace('+', ", "))
        };
        answer(ui, &format!("{}. [[{}]]{more}", i + 1, skill.trim()));
    }
    wrapped(
        ui,
        RichText::new("Added beside your own rotations and picked. Yours stay as they are.")
            .small()
            .color(MUTED),
    );
    yes_no(ui, "Yes, add it")
}

fn report_card(
    ui: &mut Ui,
    title: &mut String,
    body: &mut String,
    note: Option<&str>,
    sending: bool,
) -> Option<Press> {
    let can_send = !crate::ask::relay().is_empty();
    ui.label(RichText::new("Report a problem with the app").strong());
    wrapped(
        ui,
        if can_send {
            "This goes on a public page that anyone can read. Look it over, change what you like, then send it."
        } else {
            "Look it over and change what you like. The app can't send reports yet: copy it and give it to whoever you got the app from."
        },
    );
    ui.add_space(4.0);
    ui.add_enabled_ui(!sending, |ui| {
        ui.add(egui::TextEdit::singleline(title).desired_width(f32::INFINITY));
        ui.add(
            egui::TextEdit::multiline(body)
                .desired_rows(6)
                .desired_width(f32::INFINITY),
        );
    });
    if let Some(note) = note {
        wrapped(ui, RichText::new(note).color(BAD));
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if sending {
            ui.spinner();
            ui.label("Sending...");
            return None;
        }
        if can_send && ui.button(RichText::new("Send").strong()).clicked() {
            return Some(Press::Send);
        }
        if ui.button("Copy").clicked() {
            return Some(Press::Copy(format!("{title}\n\n{body}")));
        }
        let no = if can_send { "Don't send" } else { "Close" };
        ui.button(no).clicked().then_some(Press::Decline)
    })
    .inner
}

/// "Thinking...": while nothing else shows that something is going on.
fn waiting(ui: &mut Ui, w: &AskWindow) {
    if w.running.is_none() || w.asked.is_some() {
        return;
    }
    let words = if w.applying.is_some() {
        "Changing your build..."
    } else {
        match w.entries.last() {
            Some(Entry::Tool(_, None)) => return,
            Some(Entry::Claude(t)) if !t.is_empty() => return,
            _ => "Thinking...",
        }
    };
    ui.horizontal(|ui| {
        ui.add(egui::Spinner::new().size(12.0));
        ui.label(RichText::new(words).small().color(MUTED));
    });
}

fn footer(ui: &mut Ui, w: &mut AskWindow) {
    let ctx = ui.ctx().clone();
    let busy = w.running.is_some();
    // Enter sends and Shift+Enter starts a line, as in every other chat.
    let boxed = ui.add(
        egui::TextEdit::multiline(&mut w.typed)
            .id(egui::Id::unique("ask claude's question"))
            .hint_text("Ask a question, or paste an item")
            .return_key(egui::KeyboardShortcut::new(
                egui::Modifiers::SHIFT,
                egui::Key::Enter,
            ))
            .desired_rows(2)
            .desired_width(f32::INFINITY),
    );
    if std::mem::take(&mut w.focus) {
        boxed.request_focus();
    }
    let entered =
        boxed.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
    let can = !busy && !w.typed.trim().is_empty();
    ui.horizontal(|ui| {
        if busy {
            if ui.button("Stop").clicked() {
                w.stop();
            }
        } else if ui.add_enabled(can, egui::Button::new("Ask")).clicked() || (entered && can) {
            let q = std::mem::take(&mut w.typed).trim().to_owned();
            w.ask(Some(q), &ctx);
            w.focus = true;
        }
        if w.can_retry && !busy && ui.button("Try again").clicked() {
            w.ask(None, &ctx);
        }
        if !w.entries.is_empty()
            && ui
                .button("New chat")
                .on_hover_text("Claude forgets this one. A short chat costs less per question.")
                .clicked()
        {
            w.new_chat();
        }
        ui.label(
            RichText::new(format!("Cost: {}", dollars_text(w.spent)))
                .small()
                .color(MUTED),
        )
        .on_hover_text("What this chat has cost so far, by Anthropic's price list. Your bill on their page is what counts.");
    });
    if w.long {
        wrapped(
            ui,
            RichText::new("This chat is long, so each question costs more. New chat starts fresh.")
                .small()
                .color(PRICE),
        );
    }
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("ask brain")
            .selected_text(RichText::new(w.brain.label()).small())
            .show_ui(ui, |ui| {
                for brain in Brain::ALL {
                    if ui
                        .selectable_label(w.brain == brain, brain.label())
                        .clicked()
                    {
                        w.dos.push(Do::Cheaper(brain == Brain::Cheaper));
                    }
                }
            });
        if !busy
            && ui
                .small_button("Key...")
                .on_hover_text("Change or forget your key")
                .clicked()
        {
            w.changing_key = true;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "sk-ant-api03-not-a-real-key";

    #[test]
    fn the_key_is_kept_encrypted_and_can_be_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let new = |keep| {
            AskWindow::new(
                PathBuf::new(),
                cache.clone(),
                keep,
                runtime.handle().clone(),
            )
        };
        let mut w = new(true);
        w.typed_key = "not a key".into();
        w.save_typed_key();
        assert!(w.key.is_none() && w.key_problem.is_some());
        w.typed_key = format!(" {KEY} ");
        w.save_typed_key();
        assert!(w.typed_key.is_empty());
        let raw = std::fs::read(key_file(&cache)).unwrap();
        assert!(!raw.windows(8).any(|p| KEY.as_bytes().starts_with(p)));
        assert_eq!(new(true).key.unwrap().expose(), KEY);
        assert!(new(false).key.is_none(), "a scripted run leaves it alone");
        assert!(!w.state().to_string().contains("sk-ant"));
        w.forget_key();
        assert!(w.key.is_none() && !key_file(&cache).exists());
    }
}
