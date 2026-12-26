//! The game's log, `Client.txt`: its lines read into events (zones entered,
//! level-ups, deaths, whispers, trades, rewards, NPC speech), and a
//! [`Session`] that follows where the player is.
//!
//! GGG's developer docs allow overlays to read "the game's logs" as long as
//! the user knows what is done with them. What is read here is only shown:
//! no event ever sends anything to the game (that would be a macro set off
//! by a file change, which GGG forbids). Chat text and other players' names
//! stay in memory; they are never written to the overlay's own log.
//!
//! A line looks like
//! `2026/12/12 18:35:21 348758250 84b53090 [INFO Client 26404] message`:
//! the date and time (local), two numbers, the level and source, then the
//! message. Messages are English only (the trade site's and the overlay's
//! language).

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

/// When a line was written, as the game wrote it (local time).
#[derive(
    Debug, Clone, Copy, Default, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct LogTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl LogTime {
    /// Seconds since 1970-01-01 00:00 of the same clock, for durations.
    /// Local time, so a daylight-saving change shifts it by an hour.
    pub fn seconds(&self) -> i64 {
        // Howard Hinnant's days_from_civil.
        let (m, d) = (i64::from(self.month), i64::from(self.day));
        let y = i64::from(self.year) - i64::from(m <= 2);
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        let days = era * 146_097 + doe - 719_468;
        days * 86_400
            + i64::from(self.hour) * 3600
            + i64::from(self.minute) * 60
            + i64::from(self.second)
    }
}

impl std::fmt::Display for LogTime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

/// A chat channel, by the mark the game puts before the sender's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Channel {
    /// `#`
    Global,
    /// `$`
    Trade,
    /// `%`
    Party,
    /// `&` (an empty name is a guild notice)
    Guild,
    /// `@From`: a whisper to the player.
    WhisperFrom,
    /// `@To`: a whisper the player sent.
    WhisperTo,
    /// No mark: local chat. The log writes NPC speech the same way, so only
    /// a one-word name with `_`, a digit or a non-ASCII letter (which NPC
    /// names never have) is taken for a player; any other comes as
    /// [`Event::Speech`].
    Local,
}

/// One line of the log that means something to the overlay.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Event {
    /// `***** LOG FILE OPENING *****`: the game started.
    GameStarted,
    /// `Connected to dal.login.pathofexile2.com in 47ms.`: logged in (the
    /// character select, or a character chosen). The log never names the
    /// player's character.
    LoggedIn,
    /// A new area instance: its id (`G1_4`, `MapSpiderWoods`,
    /// `HideoutShoreline`), level, and seed. Written when the player enters
    /// it. The seed tells a new map from the same one gone back into
    /// through a portal.
    AreaGenerated {
        id: String,
        level: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        seed: Option<u64>,
    },
    /// The name of the area just entered (`Clearfell Encampment`), from the
    /// scene or loading-screen line that follows [`Event::AreaGenerated`].
    AreaNamed { name: String },
    /// `<name> (<class>) is now level <n>`: the player or a party member.
    LevelUp {
        name: String,
        class: String,
        level: u32,
    },
    /// `<name> has been slain.`: the player or a party member.
    Slain { name: String },
    /// `<name> has joined the area.`
    Joined { name: String },
    /// `<name> has left the area.`
    Left { name: String },
    /// A chat message.
    Chat {
        channel: Channel,
        name: String,
        text: String,
    },
    /// `Trade accepted.`
    TradeAccepted,
    /// `Trade cancelled.`
    TradeCancelled,
    /// `AFK mode is now ON/OFF.`
    Afk { on: bool },
    /// `You have received 2 Passive Skill Points.`: `kind` is what comes
    /// before "Skill Point" (`Passive`, `Weapon Set Passive`, `Abyss Atlas`).
    SkillPoints { count: u32, kind: String },
    /// `<name> has received +30 to Spirit.`: a permanent reward (spirit,
    /// resistances, life), with the game's `[Key|Shown]` markup resolved.
    Bonus { name: String, text: String },
    /// `<name> has lost 30% increased [Charm] Effect Duration.`: a chosen
    /// reward given back (to choose another), markup resolved.
    BonusLost { name: String, text: String },
    /// `Successfully allocated passive skill id: <id>, name: <name>`.
    PassiveAllocated { id: String, name: String },
    /// `Successfully unallocated passive skill id: <id>, name: <name>`.
    PassiveUnallocated { id: String, name: String },
    /// An NPC or boss speaking (`Doryani: …`), which marks quest steps.
    /// A player saying something in local chat looks the same when their
    /// name could be an NPC's (see [`Channel::Local`]): match speakers by
    /// name.
    Speech { speaker: String, text: String },
    /// `Abnormal disconnect: <reason>`
    Disconnected { reason: String },
    /// Any other message the game shows the player (`Collected a Silver
    /// Key`, `Item on cursor destroyed.`).
    Notice { text: String },
}

