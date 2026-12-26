//! The campaign tracker's data and log reading, shared by the overlay's
//! Campaign window and `poe2-pricer campaign`: what the game has to get
//! (read from its tables once and kept in the cache as
//! `game/campaign.json`, read again after a patch), and what the log says
//! each character has (kept as `campaign.json` in the cache, with the
//! place in the log reading stopped, so no line counts twice).

use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use pricer_bundle::{GameFiles, campaign_tables};
use pricer_core::account::CharacterSummary;
use pricer_core::campaign::{CampaignData, Change, Tracker};
use pricer_core::client_log::{Line, parse_line};
use serde::{Deserialize, Serialize};

use crate::icons;

const FILE: &str = "campaign.json";

/// Bumped when the way a table is read changes.
const LAYOUT: &str = "3";

/// Points the tracker at another log than the game's (a harness run's).
pub const LOG_VAR: &str = "POE2_PRICER_CLIENT_LOG";

#[derive(Serialize, Deserialize)]
struct Cached {
    source: String,
    data: CampaignData,
}

/// The game's tables, kept in the cache.
pub fn data_file(cache_dir: &Path) -> PathBuf {
    cache_dir.join("game").join(FILE)
}

/// What the log said, kept between runs.
pub fn state_file(cache_dir: &Path) -> PathBuf {
    cache_dir.join(FILE)
}

