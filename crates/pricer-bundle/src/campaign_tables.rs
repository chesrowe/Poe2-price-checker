//! What the campaign tracker reads from the game: the bonuses of the
//! passive tree's ring (`PassiveSkillQuestStaticRewards`, with each
//! bonus's passive skill and its stats), the rewards of weapon set passive
//! skill points (`QuestStaticRewards`), the quest items (`QuestItems`, and
//! the quest log's steps that name them, `QuestStates`), and the areas.
//!
//! The layouts were worked out on 1.0's tables (`dat`); each read checks
//! known rows first, so a patch that moves a column fails clearly.

use std::collections::{BTreeMap, HashMap};

use pricer_core::campaign::{Area, Bonus, BonusOption, Book, CampaignData, QuestItem, areas_named};
use pricer_core::craft::desc::{self, Descriptions, Value};
use pricer_core::trade::plain_text;

use crate::dat::Dat;
use crate::{Error, GameFiles, tables};

pub const RING: &str = "Data/Balance/PassiveSkillQuestStaticRewards.datc64";
pub const PASSIVES: &str = "Data/Balance/PassiveSkills.datc64";
pub const STATS: &str = "Data/Balance/Stats.datc64";
pub const STATIC_REWARDS: &str = "Data/Balance/QuestStaticRewards.datc64";
pub const FLAGS: &str = "Data/Balance/QuestFlags.datc64";
pub const ITEMS: &str = "Data/Balance/QuestItems.datc64";
pub const BASE_ITEMS: &str = "Data/Balance/BaseItemTypes.datc64";
pub const STRINGS: &str = "Data/Balance/ClientStrings.datc64";
pub const QUESTS: &str = "Data/Balance/Quest.datc64";
pub const STATES: &str = "Data/Balance/QuestStates.datc64";
pub const PASSIVE_DESCRIPTIONS: &str = "Data/StatDescriptions/passive_skill_stat_descriptions.csd";
pub const STAT_DESCRIPTIONS: &str = "Data/StatDescriptions/stat_descriptions.csd";

/// The files [`read`] needs.
pub const FILES: &[&str] = &[
    tables::WORLD_AREAS,
    RING,
    PASSIVES,
    STATS,
    STATIC_REWARDS,
    FLAGS,
    ITEMS,
    BASE_ITEMS,
    STRINGS,
    QUESTS,
    STATES,
    PASSIVE_DESCRIPTIONS,
    STAT_DESCRIPTIONS,
];

/// The passive skills of the ring are named for the quest flag that grants
/// them: `QuestFlagRewardPassive<flag>`, padded with `_` to keep ids apart.
const RING_PREFIX: &str = "QuestFlagRewardPassive";

/// Where each weapon set point reward is, by its quest flag. The tables
/// say which flags give points, and which item, but not where: these hints
/// are written from the quests' own text (`QuestStates`) and the 1.0
/// campaign. A flag not here still shows, with its item's name.
const BOOK_HINTS: &[(&str, u32, &str)] = &[
    (
        "CrowbellSkillBookUsed",
        1,
        "Defeat the Crowbell in the Hunting Grounds",
    ),
    (
        "UnaSkillBookUsed",
        1,
        "Find Una's lute in Ogham Farmlands and bring it to Una in Clearfell Encampment",
    ),
    (
        "SerpentClanCasterBossDropUsed",
        2,
        "Defeat Kabala, Constrictor Queen, in Keth",
    ),
    (
        "FinalLetterSkillBookUsed",
        2,
        "Take the Final Letter found in Deshar to Shambrin at the Ardura Caravan",
    ),
    (
        "QuadrillaBossSkillBookUsed",
        3,
        "Defeat Mighty Silverfist in the Jungle Ruins",
    ),
    (
        "SacrificialHeartDestroyed",
        3,
        "Sacrifice a Sacrificial Heart at the altar in Aggorat, with the Sacrificial Dagger in your inventory",
    ),
    (
        "A4BlindBeastSkillBookUsed",
        4,
        "Defeat the Blind Beast on the Isle of Kin (the Mist-shrouded Tome)",
    ),
    (
        "A4Tattoo4Used",
        4,
        "Give Navali the Silver Coin in the Halls of the Dead and complete the Trial of the Ancestors (the Tattoo of Hinekora)",
    ),
    (
        "CyclopsBoss-InterludePart1SkillBookUsed",
        5,
        "Defeat Thrax in the Grand Arena and bring Veronica back (Dear Veronica)",
    ),
    (
        "DwarvenPipeBoss-InterludePart2SkillBookUsed",
        5,
        "Defeat Armando, the Showman, in the Den of Pleasure (Pleasure and Pain)",
    ),
    (
        "Oriana-InterludePart3SkillBookUsed",
        6,
        "Defeat Oriana in Oriana's Dream",
    ),
    (
        "BeastKilled-InterludeFinalSkillBookUsed",
        6,
        "Defeat the Beast in the Nexus of Nightmare",
    ),
    (
        "LogbookQuestRune1Used",
        0,
        "Complete Expedition Remnant encounters near the Ruins of Kingsmarch (Olroth's Boon)",
    ),
];

