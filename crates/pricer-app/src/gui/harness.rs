//! `poe2-pricer harness`: runs a script of steps against the real overlay,
//! offline or not: price an item, open the Market, wait, hover, click,
//! type, take pictures, dump the widgets and the app's state, and check
//! what is shown. For driving and inspecting the overlay without the game,
//! the hotkey or a mouse.
//!
//! Input is injected into egui (`App::raw_input_hook`): the real code sees
//! pointer moves, clicks, keys and text, as from a mouse and keyboard over
//! the panel. The Windows cursor isn't moved and the window never takes the
//! foreground. Widgets are found by their label through egui's AccessKit
//! tree (`App::output_hook`), so a script says `{"click": "Search"}`, not
//! coordinates. Only the main window can be driven: the panel, and the
//! Market and Settings the `market` and `settings` steps draw in it (the
//! tray's Settings window is a viewport of its own, out of reach).
//!
//! A script is a JSON array of steps (or `{"steps": [...]}`); each step is
//! an object with one key, or a bare word. A widget is named by its text
//! (a label or a value: exactly, else any holding it, in any case), by its
//! role, or both:
//!
//! ```json
//! [
//!   {"price": "item.txt"},            // open the panel on an item (path from the script's folder)
//!   {"price_text": "Item Class: ..."},
//!   {"market": "Omens"},              // Market at a glance at a tab (or Recent, Favourites, Live)
//!   "road",                           // Progress at its Road to 100 tab, in the panel
//!   "deaths",                         // the same window at its Death journal tab
//!   "boss_times",                     // the same window at its Boss times tab
//!   "maps",                           // the same window at its Maps tab
//!   {"recap_picture": "summary.png"}, // the screen the Death Summary is read off (path from
//!                                     // the script's folder), in place of the real one
//!   {"account_xp": {"name": "Hero", "level": 92, "experience": 2268549086}}, // as GGG would answer
//!   "campaign",                       // the Campaign window, drawn in the panel
//!   "trader",                         // the Trader (PoB's "Trade for these items"), in the panel
//!   "menu",                           // the menu button's list, in the panel (a row
//!                                     // clicked draws its window there)
//!   "passives",                       // the passive tree (Next passives beside it), in the panel
//!   "close_window",                 // the window shown in the panel closed: drawn there it has
//!                                     // no x of its own to click (a notice's x is real: click it)
//!   "close_tree",                     // the passive tree closed (its x), the menu's list shown
//!   "ask",                            // the "Ask Claude" window, in the panel
//!   "checkup",                        // the Check-up window, in the panel
//!   "sheet",                          // the Character window, in the panel
//!   "calcs",                          // the Calcs window, in the panel
//!   "rotation",                       // the Skill rotation window, in the panel
//!   "pob_config",                     // the Configuration window, in the panel
//!   "skills",                         // the Skills window, in the panel
//!   "items",                          // the Items window, in the panel
//!   "pob_tree",                       // the passive tree window, in the panel
//!   "build_window",                   // the Build window (notes, code, share), in the panel
//!   "optimizer",                      // the build optimizer's window, in the panel
//!   "crafting",                       // the crafting simulator (no item yet), in the panel
//!   {"client_log": ["Hero (Ranger) is now level 2"]},
//!   {"pob_plan": {"kind": "level", "level": 1}},  // or "undo", "redo", "save", "drop"
//!                                     // lines added to the game's log the app follows
//!                                     // (POE2_PRICER_CLIENT_LOG; undated lines get a date)
//!   {"wait": "ready"},                // until the panel has its answer
//!   {"wait_for": "Search"},           // until a widget with this text shows
//!   {"wait_ms": 500},
//!   {"hover": "Gain 75 Life"},        // the pointer onto a widget, then the tooltip's delay
//!   {"click": "Search"},              // or {"click": {"label": "x", "nth": 1}}
//!                                     // ("exact": true: the whole text, not a part of it)
//!   {"click": {"role": "TextInput", "nth": 2}},  // text boxes have no label: by role
//!   {"right_click": "Gloves"},        // the right button, aimed as a click is
//!   {"move_to": [40, 60]}, {"click_at": [40, 60]},
//!   {"scroll": [0, -120]},            // the wheel, where the pointer is (negative: down)
//!   {"type": "divine"}, {"key": "Enter"}, {"key": "ctrl+a"},
//!   {"shot": "panel.png"},            // the window's rendered frame
//!   {"window": "Items"},              // from now on the app's real windows, on the run's
//!                                     // screen, with this tab up (not in the panel: to
//!                                     // look at, the other steps don't reach it)
//!   {"window_shot": {"tab": "Items", "to": "items.png"}},  // that window as drawn (no screen needed)
//!   {"tree": "widgets.json"},         // every labelled or clickable widget: role, label, value, bounds
//!                                     // (`.txt`: one line a widget, easier to read)
//!   {"state": "state.json"},          // the app's own state: item, content, plan, quotes, market
//!   // The checks pass once they hold, and fail if they don't within 10 s:
//!   {"expect": "Search"},             // fails unless a widget with this text shows
//!   {"expect_text": "3.19 div"},      // fails unless some label or value holds this
//!   {"expect_gone": "Searching"},     // fails while a widget with this text shows
//!   {"expect_opened": "poe2db.tw"},   // fails unless the app opened a link holding this
//!                                     // (since the last expect_opened)
//!   {"expect_no_text": "Searching"},  // fails while some label or value holds this
//!   {"expect_state": {"path": "/panel/pob/slots/0/slot", "equals": "Ring 1"}},
//!                                     // the app's state (as `state` dumps it) at a JSON
//!                                     // pointer: "equals", "contains" (text, any case)
//!                                     // or "exists" (true/false)
//!   {"expect_log": "calculations are ready"},  // a log line (info and up) holds this
//!                                     // (in its case: lines start with the level)
//!   {"expect_no_log": "WARN"},        // no log line so far holds this (in its case)
//!   {"log": "log.txt"},               // the log lines so far
//!   {"config": {"quick_mods": false}},  // config keys changed in the running app (not on
//!                                     // disk), checked as a config file is
//!   {"clipboard": "some text"},       // put on the run's own clipboard, which Copy rotation
//!                                     // and Paste rotation use (never the PC's); what's on
//!                                     // it is the state's /clipboard
//!   {"pob_build": "Z:/none.xml"},     // the build file or folder in use from now on
//!   // The stand-in sites (only under harness_mock.py / harness_suite.py):
//!   {"mock": {"faults": [{"on": "/search", "status": 429, "retry_after": 30, "times": 1}]}},
//!                                     // answer as told from now on: faults (status,
//!                                     // retry_after, html, delay_ms, times), scenario,
//!                                     // results, forget (the requests seen so far)
//!   {"expect_requests": {"method": "POST", "path": "/search", "max": 3}},
//!                                     // the requests the app sent: method, path and body
//!                                     // ("contains") filter; count, min or max
//!   "settings"                        // the Settings, drawn in the panel (a session is never saved)
//!   {"updated": {"from": "0.1.14", "to": "0.1.16"}},
//!                                     // the "Updated to" notice, as after an update
//!                                     // ("from" left out: not known)
//! ]
//! ```
//!
//! A hover or click acts only on a widget egui has under the pointer: one
//! scrolled out of view fails the step until a `scroll` brings it in. A
//! click waits for the target to keep its place a few frames, and is
//! checked against the widget egui says took it: one nothing took (the
//! layout moved between the aim and the press) is aimed again, up to three
//! tries; one another widget took fails the step.
//!
//! Each step's result goes to `transcript.jsonl` in the output folder; a
//! failing step stops the script, saves `failed.png` and `failed-tree.json`,
//! and makes the command exit non-zero.

use std::collections::VecDeque;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use eframe::egui::{self, accesskit};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::panel::{Bulk, Content};
use super::{Anchor, App, Art, Open, win};

/// How long a wait, or the search for a widget to act on, may take.
/// `wait ready` includes Path of Building's answer: its helper may start,
/// load the build and answer first (90 + 60 + 30 s at worst).
const WAIT_TIMEOUT: Duration = Duration::from_secs(200);
const FIND_TIMEOUT: Duration = Duration::from_secs(10);
/// How often a hover or click moves the pointer a hair before giving up.
const NUDGES: u32 = 6;
/// How often a click that egui didn't take (the widget moved between the
/// aim and the press: a chart or a status line came in late) is aimed again.
const CLICK_TRIES: u32 = 3;

/// The tooltip delay while a click aims: none shows.
const NO_TOOLTIPS: f32 = 3600.0;

/// After a hover, egui's tooltip delay and a frame or two.
const HOVER_SETTLE: Duration = Duration::from_millis(800);
/// egui scrolls smoothly: the wheel's motion takes this long to end.
const SCROLL_SETTLE: Duration = Duration::from_millis(400);
/// Frames to let injected input be handled before the next step.
const AFTER_INPUT_FRAMES: u32 = 3;

/// A widget to act on: by its text (a label or value: exact first, else
/// any holding it, in any case), its role (`TextInput`, `CheckBox`...), or
/// both; the nth match top to bottom.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Target {
    Label(String),
    Spec(Spec),
}

/// A target by its parts: a misspelt key is an error, not "any widget".
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    label: Option<String>,
    role: Option<String>,
    /// The nth match, top to bottom (0 is the first).
    #[serde(default)]
    nth: usize,
    /// Only a widget whose whole text is `label`, never one that holds it.
    #[serde(default)]
    exact: bool,
}

impl Target {
    fn text(&self) -> Option<&str> {
        match self {
            Target::Label(l) => Some(l),
            Target::Spec(spec) => spec.label.as_deref(),
        }
    }

    fn role(&self) -> Option<&str> {
        match self {
            Target::Label(_) => None,
            Target::Spec(spec) => spec.role.as_deref(),
        }
    }

    fn nth(&self) -> usize {
        match self {
            Target::Label(_) => 0,
            Target::Spec(spec) => spec.nth,
        }
    }

    fn exact(&self) -> bool {
        match self {
            Target::Label(_) => false,
            Target::Spec(spec) => spec.exact,
        }
    }