/// A log line: when, and what.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    pub time: Option<LogTime>,
    pub event: Event,
}

static PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(\d{4})/(\d{2})/(\d{2}) (\d{2}):(\d{2}):(\d{2})(?: \d+ [0-9a-f]+ \[(\w+) [^\]]*\])? ?(.*)$",
    )
    .unwrap()
});
static AREA: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^Generating level (\d+) area "([^"]+)"(?: with seed (\d+))?"#).unwrap()
});
static SCENE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[SCENE\] Set Source \[(.+)\]$").unwrap());
static LOADING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[LOADING SCREEN\] \((.+)\) Duration").unwrap());
static LEVEL_UP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.+) \((.+)\) is now level (\d+)$").unwrap());
static POINTS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^You have received (\d+|an?) (.+?) Skill Points?\.$").unwrap());
static BONUS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.+?) has received (.+?)\.?$").unwrap());
static LOST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.+?) has lost (.+?)\.?$").unwrap());
static PASSIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^Successfully (allocated|unallocated) passive skill id: (.+?), name: (.*)$")
        .unwrap()
});
static MARKUP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[(?:[^\]|]*\|)?([^\]|]*)\]").unwrap());
static SPEECH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\p{L}[^:\[\]<>{}=]{0,59}): (.+)$").unwrap());
/// `<colour:name>{text}` around some notices.
static COLOUR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<[a-z]+:[a-z]+>\{([^}]*)\}").unwrap());

/// Engine lines shaped like speech (`Tile hash: 123`).
const NOT_SPEAKERS: &[&str] = &[
    "Tile hash",
    "Doodad hash",
    "Enumerated",
    "Abnormal disconnect",
];

/// Whether a line of `Client.txt` is the end of a loading screen:
///
/// ```text
/// 2026/12/12 18:36:04 348804000 2caa1679 [INFO Client 26404] [LOADING SCREEN] (Clearfell Encampment) Duration = 4.1637 seconds
/// ```
///
/// The game writes it once the area is shown. [`parse_line`] reads the same
/// line as the area's name ([`Event::AreaNamed`], as it does the scene
/// line before it), so this tells the two apart for the loot filter's
/// reload. Only the client's own line counts: a chat message quoting the
/// text has its sender where `[LOADING SCREEN]` would be.
pub fn loading_screen_ended(line: &str) -> bool {
    let line = line.trim_end_matches(['\r', '\n']);
    let Some(caps) = PREFIX.captures(line) else {
        return false;
    };
    caps.get(7).is_some_and(|l| l.as_str() == "INFO") && LOADING.is_match(&caps[8])
}

/// The event in one line of `Client.txt`; `None` for the engine's own
/// lines (graphics, network, shaders) and anything not understood.
pub fn parse_line(line: &str) -> Option<Line> {
    let line = line.trim_end_matches(['\r', '\n']);
    let caps = PREFIX.captures(line)?;
    let num = |i: usize| caps[i].parse::<u8>().unwrap_or(0);
    let time = Some(LogTime {
        year: caps[1].parse().unwrap_or(0),
        month: num(2),
        day: num(3),
        hour: num(4),
        minute: num(5),
        second: num(6),
    });
    let level = caps.get(7).map(|m| m.as_str());
    let message = caps.get(8).map_or("", |m| m.as_str()).trim_end();
    let event = match level {
        None => (message == "***** LOG FILE OPENING *****").then_some(Event::GameStarted)?,
        Some(level) => event(level, message)?,
    };
    Some(Line { time, event })
}