/// Quest items that lead to a reward without the tables saying so (their
/// flags aren't the reward's): the item's id, and the bonus or book.
const ITEM_REWARDS: &[(&str, &str)] = &[
    ("Lute", "UnaSkillBookUsed"),
    ("SuicideNote", "FinalLetterSkillBookUsed"),
    ("MedallionSerpentClan", "QuestFlagRewardPassiveMedallion"),
    ("MedallionHyenaClan", "QuestFlagRewardPassiveMedallion"),
    ("MedallionCombined", "QuestFlagRewardPassiveMedallion"),
    ("SnakeLadyPotion", "QuestFlagRewardPassiveSnakeLadyPotion_"),
    ("SacrificialHeart", "SacrificialHeartDestroyed"),
    ("AggoratDagger", "SacrificialHeartDestroyed"),
    ("GreatWhiteOneDrop", "QuestFlagRewardPassiveAct4Totem"),
    ("BlankTattoo1", "QuestFlagRewardPassiveTattoo1_"),
    ("BlankTattoo2", "QuestFlagRewardPassiveTattoo2"),
    ("BlankTattoo3", "QuestFlagRewardPassiveTattoo3"),
    ("BlankTattoo4", "A4Tattoo4Used"),
    ("CyclopsBossDrop", "CyclopsBoss-InterludePart1SkillBookUsed"),
];

/// Reads it all from the install (`files` opened for [`FILES`]).
pub fn read(files: &GameFiles) -> Result<CampaignData, Error> {
    read_with(&|path| files.read(path))
}

/// Reads it all through `read` (a path to the file's bytes).
pub fn read_with(read: &dyn Fn(&str) -> Result<Vec<u8>, Error>) -> Result<CampaignData, Error> {
    let dat = |path: &str| -> Result<Dat, Error> {
        let name = path.rsplit('/').next().unwrap_or(path);
        Dat::parse(read(path)?, name)
    };
    let names = |d: &Dat, col: usize| -> Result<Vec<String>, Error> {
        (0..d.rows()).map(|r| d.string(r, col)).collect()
    };
    let areas: Vec<Area> = tables::areas(&dat(tables::WORLD_AREAS)?)?
        .into_iter()
        .filter(|a| (1..=6).contains(&a.act) && is_campaign_area(&a.id) && !a.name.starts_with('['))
        .map(|a| Area {
            id: a.id,
            name: a.name,
            act: a.act,
            town: a.town,
        })
        .collect();
    let stats = names(&dat(STATS)?, 0)?;
    let flags = names(&dat(FLAGS)?, 0)?;
    let mut text = utf16(&read(PASSIVE_DESCRIPTIONS)?);
    text.push('\n');
    text.push_str(&utf16(&read(STAT_DESCRIPTIONS)?));
    let passives = dat(PASSIVES)?;
    let ring = dat(RING)?;
    let used: Vec<String> = ring_stats(&ring, &passives, &stats)?;
    let descriptions = Descriptions::new(desc::parse(&text, |s| used.iter().any(|u| u == s)));
    let bonuses = bonuses(&ring, &passives, &stats, &descriptions, &areas)?;
    let books = books(&dat(STATIC_REWARDS)?, &flags, &areas)?;
    let bases = dat(BASE_ITEMS)?;
    let strings = names(&dat(STRINGS)?, 8)?;
    let items = quest_items(
        &dat(ITEMS)?,
        &dat(QUESTS)?,
        &dat(STATES)?,
        &bases,
        &flags,
        &strings,
        &bonuses,
        &books,
        &areas,
    )?;
    let mut data = CampaignData {
        areas,
        bonuses,
        books,
        items,
    };
    name_books(&mut data);
    Ok(data)
}

