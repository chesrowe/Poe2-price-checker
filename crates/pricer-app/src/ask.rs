//! The hands of the chat with Claude: runs the app's own commands as its
//! tools, and `poe2-pricer ask`, the same chat for agents.
//!
//! A tool is this very program started again with a command, not a call
//! into the overlay. The commands were made for agents (JSON in and out, a
//! stated error, nothing left behind), they start in a moment, they share
//! the trade site's limits with the overlay through the cache folder, and
//! one that hangs is stopped without the overlay noticing.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result};
use pricer_core::ask::compact::compact;
use pricer_core::ask::cost::{Brain, dollars_text};
use pricer_core::ask::report::redact;
use pricer_core::ask::{Proposal, Run, Step, doing};
use pricer_core::pob::Change;
use pricer_net::claude::{API, Chat, Claude, Event, Hands, Key};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// The variables a key could be in. Taken out of a tool's environment: no
/// command needs it, and one that crashed could print what it was given.
const KEY_VARS: [&str; 2] = ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"];

/// Where Claude's API is: Anthropic's, or a test's stand-in.
pub fn url() -> String {
    std::env::var("POE2_PRICER_CLAUDE_URL").unwrap_or_else(|_| API.into())
}

/// Where bug reports go (empty: nowhere yet).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn relay() -> String {
    std::env::var("POE2_PRICER_REPORT_URL").unwrap_or_else(|_| pricer_net::report::RELAY.to_owned())
}

/// What running the app's commands takes.
#[derive(Debug, Clone)]
pub struct Tools {
    pub config: PathBuf,
    pub cache_dir: PathBuf,
    /// The build in use (`None`: the command finds it, as the overlay
    /// would).
    pub build: Option<PathBuf>,
}

impl Tools {
    /// Runs one of the app's commands: its answer, cut down to size, or
    /// what went wrong. Dropping the future stops the command.
    pub async fn run(&self, run: &Run) -> Result<String, String> {
        self.raw(run).await.map(|out| redact(&compact(&out), &[]))
    }

    /// [`Tools::run`], whole and as it is: for the app's own use (a
    /// rotation's code is long, and must stay whole).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub async fn run_whole(&self, run: &Run) -> Result<String, String> {
        self.raw(run).await.map(|out| out.trim().to_owned())
    }

    async fn raw(&self, run: &Run) -> Result<String, String> {
        let exe = crate::pob_calc::process::helper_exe().map_err(|e| format!("{e:#}"))?;
        let mut command = tokio::process::Command::new(exe);
        command
            .args(&run.args)
            .arg(glued("--config=", &self.config))
            .arg(glued("--cache-dir=", &self.cache_dir))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let (Some(flag), Some(build)) = (run.build, &self.build) {
            command.arg(glued(&format!("--{flag}="), build));
        }
        for var in KEY_VARS {
            command.env_remove(var);
        }
        #[cfg(windows)]
        command.creation_flags(crate::pob_calc::process::CREATE_NO_WINDOW);
        let mut child = command
            .spawn()
            .map_err(|e| format!("the app's command couldn't be started: {e}"))?;
        // Closing the overlay ends it, whatever it is in the middle of.
        #[cfg(windows)]
        if let Some(handle) = child.raw_handle()
            && let Err(e) = crate::pob_calc::process::bind_handle_to_us(handle)
        {
            tracing::warn!(error = %format!("{e:#}"), "a tool isn't tied to the app");
        }
        let mut stdin = child.stdin.take();
        let mut stdout = child.stdout.take().expect("piped");
        let mut stderr = child.stderr.take().expect("piped");
        let (mut out, mut err) = (Vec::new(), Vec::new());
        // All at once: a command that fills one pipe while the app waits on
        // another would wait for ever.
        let all = async {
            let write = async {
                if let (Some(pipe), Some(text)) = (&mut stdin, &run.stdin) {
                    // One that doesn't read it all says why itself.
                    let _ = pipe.write_all(text.as_bytes()).await;
                }
                drop(stdin.take());
            };
            let (_, a, b) = tokio::join!(
                write,
                stdout.read_to_end(&mut out),
                stderr.read_to_end(&mut err)
            );
            a.and(b)?;
            child.wait().await
        };
        let Ok(ended) = tokio::time::timeout(Duration::from_secs(run.seconds), all).await else {
            return Err(format!(
                "it took longer than {} seconds and was stopped",
                run.seconds
            ));
        };
        let ended = ended.map_err(|e| format!("the app's command broke off: {e}"))?;
        let out = String::from_utf8_lossy(&out).into_owned();
        if ended.success() {
            return Ok(out);
        }
        Err(why(&out, &String::from_utf8_lossy(&err)))
    }

    /// What changes would really do, from the app: their lines in words,
    /// and the numbers that move. `Err`: they can't be made.
    pub async fn preview(&self, changes: &[Change]) -> Result<Preview, String> {
        let (words, tried) = (Run::describe(changes), Run::try_out(changes));
        let (words, tried) = tokio::join!(self.raw(&words), self.raw(&tried));
        // The try first: its error says what's wrong with a change, the
        // other's only that a name is missing.
        let effects = effects(&tried?)?;
        let lines: Vec<String> = serde_json::from_str(&words?)
            .map_err(|e| format!("the changes couldn't be put in words: {e}"))?;
        Ok(Preview { lines, effects })
    }
}

