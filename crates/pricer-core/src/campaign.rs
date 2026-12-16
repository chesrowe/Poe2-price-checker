//! The campaign tracker: the permanent rewards a character can miss on the
//! way through the acts (the bonuses the passive tree's ring shows, the
//! Books of Specialisation), the quest items, and which of them the game's
//! log says a character already has.
//!
//! What the game has is read from its own tables (`pricer_bundle::
//! campaign_tables`) into [`CampaignData`]. What a character has done comes
//! from `Client.txt`, one line at a time ([`Tracker::apply`]):
//!
//! - `<name> has received +30 to [Spirit|Spirit].` names the reward's
//!   text, which is matched with the rewards' own lines (the game writes a
//!   line for each stat). Two rewards with the same text (the act 1 and act
//!   3 skulls) are told apart by the area the player is in.
//! - `<name> has lost …` follows a choice changed back (the Venom Draughts,
//!   the Clan Relics): the reward stays had, its choice is forgotten.
//! - `You have received 2 Weapon Set Passive Skill Points.` names no
//!   character and no book: it goes to the character playing (after a
//!   login, the one the log names next), and to the book of the area
//!   (else the act) the player was in.
//!
//! Ticks set by hand override what the log says, both ways.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::client_log::{Event, Line};

/// What the game's tables say there is to get in the campaign.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CampaignData {
    /// The campaign's areas (acts 1 to 6, and the endgame's first town),
    /// to name the areas a reward is in and the one the player is in.
    #[serde(default)]
    pub areas: Vec<Area>,
    /// The bonuses of the passive tree's ring, in the game's order.
    #[serde(default)]
    pub bonuses: Vec<Bonus>,
    /// The quest rewards that give weapon set passive skill points.
    #[serde(default)]
    pub books: Vec<Book>,
    /// The campaign's quest items, by act.
    #[serde(default)]
    pub items: Vec<QuestItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Area {
    pub id: String,
    pub name: String,
    pub act: u32,
    pub town: bool,
}

/// A permanent bonus: one reward, or a choice of several (`options`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bonus {
    /// The passive skill's id (`QuestFlagRewardPassiveCroneDropUsed`).
    pub id: String,
    /// "Head of the Winter Wolf"; a choice's name ("Clan Relics").
    pub name: String,
    /// The act it is in; 0 after the campaign (the Expedition boons).
    pub act: u32,
    /// The game's own hint: "Find Beira in Clearfell".
    pub hint: String,
    /// The areas the hint names.
    #[serde(default)]
    pub areas: Vec<String>,
    /// One for a plain bonus; each choice's for a choice.
    pub options: Vec<BonusOption>,
    /// Its passive's place in the tree (`PassiveSkillGraphId`): GGG's
    /// character answer lists it in `passives.hashes` once used.
    #[serde(default)]
    pub hash: u32,
}

impl Bonus {
    /// A choice of rewards (the player picks one, and can change it).
    pub fn is_choice(&self) -> bool {
        self.options.len() > 1
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BonusOption {
    pub id: String,
    pub name: String,
    /// What it gives, as the game shows it ("+30 to Spirit").
    pub lines: Vec<String>,
    /// Its passive's place in the tree, as [`Bonus::hash`].
    #[serde(default)]
    pub hash: u32,
}

/// A reward of weapon set passive skill points (a Book of Specialisation,
/// the Sacrificial Heart, the Tattoo of Hinekora, Olroth's Boon).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Book {
    /// The quest flag the game sets when it is used.
    pub id: String,
    /// The item that gives the points ("Book of Specialisation").
    pub item: String,
    pub act: u32,
    pub points: u32,
    pub hint: String,
    #[serde(default)]
    pub areas: Vec<String>,
}

/// A quest item: where it is, and what it is for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestItem {
    /// The item's id (the end of its metadata path: `Lute`): two items
    /// share a name ("Book of Specialisation").
    pub id: String,
    pub name: String,
    pub act: u32,
    /// The quest it belongs to ("The Lost Lute"); empty for a reward item.
    #[serde(default)]
    pub quest: String,
    /// The quest log's first step with the item: where to find it.
    #[serde(default)]
    pub find: String,
    /// Its last: what to do with it.
    #[serde(default)]
    pub then: String,
    #[serde(default)]
    pub areas: Vec<String>,
    /// The reward it leads to (a [`Bonus`] or [`Book`] id), if any.
    #[serde(default)]
    pub reward: Option<String>,
}

impl CampaignData {
    pub fn area(&self, id: &str) -> Option<&Area> {
        self.areas.iter().find(|a| a.id == id)
    }

    /// The act an area is in (its id says: `G3_7` is act 3), if a campaign
    /// one.
    pub fn act_of(&self, area: &str) -> Option<u32> {
        self.area(area)
            .map(|a| a.act)
            .filter(|&a| (1..=6).contains(&a))
            .or_else(|| {
                let rest = area.strip_prefix('G')?;
                let act: u32 = rest.split_once('_')?.0.parse().ok()?;
                (1..=6).contains(&act).then_some(act)
            })
    }

    /// The bonus or book with this id.
    pub fn reward_name(&self, id: &str) -> Option<&str> {
        self.bonuses
            .iter()
            .find(|b| b.id == id)
            .map(|b| b.name.as_str())
            .or_else(|| {
                self.books
                    .iter()
                    .find(|b| b.id == id)
                    .map(|b| b.item.as_str())
            })
    }
}