/// `G1_4`, `G3_town`: a campaign area (not a world map, a hideout or a
/// league's area).
fn is_campaign_area(id: &str) -> bool {
    id.strip_prefix('G')
        .and_then(|r| r.split_once('_'))
        .is_some_and(|(act, rest)| act.parse::<u32>().is_ok() && rest != "WorldMap")
}

fn changed(dat: &Dat, what: &str) -> Error {
    Error::Format(format!(
        "{}: {what}; the game changed this table, so it isn't read",
        dat.name()
    ))
}

fn utf16(bytes: &[u8]) -> String {
    let body = bytes.strip_prefix(&[0xFF, 0xFE]).unwrap_or(bytes);
    let units: Vec<u16> = body
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    String::from_utf16_lossy(&units)
}

/// A passive skill (`PassiveSkills`: id 0, stats 16 (a list), their values
/// 32/36/40/44, its place in the tree 48 (u16), name 50).
struct Passive {
    id: String,
    name: String,
    hash: u32,
    stats: Vec<(String, i64)>,
}

fn passive(passives: &Dat, row: usize, stats: &[String]) -> Result<Passive, Error> {
    let ids = passives.row_refs(row, 16)?;
    let mut list = Vec::new();
    for (i, s) in ids.iter().take(4).enumerate() {
        let id = stats
            .get(*s)
            .cloned()
            .ok_or_else(|| changed(passives, "a stat out of range"))?;
        list.push((id, i64::from(passives.i32(row, 32 + 4 * i)?)));
    }
    Ok(Passive {
        id: passives.string(row, 0)?,
        name: passives.string(row, 50)?,
        hash: passives.i32(row, 48)?.cast_unsigned() & 0xFFFF,
        stats: list,
    })
}

/// The stats the ring's passives have (to keep only their descriptions).
fn ring_stats(ring: &Dat, passives: &Dat, stats: &[String]) -> Result<Vec<String>, Error> {
    let mut out = Vec::new();
    for row in 0..ring.rows() {
        if let Some(p) = ring.row_ref(row, 0)? {
            out.extend(
                passive(passives, p, stats)?
                    .stats
                    .into_iter()
                    .map(|(s, _)| s),
            );
        }
    }
    Ok(out)
}

/// `PassiveSkillQuestStaticRewards`: the passive 0 (a row), the unlock text
/// 32 ("Unlocked in Act 1"), the hint 56, the icon 65, the choice it is an
/// option of 73 (a passive). A passive with no stats heads a choice: the
/// options are the rows that name it, or whose icon extends its icon (the
/// Clan Relics, the Goddess of Justice name none).
fn bonuses(
    ring: &Dat,
    passives: &Dat,
    stats: &[String],
    descriptions: &Descriptions,
    areas: &[Area],
) -> Result<Vec<Bonus>, Error> {
    struct Row {
        passive: usize,
        p: Passive,
        unlock: String,
        hint: String,
        icon: String,
        parent: Option<usize>,
    }
    let mut rows = Vec::new();
    for row in 0..ring.rows() {
        let Some(p) = ring.row_ref(row, 0)? else {
            continue;
        };
        rows.push(Row {
            passive: p,
            p: passive(passives, p, stats)?,
            unlock: ring.string(row, 32)?,
            hint: ring.string(row, 56)?,
            icon: ring.string(row, 65)?,
            parent: ring.row_ref(row, 73)?,
        });
    }
    let known = rows
        .iter()
        .find(|r| r.p.name == "Head of the Winter Wolf")
        .ok_or_else(|| changed(ring, "no Head of the Winter Wolf"))?;
    if known.hint != "Find Beira in Clearfell" || known.unlock != "Unlocked in Act 1" {
        return Err(changed(
            ring,
            "the Head of the Winter Wolf doesn't read as Beira's, in act 1",
        ));
    }
    // GGG's character answer lists it by this (`passives.hashes`).
    if known.p.hash != 34570 {
        return Err(changed(
            passives,
            "the Head of the Winter Wolf's place in the tree isn't 34570",
        ));
    }
    let lines = |p: &Passive| -> Vec<String> {
        let values: Vec<(&str, Value)> = p
            .stats
            .iter()
            .map(|(s, v)| (s.as_str(), Value::fixed(*v)))
            .collect();
        descriptions
            .lines(&values)
            .0
            .iter()
            .map(|l| plain_text(l))
            .collect()
    };
    let mut out: Vec<Bonus> = Vec::new();
    // The choice each heading row's options go to, by passive row.
    let mut heads: HashMap<usize, usize> = HashMap::new();
    let mut last_head: Option<(usize, String)> = None;
    for r in &rows {
        let act = act_in(&r.unlock);
        let option = BonusOption {
            id: r.p.id.clone(),
            name: r.p.name.clone(),
            lines: lines(&r.p),
            hash: r.p.hash,
        };
        let head = r.parent.and_then(|p| heads.get(&p).copied()).or_else(|| {
            last_head
                .as_ref()
                .filter(|(_, icon)| !icon.is_empty() && r.icon.starts_with(icon.as_str()))
                .map(|(i, _)| *i)
        });
        if r.p.stats.is_empty() {
            heads.insert(r.passive, out.len());
            last_head = Some((out.len(), r.icon.clone()));
            out.push(Bonus {
                id: r.p.id.clone(),
                name: r.p.name.clone(),
                act,
                hint: r.hint.clone(),
                areas: areas_named(areas, &r.hint, act),
                options: Vec::new(),
                hash: r.p.hash,
            });
            continue;
        }
        match head {
            Some(i) => out[i].options.push(option),
            None => {
                last_head = None;
                out.push(Bonus {
                    id: r.p.id.clone(),
                    name: r.p.name.clone(),
                    act,
                    hint: r.hint.clone(),
                    areas: areas_named(areas, &r.hint, act),
                    options: vec![option],
                    hash: r.p.hash,
                });
            }
        }
    }
    out.retain(|b| !b.options.is_empty());
    if out
        .iter()
        .any(|b| b.options.iter().any(|o| o.lines.is_empty()))
    {
        return Err(changed(passives, "a ring bonus with no text"));
    }
    Ok(out)
}

