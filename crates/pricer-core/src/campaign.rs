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
//!   character and no book: it goes to the character playing, and to the
//!   book of the area (else the act) the player is in.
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
/// areas of act `act` (0: any act) count, and each part of the text names
/// one area at most ("Spires of Deshar" isn't Deshar too).
pub fn areas_named(areas: &[Area], text: &str, act: u32) -> Vec<String> {
    let lower = text.to_lowercase();
    let mut names: Vec<(String, &Area)> = areas
        .iter()
        .filter(|a| act == 0 || a.act == act)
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
    /// never the player).
    pub const READING: u32 = 2;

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
    }

    fn area_act(&self, data: &CampaignData) -> Option<u32> {
        self.area.as_deref().and_then(|a| data.act_of(a))
    }

    /// Applies one line of the log.
    pub fn apply(&mut self, data: &CampaignData, line: &Line) -> Option<Change> {
        match &line.event {
            Event::AreaGenerated { id, .. } => {
                self.area = Some(id.clone());
                let act = data.act_of(id);
                if let (Some(act), Some(name)) = (act, self.current.clone()) {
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
                self.logged_in = true;
                None
            }
            Event::LevelUp { name, class, level } => {
                if !self.plays(name) {
                    return None;
                }
                self.playing(name);
                let act = self.area_act(data);
                let c = self.character_mut(name);
                c.class.clone_from(class);
                c.level = *level;
                if let Some(act) = act {
                    c.act = c.act.max(act);
                }
                Some(Change::Moved)
            }
            Event::Bonus { name, text } => {
                // A party member's rewards are told too.
                if !self.plays(name) {
                    return None;
                }
                self.playing(name);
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
                let name = self.current.clone()?;
                let id = self.match_book(data, &name, *count)?;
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
    /// not had yet, in the player's area, else act, else the first.
    fn match_book(&self, data: &CampaignData, name: &str, count: u32) -> Option<String> {
        let had = self.character(name).map(|c| &c.had);
        let candidates: Vec<&Book> = data.books.iter().filter(|b| b.points == count).collect();
        let fresh = |b: &&Book| had.is_none_or(|h| !h.contains_key(&b.id));
        let open: Vec<&Book> = candidates.iter().copied().filter(fresh).collect();
        // Every book of that size already had: a repeat line, counted once.
        if open.is_empty() {
            return None;
        }
        self.best(data, &open, |_| false, |b| (&b.areas, b.act))
            .map(|b| b.id.clone())
    }

    /// Picks from `candidates`: not had, then in the area, then in the
    /// act, then first.
    fn best<'a, T>(
        &self,
        data: &CampaignData,
        candidates: &[&'a T],
        had: impl Fn(&T) -> bool,
        place: impl Fn(&T) -> (&Vec<String>, u32),
    ) -> Option<&'a T> {
        let act = self.area_act(data);
        let here = |t: &T| {
            self.area
                .as_ref()
                .is_some_and(|a| place(t).0.iter().any(|x| x == a))
        };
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

/// A stat line reduced to its wording and number (`+30 to [Spirit|Spirit]`
/// -> `+# to spirit`, 30), as Path of Building's import adds them up.
fn stat_key(line: &str) -> (String, f64) {
    let text = crate::trade::plain_text(line).trim().to_lowercase();
    let mut key = String::with_capacity(text.len());
    let mut value = None;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch.is_ascii_digit() {
            let mut number = String::from(ch);
            while let Some(&next) = chars.peek() {
                if next.is_ascii_digit() || next == '.' {
                    number.push(next);
                    chars.next();
                } else {
                    break;
                }
            }
            key.push('#');
            value.get_or_insert(number.trim_end_matches('.').parse().unwrap_or(0.0));
        } else {
            key.push(ch);
        }
    }
    (key, value.unwrap_or(0.0))
}

/// The bonuses (and the choice taken in each) that a character's quest
/// stats add up to: GGG's character answer lists them
/// (`passives.quest_stats`), one line a stat each reward gave. The game's
/// log stopped telling them in 1.0. The rewards are found whose lines
/// account for every such total exactly (two +30 Spirit skulls and +40
/// make 70 two ways: the earlier acts are taken first); when no set does
/// (a stat from something else), the first that fit are taken.
pub fn quest_rewards(data: &CampaignData, stats: &[String]) -> BTreeMap<String, Had> {
    struct Candidate {
        bonus: usize,
        choice: Option<String>,
        lines: Vec<(String, f64)>,
    }
    let mut candidates = Vec::new();
    for (i, b) in data.bonuses.iter().enumerate() {
        for o in &b.options {
            candidates.push(Candidate {
                bonus: i,
                choice: b.is_choice().then(|| o.id.clone()),
                lines: o.lines.iter().map(|l| stat_key(l)).collect(),
            });
        }
    }
    let known: std::collections::BTreeSet<&str> = candidates
        .iter()
        .flat_map(|c| c.lines.iter().map(|(k, _)| k.as_str()))
        .collect();
    let mut totals: BTreeMap<String, f64> = BTreeMap::new();
    for line in stats {
        let (key, value) = stat_key(line);
        if known.contains(key.as_str()) {
            *totals.entry(key).or_default() += value;
        }
    }
    const EPS: f64 = 1e-6;
    let fits = |c: &Candidate, totals: &BTreeMap<String, f64>| {
        c.lines
            .iter()
            .all(|(k, v)| totals.get(k).copied().unwrap_or(0.0) + EPS >= *v)
    };
    // Exactly: take or skip each candidate in order, taking first.
    fn search(
        at: usize,
        candidates: &[Candidate],
        totals: &mut BTreeMap<String, f64>,
        used: &mut Vec<bool>,
        taken: &mut Vec<usize>,
        steps: &mut u32,
        fits: &dyn Fn(&Candidate, &BTreeMap<String, f64>) -> bool,
    ) -> bool {
        *steps += 1;
        if *steps > 200_000 {
            return false;
        }
        if at == candidates.len() {
            return totals.values().all(|v| v.abs() < EPS);
        }
        let c = &candidates[at];
        if !used[c.bonus] && fits(c, totals) {
            for (k, v) in &c.lines {
                *totals.get_mut(k).unwrap() -= v;
            }
            used[c.bonus] = true;
            taken.push(at);
            if search(at + 1, candidates, totals, used, taken, steps, fits) {
                return true;
            }
            taken.pop();
            used[c.bonus] = false;
            for (k, v) in &c.lines {
                *totals.get_mut(k).unwrap() += v;
            }
        }
        search(at + 1, candidates, totals, used, taken, steps, fits)
    }
    let mut used = vec![false; data.bonuses.len()];
    let mut taken = Vec::new();
    let mut steps = 0;
    let exact = search(
        0,
        &candidates,
        &mut totals.clone(),
        &mut used,
        &mut taken,
        &mut steps,
        &fits,
    );
    if !exact {
        // Greedy, as PoB does.
        taken.clear();
        used = vec![false; data.bonuses.len()];
        for (i, c) in candidates.iter().enumerate() {
            if !used[c.bonus] && fits(c, &totals) {
                for (k, v) in &c.lines {
                    *totals.get_mut(k).unwrap() -= v;
                }
                used[c.bonus] = true;
                taken.push(i);
            }
        }
    }
    taken
        .into_iter()
        .map(|i| {
            let c = &candidates[i];
            (
                data.bonuses[c.bonus].id.clone(),
                Had {
                    choice: c.choice.clone(),
                },
            )
        })
        .collect()
}

impl Tracker {
    /// What GGG's character answer says the character has (its quest
    /// stats): the bonuses had are those, whatever the log said. Returns
    /// whether anything changed. Only the player's own characters.
    pub fn apply_quest_stats(&mut self, data: &CampaignData, name: &str, stats: &[String]) -> bool {
        if !self.is_mine(name) {
            return false;
        }
        let rewards = quest_rewards(data, stats);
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
    fn quest_stats_from_the_account_tell_the_bonuses_and_choices() {
        let mut data = data();
        data.bonuses.push(bonus(
            "skull5",
            5,
            &[],
            vec![option("skull5", "Gemcrust", &["+40 to Spirit"])],
        ));
        let had = |stats: &[&str]| {
            let stats: Vec<String> = stats.iter().map(|s| (*s).to_owned()).collect();
            quest_rewards(&data, &stats)
        };
        let r = had(&[
            "+10% to [Resistances|Cold Resistance]",
            "+1 [Charm] Slot",
            "30% increased [Charm] Effect Duration",
            "+30 to [Spirit|Spirit]",
            "3 broken boss faces",
        ]);
        let ids: Vec<&str> = r.keys().map(String::as_str).collect();
        assert_eq!(ids, ["relics", "skull1", "wolf"]);
        assert_eq!(r["relics"].choice.as_deref(), Some("sun"));
        assert_eq!(r["wolf"].choice, None);
        // 70 Spirit: the first skull and the act 5 one, not both 30s.
        let r = had(&["+30 to Spirit", "+40 to Spirit"]);
        let ids: Vec<&str> = r.keys().map(String::as_str).collect();
        assert_eq!(ids, ["skull1", "skull5"]);
        let r = had(&["+30 to Spirit", "+30 to Spirit"]);
        let ids: Vec<&str> = r.keys().map(String::as_str).collect();
        assert_eq!(ids, ["skull1", "skull2"]);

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
        assert!(t.apply_quest_stats(&data, "Hero", &["+30 to [Spirit|Spirit]".to_owned()]));
        let hero = t.character("Hero").unwrap();
        assert!(hero.done("skull1") && !hero.done("wolf") && hero.done("crowbell"));
        assert!(!t.apply_quest_stats(&data, "Hero", &["+30 to Spirit".to_owned()]));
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
    fn the_act_of_an_area_comes_from_the_tables_or_its_id() {
        let data = data();
        assert_eq!(data.act_of("G3_7"), Some(3));
        assert_eq!(data.act_of("G5_2"), Some(5), "by its id");
        assert_eq!(data.act_of("MapSpiderWoods"), None);
        assert_eq!(data.act_of("HideoutFelled"), None);
    }
}