fn event(level: &str, message: &str) -> Option<Event> {
    if let Some(c) = AREA.captures(message) {
        return Some(Event::AreaGenerated {
            id: c[2].to_owned(),
            level: c[1].parse().ok()?,
            seed: c.get(3).and_then(|m| m.as_str().parse().ok()),
        });
    }
    if let Some(host) = message.strip_prefix("Connected to ")
        && host.contains(".login.")
    {
        return Some(Event::LoggedIn);
    }
    if level != "INFO" {
        return None;
    }
    if let Some(c) = SCENE
        .captures(message)
        .or_else(|| LOADING.captures(message))
    {
        let name = &c[1];
        // `(null)` and `(unknown)` come and go while an area loads.
        return (!name.starts_with('(')).then(|| Event::AreaNamed {
            name: name.to_owned(),
        });
    }
    if let Some(text) = message.strip_prefix(": ") {
        return Some(notice(text));
    }
    if let Some(chat) = chat(message) {
        return Some(chat);
    }
    if let Some(c) = PASSIVE.captures(message) {
        let (id, name) = (c[2].to_owned(), c[3].to_owned());
        return Some(if &c[1] == "allocated" {
            Event::PassiveAllocated { id, name }
        } else {
            Event::PassiveUnallocated { id, name }
        });
    }
    if let Some(reason) = message.strip_prefix("Abnormal disconnect: ") {
        return Some(Event::Disconnected {
            reason: reason.to_owned(),
        });
    }
    let c = SPEECH.captures(message)?;
    let speaker = c[1].trim();
    if NOT_SPEAKERS.iter().any(|n| speaker.starts_with(n)) {
        return None;
    }
    let player = !speaker.contains(' ')
        && speaker
            .chars()
            .any(|ch| ch == '_' || ch.is_ascii_digit() || !ch.is_ascii());
    if player {
        return Some(Event::Chat {
            channel: Channel::Local,
            name: speaker.to_owned(),
            text: c[2].to_owned(),
        });
    }
    Some(Event::Speech {
        speaker: speaker.to_owned(),
        text: c[2].to_owned(),
    })
}

/// A message to the player, after the game's `: `.
fn notice(text: &str) -> Event {
    let owned = |s: &str| s.to_owned();
    match text {
        "Trade accepted." => return Event::TradeAccepted,
        "Trade cancelled." => return Event::TradeCancelled,
        "AFK mode is now OFF." => return Event::Afk { on: false },
        _ if text.starts_with("AFK mode is now ON.") => return Event::Afk { on: true },
        _ => {}
    }
    if let Some(c) = LEVEL_UP.captures(text)
        && let Ok(level) = c[3].parse()
    {
        return Event::LevelUp {
            name: owned(&c[1]),
            class: owned(&c[2]),
            level,
        };
    }
    if let Some(name) = text.strip_suffix(" has been slain.") {
        return Event::Slain { name: owned(name) };
    }
    if let Some(name) = text.strip_suffix(" has joined the area.") {
        return Event::Joined { name: owned(name) };
    }
    if let Some(name) = text.strip_suffix(" has left the area.") {
        return Event::Left { name: owned(name) };
    }
    if let Some(c) = POINTS.captures(text) {
        return Event::SkillPoints {
            count: c[1].parse().unwrap_or(1),
            kind: owned(&c[2]),
        };
    }
    if let Some(c) = BONUS.captures(text) {
        return Event::Bonus {
            name: owned(&c[1]),
            text: MARKUP.replace_all(&c[2], "$1").into_owned(),
        };
    }
    if let Some(c) = LOST.captures(text) {
        return Event::BonusLost {
            name: owned(&c[1]),
            text: MARKUP.replace_all(&c[2], "$1").into_owned(),
        };
    }
    Event::Notice {
        text: COLOUR.replace_all(text, "$1").into_owned(),
    }
}

/// `#name: text`, `@From name: text` and the like.
fn chat(message: &str) -> Option<Event> {
    let (channel, rest) = if let Some(rest) = message.strip_prefix("@From ") {
        (Channel::WhisperFrom, rest)
    } else if let Some(rest) = message.strip_prefix("@To ") {
        (Channel::WhisperTo, rest)
    } else {
        let mut chars = message.chars();
        let channel = match chars.next()? {
            '#' => Channel::Global,
            '$' => Channel::Trade,
            '%' => Channel::Party,
            '&' => Channel::Guild,
            _ => return None,
        };
        (channel, chars.as_str())
    };
    let (name, text) = rest.split_once(": ")?;
    // `<GUILD> Name`: the guild's tag isn't part of the name (a whisper
    // back goes to the name alone).
    let name = match name.strip_prefix('<').and_then(|r| r.split_once("> ")) {
        Some((_, bare)) if !bare.is_empty() => bare,
        _ => name,
    };
    Some(Event::Chat {
        channel,
        name: name.to_owned(),
        text: text.to_owned(),
    })
}

/// A price in a trade whisper: `3 divine`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WhisperPrice {
    pub amount: f64,
    pub currency: String,
}

/// Where a listed item sits in the seller's premium stash tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StashSpot {
    pub tab: String,
    pub left: u32,
    pub top: u32,
}