/// The account's characters as GGG's sign-in last listed them (the PoB
/// import writes it): who the player is, for the tracker.
pub fn account_file(cache_dir: &Path) -> PathBuf {
    cache_dir.join("account_characters.json")
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn save_account(cache_dir: &Path, list: &[CharacterSummary]) -> Result<()> {
    std::fs::create_dir_all(cache_dir)
        .with_context(|| format!("creating {}", cache_dir.display()))?;
    icons::write_atomically(&account_file(cache_dir), &serde_json::to_vec_pretty(list)?)
}

/// The account's characters, when a sign-in has listed them.
pub fn load_account(cache_dir: &Path) -> Option<Vec<CharacterSummary>> {
    std::fs::read(account_file(cache_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
}

/// Tells the tracker the account's own characters (an empty list tells
/// nothing).
pub fn apply_account(tracker: &mut Tracker, list: &[CharacterSummary]) {
    if list.is_empty() {
        return;
    }
    let last = list.iter().find(|c| c.current).map(|c| c.name.as_str());
    tracker.set_mine(list.iter().map(|c| c.name.clone()).collect(), last);
}

/// Each character's passives as GGG's character answer last gave them
/// (`passives.hashes`; the PoB import and the campaign tracker fetch it):
/// which bonuses it has used, now that the game's log doesn't say.
pub fn passives_file(cache_dir: &Path) -> PathBuf {
    cache_dir.join("account_passives.json")
}

pub type Passives = std::collections::BTreeMap<String, Vec<u32>>;

pub fn load_passives(cache_dir: &Path) -> Passives {
    std::fs::read(passives_file(cache_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// The passives in a whole character answer (None: it has none).
pub fn passives_of(character: &serde_json::Value) -> Option<(String, Vec<u32>)> {
    let name = character.get("name")?.as_str()?.to_owned();
    let hashes = character.pointer("/passives/hashes")?.as_array()?;
    let hashes = hashes
        .iter()
        .filter_map(|h| h.as_u64().and_then(|h| u32::try_from(h).ok()))
        .collect();
    Some((name, hashes))
}

/// Keeps what the app uses of a whole character answer just fetched: its
/// passives (the campaign's bonuses) and its experience (the Road to 100).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn save_character(cache_dir: &Path, character: &serde_json::Value) -> Result<()> {
    // Each apart: one that can't be kept is no reason to lose the other.
    let experience = crate::road::keep_told(cache_dir, character);
    save_passives(cache_dir, character)?;
    experience
}

/// Keeps one character's passives (from its whole character answer); an
/// answer without them changes nothing.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn save_passives(cache_dir: &Path, character: &serde_json::Value) -> Result<()> {
    let Some((name, hashes)) = passives_of(character) else {
        return Ok(());
    };
    let mut all = load_passives(cache_dir);
    if all.get(&name) == Some(&hashes) {
        return Ok(());
    }
    all.insert(name, hashes);
    std::fs::create_dir_all(cache_dir)
        .with_context(|| format!("creating {}", cache_dir.display()))?;
    icons::write_atomically(&passives_file(cache_dir), &serde_json::to_vec_pretty(&all)?)
}

/// Gives the tracker every character's passives kept; whether that
/// changed anything.
pub fn apply_passives(tracker: &mut Tracker, data: &CampaignData, all: &Passives) -> bool {
    let mut changed = false;
    for (name, hashes) in all {
        changed |= tracker.apply_passives(data, name, hashes);
    }
    changed
}

/// What there is to get in the campaign, for the install `game_dir` names
/// (empty: the Steam install found), from the cache when it is of the same
/// index.
pub fn load_data(game_dir: &str, cache_dir: &Path) -> Result<CampaignData> {
    let game_dir = icons::install(game_dir)?;
    let source = format!(
        "{}layout {LAYOUT}: {}\n",
        icons::stamp(&game_dir)?,
        campaign_tables::FILES.join(", ")
    );
    let path = data_file(cache_dir);
    let cached: Option<Cached> = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    if let Some(c) = cached.filter(|c| c.source == source) {
        return Ok(c.data);
    }
    let files = GameFiles::open_for(&game_dir, campaign_tables::FILES)
        .with_context(|| format!("reading the game's index in {}", game_dir.display()))?;
    let data = campaign_tables::read(&files).context("reading the game's quest tables")?;
    tracing::info!(
        bonuses = data.bonuses.len(),
        books = data.books.len(),
        items = data.items.len(),
        game = %game_dir.display(),
        "read the game's campaign rewards"
    );
    let dir = path.parent().unwrap_or(cache_dir);
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let cached = Cached { source, data };
    icons::write_atomically(&path, &serde_json::to_vec(&cached)?)?;
    Ok(cached.data)
}

/// The log to follow: [`LOG_VAR`]'s, else the configured install's, else
/// the newest found.
pub fn find_log(game_dir: &str) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(LOG_VAR) {
        return Some(PathBuf::from(path));
    }
    let game_dir = game_dir.trim();
    let configured = (!game_dir.is_empty()).then(|| Path::new(game_dir));
    pricer_bundle::client_log::find(configured)
}

/// What was kept, or a new tracker (a damaged file is started over).
pub fn load_state(cache_dir: &Path) -> Tracker {
    std::fs::read(state_file(cache_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn save_state(cache_dir: &Path, tracker: &Tracker) -> Result<()> {
    let path = state_file(cache_dir);
    std::fs::create_dir_all(cache_dir)
        .with_context(|| format!("creating {}", cache_dir.display()))?;
    icons::write_atomically(&path, &serde_json::to_vec_pretty(tracker)?)
}

/// Applies the log's new lines to the tracker ([`new_lines`]). Returns
/// what changed.
pub fn catch_up(tracker: &mut Tracker, data: &CampaignData, log: &Path) -> Result<Vec<Change>> {
    let mut changes = Vec::new();
    new_lines(tracker, log, |tracker, line| {
        changes.extend(tracker.apply(data, line));
    })?;
    Ok(changes)
}

/// Gives `each` the log's lines from where the tracker stopped to the last
/// complete line, whole (the first time, the log's whole history). A
/// different log, or one shorter than where reading stopped (deleted or
/// emptied), is read from its start.
pub fn new_lines(
    tracker: &mut Tracker,
    log: &Path,
    mut each: impl FnMut(&mut Tracker, &Line),
) -> Result<()> {
    let mut file =
        std::fs::File::open(log).with_context(|| format!("can't read {}", log.display()))?;
    let len = file.metadata()?.len();
    let name = log.display().to_string();
    // Read the old way: again. A tracker that has read nothing yet (a
    // fresh one, perhaps told the account's characters) needs no reread,
    // which would forget the character the account says was played last.
    if tracker.reading != Tracker::READING {
        if tracker.log.is_some() {
            *tracker = tracker.read_again();
        } else {
            tracker.reading = Tracker::READING;
        }
    }
    if tracker.log.as_deref() != Some(name.as_str()) || len < tracker.log_pos {
        tracker.log = Some(name);
        tracker.log_pos = 0;
    }
    file.seek(SeekFrom::Start(tracker.log_pos))?;
    let mut reader = BufReader::new(file.take(len - tracker.log_pos));
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let n = reader.read_until(b'\n', &mut buf)?;
        // The end, or a line still being written: left for the next read.
        if n == 0 || buf.last() != Some(&b'\n') {
            break;
        }
        tracker.log_pos += n as u64;
        let text = String::from_utf8_lossy(&buf);
        if let Some(line) = parse_line(&text) {
            each(tracker, &line);
        }
    }
    Ok(())
}

/// The character the log last saw playing.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn playing(game_dir: &str, cache_dir: &Path, file: Option<&Path>) -> Result<Option<String>> {
    let data = load_data(game_dir, cache_dir)?;
    let log = match file {
        Some(f) => f.to_owned(),
        None => find_log(game_dir).context("no Path of Exile 2 log found")?,
    };
    let mut tracker = Tracker::default();
    if let Some(list) = load_account(cache_dir) {
        apply_account(&mut tracker, &list);
    }
    catch_up(&mut tracker, &data, &log)?;
    Ok(tracker.current)
}

/// `poe2-pricer campaign`: the rewards each character has and hasn't.
pub fn run(
    game_dir: &str,
    cache_dir: &Path,
    file: Option<PathBuf>,
    character: Option<String>,
    json: bool,
) -> Result<()> {
    let data = load_data(game_dir, cache_dir)?;
    let log = match file {
        Some(f) => f,
        None => find_log(game_dir)
            .context("no Path of Exile 2 log found: set game_dir in the config, or give --file")?,
    };
    // Read fresh (the overlay keeps its own copy): the ticks by hand come
    // from the saved file.
    let saved = load_state(cache_dir);
    let mut tracker = Tracker::default();
    if let Some(list) = load_account(cache_dir) {
        apply_account(&mut tracker, &list);
    }
    catch_up(&mut tracker, &data, &log)?;
    apply_passives(&mut tracker, &data, &load_passives(cache_dir));
    for c in &mut tracker.characters {
        if let Some(s) = saved.character(&c.name) {
            c.ticks.clone_from(&s.ticks);
        }
    }
    let name = character
        .or_else(|| tracker.current.clone())
        .context("the log names no character yet")?;
    let c = tracker
        .character(&name)
        .with_context(|| format!("the log has no character named {name}"))?;
    if json {
        let rewards: Vec<_> = data
            .bonuses
            .iter()
            .map(|b| {
                serde_json::json!({
                    "id": b.id, "name": b.name, "act": b.act,
                    "done": c.done(&b.id),
                    "choice": c.had.get(&b.id).and_then(|h| h.choice.clone()),
                })
            })
            .chain(data.books.iter().map(|b| {
                serde_json::json!({
                    "id": b.id, "name": b.item, "act": b.act, "points": b.points,
                    "done": c.done(&b.id),
                })
            }))
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "character": c.name, "class": c.class, "level": c.level,
                "rewards": rewards,
            }))?
        );
        return Ok(());
    }
    println!("log: {}", log.display());
    println!("{} ({} {}), act {}", c.name, c.class, c.level, c.act);
    let others: Vec<&str> = tracker
        .characters
        .iter()
        .filter(|o| o.name != c.name)
        .map(|o| o.name.as_str())
        .collect();
    if !others.is_empty() {
        println!("other characters: {}", others.join(", "));
    }
    for act in (1..=6).chain([0]) {
        let bonuses: Vec<_> = data.bonuses.iter().filter(|b| b.act == act).collect();
        let books: Vec<_> = data.books.iter().filter(|b| b.act == act).collect();
        if bonuses.is_empty() && books.is_empty() {
            continue;
        }
        println!();
        println!(
            "{}",
            if act == 0 {
                "After the campaign".to_owned()
            } else {
                format!("Act {act}")
            }
        );
        for b in bonuses {
            let mark = if c.done(&b.id) { "x" } else { " " };
            let what = match c.had.get(&b.id).and_then(|h| h.choice.as_deref()) {
                Some(choice) => b
                    .options
                    .iter()
                    .find(|o| o.id == choice)
                    .map_or(String::new(), |o| format!(" -> {}", o.name)),
                None => String::new(),
            };
            let lines: Vec<String> = b.options.iter().map(|o| o.lines.join(", ")).collect();
            println!(
                "  [{mark}] {}{what}: {} ({})",
                b.name,
                lines.join(" or "),
                b.hint
            );
        }
        for b in books {
            let mark = if c.done(&b.id) { "x" } else { " " };
            println!(
                "  [{mark}] {}: {} weapon set points ({})",
                b.item, b.points, b.hint
            );
        }
    }
    Ok(())
}