/// The ids of the campaign areas `text` names, longest names first, a
/// leading "The" ignored ("the Venom Crypts" is "The Venom Crypts"). Only
/// areas of act `act` count (0, after the campaign: none, as "the Ruins of
/// Kingsmarch" isn't act 4's Kingsmarch), and each part of the text names
/// one area at most ("Spires of Deshar" isn't Deshar too).
pub fn areas_named(areas: &[Area], text: &str, act: u32) -> Vec<String> {
    let lower = text.to_lowercase();
    let mut names: Vec<(String, &Area)> = areas
        .iter()
        .filter(|a| act != 0 && a.act == act)
        .map(|a| {
            let n = a.name.to_lowercase();
            (n.strip_prefix("the ").map(str::to_owned).unwrap_or(n), a)
        })
        .filter(|(n, _)| n.len() >= 4)
        .collect();
    names.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
    let mut taken = vec![false; lower.len()];
    let mut found: Vec<(usize, String)> = Vec::new();
    for (name, area) in names {
        let mut from = 0;
        while let Some(at) = lower[from..].find(&name).map(|i| i + from) {
            let end = at + name.len();
            from = end;
            let word_start = lower[..at]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_alphanumeric());
            let word_end = lower[end..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphanumeric());
            if !word_start || !word_end || taken[at..end].iter().any(|t| *t) {
                continue;
            }
            taken[at..end].iter_mut().for_each(|t| *t = true);
            if !found.iter().any(|(_, id)| *id == area.id) {
                found.push((at, area.id.clone()));
            }
        }
    }
    found.sort();
    found.into_iter().map(|(_, id)| id).collect()
}

/// A reward a character has: which choice, when the log says.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Had {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice: Option<String>,
}

/// One of the player's characters, as the log knows it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Character {
    pub name: String,
    #[serde(default)]
    pub class: String,
    #[serde(default)]
    pub level: u32,
    /// The furthest act the log saw the character in.
    #[serde(default)]
    pub act: u32,
    /// The rewards (bonus and book ids) the log says the character has.
    #[serde(default)]
    pub had: BTreeMap<String, Had>,
    /// Ticked (true) or unticked (false) by hand: a reward's or a quest
    /// item's id. Wins over the log.
    #[serde(default)]
    pub ticks: BTreeMap<String, bool>,
}

impl Character {
    /// Whether a reward (or quest item, by name) counts as done.
    pub fn done(&self, id: &str) -> bool {
        self.ticks
            .get(id)
            .copied()
            .unwrap_or_else(|| self.had.contains_key(id))
    }

    /// Whether the log (not a tick) says so.
    pub fn logged(&self, id: &str) -> bool {
        self.had.contains_key(id)
    }

    /// A quest item counts as done when ticked, or once the reward it leads
    /// to is.
    pub fn item_done(&self, item: &QuestItem) -> bool {
        self.ticks
            .get(&item.id)
            .copied()
            .unwrap_or_else(|| item.reward.as_deref().is_some_and(|r| self.done(r)))
    }

    /// Ticks (or unticks) by hand. A tick that agrees with the log is
    /// dropped, so the log goes on deciding.
    pub fn tick(&mut self, id: &str, done: bool) {
        if done == self.had.contains_key(id) {
            self.ticks.remove(id);
        } else {
            self.ticks.insert(id.to_owned(), done);
        }
    }

    /// Ticks a quest item by hand (dropped when it agrees with its reward).
    pub fn tick_item(&mut self, item: &QuestItem, done: bool) {
        let by_reward = item.reward.as_deref().is_some_and(|r| self.done(r));
        if done == by_reward {
            self.ticks.remove(&item.id);
        } else {
            self.ticks.insert(item.id.clone(), done);
        }
    }
}

/// What the log said, kept between runs (`campaign.json` in the cache):
/// the characters, and where in the log reading stopped, so a line is
/// never counted twice.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Tracker {
    /// Most recently played first.
    #[serde(default)]
    pub characters: Vec<Character>,
    /// The character playing, as far as the log tells.
    #[serde(default)]
    pub current: Option<String>,
    /// The area the player is in.
    #[serde(default)]
    pub area: Option<String>,
    /// Other players met (joined or left the area): their level-ups aren't
    /// the player's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub others: Vec<String>,
    /// The account's own characters, when GGG's sign-in has told (empty:
    /// not known, and the log alone tells who is playing).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mine: Vec<String>,
    /// Logged in since the character playing was last told: only then can
    /// another character be playing.
    #[serde(default)]
    pub logged_in: bool,
    /// What the log told since that login, before naming the character
    /// playing: it goes to the one named next (before another login).
    #[serde(default, skip_serializing_if = "Waiting::is_empty")]
    pub waiting: Waiting,
    /// An area entered since that login: a character is in the game, and
    /// the account's last played (GGG's list) is that one.
    #[serde(default)]
    pub entered: bool,
    /// How the log was read ([`Tracker::READING`]): an older reading is
    /// done again from the log's start.
    #[serde(default)]
    pub reading: u32,
    /// The log read: its path, and the byte after the last line applied.
    #[serde(default)]
    pub log: Option<String>,
    #[serde(default)]
    pub log_pos: u64,
}

/// What waits to learn whose it is ([`Tracker::waiting`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    /// The furthest campaign act entered.
    #[serde(default)]
    pub act: u32,
    /// Weapon set points received: how many, and the area they were in.
    #[serde(default)]
    pub points: Vec<(u32, Option<String>)>,
}

impl Waiting {
    pub fn is_empty(&self) -> bool {
        self.act == 0 && self.points.is_empty()
    }
}

