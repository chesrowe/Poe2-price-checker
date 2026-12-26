//! `poe2-pricer log`: what the game's log says lately, and (with
//! `--follow`) as it happens. Only shown: nothing is sent to the game, and
//! nothing read is written anywhere.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use pricer_bundle::client_log::{self, Tail};
use pricer_core::client_log::{Channel, Event, Line, Session, buy_request, parse_line};
use pricer_core::game_data::GameData;

/// How often `--follow` looks for new lines.
const POLL: Duration = Duration::from_millis(500);

/// How far back the tail read at start goes.
const TAIL_BYTES: u64 = 2 * 1024 * 1024;

pub struct Args {
    /// The log file; `None`: the configured install's, else the newest found.
    pub file: Option<PathBuf>,
    /// `game_dir` from the config (empty: look for the install).
    pub game_dir: String,
    /// The game's tables, for area names; `None`: area ids only.
    pub game: Option<GameData>,
    pub last: usize,
    pub follow: bool,
    pub json: bool,
    /// Show public chat too (global, trade, party, guild, local); whispers
    /// always.
    pub chat: bool,
}

pub fn run(args: Args) -> Result<()> {
    let log = match args.file {
        Some(file) => file,
        None => find_log(&args.game_dir)?,
    };
    let (texts, mut tail) = start(&log).with_context(|| format!("can't read {}", log.display()))?;
    let lines: Vec<Line> = texts.iter().filter_map(|l| parse_line(l)).collect();
    let mut session = Session::default();
    let shown: Vec<&Line> = lines
        .iter()
        .filter(|l| step(&mut session, l, args.chat, args.game.as_ref()))
        .collect();
    if !args.json {
        println!("log: {}", log.display());
    }
    for line in &shown[shown.len().saturating_sub(args.last)..] {
        print_line(line, args.json, args.game.as_ref());
    }
    if !args.json {
        println!("{}", where_now(&session, args.game.as_ref()));
    }
    if !args.follow {
        return Ok(());
    }
    // A log that can't be read for a while (deleted, replaced, locked by
    // another program) is waited for, as `tail -F` would: said once, and
    // read from its start when it's back.
    let mut unreadable = false;
    loop {
        std::thread::sleep(POLL);
        let texts = match tail.poll() {
            Ok(texts) => {
                if std::mem::take(&mut unreadable) {
                    eprintln!("log: reading {} again", log.display());
                }
                texts
            }
            Err(e) => {
                if !std::mem::replace(&mut unreadable, true) {
                    eprintln!("log: can't read {} ({e}); waiting for it", log.display());
                }
                // Gone: whatever comes back in its place is a new log, read
                // from its start (it may already be longer than the old one).
                if e.kind() == std::io::ErrorKind::NotFound {
                    tail = Tail::from(&log, 0);
                }
                continue;
            }
        };
        for text in texts {
            if let Some(line) = parse_line(&text)
                && step(&mut session, &line, args.chat, args.game.as_ref())
            {
                print_line(&line, args.json, args.game.as_ref());
                if !args.json && matches!(line.event, Event::AreaNamed { .. }) {
                    println!("{}", where_now(&session, args.game.as_ref()));
                }
            }
        }
    }
}

/// The log of the install `game_dir` names (empty: the newest found).
/// Trimmed, as the icons and PoB readers trim it.
fn find_log(game_dir: &str) -> Result<PathBuf> {
    let game_dir = game_dir.trim();
    let configured = (!game_dir.is_empty()).then(|| Path::new(game_dir));
    client_log::find(configured).with_context(|| match configured {
        Some(dir) => format!("no logs/Client.txt in {}", dir.display()),
        None => {
            "no Path of Exile 2 log found: set game_dir in the config, or give --file".to_owned()
        }
    })
}

/// The log's last lines, and a [`Tail`] that follows on from them.
fn start(log: &Path) -> std::io::Result<(Vec<String>, Tail)> {
    let (lines, end) = client_log::last_lines_to(log, TAIL_BYTES)?;
    Ok((lines, Tail::from(log, end)))
}

/// Applies `line` to the session; whether to show it. Public chat shows
/// only with `chat`, and an area's name only the first time it comes (the
/// game repeats it while the player is there) and only when `game` didn't
/// name the area already.
fn step(session: &mut Session, line: &Line, chat: bool, game: Option<&GameData>) -> bool {
    // An area the game's tables name was named when it was entered.
    let unnamed = session
        .area
        .as_ref()
        .is_some_and(|a| a.name.is_none() && game.and_then(|g| g.area(&a.id)).is_none());
    session.apply(line);
    match line.event {
        Event::AreaNamed { .. } => unnamed,
        _ => chat || !public_chat(line),
    }
}

fn public_chat(line: &Line) -> bool {
    matches!(
        line.event,
        Event::Chat {
            channel: Channel::Global
                | Channel::Trade
                | Channel::Party
                | Channel::Guild
                | Channel::Local,
            ..
        }
    )
}