/// When the tracker asks GGG for the character playing (its passives: the
/// bonuses used, which the game's log no longer tells).
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Default)]
pub struct Asks {
    /// The last ask: when, and the area the player was in.
    last: Option<(Instant, Option<String>)>,
    /// Asked for (the Campaign window opened): the next ask goes as soon
    /// as [`ASK_EVERY`] allows.
    wanted: bool,
}

/// The least time between two asks.
pub const ASK_EVERY: Duration = Duration::from_secs(90);

/// How long the player can stay in one area before the tracker asks again.
pub const ASK_AGAIN: Duration = Duration::from_secs(5 * 60);

#[cfg_attr(not(windows), allow(dead_code))]
impl Asks {
    /// Whether to ask now, the player being in `area`; if so, it counts as
    /// asked.
    pub fn due(&mut self, now: Instant, area: Option<&str>) -> bool {
        // A bonus is used in an area (the Clan Relics' stone), and the log
        // doesn't say so: a new area asks, and so does staying a while.
        let due = self.last.as_ref().is_none_or(|(when, was)| {
            let since = now.saturating_duration_since(*when);
            since >= ASK_AGAIN || (since >= ASK_EVERY && (self.wanted || was.as_deref() != area))
        });
        if due {
            self.last = Some((now, area.map(str::to_owned)));
            self.wanted = false;
        }
        due
    }