/// "Unlocked in Act 3" is act 3; anything else (near the Ruins of
/// Kingsmarch) is after the campaign, 0.
fn act_in(unlock: &str) -> u32 {
    unlock
        .strip_prefix("Unlocked in Act ")
        .and_then(|a| a.trim().parse().ok())
        .unwrap_or(0)
}

/// `QuestStaticRewards`: the quest flag 0 (a row), the weapon set passive
/// skill points it gives 88.
fn books(rewards: &Dat, flags: &[String], areas: &[Area]) -> Result<Vec<Book>, Error> {
    let mut out = Vec::new();
    for row in 0..rewards.rows() {
        let points = rewards.i32(row, 88)?;
        let Some(flag) = rewards.row_ref(row, 0)?.and_then(|f| flags.get(f)) else {
            continue;
        };
        // The test rows ("SplitPointsTestFlag") give 30 and 6.
        if !(1..=2).contains(&points) || flag.contains("Test") {
            continue;
        }
        let (act, hint) = BOOK_HINTS
            .iter()
            .find(|(f, ..)| f == flag)
            .map_or((0, String::new()), |(_, act, hint)| {
                (*act, (*hint).to_owned())
            });
        out.push(Book {
            id: flag.clone(),
            item: String::new(),
            act,
            points: points as u32,
            areas: areas_named(areas, &hint, act),
            hint,
        });
    }
    if !out
        .iter()
        .any(|b| b.id == "UnaSkillBookUsed" && b.points == 2)
    {
        return Err(changed(rewards, "Una's book doesn't give 2 points"));
    }
    out.sort_by_key(|b| if b.act == 0 { u32::MAX } else { b.act });
    Ok(out)
}