/// What a line changed, for whoever shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// A reward (bonus or book id) the character now has.
    Got { character: String, reward: String },
    /// The character playing or the area changed.
    Moved,
}

/// How many other players to remember (a party, a trade or two).
const OTHERS: usize = 200;

impl Tracker {
    /// Raised when the log is read differently (2: party members are
    /// never the player; 3: nothing after a login goes to the character
    /// played before it).
    pub const READING: u32 = 3;

    /// A tracker to read the log again from its start, keeping what the
    /// log can't tell: the account's characters and the ticks by hand.
    pub fn read_again(&self) -> Tracker {
        Tracker {
            mine: self.mine.clone(),
            characters: self
                .characters
                .iter()
                .filter(|c| !c.ticks.is_empty())
                .map(|c| Character {
                    name: c.name.clone(),
                    ticks: c.ticks.clone(),
                    ..Character::default()
                })
                .collect(),
            reading: Self::READING,
            ..Tracker::default()
        }
    }

    pub fn character(&self, name: &str) -> Option<&Character> {
        self.characters.iter().find(|c| c.name == name)
    }

    pub fn character_mut(&mut self, name: &str) -> &mut Character {
        let i = match self.characters.iter().position(|c| c.name == name) {
            Some(i) => i,
            None => {
                self.characters.push(Character {
                    name: name.to_owned(),
                    ..Character::default()
                });
                self.characters.len() - 1
            }
        };
        &mut self.characters[i]
    }

    /// Whether `name` is one of the player's own characters: one of the
    /// account's, when those are known; else anyone not met in the log
    /// (another player joins or leaves the player's area; the player
    /// never does).
    pub fn is_mine(&self, name: &str) -> bool {
        if self.mine.is_empty() {
            !self.others.iter().any(|o| o == name)
        } else {
            self.mine.iter().any(|m| m.eq_ignore_ascii_case(name))
        }
    }

    /// The account's own characters, from GGG's sign-in (`last_played`:
    /// the one it says was played last). Anyone else is forgotten.
    pub fn set_mine(&mut self, names: Vec<String>, last_played: Option<&str>) {
        self.mine = names;
        self.forget_others();
        if self.current.is_none()
            && let Some(name) = last_played.filter(|n| self.is_mine(n))
        {
            self.playing(name);
        }
    }

    /// Drops the characters that aren't the player's.
    fn forget_others(&mut self) {
        let mine: Vec<bool> = self
            .characters
            .iter()
            .map(|c| self.is_mine(&c.name))
            .collect();
        let mut keep = mine.into_iter();
        self.characters.retain(|_| keep.next().unwrap_or(true));
        if self.current.as_deref().is_some_and(|c| !self.is_mine(c)) {
            self.current = self.characters.first().map(|c| c.name.clone());
        }
    }

    /// Whether a line about `name` (a level-up, a reward) is the player's:
    /// one of theirs, and the one playing, or a first one, or one chosen
    /// since a login. (A party member's level-ups are told wherever they
    /// are, before they ever join the player's area.)
    fn plays(&self, name: &str) -> bool {
        self.is_mine(name) && (self.logged_in || self.current.as_deref().is_none_or(|c| c == name))
    }

    /// Makes `name` the character playing (and first in the list).
    fn playing(&mut self, name: &str) {
        self.character_mut(name);
        if let Some(i) = self.characters.iter().position(|c| c.name == name)
            && i > 0
        {
            let c = self.characters.remove(i);
            self.characters.insert(0, c);
        }
        self.current = Some(name.to_owned());
        self.logged_in = false;
        self.entered = false;
    }

    /// GGG's sign-in says `name` is the account's last played, its list
    /// asked just now (not one kept from before): the character playing,
    /// once a login has been followed by an area (before, it is the one
    /// played before the login), or when none is known. What waited since
    /// the login is theirs.
    pub fn account_playing(&mut self, data: &CampaignData, name: &str) -> Vec<Change> {
        if !self.is_mine(name) {
            return Vec::new();
        }
        if self.logged_in {
            if !self.entered {
                return Vec::new();
            }
            let mut got = self.named(data, name);
            if got.is_empty() {
                got.push(Change::Moved);
            }
            return got;
        }
        if self.current.is_none() {
            self.playing(name);
            return vec![Change::Moved];
        }
        Vec::new()
    }

    fn area_act(&self, data: &CampaignData) -> Option<u32> {
        self.area.as_deref().and_then(|a| data.act_of(a))
    }

    /// The character a line names is playing: what waited since a login
    /// (when one did) is theirs. The rewards it gives them.
    fn named(&mut self, data: &CampaignData, name: &str) -> Vec<Change> {
        let waited = self.logged_in.then(|| std::mem::take(&mut self.waiting));
        self.playing(name);
        let Some(waited) = waited else {
            return Vec::new();
        };
        let c = self.character_mut(name);
        c.act = c.act.max(waited.act);
        let mut got = Vec::new();
        for (count, area) in waited.points {
            if let Some(id) = self.match_book(data, name, count, area.as_deref()) {
                self.character_mut(name)
                    .had
                    .insert(id.clone(), Had::default());
                got.push(Change::Got {
                    character: name.to_owned(),
                    reward: id,
                });
            }
        }
        got
    }