fn glued(flag: &str, path: &std::path::Path) -> std::ffi::OsString {
    let mut arg = std::ffi::OsString::from(flag);
    arg.push(path);
    arg
}

/// Why a command failed: what it printed for it. From its "error:" on, as
/// the lines before are its log's; the last few, when it crashed.
fn why(out: &str, err: &str) -> String {
    let lines: Vec<&str> = err.lines().filter(|l| !l.trim().is_empty()).collect();
    let from = lines
        .iter()
        .rposition(|l| l.starts_with("error:"))
        .unwrap_or(lines.len().saturating_sub(6));
    let tail = lines[from..].join("\n");
    // Said for the command line; the player has no use for a command.
    let tail = tail.replace(
        crate::pob::CLI_NO_BUILD,
        " The player has to import their character first: any of the build windows (Check-up, Items...) has a button for it.",
    );
    // `compare` prints its answer whole and fails when a variant did.
    let out = compact(out);
    let said = match (out.is_empty(), tail.is_empty()) {
        (true, true) => "it failed without saying why".into(),
        (true, false) => tail,
        (false, true) => out,
        (false, false) => format!("{out}\n{tail}"),
    };
    redact(&said, &[])
}

/// What the player is shown before a change to the build is made.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Preview {
    /// Each change in words.
    pub lines: Vec<String>,
    /// "Damage: 14,200 to 15,900 (+12%)".
    pub effects: Vec<String>,
}

/// The numbers of `compare`'s answer that move.
fn effects(answer: &str) -> Result<Vec<String>, String> {
    let v: Value =
        serde_json::from_str(answer).map_err(|e| format!("the comparison can't be read: {e}"))?;
    let (base, after) = (&v["variants"][0], &v["variants"][1]);
    if let Some(e) = after["error"].as_str() {
        return Err(e.to_owned());
    }
    let mut out = Vec::new();
    let mut add = |label: &str, a: &Value, b: &Value| {
        let (Some(a), Some(b)) = (a.as_f64(), b.as_f64()) else {
            return;
        };
        // Under a two-hundredth is a change nobody would feel.
        if (a - b).abs() <= a.abs() * 0.005 {
            return;
        }
        let percent = if a > 0.0 {
            format!(" ({:+.0}%)", (b / a - 1.0) * 100.0)
        } else {
            String::new()
        };
        out.push(format!("{label}: {} to {}{percent}", whole(a), whole(b)));
    };
    add(
        "Skill rotation's damage",
        &base["rotation"]["dps"],
        &after["rotation"]["dps"],
    );
    for (label, key) in [
        ("Damage", "dps"),
        ("Life", "Life"),
        ("Energy shield", "EnergyShield"),
        ("Effective HP", "TotalEHP"),
    ] {
        add(label, &base["values"][key], &after["values"][key]);
    }
    Ok(out)
}