/// `QuestItems`: the base item 0 (a row), the flag set while held 16, when
/// done 32, the help text 70 (a client string), the flag set when used 162.
/// `Quest`: id 0, act 8, name 12. `QuestStates`: the quest 0, its order 16
/// (the first step has the highest), the text 52, the items 190 (a list).
#[allow(clippy::too_many_arguments)]
fn quest_items(
    items: &Dat,
    quests: &Dat,
    states: &Dat,
    bases: &Dat,
    flags: &[String],
    strings: &[String],
    bonuses: &[Bonus],
    books: &[Book],
    areas: &[Area],
) -> Result<Vec<QuestItem>, Error> {
    let flag = |d: &Dat, row: usize, col: usize| -> Result<String, Error> {
        Ok(d.row_ref(row, col)?
            .and_then(|f| flags.get(f).cloned())
            .unwrap_or_default())
    };
    // The quest log's steps naming each item (by base item row): the quest
    // row, and each step's order and text.
    let mut steps: BTreeMap<usize, (usize, Vec<(i32, String)>)> = BTreeMap::new();
    for row in 0..states.rows() {
        let Some(quest) = states.row_ref(row, 0)? else {
            continue;
        };
        let act = quests.i32(quest, 8)?;
        if !(1..=6).contains(&act) {
            continue;
        }
        for base in states.row_refs(row, 190)? {
            let entry = steps.entry(base).or_insert((quest, Vec::new()));
            entry
                .1
                .push((states.i32(row, 16)?, states.string(row, 52)?));
        }
    }
    let una = (0..quests.rows())
        .find(|&r| quests.string(r, 0).is_ok_and(|id| id == "UnaLute"))
        .ok_or_else(|| changed(quests, "no UnaLute quest"))?;
    if quests.i32(una, 8)? != 1 || quests.string(una, 12)? != "The Lost Lute" {
        return Err(changed(
            quests,
            "UnaLute doesn't read as act 1's The Lost Lute",
        ));
    }
    // A ring passive's id, without the padding, by the flag it is named for.
    let ring_flag = |id: &str| -> Option<String> {
        id.strip_prefix(RING_PREFIX)
            .map(|f| f.trim_end_matches('_').to_owned())
    };
    let options: Vec<(String, &Bonus)> = bonuses
        .iter()
        .flat_map(|b| {
            b.options
                .iter()
                .filter_map(move |o| Some((ring_flag(&o.id)?, b)))
        })
        .chain(bonuses.iter().filter_map(|b| Some((ring_flag(&b.id)?, b))))
        .collect();
    let mut out: Vec<QuestItem> = Vec::new();
    // Reward items not in the quest log: one per reward option (the last
    // row is the current campaign's), by key.
    let mut reward_items: BTreeMap<String, QuestItem> = BTreeMap::new();
    let mut saw_lute = false;
    for row in 0..items.rows() {
        let Some(base) = items.row_ref(row, 0)? else {
            continue;
        };
        let name = bases.string(base, 32)?;
        let held = flag(items, row, 16)?;
        if name.is_empty() || name.starts_with('[') || held.contains("Interlude") {
            continue;
        }
        let id = bases
            .string(base, 0)?
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_owned();
        let done = flag(items, row, 32)?;
        let used = flag(items, row, 162)?;
        let help = items
            .row_ref(row, 70)?
            .and_then(|s| strings.get(s))
            .map(|s| plain_text(s))
            .unwrap_or_default();
        let option = [&used, &done]
            .into_iter()
            .find_map(|f| options.iter().find(|(o, _)| !f.is_empty() && o == f));
        let book = books.iter().find(|b| b.id == done || b.id == used);
        // Said by hand: the bonus or book, if this campaign has it.
        let named = ITEM_REWARDS
            .iter()
            .find(|(i, _)| *i == id)
            .and_then(|(_, r)| {
                let bonus = bonuses
                    .iter()
                    .find(|b| b.id == *r)
                    .map(|b| (b.act, &b.hint));
                let book = books.iter().find(|b| b.id == *r).map(|b| (b.act, &b.hint));
                bonus
                    .or(book)
                    .map(|(act, hint)| ((*r).to_owned(), act, hint.clone()))
            });
        let reward = named
            .as_ref()
            .map(|(r, ..)| r.clone())
            .or_else(|| option.map(|(_, b)| b.id.clone()))
            .or_else(|| book.map(|b| b.id.clone()));
        if id == "Lute" {
            saw_lute = held == "UnaLuteQuestHaveLute";
        }
        match steps.get(&base) {
            Some((quest, list)) => {
                let act = quests.i32(*quest, 8)? as u32;
                let first = list.iter().max_by_key(|(o, _)| *o).map(|(_, t)| t.clone());
                let last = list.iter().min_by_key(|(o, _)| *o).map(|(_, t)| t.clone());
                let find = first.unwrap_or_default();
                let then = last.filter(|l| *l != find).unwrap_or_else(|| help.clone());
                out.push(QuestItem {
                    id,
                    name,
                    act,
                    quest: quests.string(*quest, 12)?,
                    areas: areas_named(areas, &format!("{find} {then}"), act),
                    find,
                    then,
                    reward,
                });
            }
            None => {
                // A choice's own items (each Venom Draught, each Tattoo) are
                // the choice itself: the item that leads to it is shown.
                let (key, act, hint) = match (&named, option, book) {
                    (Some((_, act, hint)), ..) => (id.clone(), *act, hint.clone()),
                    (None, Some((flag, b)), _) if !b.is_choice() => {
                        (flag.clone(), b.act, b.hint.clone())
                    }
                    (None, None, Some(b)) => (b.id.clone(), b.act, b.hint.clone()),
                    _ => continue,
                };
                reward_items.insert(
                    key,
                    QuestItem {
                        id,
                        name,
                        act,
                        quest: String::new(),
                        areas: areas_named(areas, &format!("{hint} {help}"), act),
                        find: hint,
                        then: help,
                        reward,
                    },
                );
            }
        }
    }
    if !saw_lute {
        return Err(changed(
            items,
            "Una's Lute doesn't read as held for its quest",
        ));
    }
    out.extend(reward_items.into_values());
    // Each book's item, by the flag it sets.
    out.sort_by_key(|i| if i.act == 0 { u32::MAX } else { i.act });
    Ok(out)
}