    /// For messages: `"Search"`, `TextInput`, `"min" (Button) #2`.
    fn label(&self) -> String {
        let mut out = match (self.text(), self.role()) {
            (Some(t), Some(r)) => format!("{t:?} ({r})"),
            (Some(t), None) => format!("{t:?}"),
            (None, Some(r)) => r.to_owned(),
            (None, None) => "any widget".to_owned(),
        };
        if self.nth() > 0 {
            out += &format!(" #{}", self.nth());
        }
        out
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Price(PathBuf),
    PriceText(String),
    Market(String),
    /// The Settings, drawn in the panel.
    Settings,
    /// The campaign tracker, drawn in the panel.
    Campaign,
    /// Progress at its Road to 100 tab, drawn in the panel.
    Road,
    /// A character answer with this name, level and total experience, as
    /// if GGG had just given it (a scripted run is never signed in).
    AccountXp(serde_json::Value),
    /// Progress at its Death journal tab.
    Deaths,
    /// Progress at its Boss times tab.
    BossTimes,
    /// Progress at its Maps tab.
    Maps,
    /// A PNG to read the Death Summary off, in place of the screen.
    RecapPicture(PathBuf),
    /// The Trader, drawn in the panel.
    Trader,
    /// The menu button's list, drawn in the panel: a row clicked there
    /// draws its window in the panel.
    Menu,
    /// The Next passives window, drawn in the panel.
    Passives,
    /// The passive tree window closed, the menu's list in its place: what
    /// it goes on working out is seen from there.
    CloseTree,
    /// The window drawn in the panel closed, as its own x would. Here it
    /// has a title but no x: that one belongs to the real window's frame.
    CloseWindow,
    /// The "Ask Claude" window, drawn in the panel.
    Ask,
    /// The Check-up window, drawn in the panel.
    Checkup,
    /// The Character window, drawn in the panel.
    Sheet,
    /// The Calcs window, drawn in the panel.
    Calcs,
    /// The Skill rotation window, drawn in the panel.
    Rotation,
    /// The Configuration window, drawn in the panel.
    PobConfig,
    /// The Skills window, drawn in the panel.
    Skills,
    /// The Items window, drawn in the panel.
    Items,
    /// The passive tree window, drawn in the panel.
    PobTree,
    /// The Build window, drawn in the panel.
    BuildWindow,
    /// The build optimizer's window, drawn in the panel.
    Optimizer,
    /// The crafting simulator with no item (to start from a base), drawn
    /// in the panel.
    Crafting,
    /// Appends lines to the game's log the campaign tracker follows (the
    /// file `POE2_PRICER_CLIENT_LOG` names, as `harness_mock.py` sets it;
    /// refused without it). A line without a date gets the game's prefix:
    /// `": Hero has received +30 to [Spirit|Spirit]."`.
    ClientLog(Vec<String>),
    /// The "Updated to" notice, as the first start after an update from
    /// `from` to `to` shows it (its release notes from the stand-in).
    Updated(Updated),
    Wait(String),
    WaitFor(Target),
    WaitMs(u64),
    Hover(Target),
    Click(Target),
    /// The right mouse button on a widget (the optimizer's slots are left out
    /// of the search by one), found and aimed at as [`Step::Click`]'s is.
    RightClick(Target),
    MoveTo([f32; 2]),
    ClickAt([f32; 2]),
    Scroll([f32; 2]),
    Type(String),
    Key(String),
    Shot(PathBuf),
    /// The app's real windows from now on, not their screens in the panel,
    /// with this tab up. The widgets the other steps read and click are
    /// still the panel's: this is to look at a window, frame and all.
    Window(String),
    /// A picture of the window that tab is in, as it is on the screen.
    WindowShot {
        tab: String,
        to: PathBuf,
    },
    Tree(PathBuf),
    State(PathBuf),
    Expect(Target),
    ExpectText(String),
    ExpectGone(Target),
    /// Fails unless the app tried to open a link holding this (the harness
    /// notes links instead of opening a browser).
    ExpectOpened(String),
    /// Fails while some label or value holds this text.
    ExpectNoText(String),
    /// Fails unless the app's state (as `state` dumps it) holds this.
    ExpectState(StateCheck),
    /// Changes config keys in the running app (not on disk), checked as a
    /// config file is: `{"config": {"quick_mods": false, "league": "Standard"}}`.
    Config(serde_json::Map<String, serde_json::Value>),
    /// Reads builds from this file or folder from now on ([`crate::pob::place`]).
    PobBuild(String),
    /// Puts this text on the run's own clipboard (`App::harness_clipboard`),
    /// as though the user had copied it somewhere.
    Clipboard(String),
    /// Tells the stand-in sites how to answer from now on (only under
    /// `harness_mock.py`/`harness_suite.py`): `scenario`, `results`,
    /// `forget` (the requests seen so far) and `faults` (see `mock_sites.py`).
    Mock(serde_json::Map<String, serde_json::Value>),
    /// Fails unless the requests the stand-in has seen match.
    ExpectRequests(RequestCheck),
    /// Fails unless a log line (info and up, since the run began) holds this.
    ExpectLog(String),
    /// Fails if a log line so far holds this.
    ExpectNoLog(String),
    /// Writes the log lines so far to a file.
    Log(PathBuf),
    /// Turns real global hotkeys on for this run (a harness run has none)
    /// and makes this the hotkey, as the overlay does at its start. The
    /// harness never presses it.
    Hotkeys(String),
    /// Holds a hotkey from outside the app (another manager, as another
    /// program would), so the app finds it taken.
    HoldHotkey(String),
    /// Edits keys in the config file on disk, as by hand in an editor while
    /// the app runs (single-line keys only). Not the running app's config.
    EditConfigFile(serde_json::Map<String, serde_json::Value>),
    /// A made-up POESESSID for this run, in memory only (a `"live": true`
    /// script against the stand-in sites only).
    Session(String),
    /// Changes the plan on the PoB build in use, as the editing windows
    /// will: a change (`{"kind": "level", "level": 1}`, see
    /// `pricer_core::pob::Change`), or `"undo"`, `"redo"`, `"save"`,
    /// `"drop"`. Needs PoB; the open panel compares again after it.
    PobPlan(serde_json::Value),
}

/// What a `pob_plan` step asks the PoB helper.
fn plan_ask(v: &serde_json::Value) -> Result<crate::pob_calc::TraderAsk, String> {
    use crate::pob_calc::TraderAsk;
    match v.as_str() {
        Some("undo") => Ok(TraderAsk::Undo),
        Some("redo") => Ok(TraderAsk::Redo),
        Some("save") => Ok(TraderAsk::Save { anyway: false }),
        Some("drop") => Ok(TraderAsk::DropPlan),
        Some(other) => Err(format!(
            "pob_plan: {other:?} isn't undo, redo, save or drop"
        )),
        None => serde_json::from_value(v.clone())
            .map(TraderAsk::Edit)
            .map_err(|e| format!("pob_plan: {e}")),
    }
}

/// An update the `updated` step plays: from this version (none: not known)
/// to that one.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Updated {
    #[serde(default)]
    from: Option<String>,
    to: String,
}

/// A check on what the app sent the stand-in sites: the requests of a
/// method, whose path holds `path` and whose body holds `contains`, number
/// `count`, at least `min`, at most `max`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestCheck {
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    contains: Option<String>,
    #[serde(default)]
    count: Option<usize>,
    #[serde(default)]
    min: Option<usize>,
    #[serde(default)]
    max: Option<usize>,
}

impl RequestCheck {
    /// The requests it counts, and whether their number holds.
    fn holds(&self, requests: &[serde_json::Value]) -> (usize, bool) {
        let n = requests
            .iter()
            .filter(|r| {
                let method = r["method"].as_str().unwrap_or_default();
                let path = r["path"].as_str().unwrap_or_default();
                self.method
                    .as_ref()
                    .is_none_or(|m| m.eq_ignore_ascii_case(method))
                    && self.path.as_ref().is_none_or(|p| path.contains(p.as_str()))
                    && self
                        .contains
                        .as_ref()
                        .is_none_or(|c| r["body"].to_string().contains(c.as_str()))
            })
            .count();
        let ok = self.count.is_none_or(|c| n == c)
            && self.min.is_none_or(|m| n >= m)
            && self.max.is_none_or(|m| n <= m);
        (n, ok)
    }

    fn wanted(&self) -> String {
        let mut parts = Vec::new();
        if let Some(c) = self.count {
            parts.push(format!("exactly {c}"));
        }
        if let Some(m) = self.min {
            parts.push(format!("at least {m}"));
        }
        if let Some(m) = self.max {
            parts.push(format!("at most {m}"));
        }
        parts.join(", ")
    }
}

/// The stand-in sites' address (`POE2_PRICER_TRADE_URL`, set by the mock
/// runners): only a local one.
fn stand_in() -> Result<String, String> {
    let url = std::env::var("POE2_PRICER_TRADE_URL").map_err(|_| {
        "no stand-in sites: run the script with harness_mock.py or harness_suite.py".to_owned()
    })?;
    let host = url
        .strip_prefix("http://")
        .unwrap_or(&url)
        .trim_end_matches('/');
    if !(host.starts_with("127.0.0.1:") || host.starts_with("localhost:")) {
        return Err(format!("the stand-in at {url} isn't on this machine"));
    }
    Ok(host.to_owned())
}

/// One call to the stand-in's own API (`/__mock/...`): its JSON answer.
fn mock_call(
    method: &str,
    path: &str,
    body: Option<&serde_json::Value>,
) -> Result<serde_json::Value, String> {
    use std::io::Read;
    let host = stand_in()?;
    let fail = |e: std::io::Error| format!("the stand-in at {host}: {e}");
    let mut stream = std::net::TcpStream::connect(&host).map_err(fail)?;
    let wait = Some(Duration::from_secs(5));
    stream.set_read_timeout(wait).map_err(fail)?;
    stream.set_write_timeout(wait).map_err(fail)?;
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    write!(
        stream,
        "{method} {path} HTTP/1.0\r\nHost: {host}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .map_err(fail)?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).map_err(fail)?;
    let (head, text) = answer
        .split_once("\r\n\r\n")
        .ok_or_else(|| "the stand-in's answer has no body".to_owned())?;
    let status = head.split_whitespace().nth(1).unwrap_or_default();
    if status != "200" {
        return Err(format!("the stand-in said {status}: {}", text.trim()));
    }
    serde_json::from_str(text).map_err(|e| format!("the stand-in's answer: {e}"))
}

/// A check on the app's state: the value at a JSON pointer
/// (`/panel/pob/slots/0/slot`) equals a value, holds a text (any case),
/// or exists (or not).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateCheck {
    path: String,
    /// `"equals": null` is a check that the value is JSON null (the state
    /// dumps an option that's off as null: the rotation's `result_kills`).
    /// A plain `Option<Value>` reads an explicit null as no check at all
    /// (serde maps null to None), so the field is read as a Value whenever
    /// it's present, and is None only when it's left out.
    #[serde(default, deserialize_with = "present_value")]
    equals: Option<serde_json::Value>,
    #[serde(default)]
    contains: Option<String>,
    #[serde(default)]
    exists: Option<bool>,
}

/// A field that's present is `Some`, even as JSON null (see
/// [`StateCheck::equals`]); serde's `default` makes a missing one `None`.
fn present_value<'de, D>(d: D) -> Result<Option<serde_json::Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    serde_json::Value::deserialize(d).map(Some)
}

impl StateCheck {
    /// Whether the state holds it; else what is there instead.
    fn holds(&self, state: &serde_json::Value) -> Result<(), String> {
        let found = state.pointer(&self.path);
        let shown = || found.map_or("nothing".to_owned(), short_json);
        if let Some(want) = self.exists
            && found.is_some() != want
        {
            return Err(format!("{} is {}", self.path, shown()));
        }
        if let Some(want) = &self.equals
            && found != Some(want)
        {
            return Err(format!("{} is {}, not {want}", self.path, shown()));
        }
        if let Some(want) = &self.contains {
            let text = match found {
                Some(serde_json::Value::String(t)) => t.clone(),
                Some(v) => v.to_string(),
                None => String::new(),
            };
            if !text.to_lowercase().contains(&want.to_lowercase()) {
                return Err(format!("{} is {}, without {want:?}", self.path, shown()));
            }
        }
        Ok(())
    }
}