/// What a buyer's whisper from the trade site asks for.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BuyRequest {
    /// The item's name (for a bulk offer, the currency wanted).
    pub item: String,
    /// How many, for a bulk offer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<f64>,
    /// The price listed, or the buyer's offer in a bulk trade.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Option<WhisperPrice>,
    pub league: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stash: Option<StashSpot>,
    /// Anything the buyer added after the site's text.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

// The stash part (tab, left, top, then the buyer's note) closes both.
static BUY_LISTED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^Hi, I would like to buy your (.+?) listed for ([\d.,]+) (.+?) in (.+?)(?: \(stash tab "(.*?)"; position: left (\d+), top (\d+)\)(?: (.*))?)?\.?$"#,
    )
    .unwrap()
});
// Unpriced, the item is cut at its last " in " (an item may be named
// "… in …"; a league isn't): before the stash part when there is one, so
// a tab name or a note with " in " doesn't count.
static BUY_UNPRICED_STASH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^Hi, I would like to buy your (.+) in ([^()"]+?) \(stash tab "(.*?)"; position: left (\d+), top (\d+)\)(?: (.*))?$"#,
    )
    .unwrap()
});
static BUY_UNPRICED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^Hi, I would like to buy your (.+) in ([^()"]+?)\.?$"#).unwrap()
});
static BULK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^Hi, I'd like to buy your ([\d.,]+) (.+?) for my ([\d.,]+) (.+?) in (.+?)\.(?: (.*))?$",
    )
    .unwrap()
});

/// The trade site's whisper text read back (`Hi, I would like to buy your
/// … listed for 3 divine in <league> (stash tab "…"; position: left 1, top
/// 3)`, or a bulk exchange's `Hi, I'd like to buy your 10 … for my 1 … in
/// <league>.`); `None` for any other text.
pub fn buy_request(text: &str) -> Option<BuyRequest> {
    let number = |s: &str| s.replace(',', "").parse::<f64>().ok();
    if let Some(c) = BULK.captures(text) {
        return Some(BuyRequest {
            item: c[2].to_owned(),
            count: number(&c[1]),
            price: number(&c[3]).map(|amount| WhisperPrice {
                amount,
                currency: c[4].to_owned(),
            }),
            league: c[5].to_owned(),
            stash: None,
            note: c.get(6).map_or("", |m| m.as_str()).trim().to_owned(),
        });
    }
    // Priced first, so an item named "… in …" isn't cut at its " in ".
    let (c, price, league) = if let Some(c) = BUY_LISTED.captures(text) {
        let price = number(&c[2]).map(|amount| WhisperPrice {
            amount,
            currency: c[3].to_owned(),
        });
        (c, price, 4)
    } else {
        let c = BUY_UNPRICED_STASH
            .captures(text)
            .or_else(|| BUY_UNPRICED.captures(text))?;
        (c, None, 2)
    };
    let group = |i: usize| c.get(league + i).map(|m| m.as_str());
    let stash = match (group(1), group(2), group(3)) {
        (Some(tab), Some(left), Some(top)) => Some(StashSpot {
            tab: tab.to_owned(),
            left: left.parse().ok()?,
            top: top.parse().ok()?,
        }),
        _ => None,
    };
    Some(BuyRequest {
        item: c[1].to_owned(),
        count: None,
        price,
        league: c[league].to_owned(),
        stash,
        note: group(4).unwrap_or("").trim().to_owned(),
    })
}

/// What kind of place an area is, from its id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum AreaKind {
    /// A campaign town (`G1_town`).
    Town,
    /// A hideout (`HideoutShoreline`).
    Hideout,
    /// An endgame map (`MapSpiderWoods`).
    Map,
    /// A campaign zone (`G2_4_1`).
    Campaign,
    /// Anything else (trials, league areas, the atlas's other places).
    Other,
}

/// The area the player is in.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Area {
    pub id: String,
    pub level: u32,
    /// Its name, once the game has written it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// When the player entered it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entered: Option<LogTime>,
}

impl Area {
    pub fn kind(&self) -> AreaKind {
        let id = self.id.as_str();
        if id.starts_with("Hideout") {
            AreaKind::Hideout
        } else if id.starts_with("Map") {
            AreaKind::Map
        } else if act(id).is_some() {
            if id.ends_with("_town") {
                AreaKind::Town
            } else {
                AreaKind::Campaign
            }
        } else {
            AreaKind::Other
        }
    }

    /// The campaign act the area belongs to (`G3_7` is act 3).
    pub fn act(&self) -> Option<u32> {
        act(&self.id)
    }
}