/// The item each book reward is (from the quest items read): the one
/// that says it gives the points (not the Silver Coin it is traded for).
fn name_books(data: &mut CampaignData) {
    for book in &mut data.books {
        let of_book = |i: &&QuestItem| i.reward.as_deref() == Some(&book.id);
        if let Some(item) = data
            .items
            .iter()
            .rev()
            .filter(of_book)
            .find(|i| i.then.contains("Weapon Set Passive Skill Point"))
            .or_else(|| data.items.iter().rev().find(of_book))
        {
            book.item.clone_from(&item.name);
        }
        if book.hint.is_empty() {
            book.hint = format!("Use the {}", book.item);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlock_text_gives_the_act() {
        assert_eq!(act_in("Unlocked in Act 3"), 3);
        assert_eq!(act_in("Unlocked near the Ruins of Kingsmarch"), 0);
    }

    #[test]
    fn campaign_areas_are_told_from_the_rest() {
        assert!(is_campaign_area("G1_4") && is_campaign_area("G3_town"));
        assert!(!is_campaign_area("G1_WorldMap"));
        assert!(!is_campaign_area("HideoutFelled") && !is_campaign_area("MapSpiderWoods"));
    }

    /// The real tables, when a folder of them is given (`POE2_PRICER_TABLES`:
    /// the files by their lowercased names, as `game-files --extract` writes
    /// them). Run by hand: `cargo test -p pricer-bundle campaign -- --ignored
    /// --nocapture`.
    #[test]
    #[ignore]
    fn the_installed_tables_read() {
        let dir = std::path::PathBuf::from(std::env::var("POE2_PRICER_TABLES").unwrap());
        let read = |path: &str| -> Result<Vec<u8>, Error> {
            let name = path.rsplit('/').next().unwrap().to_lowercase();
            let file = [dir.join(&name), dir.join("statdescriptions").join(&name)]
                .into_iter()
                .find(|f| f.is_file())
                .unwrap_or_else(|| dir.join(&name));
            std::fs::read(&file).map_err(|e| Error::Io {
                path: file,
                source: e,
            })
        };
        let data = read_with(&read).unwrap();
        // A real character's passives (GGG's answer, 2026-12-15): the act 1
        // bonuses used, among tree nodes.
        let hashes = [
            5655, 7576, 10364, 11604, 12237, 12925, 16387, 17088, 17386, 33866, 34570, 36479,
            36778, 40462, 41601, 42857, 44360, 46213, 49220, 51741, 55982, 56045, 58915, 61196,
            64667,
        ];
        let used = pricer_core::campaign::used_rewards(&data, &hashes);
        let names: Vec<&str> = data
            .bonuses
            .iter()
            .filter(|b| used.contains_key(&b.id))
            .map(|b| b.name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "Head of the Winter Wolf",
                "Gembloom Skull",
                "Candlemass' Essence"
            ]
        );
        for b in &data.bonuses {
            println!("bonus act {} {} [{}] {:?}", b.act, b.name, b.hint, b.areas);
            for o in &b.options {
                println!("    {} {:?}", o.name, o.lines);
            }
        }
        for b in &data.books {
            println!(
                "book act {} {} x{} [{}] {:?}",
                b.act, b.item, b.points, b.hint, b.areas
            );
        }
        for i in &data.items {
            println!(
                "item act {} {} ({}) [{}] -> [{}] {:?} {:?}",
                i.act, i.name, i.quest, i.find, i.then, i.areas, i.reward
            );
        }
        assert_eq!(data.books.iter().map(|b| b.points).sum::<u32>(), 25);
    }
}