/// A value for a message, cut short.
fn short_json(v: &serde_json::Value) -> String {
    let text = v.to_string();
    if text.chars().count() > 120 {
        text.chars().take(120).collect::<String>() + "..."
    } else {
        text
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ScriptFile {
    Steps(Vec<Step>),
    Wrapped {
        steps: Vec<Step>,
        /// Live alerts may open, at the stand-in's socket only, with a
        /// `session` step's made-up session.
        #[serde(default)]
        live: bool,
    },
}

/// AccessKit 0.25's role names (`accesskit::Role`, as `{:?}` writes them):
/// a target's role must be one, or a misspelt one would match nothing.
const ROLES: &[&str] = &[
    "Unknown",
    "TextRun",
    "Cell",
    "Label",
    "Image",
    "Link",
    "Row",
    "ListItem",
    "ListMarker",
    "TreeItem",
    "ListBoxOption",
    "MenuItem",
    "MenuListOption",
    "Paragraph",
    "GenericContainer",
    "CheckBox",
    "RadioButton",
    "TextInput",
    "Button",
    "DefaultButton",
    "Pane",
    "RowHeader",
    "ColumnHeader",
    "RowGroup",
    "List",
    "Table",
    "LayoutTableCell",
    "LayoutTableRow",
    "LayoutTable",
    "Switch",
    "Menu",
    "MultilineTextInput",
    "SearchInput",
    "DateInput",
    "DateTimeInput",
    "WeekInput",
    "MonthInput",
    "TimeInput",
    "EmailInput",
    "NumberInput",
    "PasswordInput",
    "PhoneNumberInput",
    "UrlInput",
    "Abbr",
    "Alert",
    "AlertDialog",
    "Application",
    "Article",
    "Audio",
    "Banner",
    "Blockquote",
    "Canvas",
    "Caption",
    "Caret",
    "Code",
    "ColorWell",
    "ComboBox",
    "EditableComboBox",
    "Complementary",
    "Comment",
    "ContentDeletion",
    "ContentInsertion",
    "ContentInfo",
    "Definition",
    "DescriptionList",
    "Details",
    "Dialog",
    "DisclosureTriangle",
    "Document",
    "EmbeddedObject",
    "Emphasis",
    "Feed",
    "FigureCaption",
    "Figure",
    "Footer",
    "Form",
    "Grid",
    "GridCell",
    "Group",
    "Header",
    "Heading",
    "Iframe",
    "IframePresentational",
    "ImeCandidate",
    "Keyboard",
    "Legend",
    "LineBreak",
    "ListBox",
    "Log",
    "Main",
    "Mark",
    "Marquee",
    "Math",
    "MenuBar",
    "MenuItemCheckBox",
    "MenuItemRadio",
    "MenuListPopup",
    "Meter",
    "Navigation",
    "Note",
    "PluginObject",
    "ProgressIndicator",
    "RadioGroup",
    "Region",
    "RootWebArea",
    "Ruby",
    "RubyAnnotation",
    "ScrollBar",
    "ScrollView",
    "Search",
    "Section",
    "SectionFooter",
    "SectionHeader",
    "Slider",
    "SpinButton",
    "Splitter",
    "Status",
    "Strong",
    "Suggestion",
    "SvgRoot",
    "Tab",
    "TabList",
    "TabPanel",
    "Term",
    "Time",
    "Timer",
    "TitleBar",
    "Toolbar",
    "Tooltip",
    "Tree",
    "TreeGrid",
    "Video",
    "WebView",
    "Window",
    "PdfActionableHighlight",
    "PdfRoot",
    "GraphicsDocument",
    "GraphicsObject",
    "GraphicsSymbol",
    "DocAbstract",
    "DocAcknowledgements",
    "DocAfterword",
    "DocAppendix",
    "DocBackLink",
    "DocBiblioEntry",
    "DocBibliography",
    "DocBiblioRef",
    "DocChapter",
    "DocColophon",
    "DocConclusion",
    "DocCover",
    "DocCredit",
    "DocCredits",
    "DocDedication",
    "DocEndnote",
    "DocEndnotes",
    "DocEpigraph",
    "DocEpilogue",
    "DocErrata",
    "DocExample",
    "DocFootnote",
    "DocForeword",
    "DocGlossary",
    "DocGlossRef",
    "DocIndex",
    "DocIntroduction",
    "DocNoteRef",
    "DocNotice",
    "DocPageBreak",
    "DocPageFooter",
    "DocPageHeader",
    "DocPageList",
    "DocPart",
    "DocPreface",
    "DocPrologue",
    "DocPullquote",
    "DocQna",
    "DocSubtitle",
    "DocTip",
    "DocToc",
    "ListGrid",
    "Terminal",
];

/// Reads a script: a JSON array of steps, or `{"steps": [...]}`.
#[cfg(test)]
pub fn parse_script(text: &str) -> Result<Vec<Step>> {
    Ok(parse_script_live(text)?.0)
}

/// Reads a script, and whether it lets live alerts open (`"live": true`).
pub fn parse_script_live(text: &str) -> Result<(Vec<Step>, bool)> {
    let file: ScriptFile = serde_json::from_str(text).context("not a harness script")?;
    let (steps, live) = match file {
        ScriptFile::Steps(s) => (s, false),
        ScriptFile::Wrapped { steps, live } => (steps, live),
    };
    if !live && steps.iter().any(|s| matches!(s, Step::Session(_))) {
        bail!("a session step needs \"live\": true beside the steps");
    }
    // A target that would match any widget is a mistake in the script.
    for (i, step) in steps.iter().enumerate() {
        if let Step::ExpectText(t) | Step::ExpectOpened(t) | Step::ExpectNoText(t) = step
            && t.trim().is_empty()
        {
            bail!("step {i}: the check names no text");
        }
        if let Step::ExpectLog(t) | Step::ExpectNoLog(t) = step
            && t.trim().is_empty()
        {
            bail!("step {i}: the check names no text");
        }
        if let Step::ExpectRequests(c) = step
            && c.count.is_none()
            && c.min.unwrap_or(0) == 0
            && c.max.is_none()
        {
            // `min: 0` alone holds for any requests at all (audit: a check
            // that could never fail).
            bail!("step {i}: the request check needs count, min (above 0) or max");
        }
        if let Step::ExpectRequests(c) = step
            && [&c.method, &c.path, &c.contains]
                .iter()
                .any(|t| t.as_deref().is_some_and(|t| t.trim().is_empty()))
        {
            bail!("step {i}: an empty method, path or contains matches every request");
        }
        if let Step::Config(keys) = step {
            if keys.is_empty() {
                bail!("step {i}: the config step names no key");
            }
            if let Some((key, _)) = keys.iter().find(|(_, v)| v.is_object() || v.is_null()) {
                bail!("step {i}: {key} isn't a value a config key takes");
            }
        }
        if let Step::EditConfigFile(keys) = step
            && keys.is_empty()
        {
            bail!("step {i}: the edit names no key");
        }
        if let Step::PobPlan(v) = step
            && let Err(e) = plan_ask(v)
        {
            bail!("step {i}: {e}");
        }
        if let Step::Mock(change) = step
            && change.is_empty()
        {
            bail!("step {i}: the mock step changes nothing");
        }
        if let Step::ExpectState(c) = step {
            if !(c.path.is_empty() || c.path.starts_with('/')) {
                bail!("step {i}: a state path is a JSON pointer, like /panel/kind");
            }
            if c.equals.is_none() && c.contains.is_none() && c.exists.is_none() {
                bail!("step {i}: the state check needs equals, contains or exists");
            }
            // Every value's text holds "", even a path with nothing there
            // (audit: such a check could never fail).
            if c.contains.as_deref().is_some_and(|t| t.is_empty()) {
                bail!("step {i}: contains \"\" holds for anything");
            }
            if c.exists == Some(false) && (c.equals.is_some() || c.contains.is_some()) {
                bail!("step {i}: a value can't be checked where nothing must be");
            }
        }
        let target = match step {
            Step::WaitFor(t)
            | Step::Hover(t)
            | Step::Click(t)
            | Step::RightClick(t)
            | Step::Expect(t)
            | Step::ExpectGone(t) => t,
            _ => continue,
        };
        let empty_text = target.text().is_some_and(|t| t.trim().is_empty());
        let nothing = target.text().is_none() && target.role().is_none();
        if empty_text || nothing {
            bail!("step {i}: the target names no text or role");
        }
        if let Some(role) = target.role()
            && !ROLES.iter().any(|r| r.eq_ignore_ascii_case(role))
        {
            bail!("step {i}: no widget role {role:?} (e.g. Button, Label, TextInput, CheckBox)");
        }
    }
    Ok((steps, live))
}

/// One widget from egui's AccessKit tree.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Widget {
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// min x, min y, max x, max y, in points of the window.
    pub bounds: Option<[f32; 4]>,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toggled: Option<bool>,
    pub clickable: bool,
    /// Its AccessKit node id (egui's widget id): to tell it is the one
    /// under the pointer.
    #[serde(skip)]
    pub node: u64,
}

impl Widget {
    fn centre(&self) -> Option<egui::Pos2> {
        self.bounds
            .map(|[x0, y0, x1, y1]| egui::pos2((x0 + x1) / 2.0, (y0 + y1) / 2.0))
    }

    /// `Button* "Search" [11,520 88,540]`: the role (`*` if it takes a
    /// click, `-` if disabled), label, value, toggle state and bounds.
    pub fn line(&self) -> String {
        let mut out = self.role.clone();
        if self.clickable {
            out.push('*');
        }
        if !self.enabled {
            out.push('-');
        }
        if let Some(l) = &self.label {
            out += &format!(" {l:?}");
        }
        if let Some(v) = &self.value {
            out += &format!(" value={v:?}");
        }
        if let Some(t) = self.toggled {
            out += if t { " [on]" } else { " [off]" };
        }
        if let Some([x0, y0, x1, y1]) = self.bounds {
            out += &format!(" [{x0:.0},{y0:.0} {x1:.0},{y1:.0}]");
        }
        out
    }

    fn texts(&self) -> impl Iterator<Item = &str> {
        self.label
            .as_deref()
            .into_iter()
            .chain(self.value.as_deref())
    }
}

/// The widgets of one AccessKit update worth knowing: labelled, valued or
/// clickable, top to bottom.
pub fn widgets(update: &accesskit::TreeUpdate) -> Vec<Widget> {
    let mut out: Vec<Widget> = update
        .nodes
        .iter()
        .map(|(id, node)| Widget {
            role: format!("{:?}", node.role()),
            label: node.label().map(str::to_owned).filter(|l| !l.is_empty()),
            value: node.value().map(str::to_owned).filter(|v| !v.is_empty()),
            bounds: node
                .bounds()
                .map(|r| [r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32]),
            enabled: !node.is_disabled(),
            toggled: node.toggled().map(|t| t == accesskit::Toggled::True),
            clickable: node.supports_action(accesskit::Action::Click),
            node: id.0,
        })
        .filter(|w| w.label.is_some() || w.value.is_some() || w.clickable)
        .collect();
    out.sort_by(|a, b| {
        let key = |w: &Widget| w.bounds.map_or((f32::MAX, f32::MAX), |b| (b[1], b[0]));
        key(a)
            .partial_cmp(&key(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

/// The widgets a target names: exact labels if any, else labels or values
/// holding it (any case); the nth of them.
pub fn find<'a>(widgets: &'a [Widget], target: &Target) -> Option<&'a Widget> {
    let of_role: Vec<&Widget> = widgets
        .iter()
        // Text shows twice (a Label and its TextRun): keep the Label.
        .filter(|w| w.role != "TextRun")
        .filter(|w| target.role().is_none_or(|r| w.role.eq_ignore_ascii_case(r)))
        .collect();
    let Some(want) = target.text() else {
        return of_role.get(target.nth()).copied();
    };
    let exact: Vec<&Widget> = of_role
        .iter()
        .copied()
        .filter(|w| w.texts().any(|t| t == want))
        .collect();
    let matches = if exact.is_empty() && !target.exact() {
        let lower = want.to_lowercase();
        of_role
            .into_iter()
            .filter(|w| w.texts().any(|t| t.to_lowercase().contains(&lower)))
            .collect()
    } else {
        exact
    };
    matches.get(target.nth()).copied()
}

/// "ctrl+shift+a" -> the key and its modifiers.
pub fn parse_key(text: &str) -> Option<(egui::Key, egui::Modifiers)> {
    let mut modifiers = egui::Modifiers::NONE;
    let mut key = None;
    for part in text.split('+') {
        match part.trim().to_lowercase().as_str() {
            "ctrl" | "control" => {
                modifiers.ctrl = true;
                modifiers.command = true;
            }
            "shift" => modifiers.shift = true,
            "alt" => modifiers.alt = true,
            other => {
                let name = match other {
                    "enter" | "return" => "Enter".to_owned(),
                    "esc" | "escape" => "Escape".to_owned(),
                    "tab" => "Tab".to_owned(),
                    "space" => "Space".to_owned(),
                    "backspace" => "Backspace".to_owned(),
                    "delete" => "Delete".to_owned(),
                    "up" => "ArrowUp".to_owned(),
                    "down" => "ArrowDown".to_owned(),
                    "left" => "ArrowLeft".to_owned(),
                    "right" => "ArrowRight".to_owned(),
                    s if s.len() == 1 => s.to_uppercase(),
                    s => {
                        let mut c = s.chars();
                        c.next()
                            .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                            .unwrap_or_default()
                    }
                };
                key = Some(egui::Key::from_name(&name)?);
            }
        }
    }
    key.map(|k| (k, modifiers))
}

/// How a run ended: `Ok` or the failing step's message.
pub type Outcome = Arc<Mutex<Option<Result<(), String>>>>;

pub struct Harness {
    steps: Vec<Step>,
    /// Relative paths in steps are from here (the script's folder).
    base: PathBuf,
    out_dir: PathBuf,
    at: (i32, i32),
    /// The screen panels show on (`at` is read as if on the main one).
    screen: crate::screen::Screen,
    transcript: File,
    outcome: Outcome,
    i: usize,
    step_started: Instant,
    /// The step's own progress (what it has queued, a widget it found...).
    phase: u32,
    /// Frames since the step's input was queued.
    frames: u32,
    /// Input to inject, one batch a frame.
    queue: VecDeque<Vec<egui::Event>>,
    /// The latest frame's widgets.
    widgets: Vec<Widget>,
    /// Frames still to see before `widgets` show a new screen (a price,
    /// the Market or the Settings opened): a step reading widgets waits.
    stale: u32,
    /// When the pointer was last moved (a hover settles from then).
    moved: Instant,
    /// The widget a hover or click is aimed at, once the pointer moves.
    aim: u64,
    pointer: egui::Pos2,
    shot: Option<(Receiver<Arc<egui::ColorImage>>, PathBuf)>,
    /// Links the app would have opened in the browser, oldest first.
    opened: Vec<String>,
    /// How many of them an `expect_opened` already looked at: a check sees
    /// only links opened since the last one.
    opened_seen: usize,
    accesskit_on: bool,
    done: bool,
    /// Live alerts may open at the stand-in (`"live": true`).
    live: bool,
    /// Hotkeys held as another program would (`hold_hotkey`).
    held: Option<global_hotkey::GlobalHotKeyManager>,
    /// egui's tooltip delay, kept while a click aims with tooltips off.
    tooltip_delay: Option<f32>,
    /// The window's rect and the target's bounds, and for how many frames
    /// both have kept still, while a hover or click waits to aim.
    window: Option<(egui::Rect, Option<[f32; 4]>, u32)>,
    /// The widget egui reported clicked since the press was queued.
    clicked: Option<u64>,
    /// The app's state at the press: a click egui gives to an id no widget
    /// has is taken only if the state moved since.
    before_press: Option<serde_json::Value>,
    /// How often this click step has pressed.
    tries: u32,
    /// How often the pointer was moved a hair to get the hover.
    nudges: u32,
}

impl Harness {
    pub fn new(
        script: &Path,
        out_dir: &Path,
        at: (i32, i32),
        screen: crate::screen::Screen,
    ) -> Result<(Harness, Outcome)> {
        let text = std::fs::read_to_string(script)
            .with_context(|| format!("reading {}", script.display()))?;
        let (steps, live) =
            parse_script_live(&text).with_context(|| script.display().to_string())?;
        if live {
            // Live sockets only ever go to a stand-in on this machine.
            stand_in().map_err(|e| anyhow!("a \"live\" script: {e}"))?;
        }
        std::fs::create_dir_all(out_dir)
            .with_context(|| format!("creating {}", out_dir.display()))?;
        let transcript = File::create(out_dir.join("transcript.jsonl"))?;
        crate::log_capture::start();
        let outcome: Outcome = Arc::default();
        let harness = Harness {
            steps,
            base: script.parent().map(Path::to_owned).unwrap_or_default(),
            out_dir: out_dir.to_owned(),
            at,
            screen,
            transcript,
            outcome: Arc::clone(&outcome),
            i: 0,
            step_started: Instant::now(),
            phase: 0,
            frames: 0,
            queue: VecDeque::new(),
            widgets: Vec::new(),
            stale: 0,
            moved: Instant::now(),
            aim: 0,
            pointer: egui::pos2(-100.0, -100.0),
            shot: None,
            opened: Vec::new(),
            opened_seen: 0,
            accesskit_on: false,
            done: false,
            live,
            held: None,
            tooltip_delay: None,
            window: None,
            nudges: 0,
            clicked: None,
            before_press: None,
            tries: 0,
        };
        Ok((harness, outcome))
    }

    /// Adds the next batch of queued input to this frame's.
    pub(super) fn inject(&mut self, raw: &mut egui::RawInput) {
        // egui keeps the keyboard only in a focused window; the panel is
        // driven without taking the foreground.
        raw.focused = true;
        // Only the script points: the real mouse (the user's, on another
        // monitor or over the game) could move or clear the hover between
        // the aim and the click.
        drop_os_pointer(&mut raw.events);
        if let Some(batch) = self.queue.pop_front() {
            raw.events.extend(batch);
        }
    }

    /// A link the app would have opened (a harness run opens no browser).
    pub(super) fn opened(&mut self, url: String) {
        tracing::info!(%url, "harness: a link was clicked");
        self.opened.push(url);
    }

    /// Where panels open (the script's "cursor").
    pub(super) fn at(&self) -> (i32, i32) {
        self.at
    }

    /// The screen panels show on.
    pub(super) fn screen(&self) -> crate::screen::Screen {
        self.screen
    }

    /// Whether live alerts may open, at the stand-in's socket (checked to
    /// be on this machine), with a made-up session.
    pub(super) fn live(&self) -> bool {
        self.live
    }

    /// Keeps the frame's widgets, to find targets in.
    pub(super) fn observe(&mut self, output: &egui::FullOutput) {
        if let Some(update) = &output.platform_output.accesskit_update {
            self.widgets = widgets(update);
            self.stale = self.stale.saturating_sub(1);
        }
    }

    fn path(&self, p: &Path) -> PathBuf {
        if p.is_absolute() {
            p.to_owned()
        } else {
            self.out_dir.join(p)
        }
    }

    fn input_path(&self, p: &Path) -> PathBuf {
        if p.is_absolute() {
            p.to_owned()
        } else {
            self.base.join(p)
        }
    }

    fn log(&mut self, ok: bool, note: &str) {
        let step = self.steps.get(self.i).map(|s| format!("{s:?}"));
        let line = json!({
            "step": self.i,
            "action": step,
            "ok": ok,
            "ms": self.step_started.elapsed().as_millis() as u64,
            "note": note,
        });
        let _ = writeln!(self.transcript, "{line}");
        let mark = if ok { "ok  " } else { "FAIL" };
        println!("{mark} {:>3} {} {note}", self.i, step.unwrap_or_default());
    }

    fn next(&mut self, note: &str) {
        self.log(true, note);
        self.i += 1;
        self.phase = 0;
        self.frames = 0;
        self.tries = 0;
        self.step_started = Instant::now();
    }

    fn fail(&mut self, app: &App, ctx: &egui::Context, why: String) {
        self.log(false, &why);
        // The failure picture gets its own wait.
        self.step_started = Instant::now();
        let _ = std::fs::write(
            self.out_dir.join("failed-tree.json"),
            serde_json::to_vec_pretty(&self.widgets).unwrap_or_default(),
        );
        let _ = std::fs::write(
            self.out_dir.join("failed-log.txt"),
            crate::log_capture::lines().join("\n"),
        );
        let _ = std::fs::write(
            self.out_dir.join("failed-state.json"),
            serde_json::to_vec_pretty(&state(app)).unwrap_or_default(),
        );
        *self.outcome.lock().unwrap() = Some(Err(format!("step {}: {why}", self.i)));
        // A long search the script started is its own process: left
        // running, it held harness_mock.py's run for good (found on Ches's
        // PC). Only those this run started are stopped, never the user's.
        super::stop_long_searches_started();
        // One last picture, then close.
        self.request_shot(ctx, self.out_dir.join("failed.png"));
        self.done = true;
    }

    fn request_shot(&mut self, ctx: &egui::Context, path: PathBuf) {
        let (tx, rx) = channel();
        let waker = ctx.clone();
        ctx.request_screenshot(move |image| {
            let _ = tx.send(image);
            waker.request_repaint();
        });
        self.shot = Some((rx, path));
    }

    /// Runs the current step as far as it goes this frame.
    pub(super) fn frame(&mut self, app: &mut App, ctx: &egui::Context) {
        ctx.request_repaint();
        if !self.accesskit_on {
            ctx.enable_accesskit();
            self.accesskit_on = true;
        }
        if let Some((rx, path)) = &self.shot {
            match rx.try_recv() {
                Ok(image) => {
                    let saved = super::preview::save_png(&image, path, true);
                    let path = path.clone();
                    self.shot = None;
                    if self.done {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        return;
                    }
                    match saved {
                        Ok(()) => self.next(&path.display().to_string()),
                        Err(e) => self.fail(app, ctx, e),
                    }
                }
                Err(_) if self.step_started.elapsed() > WAIT_TIMEOUT => {
                    self.shot = None;
                    if self.done {
                        // The failure picture never came either: close.
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        return;
                    }
                    self.step_started = Instant::now();
                    self.fail(app, ctx, "no screenshot came".into());
                }
                Err(_) => {}
            }
            return;
        }
        if self.done {
            return;
        }
        let Some(step) = self.steps.get(self.i).cloned() else {
            super::stop_long_searches_started();
            *self.outcome.lock().unwrap() = Some(Ok(()));
            self.done = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        };
        if !self.queue.is_empty() {
            return;
        }
        self.frames += 1;
        let elapsed = self.step_started.elapsed();
        let reads_widgets = matches!(
            step,
            Step::WaitFor(_)
                | Step::Hover(_)
                | Step::Click(_)
                | Step::RightClick(_)
                | Step::Tree(_)
                | Step::Expect(_)
                | Step::ExpectText(_)
                | Step::ExpectGone(_)
                | Step::ExpectNoText(_)
        );
        if reads_widgets && self.stale > 0 {
            if elapsed > FIND_TIMEOUT {
                self.fail(app, ctx, "the screen never redrew".to_owned());
            }
            return;
        }
        match step {
            Step::Price(path) => {
                let path = self.input_path(&path);
                match std::fs::read_to_string(&path) {
                    Ok(text) => {
                        app.price_text_at(text, self.anchor());
                        self.stale = AFTER_INPUT_FRAMES;
                        self.next(&path.display().to_string());
                    }
                    Err(e) => self.fail(app, ctx, format!("reading {}: {e}", path.display())),
                }
            }
            Step::PriceText(text) => {
                app.price_text_at(text, self.anchor());
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::Market(tab) => match market_tab(&tab) {
                Some(index) => {
                    app.market.open = true;
                    app.market.show_tab(index);
                    app.open = Some(Open::new(0, None, Content::Market, self.anchor()));
                    self.stale = AFTER_INPUT_FRAMES;
                    self.next("");
                }
                None => self.fail(app, ctx, format!("no market tab {tab:?}")),
            },
            Step::Trader => {
                app.trader.open = true;
                app.open = Some(Open::new(0, None, Content::Trader, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::Ask => {
                app.ask.open = true;
                app.open = Some(Open::new(0, None, Content::Ask, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::Checkup => {
                app.checkup.open = true;
                app.open = Some(Open::new(0, None, Content::Checkup, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::Sheet => {
                app.sheet.open = true;
                app.open = Some(Open::new(0, None, Content::Sheet, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::Calcs => {
                app.calcs.open = true;
                app.open = Some(Open::new(0, None, Content::Calcs, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::Rotation => {
                app.rotation.open = true;
                app.open = Some(Open::new(0, None, Content::Rotation, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::PobConfig => {
                app.pob_config.open = true;
                app.open = Some(Open::new(0, None, Content::PobConfig, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::Skills => {
                app.skills.open = true;
                app.open = Some(Open::new(0, None, Content::Skills, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::Items => {
                app.items.open = true;
                app.open = Some(Open::new(0, None, Content::Items, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::Crafting => {
                app.craft.open = true;
                app.open = Some(Open::new(0, None, Content::Craft, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::BuildWindow => {
                app.build_win.open = true;
                app.open = Some(Open::new(0, None, Content::Build, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::Optimizer => {
                app.optimizer.open = true;
                app.open = Some(Open::new(0, None, Content::Optimizer, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::PobTree => {
                app.pob_tree.open = true;
                app.open = Some(Open::new(0, None, Content::Tree, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::Menu => {
                app.open = Some(Open::new(0, None, Content::Menu, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            // Next passives are beside the passive tree.
            Step::Passives => {
                app.pob_tree.open = true;
                app.open = Some(Open::new(0, None, Content::Tree, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::CloseTree => {
                app.pob_tree.open = false;
                app.open = Some(Open::new(0, None, Content::Menu, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::CloseWindow => {
                // Only these need their own flags put back: the omen's
                // reminders and the upgrade watch's note go on once closed.
                app.road.open = false;
                app.trader.open = false;
                app.close();
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::Road => {
                app.road.open = true;
                app.road.tab = super::road::Tab::Road;
                app.open = Some(Open::new(0, None, Content::Road, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::Deaths => {
                app.road.open = true;
                app.road.tab = super::road::Tab::Deaths;
                app.open = Some(Open::new(0, None, Content::Road, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::BossTimes => {
                app.road.open = true;
                app.road.tab = super::road::Tab::Bosses;
                app.open = Some(Open::new(0, None, Content::Road, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::Maps => {
                app.road.open = true;
                app.road.tab = super::road::Tab::Maps;
                app.open = Some(Open::new(0, None, Content::Road, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::RecapPicture(path) => {
                app.deaths.picture_from = Some(self.input_path(&path));
                self.next("");
            }
            Step::AccountXp(character) => {
                match crate::road::keep_told(&app.paths.cache_dir, &character) {
                    Ok(()) => self.next(""),
                    Err(e) => self.fail(app, ctx, format!("{e:#}")),
                }
            }
            Step::Campaign => {
                app.campaign.open = true;
                app.open = Some(Open::new(0, None, Content::Campaign, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::PobPlan(v) => match plan_ask(&v) {
                Ok(ask) => {
                    let id = app.open.as_ref().map_or(0, |o| o.id);
                    if app.ask_plan(id, ask) {
                        self.next("");
                    } else {
                        self.fail(app, ctx, "pob_plan: no PoB build in use".to_owned());
                    }
                }
                Err(e) => self.fail(app, ctx, e),
            },
            Step::ClientLog(lines) => match client_log_append(&lines) {
                Ok(path) => self.next(&format!("{} lines -> {path}", lines.len())),
                Err(e) => self.fail(app, ctx, e),
            },
            Step::Settings => {
                let session_saved = app.session.is_some();
                let config = app.config();
                app.settings = Some(super::settings::Settings::new(
                    &config,
                    session_saved,
                    &app.paths.cache_dir,
                ));
                app.open = Some(Open::new(0, None, Content::Settings, self.anchor()));
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::Updated(Updated { from, to }) => {
                let contact = app.config().contact_email.clone();
                app.updated(&contact, from, &to);
                self.stale = AFTER_INPUT_FRAMES;
                self.next("");
            }
            Step::Wait(what) => {
                if what != "ready" {
                    return self.fail(
                        app,
                        ctx,
                        format!("can't wait for {what:?} (only \"ready\")"),
                    );
                }
                // Ready for a few frames running: the widgets seen come
                // from the frame before.
                self.phase = if ready(app) { self.phase + 1 } else { 0 };
                if self.phase > AFTER_INPUT_FRAMES {
                    self.next("");
                } else if elapsed > WAIT_TIMEOUT {
                    self.fail(app, ctx, format!("not ready within {WAIT_TIMEOUT:?}"));
                }
            }
            Step::WaitFor(target) => {
                if find(&self.widgets, &target).is_some() {
                    self.next("");
                } else if elapsed > WAIT_TIMEOUT {
                    self.fail(
                        app,
                        ctx,
                        format!("no {} within {WAIT_TIMEOUT:?}", target.label()),
                    );
                }
            }
            Step::WaitMs(ms) => {
                if elapsed >= Duration::from_millis(ms) {
                    self.next("");
                }
            }
            Step::Hover(target) | Step::Click(target) | Step::RightClick(target) => {
                // The button pressed, none for a hover. egui names the
                // widget clicked whatever the button, so a right click is
                // checked to have landed as a left one is.
                let button = match self.steps[self.i] {
                    Step::Click(_) => Some(egui::PointerButton::Primary),
                    Step::RightClick(_) => Some(egui::PointerButton::Secondary),
                    _ => None,
                };
                let click = button.is_some();
                if self.phase == 0 {
                    let Some(widget) = find(&self.widgets, &target).cloned() else {
                        if elapsed > FIND_TIMEOUT {
                            self.fail(app, ctx, format!("no widget {}", target.label()));
                        }
                        return;
                    };
                    let Some(at) = widget.centre() else {
                        return self.fail(app, ctx, format!("{} has no place", target.label()));
                    };
                    // A disabled target may be enabled a frame later: wait
                    // as for one not shown yet.
                    if click && !widget.enabled {
                        if elapsed > FIND_TIMEOUT {
                            self.fail(
                                app,
                                ctx,
                                format!("{} is disabled: a click does nothing", target.label()),
                            );
                        }
                        return;
                    }
                    // Only once the window has kept its size and the target its
                    // place a few frames, and the window holds the target: the
                    // panel grows after a price comes, egui reads no pointer
                    // outside the window (the tree lays widgets out before the
                    // window has grown to them), and a part drawn late (the
                    // bulk offers' chart) moves what is below it.
                    let rect = ctx.viewport_rect();
                    match self.window {
                        Some((r, b, n)) if r == rect && b == widget.bounds => {
                            self.window = Some((r, b, n + 1));
                        }
                        _ => self.window = Some((rect, widget.bounds, 0)),
                    }
                    let steady = self.window.is_some_and(|(_, _, n)| n >= AFTER_INPUT_FRAMES);
                    if !steady || !rect.contains(at) {
                        ctx.request_repaint();
                        if elapsed > FIND_TIMEOUT {
                            let why = if rect.contains(at) {
                                format!("{} kept moving", target.label())
                            } else {
                                format!(
                                    "{} at {:.0},{:.0} is outside the window ({rect:?})",
                                    target.label(),
                                    at.x,
                                    at.y
                                )
                            };
                            self.fail(app, ctx, why);
                        }
                        return;
                    }
                    self.window = None;
                    self.nudges = 0;
                    // No tooltips while a click aims: one shown after its
                    // delay can open over the pointer (the panel is small) and
                    // take the hover or the click.
                    if click {
                        ctx.global_style_mut(|s| {
                            self.tooltip_delay
                                .get_or_insert(s.interaction.tooltip_delay);
                            s.interaction.tooltip_delay = NO_TOOLTIPS;
                        });
                    }
                    // The pointer first; the button only once egui has it
                    // over this widget, topmost (not one scrolled out of view, or
                    // covered).
                    self.point(at, false);
                    self.aim = widget.node;
                    self.moved = Instant::now();
                    self.phase = 1;
                    self.frames = 0;
                    return;
                }
                if self.phase == 1 {
                    if self.frames <= AFTER_INPUT_FRAMES {
                        return;
                    }
                    // A widget with an automatic id (by its place in the
                    // layout) gets another when something above it changes,
                    // though it stays put: aim at the one it is now.
                    if let Some(w) = find(&self.widgets, &target) {
                        self.aim = w.node;
                    }
                    let aim = self.aim;
                    let over = ctx.interaction_snapshot(|s| {
                        s.hovered.iter().any(|id| id.accesskit_id().0 == aim)
                    });
                    if !over {
                        // The widget moved since it was aimed at (a scroll
                        // still easing, a panel growing): aim again.
                        let now = find(&self.widgets, &target).and_then(Widget::centre);
                        if let Some(at) = now.filter(|at| at.distance(self.pointer) > 1.0)
                            && elapsed < FIND_TIMEOUT
                        {
                            self.point(at, false);
                            self.frames = 0;
                            return;
                        }
                        // Over the widget but not hovered (seen on a Windows
                        // PC now and then, the window steady): move the
                        // pointer a hair and look again, a few times.
                        if self.frames > AFTER_INPUT_FRAMES * 4 && self.nudges < NUDGES {
                            self.nudges += 1;
                            let hair = if self.nudges % 2 == 1 { 0.5 } else { -0.5 };
                            self.point(self.pointer + egui::vec2(hair, 0.0), false);
                            self.frames = 0;
                            return;
                        }
                        if self.frames > AFTER_INPUT_FRAMES * 4 {
                            // What egui has there instead, to tell a cover
                            // (a tooltip, a popup) from a widget that moved.
                            let hovered: Vec<String> = ctx.interaction_snapshot(|s| {
                                s.hovered
                                    .iter()
                                    .map(|id| {
                                        let node = id.accesskit_id().0;
                                        self.widgets.iter().find(|w| w.node == node).map_or_else(
                                            || format!("#{node:x}"),
                                            |w| {
                                                format!(
                                                    "{} {:?}",
                                                    w.role,
                                                    w.label.as_deref().unwrap_or("")
                                                )
                                            },
                                        )
                                    })
                                    .collect()
                            });
                            let now = find(&self.widgets, &target).and_then(|w| w.bounds);
                            let why = format!(
                                "{} isn't under the pointer at {:.0},{:.0} (scrolled out of \
                                 view, or covered): scroll it into view first [egui hovers \
                                 {hovered:?}; its bounds now {now:?}; \
                                 window {:?}]",
                                target.label(),
                                self.pointer.x,
                                self.pointer.y,
                                ctx.viewport_rect(),
                            );
                            self.fail(app, ctx, why);
                        }
                        return;
                    }
                    if let Some(button) = button {
                        self.before_press = Some(state(app));
                        self.press(button);
                        self.tries += 1;
                        self.clicked = None;
                    }
                    self.phase = 2;
                    self.frames = 0;
                    return;
                }
                if click {
                    // egui says which widget a click went to, the frame the
                    // button comes up (every pass: a pass may be discarded).
                    // A slider senses drags alone, so egui never says it was
                    // clicked: a press on one is a drag that ended there
                    // (found on Ches's PC, 2026-12-24: the optimizer's slider
                    // moved, and the click "wasn't taken"). Only the widget
                    // aimed at counts that way: a scroll area or a window
                    // under a button ends a drag on any press too.
                    let aimed = find(&self.widgets, &target).map(|w| w.node);
                    let took = ctx.interaction_snapshot(|s| {
                        let node = |id: egui::Id| id.accesskit_id().0;
                        s.clicked.map(node).or(s
                            .drag_stopped
                            .map(node)
                            .filter(|id| *id == self.aim || Some(*id) == aimed))
                    });
                    if let Some(id) = took {
                        self.clicked.get_or_insert(id);
                    }
                    if self.frames <= AFTER_INPUT_FRAMES {
                        return;
                    }
                    // The click's widget, by its id at the press or now.
                    let now = find(&self.widgets, &target).map(|w| w.node);
                    // An id no widget has now is one of a pass egui threw
                    // away (its ids are by layout, which moved). Whether
                    // the press acted is told by the app's state: moved,
                    // it's the target's; still, nothing took it (press
                    // again). Only a click another widget shown took is
                    // elsewhere.
                    let moved = || self.before_press.as_ref() != Some(&state(app));
                    let clicked = self.clicked.and_then(|id| match now {
                        Some(now) if id == now => Some(self.aim),
                        _ if !self.widgets.iter().any(|w| w.node == id) => {
                            moved().then_some(self.aim)
                        }
                        _ => Some(id),
                    });
                    // A click a widget that does nothing on one took (a
                    // label the layout moved under the pointer between the
                    // aim and the press) is as if nothing took it.
                    let clicked = clicked.filter(|id| {
                        *id == self.aim
                            || self
                                .widgets
                                .iter()
                                .find(|w| w.node == *id)
                                .is_none_or(|w| w.clickable)
                    });
                    match check_click(clicked, self.aim, self.tries) {
                        Click::Took => {}
                        Click::Elsewhere(other) => {
                            let what = self
                                .widgets
                                .iter()
                                .find(|w| w.node == other)
                                .map_or_else(|| format!("node {other}"), Widget::line);
                            return self.fail(
                                app,
                                ctx,
                                format!("the click on {} went to {what}", target.label()),
                            );
                        }
                        Click::Again => {
                            // Nothing took it: the widget moved between the
                            // aim and the press. Aim again where it is now.
                            tracing::info!(
                                target = %target.label(),
                                tries = self.tries,
                                "harness: a click wasn't taken; aiming again"
                            );
                            self.phase = 0;
                            self.frames = 0;
                            return;
                        }
                        Click::Missed => {
                            return self.fail(
                                app,
                                ctx,
                                format!(
                                    "{} didn't take the click ({} tries)",
                                    target.label(),
                                    self.tries
                                ),
                            );
                        }
                    }
                }
                let settled = if click {
                    true
                } else {
                    self.moved.elapsed() >= HOVER_SETTLE
                };
                if settled {
                    if let Some(delay) = self.tooltip_delay.take() {
                        ctx.global_style_mut(|s| s.interaction.tooltip_delay = delay);
                    }
                    let mut note = format!("at {:.0},{:.0}", self.pointer.x, self.pointer.y);
                    if self.tries > 1 {
                        note += &format!(" (taken on try {})", self.tries);
                    }
                    self.next(&note);
                }
            }
            Step::MoveTo([x, y]) | Step::ClickAt([x, y]) => {
                let click = matches!(self.steps[self.i], Step::ClickAt(_));
                if self.phase == 0 {
                    self.point(egui::pos2(x, y), click);
                    self.phase = 1;
                    self.frames = 0;
                } else if self.frames > AFTER_INPUT_FRAMES {
                    self.next("");
                }
            }
            Step::Scroll([dx, dy]) => {
                if self.phase == 0 {
                    // The wheel scrolls what is under the pointer: onto the
                    // window first if it was never put anywhere.
                    if self.pointer.x < 0.0 {
                        self.point(egui::pos2(100.0, 100.0), false);
                    }
                    self.queue.push_back(vec![egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(dx, dy),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Wheel,
                        modifiers: egui::Modifiers::NONE,
                    }]);
                    self.phase = 1;
                    self.frames = 0;
                } else if elapsed >= SCROLL_SETTLE && self.frames > AFTER_INPUT_FRAMES {
                    // egui eases a wheel notch over several frames: done once
                    // it has stopped (a slow frame rate stretches it), and the
                    // next step reads widgets drawn after.
                    if !ctx.input(egui::InputState::is_scrolling) || elapsed > FIND_TIMEOUT {
                        self.stale = AFTER_INPUT_FRAMES;
                        self.next("");
                    }
                }
            }
            Step::Type(text) => {
                if self.phase == 0 {
                    self.queue.push_back(vec![egui::Event::Text(text)]);
                    self.phase = 1;
                    self.frames = 0;
                } else if self.frames > AFTER_INPUT_FRAMES {
                    self.next("");
                }
            }
            Step::Key(name) => {
                if self.phase == 0 {
                    let Some((key, modifiers)) = parse_key(&name) else {
                        return self.fail(app, ctx, format!("no key {name:?}"));
                    };
                    let event = |pressed| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers,
                    };
                    self.queue.push_back(vec![event(true)]);
                    self.queue.push_back(vec![event(false)]);
                    self.phase = 1;
                    self.frames = 0;
                } else if self.frames > AFTER_INPUT_FRAMES {
                    self.next("");
                }
            }
            Step::Shot(path) => {
                let path = self.path(&path);
                self.request_shot(ctx, path);
            }
            Step::Window(tab) => {
                if app.show_real_window(&tab) {
                    self.next(&tab);
                } else {
                    self.fail(app, ctx, format!("no window has a tab {tab:?}"));
                }
            }
            Step::WindowShot { tab, to } => {
                let path = self.path(&to);
                match app.window_picture(&tab) {
                    Some(image) => match super::preview::save_png(&image, &path, false) {
                        Ok(()) => self.next(&path.display().to_string()),
                        Err(e) => self.fail(app, ctx, e),
                    },
                    // It may not be up, or not painted, yet.
                    None if elapsed < FIND_TIMEOUT => ctx.request_repaint(),
                    None => {
                        app.window_shot = None;
                        self.fail(app, ctx, format!("no window with {tab:?} was drawn"));
                    }
                }
            }
            Step::Tree(path) => {
                let path = self.path(&path);
                // `.txt`: one line a widget, for reading; else JSON.
                let bytes = if path.extension().is_some_and(|e| e == "txt") {
                    let lines: Vec<String> = self.widgets.iter().map(Widget::line).collect();
                    Ok(lines.join("\n").into_bytes())
                } else {
                    serde_json::to_vec_pretty(&self.widgets).map_err(|e| e.to_string())
                };
                match bytes.and_then(|b| std::fs::write(&path, b).map_err(|e| e.to_string())) {
                    Ok(()) => {
                        let note = format!("{} widgets -> {}", self.widgets.len(), path.display());
                        self.next(&note);
                    }
                    Err(e) => self.fail(app, ctx, e),
                }
            }
            Step::Config(keys) => {
                let text: String = keys.iter().map(|(k, v)| format!("{k} = {v}\n")).collect();
                match app.config().with_toml(&text) {
                    Ok(parsed) if parsed.unknown_keys.is_empty() => {
                        app.set_config(parsed.config);
                        let names: Vec<&str> = keys.keys().map(String::as_str).collect();
                        self.next(&names.join(", "));
                    }
                    Ok(parsed) => {
                        let why = format!("no config key {}", parsed.unknown_keys.join(", "));
                        self.fail(app, ctx, why);
                    }
                    Err(e) => self.fail(app, ctx, format!("config: {e}")),
                }
            }
            Step::Clipboard(text) => {
                app.harness_clipboard = Some(text);
                self.next("");
            }
            Step::PobBuild(place) => {
                crate::pob::set_place(place.clone());
                self.next(&place);
            }
            Step::Hotkeys(text) => {
                if app.hotkeys.is_none() {
                    match global_hotkey::GlobalHotKeyManager::new() {
                        Ok(m) => app.hotkeys = Some(m),
                        Err(e) => return self.fail(app, ctx, format!("no global hotkeys: {e}")),
                    }
                }
                if app.register_hotkey(&text) {
                    app.change_config("hotkey", |c| c.hotkey.clone_from(&text));
                    let status = app.hotkey_status.clone();
                    self.next(&status);
                } else {
                    let status = app.hotkey_status.clone();
                    self.fail(app, ctx, status);
                }
            }
            Step::HoldHotkey(text) => {
                let held = match self.held.take() {
                    Some(m) => Ok(m),
                    None => global_hotkey::GlobalHotKeyManager::new(),
                };
                let result = held.map_err(|e| e.to_string()).and_then(|m| {
                    let key = text
                        .parse::<global_hotkey::hotkey::HotKey>()
                        .map_err(|e| e.to_string())?;
                    m.register(key).map_err(|e| e.to_string())?;
                    Ok(m)
                });
                match result {
                    Ok(m) => {
                        self.held = Some(m);
                        self.next("");
                    }
                    Err(e) => self.fail(app, ctx, format!("holding {text}: {e}")),
                }
            }
            Step::EditConfigFile(keys) => match edit_config_file(&app.paths, &keys) {
                Ok(()) => {
                    let names: Vec<&str> = keys.keys().map(String::as_str).collect();
                    self.next(&names.join(", "));
                }
                Err(e) => self.fail(app, ctx, e),
            },
            Step::Session(text) => match pricer_net::live::Session::new(&text) {
                Some(s) => {
                    app.session = Some(s);
                    self.next("");
                }
                None => self.fail(app, ctx, "not a session (letters and digits)".into()),
            },
            Step::Mock(change) => {
                let change = serde_json::Value::Object(change);
                match mock_call("POST", "/__mock/set", Some(&change)) {
                    Ok(_) => self.next(&change.to_string()),
                    Err(e) => self.fail(app, ctx, e),
                }
            }
            Step::ExpectRequests(check) => {
                // Asked of the stand-in a few times a second, not each frame.
                if self.phase > 0 && self.moved.elapsed() < Duration::from_millis(200) {
                    return;
                }
                self.phase = 1;
                self.moved = Instant::now();
                let requests = match mock_call("GET", "/__mock/requests", None) {
                    Ok(v) => v["requests"].as_array().cloned().unwrap_or_default(),
                    Err(e) => return self.fail(app, ctx, e),
                };
                match check.holds(&requests) {
                    (n, true) => self.next(&format!("{n} matched")),
                    (n, false) if elapsed > FIND_TIMEOUT => {
                        let paths: Vec<String> = requests
                            .iter()
                            .map(|r| format!("{} {}", r["method"], r["path"]))
                            .collect();
                        let why = format!(
                            "{n} requests matched, wanted {}; seen: {}",
                            check.wanted(),
                            paths.join(", ")
                        );
                        self.fail(app, ctx, why);
                    }
                    _ => {}
                }
            }
            Step::ExpectLog(text) => match crate::log_capture::line_holding(&text) {
                Some(line) => self.next(&line),
                None if elapsed > FIND_TIMEOUT => {
                    self.fail(app, ctx, format!("no log line holds {text:?}"));
                }
                None => {}
            },
            Step::ExpectNoLog(text) => match crate::log_capture::line_holding(&text) {
                None => self.next(""),
                Some(line) => self.fail(app, ctx, format!("the log says {line:?}")),
            },
            Step::Log(path) => {
                let path = self.path(&path);
                let lines = crate::log_capture::lines();
                match std::fs::write(&path, lines.join("\n")) {
                    Ok(()) => self.next(&format!("{} lines -> {}", lines.len(), path.display())),
                    Err(e) => self.fail(app, ctx, e.to_string()),
                }
            }
            Step::ExpectState(check) => {
                let mut dump = state(app);
                dump["links_opened"] = json!(self.opened);
                match check.holds(&dump) {
                    Ok(()) => self.next(&check.path),
                    Err(why) if elapsed > FIND_TIMEOUT => self.fail(app, ctx, why),
                    Err(_) => {}
                }
            }
            Step::ExpectNoText(text) => {
                let lower = text.to_lowercase();
                let shown = self
                    .widgets
                    .iter()
                    .flat_map(Widget::texts)
                    .find(|t| t.to_lowercase().contains(&lower))
                    .map(str::to_owned);
                match shown {
                    None if self.frames > AFTER_INPUT_FRAMES => self.next(""),
                    None => {}
                    Some(t) if elapsed > FIND_TIMEOUT => {
                        self.fail(app, ctx, format!("{text:?} still shows: {t:?}"));
                    }
                    Some(_) => {}
                }
            }
            Step::State(path) => {
                let path = self.path(&path);
                let mut dump = state(app);
                dump["links_opened"] = json!(self.opened);
                let bytes = serde_json::to_vec_pretty(&dump).unwrap_or_default();
                match std::fs::write(&path, bytes) {
                    Ok(()) => self.next(&path.display().to_string()),
                    Err(e) => self.fail(app, ctx, e.to_string()),
                }
            }
            // Each check passes once it holds, and fails if it doesn't within
            // FIND_TIMEOUT (the widgets seen are a frame old).
            Step::Expect(target) => match find(&self.widgets, &target) {
                Some(w) => {
                    let note = w.label.clone().or(w.value.clone()).unwrap_or_default();
                    self.next(&note);
                }
                None if elapsed > FIND_TIMEOUT => {
                    self.fail(app, ctx, format!("no widget {}", target.label()));
                }
                None => {}
            },
            Step::ExpectText(text) => {
                let lower = text.to_lowercase();
                let found = self
                    .widgets
                    .iter()
                    .flat_map(Widget::texts)
                    .find(|t| t.to_lowercase().contains(&lower))
                    .map(str::to_owned);
                match found {
                    Some(t) => self.next(&t),
                    None if elapsed > FIND_TIMEOUT => {
                        self.fail(app, ctx, format!("no text {text:?} shown"));
                    }
                    None => {}
                }
            }
            Step::ExpectOpened(text) => {
                let fresh = &self.opened[self.opened_seen.min(self.opened.len())..];
                match fresh.iter().rev().find(|u| u.contains(&text)).cloned() {
                    Some(url) => {
                        self.opened_seen = self.opened.len();
                        self.next(&url);
                    }
                    None if elapsed > FIND_TIMEOUT => {
                        let why = format!("no link holding {text:?} opened: {:?}", self.opened);
                        self.fail(app, ctx, why);
                    }
                    None => {}
                }
            }
            Step::ExpectGone(target) => match find(&self.widgets, &target) {
                None if self.frames > AFTER_INPUT_FRAMES => self.next(""),
                None => {}
                Some(_) if elapsed > FIND_TIMEOUT => {
                    self.fail(app, ctx, format!("{} still shows", target.label()));
                }
                Some(_) => {}
            },
        }
    }

    fn anchor(&self) -> Anchor {
        Anchor {
            area: win::work_area_at(self.at.0, self.at.1),
        }
    }

    /// Moves the pointer to `at` (and clicks there), one event a frame.
    fn point(&mut self, at: egui::Pos2, click: bool) {
        self.pointer = at;
        self.queue.push_back(vec![egui::Event::PointerMoved(at)]);
        if click {
            self.press(egui::PointerButton::Primary);
        }
    }

    /// A click of `button` where the pointer is.
    fn press(&mut self, button: egui::PointerButton) {
        let at = self.pointer;
        let event = |pressed| egui::Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.queue.push_back(vec![event(true)]);
        self.queue.push_back(vec![event(false)]);
    }

    /// The run's result: `Ok` when every step passed.
    pub fn result(outcome: &Outcome) -> Result<()> {
        match outcome.lock().unwrap().clone() {
            Some(Ok(())) => Ok(()),
            Some(Err(e)) => Err(anyhow!(e)),
            None => Err(anyhow!("the harness stopped before the script ended")),
        }
    }
}

/// What became of a click, as egui reported it.
#[derive(Debug, PartialEq)]
enum Click {
    /// The aimed-at widget took it.
    Took,
    /// Another widget took it: the script acted on the wrong thing.
    Elsewhere(u64),
    /// No widget took it: aim and press again.
    Again,
    /// No widget took it, and the tries are spent.
    Missed,
}

fn check_click(clicked: Option<u64>, aim: u64, tries: u32) -> Click {
    match clicked {
        Some(id) if id == aim => Click::Took,
        Some(id) => Click::Elsewhere(id),
        None if tries < CLICK_TRIES => Click::Again,
        None => Click::Missed,
    }
}

/// Writes `keys` into the config file on disk, each over its own line (or
/// added at the end), as a hand edit would; the running app isn't told.
fn edit_config_file(
    paths: &crate::paths::Paths,
    keys: &serde_json::Map<String, serde_json::Value>,
) -> Result<(), String> {
    if paths.config_read_only {
        return Err("the config is the user's own: run with --config".into());
    }
    let file = &paths.config_file;
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    for (key, value) in keys {
        if value.is_object() || value.is_null() || value.is_array() {
            return Err(format!("{key}: only a single-line value can be edited"));
        }
        let line = format!("{key} = {value}");
        let at = lines.iter().position(|l| {
            l.split_once('=')
                .is_some_and(|(k, _)| k.trim() == key.as_str())
        });
        match at {
            Some(i) if lines[i].contains('[') && !lines[i].contains(']') => {
                return Err(format!("{key} spans lines in the file"));
            }
            Some(i) => lines[i] = line,
            None => lines.push(line),
        }
    }
    std::fs::write(file, lines.join("\n") + "\n").map_err(|e| format!("{}: {e}", file.display()))
}

/// A Market tab by name: a category, Recent, Favourites or Live.
/// Appends `lines` to the log the campaign tracker follows, each given the
/// game's prefix unless it has a date; the file's path.
fn client_log_append(lines: &[String]) -> Result<String, String> {
    use std::io::Write;
    let path = std::env::var_os(crate::campaign::LOG_VAR).ok_or_else(|| {
        format!(
            "client_log needs {} (harness_mock.py sets it)",
            crate::campaign::LOG_VAR
        )
    })?;
    let mut text = String::new();
    for line in lines {
        let dated = line.len() > 4 && line[..4].bytes().all(|b| b.is_ascii_digit());
        if dated {
            text.push_str(line);
        } else if line.starts_with("Generating level") {
            text.push_str(&format!("2026/12/15 12:00:00 1 a [DEBUG Client 1] {line}"));
        } else {
            text.push_str(&format!("2026/12/15 12:00:00 1 a [INFO Client 1] {line}"));
        }
        text.push_str("\r\n");
    }
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(&path)
        .map_err(|e| format!("{}: {e}", std::path::Path::new(&path).display()))?;
    file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    Ok(std::path::Path::new(&path).display().to_string())
}

fn market_tab(name: &str) -> Option<usize> {
    let tabs = pricer_core::market::TABS;
    match name.to_lowercase().as_str() {
        "recent" => Some(super::market::RECENT),
        "favourites" | "favorites" => Some(super::market::FAVOURITES),
        "live" => Some(super::market::LIVE),
        "my shop" => Some(super::market::SHOP),
        "stash search" => Some(super::market::STASH),
        "flips" => Some(super::market::FLIPS),
        _ => tabs
            .iter()
            .position(|t| Some(t) == pricer_core::market::tab(name)),
    }
}

/// Whether the panel has its answer: the item's picture is in (or isn't
/// coming) and nothing is being asked for.
fn ready(app: &App) -> bool {
    let Some(open) = &app.open else {
        return false;
    };
    if matches!(open.art, Art::Waiting)
        || matches!(open.pob, Some(super::panel::PobCalc::Asking))
        || open
            .map
            .as_ref()
            .is_some_and(super::panel::MapCheck::asking)
    {
        return false;
    }
    // The game's fonts and art are loaded and drawn (the fonts take a frame
    // to apply), so the layout won't change under a click that follows.
    if !app.look_frames.is_some_and(|f| f >= 2) {
        return false;
    }
    match &open.content {
        Content::Pricing => false,
        Content::Planned { searching, .. } | Content::Trade { searching, .. } => !searching,
        Content::Ninja {
            bulk, searching, ..
        } => !matches!(bulk, Bulk::Asking) && !searching,
        Content::Market => app.market.settled(),
        Content::Craft => app.craft.settled(),
        Content::Campaign => app.campaign.settled(),
        Content::Road => app.road.settled() && app.deaths.settled() && app.maps.settled(),
        Content::DeathNote => app.deaths.settled(),
        Content::UpgradeNote | Content::FlipNote => true,
        Content::LootFilter => app.loot_filter.settled(),
        Content::Trader => app.trader.settled(),
        Content::Menu => true,
        Content::Ask => app.ask.settled(),
        Content::Checkup => app.checkup.settled(),
        Content::Sheet => app.sheet.settled(),
        Content::Calcs => app.calcs.settled(),
        Content::Rotation => app.rotation.settled(),
        Content::PobConfig => app.pob_config.settled(),
        Content::Skills => app.skills.settled(),
        Content::Items => app.items.settled(),
        Content::Tree => app.pob_tree.settled(),
        Content::Build => app.build_win.settled(),
        Content::Optimizer => app.optimizer.settled(),
        Content::Settings | Content::Error { .. } | Content::Notice { .. } => true,
    }
}

/// A failed request in the state: its message and whether the site itself
/// blocked requests (the key is dropped when nothing failed).
fn failure(f: Option<&super::panel::Failure>) -> Option<serde_json::Value> {
    f.map(|f| json!({ "message": f.message, "blocked": f.blocked }))
}

/// The app's state as JSON: what the panel shows, and the Market's.
pub(super) fn state(app: &App) -> serde_json::Value {
    let panel = app.open.as_ref().map(|o| {
        let mut content = match &o.content {
            Content::Pricing => json!({ "kind": "pricing" }),
            Content::Ninja {
                quote,
                bulk,
                min_stock,
                searching,
                failed,
            } => json!({
                "kind": "ninja",
                "quote": quote,
                "bulk": match bulk {
                    Bulk::NotAsked => json!("not asked"),
                    Bulk::Asking => json!("asking"),
                    Bulk::Got { quote, tab } => json!({ "quote": quote, "tab": tab }),
                    Bulk::Failed(e) => json!({ "failed": e }),
                },
                "min_stock": min_stock,
                "searching": searching,
                "error": failure(failed.as_ref()),
            }),
            Content::Planned {
                plan,
                searching,
                failed,
            } => json!({
                "kind": "planned",
                "plan": plan,
                "searching": searching,
                "error": failure(failed.as_ref()),
            }),
            Content::Trade {
                quote,
                plan,
                searching,
                failed,
            } => json!({
                "kind": "trade",
                "quote": quote,
                "plan": plan,
                "searching": searching,
                "error": failure(failed.as_ref()),
            }),
            Content::Error(f) => json!({
                "kind": "error",
                "message": f.message,
                "blocked": f.blocked,
            }),
            Content::Market => json!({ "kind": "market" }),
            Content::Craft => json!({ "kind": "craft" }),
            Content::Campaign => json!({ "kind": "campaign" }),
            Content::Road => json!({ "kind": "road" }),
            Content::DeathNote => json!({ "kind": "death_note" }),
            Content::UpgradeNote => json!({ "kind": "upgrade_note" }),
            Content::FlipNote => json!({ "kind": "flip_note" }),
            Content::LootFilter => json!({ "kind": "loot_filter" }),
            Content::Trader => json!({ "kind": "trader" }),
            Content::Menu => json!({ "kind": "menu" }),
            Content::Ask => json!({ "kind": "ask" }),
            Content::Checkup => json!({ "kind": "checkup" }),
            Content::Sheet => json!({ "kind": "sheet" }),
            Content::Calcs => json!({ "kind": "calcs" }),
            Content::Rotation => json!({ "kind": "rotation" }),
            Content::PobConfig => json!({ "kind": "pob_config" }),
            Content::Skills => json!({ "kind": "skills" }),
            Content::Items => json!({ "kind": "items" }),
            Content::Tree => json!({ "kind": "pob_tree" }),
            Content::Build => json!({ "kind": "build_window" }),
            Content::Optimizer => json!({ "kind": "optimizer" }),
            Content::Settings => json!({ "kind": "settings" }),
            Content::Notice {
                text, url, notes, ..
            } => json!({
                "kind": "notice",
                "text": text,
                "url": url,
                "notes": notes
                    .iter()
                    .map(|n| json!({ "version": n.version, "items": n.items }))
                    .collect::<Vec<_>>(),
            }),
        };
        // No failure: no `error` key (an `exists: false` check).
        if let Some(fields) = content.as_object_mut()
            && fields.get("error").is_some_and(serde_json::Value::is_null)
        {
            fields.remove("error");
        }
        json!({
            "check": o.id,
            "item": o.item,
            "route": o.item.as_ref().map(|i| format!("{:?}", pricer_core::route::route(i))),
            "content": content,
            "yours": o.yours,
            "triage": o.triage,
            "sockets": o.sockets.as_ref().map(super::panel::Sockets::json),
            "pob_saved": o.pob_saved,
            "pob_plan": o.pob_plan,
            "pob_plan_failed": o.pob_plan_failed,
            "map": o.map.as_ref().map(super::panel::MapCheck::json),
            "pob": o.pob.as_ref().map(super::panel::PobCalc::json),
            "window": o.placed,
            "focused": o.focused,
            "keyboard": o.keyboard,
            "art": match &o.art {
                Art::Waiting => json!("waiting"),
                Art::Shown(a) => json!(a),
                Art::None => json!(null),
            },
        })
    });
    let m = &app.market;
    let c = app.config();
    let keys = |c: &pricer_core::config::Config| {
        let mut keys = json!({
            "hotkey": c.hotkey,
            "league": c.league,
            "display_currency": c.display_currency,
            "match_base_type": c.match_base_type,
            "quick_mods": c.quick_mods,
            "collapse_listings": c.collapse_listings,
            "market_favourites": c.market_favourites,
            "waystone_avoid": c.waystone_avoid,
            "waystone_want": c.waystone_want,
            "ui_scale_pct": c.ui_scale_pct,
            "campaign_hide_done": c.campaign_hide_done,
            "omen_reminders": c.omen_reminders,
            "death_pictures": c.death_pictures,
            "upgrade_watch": c.upgrade_watch,
            "upgrade_budget": c.upgrade_budget,
            "upgrade_skip": c.upgrade_skip,
            "flip_watch": c.flip_watch,
            "flip_spend": c.flip_spend,
            "flip_profit": c.flip_profit,
            "pob_skill": c.pob_skill,
            "pob_patches_off": c.pob_patches_off,
        });
        for (key, value) in c.window_hotkeys() {
            keys[key] = json!(value);
        }
        keys
    };
    let config = keys(&c);
    // The file as it is on disk now (a scratch config: `--config`).
    let saved = (!app.paths.config_read_only)
        .then(|| std::fs::read_to_string(&app.paths.config_file).ok())
        .flatten()
        .and_then(|text| pricer_core::Config::from_toml(&text).ok())
        .map(|parsed| keys(&parsed.config));
    // The hotkey in place: whether it is the config's, whatever the spelling.
    let id = |text: &str| {
        text.parse::<global_hotkey::hotkey::HotKey>()
            .ok()
            .map(|h| h.id())
    };
    let hotkey = json!({
        "on": app.hotkeys.is_some(),
        "registered": app.hotkey.is_some(),
        "is_config's": app.hotkey.is_some_and(|h| Some(h.id()) == id(&c.hotkey)),
        "status": app.hotkey_status,
    });
    let live: Vec<serde_json::Value> = m
        .live
        .iter()
        .map(|a| {
            json!({
                "title": a.title,
                "state": match &a.state {
                    super::market::LiveState::Connecting => "connecting".to_owned(),
                    super::market::LiveState::Live => "live".to_owned(),
                    super::market::LiveState::Ended(None) => "ended".to_owned(),
                    super::market::LiveState::Ended(Some(why)) => format!("ended: {why}"),
                },
                "hits": a.hits.len(),
                "unseen": a.unseen,
                "missed": a.missed,
                "missed_why": a.missed_why,
            })
        })
        .collect();
    // Apart from the object below: `json!` recurses once per word, and with
    // every window in one object it ran past the compiler's limit.
    let market = json!({
        "open": m.open,
        "tab": m.tab,
        "tab_name": pricer_core::market::TABS.get(m.tab).map(|t| t.label),
        "filter": m.filter,
        // The converter's two currencies (ids): what its drop-downs set.
        "convert_from": m.convert_from,
        "convert_to": m.convert_to,
        "favourites": m.favourites,
        "boards": m.boards.keys().collect::<Vec<_>>(),
        // The tabs whose last answer was an error, with it.
        "board_errors": m.board_errors(),
        // The Kalguuran gems' background look-ups.
        "gem_scan": app.gem_scan.state(),
        // The My shop tab: the user's own listings, judged.
        "shop": m.shop.state(),
        // The Stash search tab: the text it made.
        "stash": m.stash.state(),
        // The Flips tab: its finds, its note and the currency list.
        "flips": m.flips.state(),
        "live_alerts": m.live.len(),
        "live": live,
        "session": app.session.is_some(),
        "recent_checks": m.history.entries.len(),
        // Title and what was found, newest first.
        "recent": m.history.entries.iter().map(|e| json!({
            "title": e.title,
            "found": e.found,
        })).collect::<Vec<_>>(),
        // As kept on disk for the next start (`--cache-dir` runs only).
        "recent_saved": (!app.paths.user_data_read_only)
            .then(|| std::fs::read_to_string(super::history_file(&app.paths)).ok())
            .flatten()
            .map(|j| pricer_core::history::History::from_json(&j).entries.len()),
    });
    json!({
        "panel": panel,
        "craft": app.craft.state(),
        "campaign": app.campaign.state(),
        "road": app.road.state(),
        "deaths": app.deaths.state(),
        "boss_times": app.boss_timer.state(),
        "maps": app.maps.state(),
        "loot_filter": app.loot_filter.state(),
        "trader": app.trader.state(),
        // The upgrade watch: its strip in the Trader, and its note.
        "upgrades": app.upgrades.state(),
        // Each listing's "Travel to Hideout", by the trade site's id.
        "travel": app.travels.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state(),
        // The login window that renews the POESESSID (`gui/login.rs`).
        "login": app.travels.lock().unwrap_or_else(std::sync::PoisonError::into_inner).login_state(),
        // The menu button's rows: each window, open or not.
        "menu": app.menu_rows().iter().map(|r| json!({
            "label": r.entry.label(),
            "open": r.open,
            "enabled": r.enabled,
            "news": r.news,
            "hotkey": r.keys,
        })).collect::<Vec<_>>(),
        "ask": app.ask.state(),
        "checkup": app.checkup.state(),
        "sheet": app.sheet.state(),
        "calcs": app.calcs.state(),
        "rotation": app.rotation.state(),
        // The run's own clipboard, not the PC's.
        "clipboard": app.harness_clipboard,
        "pob_config": app.pob_config.state(),
        "skills": app.skills.state(),
        "gem_icons": super::gem_icons::state(),
        "items": app.items.state(),
        "pob_tree": app.pob_tree.state(),
        "build_window": app.build_win.state(),
        "optimizer": app.optimizer.state(),
        // Whether the game's tooltip art is drawn (game_look, extracted).
        "game_look": { "art": app.look.is_some() },
        // The UI scale in place (1.0 = 100%).
        "ui_scale": app.zoom,
        "market": market,
        "settings_open": app.settings.is_some(),
        // The Settings' own status lines, apart: "No session saved." is
        // always shown and holds "saved.", so text alone can't tell a save.
        "settings": app.settings.as_ref().map(|s| json!({
            "status": s.status,
            "session_status": s.session_status,
            // What "Check for updates" (or an update) last said.
            "update_note": s.update_note.as_ref().map(|(note, _)| note),
            // The game folder field's grey hint (not in the widget tree).
            "game_found": super::settings::game_found(),
        })),
        // What the running app has, as a save leaves it.
        "config": config,
        // The config file on disk (`--config` runs only).
        "config_file": saved,
        "hotkey": hotkey,
    })
}

/// Drops the OS's own pointer events, so only the script's pointer counts.
fn drop_os_pointer(events: &mut Vec<egui::Event>) {
    events.retain(|e| {
        !matches!(
            e,
            egui::Event::PointerMoved(_)
                | egui::Event::MouseMoved(_)
                | egui::Event::PointerGone
                | egui::Event::PointerButton { .. }
                | egui::Event::MouseWheel { .. }
        )
    });
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_real_mouse_is_ignored_in_a_scripted_run() {
        let mut events = vec![
            egui::Event::PointerMoved(egui::pos2(1.0, 2.0)),
            egui::Event::PointerGone,
            egui::Event::Text("a".into()),
        ];
        super::drop_os_pointer(&mut events);
        assert_eq!(events, vec![egui::Event::Text("a".into())]);
    }

    use super::*;

    #[test]
    fn a_request_check_counts_what_it_names() {
        let seen = [
            json!({"method": "POST", "path": "/api/trade2/search/poe2/S", "body": {"q": "pseudo_total_life"}}),
            json!({"method": "GET", "path": "/api/trade2/fetch/L0,L1", "body": null}),
            json!({"method": "POST", "path": "/api/trade2/search/poe2/S", "body": {"q": "other"}}),
        ];
        let check = |text: &str| -> RequestCheck { serde_json::from_str(text).unwrap() };
        assert_eq!(
            check(r#"{"path": "/search", "count": 2}"#).holds(&seen),
            (2, true)
        );
        assert_eq!(
            check(r#"{"method": "get", "max": 1}"#).holds(&seen),
            (1, true)
        );
        assert_eq!(
            check(r#"{"path": "/search", "contains": "pseudo_total_life", "min": 2}"#).holds(&seen),
            (1, false)
        );
        assert_eq!(check(r#"{"max": 2}"#).holds(&seen), (3, false));
    }

    #[test]
    fn a_state_check_holds_or_says_what_is_there() {
        let state = json!({"panel": {"kind": "pricing", "pob": {"slots": [{"slot": "Ring 1"}]}}});
        let check = |text: &str| -> StateCheck { serde_json::from_str(text).unwrap() };
        let ok = |c: &StateCheck| c.holds(&state).is_ok();
        assert!(ok(&check(
            r#"{"path": "/panel/pob/slots/0/slot", "equals": "Ring 1"}"#
        )));
        assert!(ok(&check(r#"{"path": "/panel/kind", "contains": "PRIC"}"#)));
        assert!(ok(&check(r#"{"path": "/panel/pob", "exists": true}"#)));
        assert!(ok(&check(r#"{"path": "/panel/market", "exists": false}"#)));
        let why = check(r#"{"path": "/panel/kind", "equals": "market"}"#)
            .holds(&state)
            .unwrap_err();
        assert!(why.contains("\"pricing\""), "{why}");
        assert!(!ok(&check(r#"{"path": "/nope", "contains": "x"}"#)));
    }

    /// `"equals": null` checks for JSON null (an option that's off, as the
    /// rotation's `result_kills`), rather than being read as no check at
    /// all, which the script parser then refused.
    #[test]
    fn a_state_check_can_ask_for_null() {
        let state = json!({"rotation": {"result_kills": null, "kills": false}});
        let check = |text: &str| -> StateCheck { serde_json::from_str(text).unwrap() };
        let null = check(r#"{"path": "/rotation/result_kills", "equals": null}"#);
        assert_eq!(null.equals, Some(serde_json::Value::Null));
        assert!(null.holds(&state).is_ok());
        // Something there that isn't null fails it; so does nothing there.
        assert!(
            check(r#"{"path": "/rotation/kills", "equals": null}"#)
                .holds(&state)
                .is_err()
        );
        assert!(
            check(r#"{"path": "/nope", "equals": null}"#)
                .holds(&state)
                .is_err()
        );
        // Left out, it's still no check.
        assert_eq!(
            check(r#"{"path": "/rotation", "exists": true}"#).equals,
            None
        );
    }

    #[test]
    fn scripts_read_both_forms() {
        let steps = parse_script(
            r#"[{"price": "a.txt"}, {"wait": "ready"}, {"click": "Search"},
                {"click": {"label": "Copy", "nth": 1}}, {"key": "ctrl+a"},
                {"click_at": [3, 4]}, {"shot": "x.png"}, {"expect_text": "div"},
                {"click": {"role": "TextInput"}}, "settings"]"#,
        )
        .unwrap();
        assert_eq!(steps.len(), 10);
        let Step::Click(copy) = &steps[3] else {
            panic!("{:?}", steps[3])
        };
        assert_eq!(
            (copy.text(), copy.role(), copy.nth()),
            (Some("Copy"), None, 1)
        );
        assert!(matches!(steps[5], Step::ClickAt([x, y]) if x == 3.0 && y == 4.0));
        let Step::Click(input) = &steps[8] else {
            panic!("{:?}", steps[8])
        };
        assert_eq!(input.label(), "TextInput");
        assert!(matches!(steps[9], Step::Settings));
        // A made-up session only in a script that says it opens live alerts.
        assert!(parse_script(r#"[{"session": "abc123"}]"#).is_err());
        let (steps, live) =
            parse_script_live(r#"{"live": true, "steps": [{"session": "abc123"}]}"#).unwrap();
        assert!(live && matches!(steps[0], Step::Session(_)));
        assert!(parse_script(r#"[{"edit_config_file": {}}]"#).is_err());
        let wrapped = parse_script(r#"{"steps": [{"wait_ms": 5}]}"#).unwrap();
        assert!(matches!(wrapped[0], Step::WaitMs(5)));
        assert!(parse_script(r#"[{"fly": 1}]"#).is_err());
        // A plan's step: a change PoB's driver takes, or a word it knows.
        assert!(
            parse_script(r#"[{"pob_plan": {"kind": "level", "level": 1}}, {"pob_plan": "drop"}]"#)
                .is_ok()
        );
        assert!(parse_script(r#"[{"pob_plan": "undo_everything"}]"#).is_err());
        assert!(parse_script(r#"[{"pob_plan": {"kind": "fly"}}]"#).is_err());
        let right = parse_script(r#"[{"right_click": "Gloves"}]"#).unwrap();
        assert!(matches!(&right[0], Step::RightClick(t) if t.text() == Some("Gloves")));
        // A target that would match anything is refused.
        assert!(parse_script(r#"[{"click": {"lable": "Search"}}]"#).is_err());
        assert!(parse_script(r#"[{"expect": {}}]"#).is_err());
        assert!(parse_script(r#"[{"expect": ""}]"#).is_err());
        assert!(parse_script(r#"[{"expect_text": " "}]"#).is_err());
        assert!(parse_script(r#"[{"expect_opened": ""}]"#).is_err());
        assert!(parse_script(r#"[{"expect_no_text": ""}]"#).is_err());
        assert!(parse_script(r#"[{"expect_state": {"path": "/a"}}]"#).is_err());
        assert!(parse_script(r#"[{"expect_state": {"path": "a", "exists": true}}]"#).is_err());
        assert!(parse_script(r#"[{"expect_state": {"path": "/a", "equls": 1}}]"#).is_err());
        assert!(parse_script(r#"[{"expect_state": {"path": "/a", "equals": 1}}]"#).is_ok());
        assert!(parse_script(r#"[{"expect_log": ""}]"#).is_err());
        assert!(parse_script(r#"[{"expect_requests": {"path": "/search"}}]"#).is_err());
        assert!(parse_script(r#"[{"expect_requests": {"pth": "/s", "max": 1}}]"#).is_err());
        assert!(parse_script(r#"[{"expect_requests": {"path": "/s", "max": 3}}]"#).is_ok());
        // Audit: checks that could never fail.
        assert!(parse_script(r#"[{"expect_requests": {"path": "/s", "min": 0}}]"#).is_err());
        assert!(parse_script(r#"[{"expect_requests": {"path": "", "max": 3}}]"#).is_err());
        assert!(parse_script(r#"[{"expect_state": {"path": "/a", "contains": ""}}]"#).is_err());
        assert!(
            parse_script(r#"[{"expect_state": {"path": "/a", "exists": false, "equals": 1}}]"#)
                .is_err()
        );
        assert!(parse_script(r#"[{"expect_state": {"path": "/a", "exists": false}}]"#).is_ok());
        assert!(parse_script(r#"[{"config": {}}]"#).is_err());
        assert!(parse_script(r#"[{"config": {"league": {"a": 1}}}]"#).is_err());
        assert!(parse_script(r#"[{"config": {"league": "Standard"}}]"#).is_ok());
        assert!(parse_script(r#"[{"mock": {}}]"#).is_err());
        assert!(parse_script(r#"[{"mock": {"scenario": "empty"}}]"#).is_ok());
        assert!(parse_script(r#"[{"click": {"role": "Button", "nth": 2}}]"#).is_ok());
        assert!(parse_script(r#"[{"click": {"role": "textinput"}}]"#).is_ok());
        // The names are accesskit's own, as the tree gives them.
        for role in [
            accesskit::Role::Button,
            accesskit::Role::TextInput,
            accesskit::Role::CheckBox,
            accesskit::Role::Label,
            accesskit::Role::ComboBox,
        ] {
            assert!(ROLES.contains(&format!("{role:?}").as_str()), "{role:?}");
        }
        assert!(
            parse_script(r#"[{"expect_gone": {"label": "Search", "role": "Buton"}}]"#).is_err()
        );
        assert!(parse_script(r#"[{"expect_gone": {"role": ""}}]"#).is_err());
    }

    fn widget(role: &str, label: Option<&str>, value: Option<&str>, y: f32) -> Widget {
        Widget {
            role: role.into(),
            label: label.map(Into::into),
            value: value.map(Into::into),
            bounds: Some([0.0, y, 10.0, y + 10.0]),
            enabled: true,
            toggled: None,
            clickable: true,
            node: 0,
        }
    }

    #[test]
    fn targets_match_exact_text_first_then_any_holding_it() {
        let ws = vec![
            widget("Button", Some("Search exact"), None, 0.0),
            widget("Button", Some("Search"), None, 20.0),
            widget("TextRun", None, Some("12h"), 30.0),
            widget("Label", None, Some("12h"), 30.0),
            widget("Label", None, Some("2h"), 40.0),
            widget("CheckBox", Some("search more"), None, 50.0),
            widget("TextInput", None, None, 60.0),
        ];
        let spec = |label: Option<&str>, role: Option<&str>, nth| {
            Target::Spec(Spec {
                label: label.map(Into::into),
                role: role.map(Into::into),
                nth,
                exact: false,
            })
        };
        let y = |t: Target| find(&ws, &t).and_then(|w| w.bounds).map(|b| b[1]);
        assert_eq!(y(Target::Label("Search".into())), Some(20.0));
        assert_eq!(y(Target::Label("exact".into())), Some(0.0));
        // A value counts, exactly: "2h" isn't "12h".
        assert_eq!(y(Target::Label("2h".into())), Some(40.0));
        // Any case, holding it; the nth; TextRuns skipped.
        assert_eq!(y(spec(Some("MORE"), None, 0)), Some(50.0));
        assert_eq!(y(spec(Some("earch "), None, 1)), Some(50.0));
        assert_eq!(y(spec(Some("h"), Some("Label"), 1)), Some(40.0));
        // By role, with or without text.
        assert_eq!(y(spec(None, Some("textinput"), 0)), Some(60.0));
        assert_eq!(y(spec(Some("search"), Some("CheckBox"), 0)), Some(50.0));
        assert_eq!(y(spec(None, Some("Slider"), 0)), None);
        assert_eq!(y(Target::Label("Nope".into())), None);
        // Exact: the whole text or nothing, never one holding it.
        let exact = |label: &str| {
            Target::Spec(Spec {
                label: Some(label.into()),
                role: None,
                nth: 0,
                exact: true,
            })
        };
        assert_eq!(y(exact("Search")), Some(20.0));
        assert_eq!(y(exact("search more")), Some(50.0));
        assert_eq!(y(exact("more")), None);
        assert_eq!(ws[1].centre(), Some(egui::pos2(5.0, 25.0)));
        assert_eq!(
            spec(Some("min"), Some("Button"), 2).label(),
            "\"min\" (Button) #2"
        );
    }

    #[test]
    fn a_click_nothing_took_is_aimed_again_a_few_times() {
        assert_eq!(check_click(Some(7), 7, 1), Click::Took);
        assert_eq!(check_click(Some(8), 7, 1), Click::Elsewhere(8));
        assert_eq!(check_click(None, 7, 1), Click::Again);
        assert_eq!(check_click(None, 7, CLICK_TRIES - 1), Click::Again);
        assert_eq!(check_click(None, 7, CLICK_TRIES), Click::Missed);
    }

    #[test]
    fn keys_read_with_their_modifiers() {
        let (key, m) = parse_key("ctrl+a").unwrap();
        assert_eq!(key, egui::Key::A);
        assert!(m.ctrl && m.command && !m.shift);
        assert_eq!(parse_key("Enter").unwrap().0, egui::Key::Enter);
        assert_eq!(parse_key("esc").unwrap().0, egui::Key::Escape);
        assert_eq!(
            parse_key("shift+tab").unwrap(),
            (egui::Key::Tab, egui::Modifiers::SHIFT)
        );
        assert_eq!(parse_key("down").unwrap().0, egui::Key::ArrowDown);
        assert!(parse_key("ctrl+").is_none());
        assert!(parse_key("nosuchkey").is_none());
    }
}