/// `G<act>_…` is a campaign area of that act.
fn act(id: &str) -> Option<u32> {
    let rest = id.strip_prefix('G')?;
    let (act, _) = rest.split_once('_')?;
    act.parse().ok().filter(|&a| a > 0)
}

/// What the log says about where the player is, kept up to date one event
/// at a time.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Session {
    /// The area the player is in; `None` until one is entered.
    pub area: Option<Area>,
    /// The latest campaign act entered: it stays when the player goes to a
    /// hideout or a map.
    pub act: Option<u32>,
    /// The last player who whispered (the game's `@last`).
    pub last_whisper_from: Option<String>,
    /// When the game was last started.
    pub game_started: Option<LogTime>,
}

impl Session {
    pub fn apply(&mut self, line: &Line) {
        match &line.event {
            Event::GameStarted => {
                *self = Session {
                    act: self.act,
                    game_started: line.time,
                    ..Session::default()
                };
            }
            Event::AreaGenerated { id, level, .. } => {
                let area = Area {
                    id: id.clone(),
                    level: *level,
                    name: None,
                    entered: line.time,
                };
                if let Some(act) = area.act() {
                    self.act = Some(act);
                }
                self.area = Some(area);
            }
            Event::AreaNamed { name } => {
                if let Some(area) = self.area.as_mut().filter(|a| a.name.is_none()) {
                    area.name = Some(name.clone());
                }
            }
            Event::Chat {
                channel: Channel::WhisperFrom,
                name,
                ..
            } => self.last_whisper_from = Some(name.clone()),
            _ => {}
        }
    }