/// 14200.4 -> "14,200".
fn whole(n: f64) -> String {
    let digits = format!("{:.0}", n.abs());
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n <= -0.5 { format!("-{out}") } else { out }
}

pub struct Request {
    pub contact: String,
    pub tools: Tools,
    pub question: String,
    pub brain: Brain,
}

/// `ask`'s own hands: tools run, but there is no player to agree to
/// anything, so what Claude proposes is printed and turned down.
struct Cli(Tools);

impl Hands for Cli {
    async fn take(&mut self, step: Step) -> Result<String, String> {
        match step {
            Step::Run(run) => self.0.run(&run).await,
            Step::Ask(proposal) => {
                let told = match &proposal {
                    Proposal::Build { why, changes } => {
                        let preview = self.0.preview(changes).await?;
                        format!("{why}\n{:#?}", preview)
                    }
                    Proposal::Rotation { why, rotation } => {
                        let code = self.0.raw(&rotation.code_command()).await?;
                        format!("{why}\n{}: {}", rotation.name, code.trim())
                    }
                    Proposal::Report(report) => {
                        format!(
                            "{}\n\n{}",
                            report.title(&[]),
                            report.body(pricer_net::VERSION, &[])
                        )
                    }
                };
                eprintln!("proposed, not done:\n{told}");
                Err("This was asked from the command line, where nobody can agree to it. Nothing was changed or sent.".into())
            }
        }
    }
}

pub fn run(req: Request) -> Result<()> {
    let key = std::env::var(KEY_VARS[0]).unwrap_or_default();
    let key = Key::new(&key).context("set ANTHROPIC_API_KEY to an Anthropic API key first")?;
    let claude = Claude::new(&key, &req.contact, &url())?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut chat = Chat::default();
    let mut answer = String::new();
    let done = runtime.block_on(claude.answer(
        &mut chat,
        Some(&req.question),
        req.brain,
        &mut Cli(req.tools),
        |event| match event {
            Event::Reply if !answer.is_empty() => answer.push_str("\n\n"),
            Event::Text(t) => answer.push_str(&t),
            Event::Tool(t) => eprintln!("{} ({t})", doing(&t)),
            Event::ToolDone { tool, ok: false } => eprintln!("  {tool} failed"),
            _ => {}
        },
    ));
    println!("{answer}");
    eprintln!("cost: {}", dollars_text(chat.spent));
    done?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effects_are_the_numbers_that_move() {
        let answer = serde_json::json!({ "variants": [
            { "values": { "dps": 14200.4, "Life": 1200, "TotalEHP": 9000, "EnergyShield": 0 } },
            { "values": { "dps": 15904.4, "Life": 1201, "TotalEHP": 8100, "EnergyShield": 50 } },
        ]});
        assert_eq!(
            effects(&answer.to_string()).unwrap(),
            [
                "Damage: 14,200 to 15,904 (+12%)",
                "Energy shield: 0 to 50",
                "Effective HP: 9,000 to 8,100 (-10%)",
            ]
        );
        let bad = serde_json::json!({ "variants": [{}, { "error": "the tree has no passive 9" }] });
        assert_eq!(
            effects(&bad.to_string()),
            Err("the tree has no passive 9".into())
        );
    }

    #[test]
    fn a_failure_is_told_without_the_command_line() {
        let err = format!(
            "WARN a log line\nerror: no build for your character yet{}\n",
            crate::pob::CLI_NO_BUILD
        );
        let said = why("", &err);
        assert!(
            said.contains("import their character") && !said.contains("--file"),
            "{said}"
        );
        assert_eq!(why("", ""), "it failed without saying why");
    }
}