    /// Applies one line of the log.
    pub fn apply(&mut self, data: &CampaignData, line: &Line) -> Option<Change> {
        match &line.event {
            Event::AreaGenerated { id, .. } => {
                self.area = Some(id.clone());
                let act = data.act_of(id);
                if self.logged_in {
                    // Not known whose yet.
                    self.entered = true;
                    let w = &mut self.waiting;
                    w.act = w.act.max(act.unwrap_or(0));
                } else if let (Some(act), Some(name)) = (act, self.current.clone()) {
                    let c = self.character_mut(&name);
                    c.act = c.act.max(act);
                }
                Some(Change::Moved)
            }
            Event::Joined { name } | Event::Left { name } => {
                if self.others.contains(name) {
                    return None;
                }
                self.others.push(name.clone());
                if self.others.len() > OTHERS {
                    self.others.remove(0);
                }
                let was = self.current.clone();
                self.forget_others();
                (self.current != was).then_some(Change::Moved)
            }
            Event::LoggedIn => {
                // What waited for a character never named is nobody's
                // for sure: left to tick by hand.
                self.logged_in = true;
                self.entered = false;
                self.waiting = Waiting::default();
                None
            }
            Event::LevelUp { name, class, level } => {
                if !self.plays(name) {
                    return None;
                }
                let got = self.named(data, name);
                let act = self.area_act(data);
                let c = self.character_mut(name);
                c.class.clone_from(class);
                c.level = *level;
                if let Some(act) = act {
                    c.act = c.act.max(act);
                }
                Some(got.into_iter().next().unwrap_or(Change::Moved))
            }
            Event::Bonus { name, text } => {
                // A party member's rewards are told too.
                if !self.plays(name) {
                    return None;
                }
                self.named(data, name);
                let (id, choice) = self.match_bonus(data, name, text)?;
                let c = self.character_mut(name);
                let had = c.had.entry(id.clone()).or_default();
                if choice.is_some() {
                    had.choice = choice;
                }
                Some(Change::Got {
                    character: name.clone(),
                    reward: id,
                })
            }
            Event::BonusLost { name, text } => {
                let c = self.characters.iter_mut().find(|c| c.name == *name)?;
                for b in &data.bonuses {
                    if let Some(had) = c.had.get_mut(&b.id)
                        && let Some(choice) = had.choice.clone()
                        && b.options
                            .iter()
                            .any(|o| o.id == choice && o.lines.iter().any(|l| same(l, text)))
                    {
                        had.choice = None;
                    }
                }
                None
            }
            Event::SkillPoints { count, kind } if kind == "Weapon Set Passive" => {
                if self.logged_in {
                    // Not known whose yet.
                    self.waiting.points.push((*count, self.area.clone()));
                    return None;
                }
                let name = self.current.clone()?;
                let id = self.match_book(data, &name, *count, self.area.as_deref())?;
                self.character_mut(&name)
                    .had
                    .insert(id.clone(), Had::default());
                Some(Change::Got {
                    character: name,
                    reward: id,
                })
            }
            _ => None,
        }
    }

    /// The bonus (and the choice in it, if the text tells) a received line
    /// is from: of those with a line that reads the same, the first one
    /// not had yet that is in the player's area, else in their act, else
    /// any.
    fn match_bonus(
        &self,
        data: &CampaignData,
        name: &str,
        text: &str,
    ) -> Option<(String, Option<String>)> {
        let had = self.character(name).map(|c| &c.had);
        let candidates: Vec<&Bonus> = data
            .bonuses
            .iter()
            .filter(|b| {
                b.options
                    .iter()
                    .any(|o| o.lines.iter().any(|l| same(l, text)))
            })
            .collect();
        let bonus = self.best(
            data,
            self.area.as_deref(),
            &candidates,
            |b| had.is_some_and(|h| h.contains_key(&b.id)),
            |b| (&b.areas, b.act),
        )?;
        let matching: Vec<&BonusOption> = bonus
            .options
            .iter()
            .filter(|o| o.lines.iter().any(|l| same(l, text)))
            .collect();
        // A line two choices share ("+1 Charm Slot") doesn't tell which.
        let choice = match matching.as_slice() {
            [one] if bonus.is_choice() => Some(one.id.clone()),
            _ => None,
        };
        Some((bonus.id.clone(), choice))
    }

    /// The book `count` weapon set points are from: one giving that many,
    /// not had yet, in the area they came in, else its act, else the first.
    fn match_book(
        &self,
        data: &CampaignData,
        name: &str,
        count: u32,
        area: Option<&str>,
    ) -> Option<String> {
        let had = self.character(name).map(|c| &c.had);
        let candidates: Vec<&Book> = data.books.iter().filter(|b| b.points == count).collect();
        let fresh = |b: &&Book| had.is_none_or(|h| !h.contains_key(&b.id));
        let open: Vec<&Book> = candidates.iter().copied().filter(fresh).collect();
        // Every book of that size already had: a repeat line, counted once.
        if open.is_empty() {
            return None;
        }
        self.best(data, area, &open, |_| false, |b| (&b.areas, b.act))
            .map(|b| b.id.clone())
    }

    /// Picks from `candidates`: not had, then in `area`, then in its act,
    /// then first.
    fn best<'a, T>(
        &self,
        data: &CampaignData,
        area: Option<&str>,
        candidates: &[&'a T],
        had: impl Fn(&T) -> bool,
        place: impl Fn(&T) -> (&Vec<String>, u32),
    ) -> Option<&'a T> {
        let act = area.and_then(|a| data.act_of(a));
        let here = |t: &T| area.is_some_and(|a| place(t).0.iter().any(|x| x == a));
        let in_act = |t: &T| act.is_some_and(|a| place(t).1 == a);
        let score = |t: &T| (!had(t), here(t), in_act(t));
        let mut best: Option<&'a T> = None;
        for &c in candidates {
            if best.is_none_or(|b| score(c) > score(b)) {
                best = Some(c);
            }
        }
        best
    }
}