    /// The session after these lines (the log's tail, read at start).
    pub fn from_lines<'a>(lines: impl IntoIterator<Item = &'a Line>) -> Session {
        let mut s = Session::default();
        for line in lines {
            s.apply(line);
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Hand-written lines in the game's format; the names are made up.
    const SAMPLE: &str = "\
2026/12/12 18:35:18 ***** LOG FILE OPENING *****
2026/12/12 18:35:18 348758468 a1e2d6b1 [INFO Client 26404] [HTTP2] Using backend: cURL
2026/12/12 18:36:02 348802111 cffb0719 [DEBUG Client 26404] Generating level 15 area \"G1_town\" with seed 1
2026/12/12 18:36:03 348803020 403248f9 [INFO Client 26404] [SCENE] Set Source [(null)]
2026/12/12 18:36:03 348803020 403248f9 [INFO Client 26404] [SCENE] Set Source [Clearfell Encampment]
2026/12/12 18:36:04 348804000 2caa1679 [INFO Client 26404] [LOADING SCREEN] (Clearfell Encampment) Duration = 4.1637 seconds
2026/12/12 18:36:05 348805000 2caa1679 [INFO Client 26404] Tile hash: 2915624134
2026/12/12 18:36:09 348809000 2caa1679 [INFO Client 26404] Renly: You're back! Good.
2026/12/12 18:37:00 348860000 cffb0719 [DEBUG Client 26404] Generating level 3 area \"G1_2\" with seed 77
2026/12/12 18:37:01 348861000 403248f9 [INFO Client 26404] [SCENE] Set Source [Clearfell]
2026/12/12 18:38:10 348930000 5c2f1d10 [INFO Client 26404] : ExampleHero (Mercenary) is now level 4
2026/12/12 18:38:30 348950000 5c2f1d10 [INFO Client 26404] : ExampleHero has received +30 to [Spirit|Spirit].
2026/12/12 18:38:31 348951000 5c2f1d10 [INFO Client 26404] : ExampleHero has received +10% to [Resistances|Fire Resistance].
2026/12/12 18:38:40 348960000 5c2f1d10 [INFO Client 26404] : You have received 2 Passive Skill Points.
2026/12/12 18:38:41 348961000 5c2f1d10 [INFO Client 26404] : You have received a Genesis Tree Ring Skill Point.
2026/12/12 18:39:00 348980000 5c2f1d10 [INFO Client 26404] @From SomeBuyer: Hi, I would like to buy your Phoenix Nail Prismatic Ring listed for 3 divine in Rise of the Abyssal (stash tab \"~price 3 divine\"; position: left 1, top 3)
2026/12/12 18:39:10 348990000 5c2f1d10 [INFO Client 26404] @To SomeBuyer: sure, inviting
2026/12/12 18:39:20 349000000 5c2f1d10 [INFO Client 26404] $Seller_One: WTS 4th trial carry
2026/12/12 18:39:21 349001000 5c2f1d10 [INFO Client 26404] &: GUILD UPDATE: hello
2026/12/12 18:40:00 349040000 5c2f1d10 [INFO Client 26404] : SomeBuyer has joined the area.
2026/12/12 18:40:30 349070000 5c2f1d10 [INFO Client 26404] : Trade accepted.
2026/12/12 18:41:00 349100000 5c2f1d10 [INFO Client 26404] : ExampleHero has been slain.
2026/12/12 18:41:05 349105000 5c2f1d10 [INFO Client 26404] : Collected a Silver Key
2026/12/12 18:41:05 349105000 5c2f1d10 [INFO Client 26404] : <colour:ancestralblue>{Omen of Light in your inventory has been consumed}
2026/12/12 18:41:05 349105000 5c2f1d10 [INFO Client 26404] Some_Player2: herro
2026/12/12 18:41:05 349105000 5c2f1d10 [INFO Client 26404] Geonor, the Putrid Wolf: The pack feeds!
2026/12/12 18:41:06 349106000 5c2f1d10 [INFO Client 26404] : AFK mode is now ON. Autoreply \"This player is AFK.\"
2026/12/12 18:41:07 349107000 5c2f1d10 [INFO Client 26404] Successfully allocated passive skill id: attack_speed25, name: Attack Damage
2026/12/12 18:41:08 349108000 5c2f1d10 [INFO Client 26404] Abnormal disconnect: Disconnected from server.
2026/12/12 18:42:00 349160000 cffb0719 [DEBUG Client 26404] Generating level 80 area \"MapSpiderWoods\" with seed 1949854833
2026/12/12 18:42:01 349161000 cffb0719 [WARN Client 26404] \"AtlasAbyssNotable1\" is missing from the 'MavenJewelRadiusKeystones' table.
";

    fn events() -> Vec<Event> {
        SAMPLE
            .lines()
            .filter_map(parse_line)
            .map(|l| l.event)
            .collect()
    }

    #[test]
    fn lines_read_into_events() {
        let s = |v: &str| v.to_owned();
        assert_eq!(
            events(),
            vec![
                Event::GameStarted,
                Event::AreaGenerated {
                    id: s("G1_town"),
                    level: 15,
                    seed: Some(1),
                },
                Event::AreaNamed {
                    name: s("Clearfell Encampment")
                },
                Event::AreaNamed {
                    name: s("Clearfell Encampment")
                },
                Event::Speech {
                    speaker: s("Renly"),
                    text: s("You're back! Good.")
                },
                Event::AreaGenerated {
                    id: s("G1_2"),
                    level: 3,
                    seed: Some(77),
                },
                Event::AreaNamed {
                    name: s("Clearfell")
                },
                Event::LevelUp {
                    name: s("ExampleHero"),
                    class: s("Mercenary"),
                    level: 4
                },
                Event::Bonus {
                    name: s("ExampleHero"),
                    text: s("+30 to Spirit")
                },
                Event::Bonus {
                    name: s("ExampleHero"),
                    text: s("+10% to Fire Resistance")
                },
                Event::SkillPoints {
                    count: 2,
                    kind: s("Passive")
                },
                Event::SkillPoints {
                    count: 1,
                    kind: s("Genesis Tree Ring")
                },
                Event::Chat {
                    channel: Channel::WhisperFrom,
                    name: s("SomeBuyer"),
                    text: s(
                        "Hi, I would like to buy your Phoenix Nail Prismatic Ring listed for 3 divine in Rise of the Abyssal (stash tab \"~price 3 divine\"; position: left 1, top 3)"
                    )
                },
                Event::Chat {
                    channel: Channel::WhisperTo,
                    name: s("SomeBuyer"),
                    text: s("sure, inviting")
                },
                Event::Chat {
                    channel: Channel::Trade,
                    name: s("Seller_One"),
                    text: s("WTS 4th trial carry")
                },
                Event::Chat {
                    channel: Channel::Guild,
                    name: s(""),
                    text: s("GUILD UPDATE: hello")
                },
                Event::Joined {
                    name: s("SomeBuyer")
                },
                Event::TradeAccepted,
                Event::Slain {
                    name: s("ExampleHero")
                },
                Event::Notice {
                    text: s("Collected a Silver Key")
                },
                Event::Notice {
                    text: s("Omen of Light in your inventory has been consumed")
                },
                Event::Chat {
                    channel: Channel::Local,
                    name: s("Some_Player2"),
                    text: s("herro")
                },
                Event::Speech {
                    speaker: s("Geonor, the Putrid Wolf"),
                    text: s("The pack feeds!")
                },
                Event::Afk { on: true },
                Event::PassiveAllocated {
                    id: s("attack_speed25"),
                    name: s("Attack Damage")
                },
                Event::Disconnected {
                    reason: s("Disconnected from server.")
                },
                Event::AreaGenerated {
                    id: s("MapSpiderWoods"),
                    level: 80,
                    seed: Some(1_949_854_833),
                },
            ]
        );
    }

    #[test]
    fn the_session_follows_the_player() {
        let lines: Vec<Line> = SAMPLE.lines().filter_map(parse_line).collect();
        let s = Session::from_lines(&lines);
        let area = s.area.as_ref().unwrap();
        assert_eq!(area.id, "MapSpiderWoods");
        assert_eq!(area.level, 80);
        assert_eq!(area.kind(), AreaKind::Map);
        assert_eq!(area.name, None);
        assert_eq!(s.act, Some(1), "the act stays while in a map");
        assert_eq!(s.last_whisper_from.as_deref(), Some("SomeBuyer"));
        assert_eq!(s.game_started.unwrap().to_string(), "2026-12-12 18:35:18");

        // The first name after entering is kept (the loading screen repeats it).
        let town = Session::from_lines(&lines[..5]);
        let area = town.area.unwrap();
        assert_eq!(area.name.as_deref(), Some("Clearfell Encampment"));
        assert_eq!(area.kind(), AreaKind::Town);
        assert_eq!(area.act(), Some(1));

        // A restart forgets the area but not the act.
        let restart = parse_line("2026/12/13 09:00:00 ***** LOG FILE OPENING *****").unwrap();
        let mut again = s.clone();
        again.apply(&restart);
        assert_eq!(again.area, None);
        assert_eq!(again.act, Some(1));
    }

    #[test]
    fn area_ids_say_what_kind_of_place() {
        let area = |id: &str| Area {
            id: id.to_owned(),
            level: 1,
            name: None,
            entered: None,
        };
        assert_eq!(area("G3_10_Airlock").act(), Some(3));
        assert_eq!(area("G4_11_1a").kind(), AreaKind::Campaign);
        assert_eq!(area("G2_town").kind(), AreaKind::Town);
        assert_eq!(area("HideoutShoreline").kind(), AreaKind::Hideout);
        assert_eq!(
            area("ExpeditionSubArea_Kalguur_Act1").kind(),
            AreaKind::Other
        );
        assert_eq!(area("ExpeditionSubArea_Kalguur_Act1").act(), None);
        assert_eq!(area("Gx_1").act(), None);
    }

    #[test]
    fn trade_whispers_read_back() {
        let r = buy_request("Hi, I would like to buy your Torment Clasp Gold Amulet listed for 1 divine in Rise of the Abyssal (stash tab \"B/O\"; position: left 24, top 24)").unwrap();
        assert_eq!(r.item, "Torment Clasp Gold Amulet");
        assert_eq!(
            r.price,
            Some(WhisperPrice {
                amount: 1.0,
                currency: "divine".into()
            })
        );
        assert_eq!(r.league, "Rise of the Abyssal");
        assert_eq!(
            r.stash,
            Some(StashSpot {
                tab: "B/O".into(),
                left: 24,
                top: 24
            })
        );
        assert_eq!(r.note, "");

        let r = buy_request("Hi, I would like to buy your Ruby Ring listed for 2.5 exalted in Standard (stash tab \"sale\"; position: left 3, top 7) still there?").unwrap();
        assert_eq!(r.price.unwrap().amount, 2.5);
        assert_eq!(r.league, "Standard");
        assert_eq!(r.note, "still there?");

        let r = buy_request("Hi, I would like to buy your Ruby Ring in Standard (stash tab \"x\"; position: left 3, top 7)").unwrap();
        assert_eq!((r.item.as_str(), r.price), ("Ruby Ring", None));

        // Unpriced, an item named "… in …", a tab and a note with " in ".
        let r = buy_request("Hi, I would like to buy your Blood in the Eyes Hunter Hood in Standard (stash tab \"dump in here\"; position: left 3, top 7) I'm in town").unwrap();
        assert_eq!(r.item, "Blood in the Eyes Hunter Hood");
        assert_eq!(r.league, "Standard");
        assert_eq!(r.stash.unwrap().tab, "dump in here");
        assert_eq!(r.note, "I'm in town");
        let r = buy_request(
            "Hi, I would like to buy your Blood in the Eyes Hunter Hood in Rise of the Abyssal",
        )
        .unwrap();
        assert_eq!(
            (r.item.as_str(), r.league.as_str()),
            ("Blood in the Eyes Hunter Hood", "Rise of the Abyssal")
        );

        let r = buy_request("Hi, I would like to buy your Blood in the Eyes Hunter Hood listed for 5 chaos in Standard (stash tab \"x\"; position: left 3, top 7)").unwrap();
        assert_eq!(r.item, "Blood in the Eyes Hunter Hood");
        assert_eq!(r.league, "Standard");

        let r = buy_request(
            "Hi, I'd like to buy your 150 Exalted Orb for my 1 Divine Orb in Rise of the Abyssal.",
        )
        .unwrap();
        assert_eq!(r.item, "Exalted Orb");
        assert_eq!(r.count, Some(150.0));
        let p = r.price.unwrap();
        assert_eq!((p.amount, p.currency.as_str()), (1.0, "Divine Orb"));
        assert_eq!(r.league, "Rise of the Abyssal");

        assert_eq!(buy_request("wait here"), None);
        assert_eq!(
            buy_request("Hi there, I would like to buy you pariah's embrace"),
            None
        );
    }

    #[test]
    fn a_guild_tag_isnt_part_of_the_name() {
        let chat = |m: &str| match chat(m) {
            Some(Event::Chat { name, text, .. }) => (name, text),
            e => panic!("{e:?}"),
        };
        assert_eq!(
            chat("@From <GUILD> SomeBuyer: hi"),
            ("SomeBuyer".into(), "hi".into())
        );
        assert_eq!(chat("&<ABC> Mate: gg"), ("Mate".into(), "gg".into()));
        assert_eq!(chat("#Plain: hello"), ("Plain".into(), "hello".into()));
    }

    #[test]
    fn engine_lines_and_odd_text_give_nothing() {
        for line in [
            "",
            "garbage",
            "2026/12/12 18:36:05 348805000 2caa1679 [INFO Client 26404] Tile hash: 2915624134",
            "2026/12/12 18:36:05 348805000 2caa1679 [INFO Client 26404] Connecting to instance server at 1.2.3.4:21360",
            "2026/12/12 18:36:05 348805000 2caa1679 [INFO Client 26404] Enumerated adapter: Some GPU",
            "2026/12/12 18:36:05 348805000 2caa1679 [INFO Client 26404] [SCENE] Set Source [(unknown)]",
            "2026/12/12 18:36:05 348805000 2caa1679 [DEBUG Client 26404] Renly: not from INFO",
            "2026/12/12 18:36:05 348805000 2caa1679 [INFO Client 26404] [WINDOW] Gained focus",
        ] {
            assert_eq!(parse_line(line), None, "{line:?}");
        }
        // A CRLF ending is fine.
        let crlf =
            "2026/12/12 18:40:30 349070000 5c2f1d10 [INFO Client 26404] : Trade accepted.\r\n";
        assert_eq!(parse_line(crlf).unwrap().event, Event::TradeAccepted);
    }

    #[test]
    fn a_login_is_read() {
        let line = "2026/12/15 12:12:46 1 a [INFO Client 1] Connected to dal.login.pathofexile2.com in 47ms.";
        assert_eq!(parse_line(line).unwrap().event, Event::LoggedIn);
        let instance = "2026/12/15 12:12:47 1 a [INFO Client 1] Connected to 1.2.3.4 in 47ms.";
        assert!(parse_line(instance).is_none_or(|l| l.event != Event::LoggedIn));
    }

    #[test]
    fn a_bonus_given_back_is_read() {
        let line = "2026/12/12 18:38:32 348952000 5c2f1d10 [INFO Client 26404] : \
                    ExampleHero has lost 15% increased [Charm|Charm] Effect Duration.";
        assert_eq!(
            parse_line(line).unwrap().event,
            Event::BonusLost {
                name: "ExampleHero".to_owned(),
                text: "15% increased Charm Effect Duration".to_owned(),
            }
        );
    }

    #[test]
    fn log_times_count_seconds() {
        let t = |s: &str| {
            parse_line(&format!("{s} ***** LOG FILE OPENING *****"))
                .unwrap()
                .time
                .unwrap()
        };
        let a = t("2026/12/31 23:59:30");
        let b = t("2027/01/01 00:00:15");
        assert_eq!(b.seconds() - a.seconds(), 45);
        assert_eq!(t("1970/01/01 00:00:01").seconds(), 1);
        assert_eq!(
            t("2024/03/01 00:00:00").seconds() - t("2024/02/28 00:00:00").seconds(),
            2 * 86_400
        );
    }
}