    /// The window opened: ask again soon, wherever the player is.
    pub fn want(&mut self) {
        self.wanted = true;
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use pricer_core::campaign::{Book, CampaignData};

    use super::*;

    fn data() -> CampaignData {
        CampaignData {
            books: vec![
                Book {
                    id: "crowbell".into(),
                    item: "Book of Specialisation".into(),
                    act: 1,
                    points: 2,
                    hint: String::new(),
                    areas: vec!["G1_11".into()],
                },
                Book {
                    id: "una".into(),
                    item: "Book of Specialisation".into(),
                    act: 1,
                    points: 2,
                    hint: String::new(),
                    areas: vec!["G1_town".into()],
                },
            ],
            ..CampaignData::default()
        }
    }

    #[test]
    fn the_accounts_last_played_stands_until_the_log_names_another() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("Client.txt");
        // A new log (the game reinstalled, or the old one deleted): no
        // character named yet.
        std::fs::write(
            &log,
            "2026/12/14 10:00:01 1 a [DEBUG Client 1] Generating level 10 area \"G1_11\" with seed 1\r\n",
        )
        .unwrap();
        let list = |name: &str| CharacterSummary {
            name: name.into(),
            class: String::new(),
            league: None,
            level: 0,
            current: name == "Hero",
        };
        let mut t = Tracker::default();
        apply_account(&mut t, &[list("Alt"), list("Hero")]);
        catch_up(&mut t, &data(), &log).unwrap();
        assert_eq!(t.current.as_deref(), Some("Hero"));
        assert_eq!(t.mine, ["Alt", "Hero"]);
    }