fn print_line(line: &Line, json: bool, game: Option<&GameData>) {
    if json {
        if let Ok(text) = serde_json::to_string(line) {
            println!("{text}");
        }
        return;
    }
    let time = line
        .time
        .map(|t| format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second))
        .unwrap_or_default();
    println!("{time}  {}", describe(&line.event, game));
}

/// One event in words; `game` names areas.
pub fn describe(event: &Event, game: Option<&GameData>) -> String {
    match event {
        Event::GameStarted => "game started".into(),
        Event::LoggedIn => "logged in".into(),
        Event::AreaGenerated { id, level, .. } => match game.and_then(|g| g.area(id)) {
            Some(area) => format!("entered {} ({id}, level {level})", area.name),
            None => format!("entered {id} (level {level})"),
        },
        Event::AreaNamed { name } => format!("  ({name})"),
        Event::LevelUp { name, class, level } => format!("{name} ({class}) reached level {level}"),
        Event::Slain { name } => format!("{name} died"),
        Event::Joined { name } => format!("{name} joined the area"),
        Event::Left { name } => format!("{name} left the area"),
        Event::Chat {
            channel: Channel::WhisperFrom,
            name,
            text,
        } => match buy_request(text) {
            Some(r) => {
                let mut s = format!("BUYER {name} wants {}", r.item);
                if let Some(count) = r.count {
                    s = format!("BUYER {name} wants {count} {}", r.item);
                }
                if let Some(p) = &r.price {
                    s += &format!(" for {} {}", p.amount, p.currency);
                }
                s += &format!(" in {}", r.league);
                if let Some(spot) = &r.stash {
                    s += &format!(
                        " (tab \"{}\", left {}, top {})",
                        spot.tab, spot.left, spot.top
                    );
                }
                if !r.note.is_empty() {
                    s += &format!(": {}", r.note);
                }
                s
            }
            None => format!("whisper from {name}: {text}"),
        },
        Event::Chat {
            channel,
            name,
            text,
        } => {
            let channel = match channel {
                Channel::Global => "global",
                Channel::Trade => "trade",
                Channel::Party => "party",
                Channel::Guild => "guild",
                Channel::WhisperFrom => "whisper from",
                Channel::WhisperTo => "whisper to",
                Channel::Local => "local",
            };
            if name.is_empty() {
                format!("[{channel}] {text}")
            } else {
                format!("[{channel}] {name}: {text}")
            }
        }
        Event::TradeAccepted => "trade accepted".into(),
        Event::TradeCancelled => "trade cancelled".into(),
        Event::Afk { on } => format!("AFK {}", if *on { "on" } else { "off" }),
        Event::SkillPoints { count, kind } => format!("+{count} {kind} skill point(s)"),
        Event::Bonus { name, text } => format!("{name} got {text}"),
        Event::BonusLost { name, text } => format!("{name} gave back {text}"),
        Event::PassiveAllocated { name, .. } => format!("allocated {name}"),
        Event::PassiveUnallocated { name, .. } => format!("unallocated {name}"),
        Event::Speech { speaker, text } => format!("{speaker}: \"{text}\""),
        Event::Disconnected { reason } => format!("disconnected: {reason}"),
        Event::Notice { text } => text.clone(),
    }
}

/// Where the player is, in a line.
fn where_now(s: &Session, game: Option<&GameData>) -> String {
    let Some(area) = &s.area else {
        return "now: no area entered yet in the log's tail".into();
    };
    let name = area
        .name
        .as_deref()
        .or_else(|| Some(game?.area(&area.id)?.name.as_str()))
        .unwrap_or("?");
    let mut out = format!(
        "now: {name} ({}, level {}, {:?})",
        area.id,
        area.level,
        area.kind()
    );
    if let Some(act) = s.act {
        out += &format!(", campaign act {act}");
    }
    if let Some(t) = area.entered {
        out += &format!(", since {t}");
    }
    out
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn a_configured_folder_is_trimmed_like_the_other_readers() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("logs")).unwrap();
        std::fs::write(client_log::path(dir.path()), "x\n").unwrap();
        let padded = format!("  {} ", dir.path().display());
        assert_eq!(
            find_log(&padded).unwrap(),
            client_log::path(dir.path()),
            "a stray space around game_dir is ignored"
        );
        let missing = dir.path().join("nothing");
        let error = find_log(&format!("{} ", missing.display())).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("no logs/Client.txt in {}", missing.display())
        );
    }

    fn append(file: &Path, text: &str) {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(file)
            .unwrap();
        f.write_all(text.as_bytes()).unwrap();
    }

    /// `--follow` goes on from where the tail read stopped: a line being
    /// written then (no newline yet), or written just after, isn't lost.
    /// Fifth audit, finding 21.
    #[test]
    fn following_goes_on_from_where_the_tail_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("Client.txt");
        append(&log, "one\ntwo\nthr");
        let (lines, mut tail) = start(&log).unwrap();
        assert_eq!(lines, ["one", "two"]);
        append(&log, "ee\nfour\n");
        assert_eq!(tail.poll().unwrap(), ["three", "four"]);
    }
}