/// Two reward lines read the same: case and spaces aside.
fn same(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .trim_end_matches('.')
            .to_lowercase()
    };
    norm(a) == norm(b)
}

/// The bonuses (and the choice taken in each) a character has used, by
/// the passives GGG's character answer lists (`passives.hashes`): in 1.0 a
/// bonus is a passive skill the character gains, and the game's log no
/// longer says so.
pub fn used_rewards(data: &CampaignData, hashes: &[u32]) -> BTreeMap<String, Had> {
    let has = |h: u32| h != 0 && hashes.contains(&h);
    let mut out = BTreeMap::new();
    for b in &data.bonuses {
        let chosen = b.options.iter().find(|o| has(o.hash));
        if let Some(o) = chosen {
            out.insert(
                b.id.clone(),
                Had {
                    choice: b.is_choice().then(|| o.id.clone()),
                },
            );
        } else if has(b.hash) {
            out.insert(b.id.clone(), Had::default());
        }
    }
    out
}

impl Tracker {
    /// What GGG's character answer says the character has used (its
    /// passives): the bonuses had are those, whatever the log said.
    /// Returns whether anything changed. Only the player's own characters.
    pub fn apply_passives(&mut self, data: &CampaignData, name: &str, hashes: &[u32]) -> bool {
        if !self.is_mine(name) {
            return false;
        }
        let rewards = used_rewards(data, hashes);
        let c = self.character_mut(name);
        let before = c.had.clone();
        c.had
            .retain(|id, _| !data.bonuses.iter().any(|b| b.id == *id));
        c.had.extend(rewards);
        c.had != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client_log::parse_line;

    fn area(id: &str, name: &str, act: u32) -> Area {
        Area {
            id: id.into(),
            name: name.into(),
            act,
            town: id.ends_with("_town"),
        }
    }

    fn option(id: &str, name: &str, lines: &[&str]) -> BonusOption {
        BonusOption {
            id: id.into(),
            name: name.into(),
            lines: lines.iter().map(|l| (*l).to_owned()).collect(),
            hash: 0,
        }
    }

    fn bonus(id: &str, act: u32, areas: &[&str], options: Vec<BonusOption>) -> Bonus {
        Bonus {
            id: id.into(),
            name: id.into(),
            act,
            hint: String::new(),
            areas: areas.iter().map(|a| (*a).to_owned()).collect(),
            options,
            hash: 0,
        }
    }

    fn book(id: &str, act: u32, areas: &[&str], points: u32) -> Book {
        Book {
            id: id.into(),
            item: "Book of Specialisation".into(),
            act,
            points,
            hint: String::new(),
            areas: areas.iter().map(|a| (*a).to_owned()).collect(),
        }
    }

    /// A small campaign in the game's shape.
    fn data() -> CampaignData {
        CampaignData {
            areas: vec![
                area("G1_town", "Clearfell Encampment", 1),
                area("G1_2", "Clearfell", 1),
                area("G1_11", "Hunting Grounds", 1),
                area("G1_12", "Freythorn", 1),
                area("G2_6", "Valley of the Titans", 2),
                area("G2_8", "Deshar", 2),
                area("G2_9_2", "The Spires of Deshar", 2),
                area("G3_7", "The Azak Bog", 3),
                area("G3_town", "Ziggurat Encampment", 3),
            ],
            bonuses: vec![
                bonus(
                    "wolf",
                    1,
                    &["G1_2"],
                    vec![option("wolf", "Head", &["+10% to Cold Resistance"])],
                ),
                bonus(
                    "skull1",
                    1,
                    &["G1_12"],
                    vec![option("skull1", "Gembloom", &["+30 to Spirit"])],
                ),
                bonus(
                    "relics",
                    2,
                    &["G2_6"],
                    vec![
                        option(
                            "kabala",
                            "Kabala",
                            &["30% increased Charm Charges gained", "+1 Charm Slot"],
                        ),
                        option(
                            "sun",
                            "Sun",
                            &["30% increased Charm Effect Duration", "+1 Charm Slot"],
                        ),
                    ],
                ),
                bonus(
                    "skull2",
                    3,
                    &["G3_7"],
                    vec![option("skull2", "Gemrot", &["+30 to Spirit"])],
                ),
            ],
            books: vec![
                book("crowbell", 1, &["G1_11"], 2),
                book("una", 1, &["G1_town"], 2),
                book("letter", 2, &["G2_8"], 2),
                book("olroth", 0, &[], 1),
            ],
            items: Vec::new(),
        }
    }

    fn run(tracker: &mut Tracker, data: &CampaignData, log: &str) -> Vec<Change> {
        log.lines()
            .filter_map(parse_line)
            .filter_map(|l| tracker.apply(data, &l))
            .collect()
    }

    const PREFIX: &str = "2026/12/14 10:00:00 1 a [INFO Client 1]";

    fn lines(body: &[&str]) -> String {
        body.iter()
            .map(|l| {
                if l.starts_with("Generating") {
                    format!("2026/12/14 10:00:00 1 a [DEBUG Client 1] {l}")
                } else {
                    format!("{PREFIX} {l}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn rewards_received_are_had_by_the_character_who_got_them() {
        let data = data();
        let mut t = Tracker::default();
        let log = lines(&[
            ": Hero (Witch) is now level 2",
            "Generating level 2 area \"G1_2\" with seed 1",
            ": Hero has received +10% to [Resistances|Cold Resistance].",
            "Generating level 11 area \"G1_12\" with seed 1",
            ": Hero has received +30 to [Spirit|Spirit].",
        ]);
        let changes = run(&mut t, &data, &log);
        assert!(changes.contains(&Change::Got {
            character: "Hero".into(),
            reward: "skull1".into()
        }));
        let hero = t.character("Hero").unwrap();
        assert!(hero.done("wolf") && hero.done("skull1"));
        assert!(!hero.done("skull2"), "the act 1 skull, by its area");
        assert_eq!((hero.class.as_str(), hero.level, hero.act), ("Witch", 2, 1));
    }

    #[test]
    fn the_same_text_in_another_act_is_the_other_reward() {
        let data = data();
        let mut t = Tracker::default();
        // The act 3 skull used in act 3's town: its act tells.
        let log = lines(&[
            "Generating level 44 area \"G3_town\" with seed 1",
            ": Hero has received +30 to [Spirit|Spirit].",
        ]);
        run(&mut t, &data, &log);
        let hero = t.character("Hero").unwrap();
        assert!(hero.done("skull2") && !hero.done("skull1"));
        // A second +30 Spirit anywhere: the one not had yet.
        run(
            &mut t,
            &data,
            &lines(&[": Hero has received +30 to Spirit."]),
        );
        assert!(t.character("Hero").unwrap().done("skull1"));
    }

    #[test]
    fn a_choice_is_known_by_its_own_line_and_forgotten_when_lost() {
        let data = data();
        let mut t = Tracker::default();
        let log = lines(&[
            "Generating level 26 area \"G2_6\" with seed 1",
            ": Hero has received 30% increased [Charm] Effect Duration.",
            ": Hero has received +1 [Charm] Slot.",
        ]);
        run(&mut t, &data, &log);
        let had = &t.character("Hero").unwrap().had["relics"];
        assert_eq!(
            had.choice.as_deref(),
            Some("sun"),
            "the shared line keeps it"
        );
        run(
            &mut t,
            &data,
            &lines(&[": Hero has lost 30% increased [Charm] Effect Duration."]),
        );
        let hero = t.character("Hero").unwrap();
        assert!(hero.done("relics"), "still had: only the choice changes");
        assert_eq!(hero.had["relics"].choice, None);
        run(
            &mut t,
            &data,
            &lines(&[": Hero has received 30% increased [Charm] Charges gained."]),
        );
        let had = &t.character("Hero").unwrap().had["relics"];
        assert_eq!(had.choice.as_deref(), Some("kabala"));
    }

    #[test]
    fn weapon_set_points_go_to_the_book_of_the_area_then_the_act() {
        let data = data();
        let mut t = Tracker::default();
        let log = lines(&[
            ": Hero (Mercenary) is now level 9",
            "Generating level 15 area \"G1_town\" with seed 1",
            ": You have received 2 Weapon Set Passive Skill Points.",
            "Generating level 10 area \"G1_11\" with seed 1",
            ": You have received 2 Weapon Set Passive Skill Points.",
        ]);
        run(&mut t, &data, &log);
        let hero = t.character("Hero").unwrap();
        assert!(hero.done("una") && hero.done("crowbell"));
        // Deshar's book read in act 2's town: Deshar isn't the area, but the
        // act tells.
        let log = lines(&[
            "Generating level 32 area \"G2_town\" with seed 1",
            ": You have received 2 Weapon Set Passive Skill Points.",
            ": You have received a Weapon Set Passive Skill Point.",
        ]);
        run(&mut t, &data, &log);
        let hero = t.character("Hero").unwrap();
        assert!(hero.done("letter") && hero.done("olroth"));
        // More than there are books: nothing to give them to.
        let log = lines(&[": You have received 2 Weapon Set Passive Skill Points."]);
        assert!(run(&mut t, &data, &log).is_empty());
    }

    #[test]
    fn the_accounts_last_played_names_the_player_once_in_an_area() {
        let data = data();
        let mut t = Tracker::default();
        run(&mut t, &data, &lines(&[": Hero (Witch) is now level 10"]));
        t.set_mine(vec!["Hero".into(), "Alt".into()], Some("Hero"));
        // A login, and the list asked before a character is chosen: it
        // still says the one played before.
        run(
            &mut t,
            &data,
            &lines(&["Connected to dal.login.pathofexile2.com in 47ms."]),
        );
        assert!(t.account_playing(&data, "Hero").is_empty());
        assert!(t.logged_in);
        // In an area (no level-up yet): the list now names who it is, and
        // the book read meanwhile is theirs.
        run(
            &mut t,
            &data,
            &lines(&[
                "Generating level 10 area \"G1_11\" with seed 1",
                ": You have received 2 Weapon Set Passive Skill Points.",
            ]),
        );
        assert!(t.account_playing(&data, "Stranger").is_empty());
        let got = t.account_playing(&data, "Alt");
        assert!(matches!(&got[..], [Change::Got { reward, .. }] if reward == "crowbell"));
        assert_eq!(t.current.as_deref(), Some("Alt"));
        assert!(!t.logged_in && !t.entered);
        assert_eq!(t.character("Alt").unwrap().act, 1);
        // Told again with nothing new: nothing changes.
        assert!(t.account_playing(&data, "Alt").is_empty());
        // Known from the log: the list doesn't overrule it.
        assert!(t.account_playing(&data, "Hero").is_empty());
        assert_eq!(t.current.as_deref(), Some("Alt"));
        // Nobody known yet: the list's is the one.
        let mut fresh = Tracker::default();
        fresh.set_mine(vec!["Hero".into()], None);
        assert!(!fresh.account_playing(&data, "Hero").is_empty());
        assert_eq!(fresh.current.as_deref(), Some("Hero"));
    }

    #[test]
    fn other_players_level_ups_dont_change_who_is_playing() {
        let data = data();
        let mut t = Tracker::default();
        let log = lines(&[
            ": Hero (Witch) is now level 10",
            ": Friend has joined the area.",
            ": Friend (Ranger) is now level 11",
            "Generating level 10 area \"G1_11\" with seed 1",
            ": You have received 2 Weapon Set Passive Skill Points.",
        ]);
        run(&mut t, &data, &log);
        assert_eq!(t.current.as_deref(), Some("Hero"));
        assert!(t.character("Friend").is_none());
        assert!(t.character("Hero").unwrap().done("crowbell"));
    }

    #[test]
    fn a_party_member_told_before_joining_is_never_the_player() {
        let data = data();
        let mut t = Tracker::default();
        // As in a real log: a party member's level-up (and death) is told
        // from another area, before they first join the player's.
        let log = lines(&[
            "Connected to dal.login.pathofexile2.com in 47ms.",
            ": Hero (Witch) is now level 10",
            ": Friend (Ranger) is now level 3",
            ": Friend has been slain.",
            ": Hero has received +10% to Cold Resistance.",
        ]);
        run(&mut t, &data, &log);
        assert_eq!(t.current.as_deref(), Some("Hero"));
        assert!(t.character("Friend").is_none(), "not since a login");
        // A friend who slipped in (the log's first line) goes once they
        // join; the player's own character is playing again.
        let mut t = Tracker::default();
        let log = lines(&[
            ": Friend (Ranger) is now level 3",
            "Connected to dal.login.pathofexile2.com in 47ms.",
            ": Hero (Witch) is now level 10",
            ": Friend (Ranger) is now level 4",
            ": Friend has joined the area.",
        ]);
        run(&mut t, &data, &log);
        assert_eq!(t.current.as_deref(), Some("Hero"));
        let names: Vec<&str> = t.characters.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Hero"]);
        // A login, then a new character of the player's own.
        let log = lines(&[
            "Connected to dal.login.pathofexile2.com in 51ms.",
            ": Alt (Monk) is now level 2",
            ": Friend (Ranger) is now level 5",
        ]);
        run(&mut t, &data, &log);
        assert_eq!(t.current.as_deref(), Some("Alt"));
        let names: Vec<&str> = t.characters.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Alt", "Hero"]);
    }

    #[test]
    fn the_accounts_characters_decide_who_is_the_player() {
        let data = data();
        let mut t = Tracker::default();
        // Kept from before: a friend taken for the player.
        run(
            &mut t,
            &data,
            &lines(&[
                ": Friend (Ranger) is now level 3",
                ": Hero (Witch) is now level 9",
            ]),
        );
        t.logged_in = true;
        run(&mut t, &data, &lines(&[": Hero (Witch) is now level 10"]));
        t.set_mine(vec!["Hero".into(), "Alt".into()], Some("Hero"));
        let names: Vec<&str> = t.characters.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Hero"]);
        assert!(!t.is_mine("Friend") && t.is_mine("hero"));
        // Never on the account: never the player, login or not.
        let log = lines(&[
            "Connected to dal.login.pathofexile2.com in 47ms.",
            ": Stranger (Ranger) is now level 3",
            ": Alt (Monk) is now level 2",
        ]);
        run(&mut t, &data, &log);
        assert_eq!(t.current.as_deref(), Some("Alt"));
        assert!(t.character("Stranger").is_none());
    }

    #[test]
    fn the_accounts_passives_tell_the_bonuses_and_choices() {
        let mut data = data();
        let hash = |id: &str| match id {
            "wolf" => 34570,
            "skull1" => 46213,
            "kabala" => 59392,
            "sun" => 53229,
            "relics" => 22820,
            _ => 0,
        };
        for b in &mut data.bonuses {
            b.hash = hash(&b.id);
            for o in &mut b.options {
                o.hash = hash(&o.id);
            }
        }
        let r = used_rewards(&data, &[5655, 34570, 53229, 46213]);
        let ids: Vec<&str> = r.keys().map(String::as_str).collect();
        assert_eq!(ids, ["relics", "skull1", "wolf"]);
        assert_eq!(r["relics"].choice.as_deref(), Some("sun"));
        assert_eq!(r["wolf"].choice, None);
        assert!(used_rewards(&data, &[]).is_empty());
        // The choice's own passive alone: had, the choice not known.
        let r = used_rewards(&data, &[22820]);
        assert_eq!(r["relics"].choice, None);

        // The account's word replaces the log's for bonuses, not books.
        let mut t = Tracker::default();
        run(
            &mut t,
            &data,
            &lines(&[
                ": Hero has received +10% to Cold Resistance.",
                "Generating level 10 area \"G1_11\" with seed 1",
                ": You have received 2 Weapon Set Passive Skill Points.",
            ]),
        );
        assert!(t.apply_passives(&data, "Hero", &[46213]));
        let hero = t.character("Hero").unwrap();
        assert!(hero.done("skull1") && !hero.done("wolf") && hero.done("crowbell"));
        assert!(!t.apply_passives(&data, "Hero", &[46213]));
    }

    #[test]
    fn ticks_by_hand_win_and_drop_when_they_agree_with_the_log() {
        let data = data();
        let mut t = Tracker::default();
        run(
            &mut t,
            &data,
            &lines(&[": Hero has received +10% to Cold Resistance."]),
        );
        let hero = t.character_mut("Hero");
        hero.tick("wolf", false);
        assert!(!hero.done("wolf") && hero.logged("wolf"));
        hero.tick("wolf", true);
        assert!(hero.ticks.is_empty(), "agrees with the log again");
        hero.tick("una", true);
        assert!(hero.done("una"));
        let item = QuestItem {
            id: "Lute".into(),
            name: "Una's Lute".into(),
            act: 1,
            quest: "The Lost Lute".into(),
            find: String::new(),
            then: String::new(),
            areas: Vec::new(),
            reward: Some("una".into()),
        };
        assert!(hero.item_done(&item), "its reward is done");
        hero.tick_item(&item, false);
        assert!(!hero.item_done(&item));
    }

    #[test]
    fn areas_are_found_in_hints_by_their_names() {
        let data = data();
        let named = |text: &str, act| areas_named(&data.areas, text, act);
        assert_eq!(named("Find Beira in Clearfell", 1), ["G1_2"]);
        assert_eq!(
            named(
                "Find the Sisters of Garukhan shrine in the Spires of Deshar",
                2
            ),
            ["G2_9_2"],
            "not Deshar as well"
        );
        assert_eq!(named("Find Ignagduk in the Azak Bog", 3), ["G3_7"]);
        assert_eq!(
            named("Find Ignagduk in the Azak Bog", 1),
            Vec::<String>::new()
        );
        assert_eq!(
            named("Bring it from Hunting Grounds to Clearfell Encampment", 1),
            ["G1_11", "G1_town"]
        );
        assert_eq!(named("Clearfellish", 1), Vec::<String>::new());
    }

    #[test]
    fn after_a_login_nothing_goes_to_the_character_played_before() {
        let data = data();
        let mut t = Tracker::default();
        t.set_mine(vec!["Hero".into(), "Alt".into()], None);
        run(
            &mut t,
            &data,
            &lines(&[
                ": Hero (Witch) is now level 9",
                "Generating level 2 area \"G1_2\" with seed 1",
            ]),
        );
        // Another character chosen: the log doesn't say who until it
        // levels up, so its book and act wait for that.
        let log = lines(&[
            "Connected to dal.login.pathofexile2.com in 47ms.",
            "Generating level 10 area \"G1_11\" with seed 1",
            ": You have received 2 Weapon Set Passive Skill Points.",
            "Generating level 32 area \"G2_8\" with seed 1",
            ": Alt (Monk) is now level 31",
        ]);
        run(&mut t, &data, &log);
        let hero = t.character("Hero").unwrap();
        assert!(!hero.done("crowbell"), "Hero wasn't playing");
        assert_eq!(hero.act, 1);
        let alt = t.character("Alt").unwrap();
        assert!(alt.done("crowbell"));
        assert_eq!(alt.act, 2);
        // The same character again after a login: its own once it levels.
        let log = lines(&[
            "Connected to dal.login.pathofexile2.com in 47ms.",
            "Generating level 15 area \"G1_town\" with seed 1",
            ": You have received 2 Weapon Set Passive Skill Points.",
            ": Alt (Monk) is now level 32",
        ]);
        run(&mut t, &data, &log);
        assert!(t.character("Alt").unwrap().done("una"));
        assert!(!t.character("Hero").unwrap().done("una"));
        // A login with nobody named before the next one: not guessed.
        let log = lines(&[
            "Connected to dal.login.pathofexile2.com in 47ms.",
            "Generating level 32 area \"G2_8\" with seed 1",
            ": You have received 2 Weapon Set Passive Skill Points.",
            "Connected to dal.login.pathofexile2.com in 47ms.",
            ": Hero (Witch) is now level 10",
        ]);
        run(&mut t, &data, &log);
        assert!(!t.character("Hero").unwrap().done("letter"));
        assert!(!t.character("Alt").unwrap().done("letter"));
        // Kept between runs while it waits.
        let log = lines(&[
            "Connected to dal.login.pathofexile2.com in 47ms.",
            "Generating level 32 area \"G2_8\" with seed 1",
            ": You have received 2 Weapon Set Passive Skill Points.",
        ]);
        run(&mut t, &data, &log);
        let json = serde_json::to_string(&t).unwrap();
        let mut again: Tracker = serde_json::from_str(&json).unwrap();
        run(
            &mut again,
            &data,
            &lines(&[": Hero (Witch) is now level 11"]),
        );
        assert!(again.character("Hero").unwrap().done("letter"));
        assert_eq!(again.character("Hero").unwrap().act, 2);
    }

    #[test]
    fn rewards_after_the_campaign_are_in_no_campaign_area() {
        let mut data = data();
        data.areas.push(area("G4_town", "Kingsmarch", 4));
        // Olroth's Boon is near the Ruins of Kingsmarch (the endgame's
        // town), not in act 4's Kingsmarch.
        assert_eq!(
            areas_named(
                &data.areas,
                "Complete Expedition Remnant encounters near the Ruins of Kingsmarch",
                0
            ),
            Vec::<String>::new()
        );
        assert_eq!(
            areas_named(&data.areas, "Return to Kingsmarch", 4),
            ["G4_town"]
        );
    }

    #[test]
    fn the_act_of_an_area_comes_from_the_tables_or_its_id() {
        let data = data();
        assert_eq!(data.act_of("G3_7"), Some(3));
        assert_eq!(data.act_of("G5_2"), Some(5), "by its id");
        assert_eq!(data.act_of("MapSpiderWoods"), None);
        assert_eq!(data.act_of("HideoutFelled"), None);
    }
}