    #[test]
    fn the_log_is_read_once_and_a_half_line_waits() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("Client.txt");
        let data = data();
        let mut f = std::fs::File::create(&log).unwrap();
        write!(
            f,
            "2026/12/14 10:00:00 1 a [INFO Client 1] : Hero (Witch) is now level 9\r\n\
             2026/12/14 10:00:01 1 a [DEBUG Client 1] Generating level 10 area \"G1_11\" with seed 1\r\n\
             2026/12/14 10:00:02 1 a [INFO Client 1] : You have received 2 Weapon Set Passive Skill Points.\r\n\
             2026/12/14 10:00:03 1 a [INFO Client 1] : You have rec"
        )
        .unwrap();
        let mut t = Tracker::default();
        let changes = catch_up(&mut t, &data, &log).unwrap();
        assert_eq!(
            changes
                .iter()
                .filter(|c| matches!(c, Change::Got { .. }))
                .count(),
            1
        );
        // Read again: nothing new, and the same line isn't counted twice.
        assert!(catch_up(&mut t, &data, &log).unwrap().is_empty());
        assert!(!t.character("Hero").unwrap().done("una"));
        // The half line, finished.
        write!(f, "eived 2 Weapon Set Passive Skill Points.\r\n").unwrap();
        let changes = catch_up(&mut t, &data, &log).unwrap();
        assert_eq!(changes.len(), 1);
        assert!(t.character("Hero").unwrap().done("una"));

        // Kept and loaded again: it goes on where it stopped.
        let cache = dir.path().join("cache");
        save_state(&cache, &t).unwrap();
        let mut again = load_state(&cache);
        assert_eq!(again, t);
        assert!(catch_up(&mut again, &data, &log).unwrap().is_empty());

        // Emptied (or a new install's log): read from its start.
        std::fs::write(&log, "").unwrap();
        assert!(catch_up(&mut again, &data, &log).unwrap().is_empty());
        assert_eq!(again.log_pos, 0);
    }

    /// Ches put both Clan Relics in on 2026-12-16 and stayed in the area:
    /// the tracker had asked GGG as they came in, and didn't again until
    /// they left, so the Clan Relics stayed unticked.
    #[test]
    fn a_bonus_used_without_leaving_the_area_is_asked_about() {
        let start = Instant::now();
        let mut asks = Asks::default();
        assert!(asks.due(start, Some("G2_6")), "the first ask");
        assert!(!asks.due(start + Duration::from_secs(30), Some("G2_6")));
        assert!(
            !asks.due(start + Duration::from_secs(60), Some("G2_7")),
            "not again before {ASK_EVERY:?}"
        );
        assert!(
            asks.due(start + Duration::from_secs(100), Some("G2_7")),
            "a new area"
        );
        let later = start + Duration::from_secs(100);
        assert!(!asks.due(later + Duration::from_secs(60), Some("G2_7")));
        assert!(
            asks.due(later + ASK_AGAIN, Some("G2_7")),
            "the same area, a while later"
        );
    }

    /// Opening the Campaign window asks again (once the least time between
    /// asks has gone), so what was just used shows.
    #[test]
    fn opening_the_window_asks_again() {
        let start = Instant::now();
        let mut asks = Asks::default();
        assert!(asks.due(start, Some("G2_6")));
        asks.want();
        assert!(
            !asks.due(start + Duration::from_secs(10), Some("G2_6")),
            "not before {ASK_EVERY:?}"
        );
        assert!(asks.due(start + ASK_EVERY, Some("G2_6")));
        assert!(
            !asks.due(start + ASK_EVERY * 2, Some("G2_6")),
            "once for each opening"
        );
    }
}
