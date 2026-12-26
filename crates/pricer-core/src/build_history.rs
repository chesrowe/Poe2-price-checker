//! The build history: what the character was at each import, how strong it
//! was, and what changed between any two of them.
//!
//! Every import from GGG that finds the character changed is kept whole, as
//! the build's own text, not only as the few numbers the chart draws. Two
//! things need that. The numbers can be worked out again: the app learns to
//! count another mechanic nearly every day, and a chart of what it said at
//! the time would mostly show the app changing, not the character. And two
//! dates can be compared in full, item by item. (It also leaves what a
//! report about the season, or about a patch, would want to ask later.)
//!
//! Pure: `crate::pob` reads the gear, this reads the gems and passives, and
//! pricer-app keeps the files and has Path of Building work out the numbers.

use std::collections::{BTreeMap, BTreeSet};

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use serde::{Deserialize, Serialize};

use crate::pob::{PobError, PobItem};

/// What makes a character what it is, out of a build's text: not PoB's
/// numbers, nor its window's state, which differ from save to save.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    pub level: u32,
    pub class: Option<String>,
    pub ascendancy: Option<String>,
    /// Who it is, as PoB names a character ([`crate::pob::Build`]).
    pub character: Option<String>,
    pub league: Option<String>,
    /// The gear worn by slot, and the jewels ([`JEWEL`]). Slots of a kind
    /// (rings, charms) share one name and are in a set order: a ring moved
    /// to the other hand is no change to the character.
    pub gear: Vec<(String, PobItem)>,
    pub skills: Vec<Skill>,
    pub passives: BTreeSet<u32>,
    /// PoB's own numbers when the text was written, to show until they are
    /// worked out again.
    pub toughness: Option<f64>,
}

/// What a jewel's slot is called: which socket it is in only matters to the
/// tree window.
pub const JEWEL: &str = "Jewel";

/// A skill gem and its supports.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Skill {
    pub name: String,
    pub level: u32,
    pub quality: u32,
    pub supports: Vec<String>,
}

fn attribute(e: &BytesStart<'_>, key: &str) -> Option<String> {
    let a = e.try_get_attribute(key).ok()??;
    let value = a
        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
        .ok()?;
    Some(value.into_owned())
}

/// `Ring 2` is a `Ring`: the slots that are alike, and so interchangeable.
/// The weapon slots aren't: which set a weapon is in matters.
fn slot_kind(slot: &str) -> &str {
    let bare = slot.trim_end_matches(|c: char| c.is_ascii_digit()).trim();
    match bare {
        "Ring" | "Charm" | "Flask" | "Prospero's Coin" => bare,
        _ => slot,
    }
}

/// Reads a build's text.
pub fn facts(xml: &str) -> Result<Facts, PobError> {
    let build = crate::pob::read(xml)?;
    let mut gear: Vec<(String, PobItem)> = build
        .sets
        .iter()
        .find(|s| s.id == build.active_set)
        .or(build.sets.first())
        .into_iter()
        .flat_map(|s| &s.slots)
        .filter_map(|(slot, id)| {
            let item = build.items.get(id)?.clone();
            Some((slot_kind(slot).to_owned(), item))
        })
        .collect();

    // The gems, the passives and the jewels' sockets, which `pob::read`
    // has no use for. Only the set and the tree in use count.
    let mut reader = Reader::from_str(xml);
    let mut skill_sets: Vec<(u32, Vec<Skill>)> = Vec::new();
    let mut trees: Vec<(BTreeSet<u32>, Vec<u32>)> = Vec::new();
    let (mut skill_set, mut tree) = (1u32, 1usize);
    // The group being read: its skill, and supports met before it.
    let mut group: Option<(Option<Skill>, Vec<String>)> = None;
    let mut league = None;
    loop {
        let event = reader
            .read_event()
            .map_err(|e| PobError::Xml(e.to_string()))?;
        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let num = |k| attribute(e, k).and_then(|v| v.parse::<u32>().ok());
                match e.name().as_ref() {
                    b"Skills" => skill_set = num("activeSkillSet").unwrap_or(1),
                    b"SkillSet" => {
                        let id = num("id").unwrap_or(skill_sets.len() as u32 + 1);
                        skill_sets.push((id, Vec::new()));
                    }
                    b"Skill" if matches!(event, Event::Start(_)) => {
                        // Switched off is as good as not there.
                        if attribute(e, "enabled").as_deref() != Some("false") {
                            group = Some((None, Vec::new()));
                        }
                    }
                    b"Gem" => gem(e, group.as_mut()),
                    b"Tree" => tree = num("activeSpec").unwrap_or(1) as usize,
                    b"Spec" => {
                        let nodes = attribute(e, "nodes").unwrap_or_default();
                        let ids = nodes.split(',').filter_map(|n| n.trim().parse().ok());
                        trees.push((ids.collect(), Vec::new()));
                    }
                    b"Socket" => {
                        if let (Some((_, jewels)), Some(id)) = (trees.last_mut(), num("itemId")) {
                            jewels.push(id);
                        }
                    }
                    b"Import" => {
                        league = attribute(e, "lastLeague").filter(|l| !l.trim().is_empty());
                    }
                    _ => {}
                }
            }
            Event::End(e) if e.name().as_ref() == b"Skill" => {
                if let Some((Some(mut skill), supports)) = group.take()
                    && let Some((_, skills)) = skill_sets.last_mut()
                {
                    skill.supports = supports;
                    skill.supports.sort();
                    skills.push(skill);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let at = skill_sets.iter().position(|(id, _)| *id == skill_set);
    let mut skills = match at {
        Some(at) => skill_sets.swap_remove(at).1,
        None => skill_sets
            .into_iter()
            .next()
            .map(|s| s.1)
            .unwrap_or_default(),
    };
    skills.sort();
    let tree = tree.saturating_sub(1).min(trees.len().saturating_sub(1));
    let (passives, jewels) = trees.into_iter().nth(tree).unwrap_or_default();
    for id in jewels {
        if let Some(item) = build.items.get(&id) {
            gear.push((JEWEL.to_owned(), item.clone()));
        }
    }
    // By slot, and alike slots by what is in them.
    gear.sort_by_cached_key(|(slot, item)| {
        let lines: Vec<String> = item.lines().map(str::to_owned).collect();
        (slot.clone(), item.title(), lines)
    });
    Ok(Facts {
        level: build.level.unwrap_or(0),
        class: build.class,
        ascendancy: build.ascendancy,
        character: build.character_hash,
        league,
        gear,
        skills,
        passives,
        toughness: build.stats.get("TotalEHP").copied(),
    })
}

/// One gem of a group: its first that is no support is the skill.
fn gem(e: &BytesStart<'_>, group: Option<&mut (Option<Skill>, Vec<String>)>) {
    let Some((skill, supports)) = group else {
        return;
    };
    if attribute(e, "enabled").as_deref() == Some("false") {
        return;
    }
    let Some(name) = attribute(e, "nameSpec").filter(|n| !n.is_empty()) else {
        return;
    };
    let num = |k| attribute(e, k).and_then(|v| v.parse().ok()).unwrap_or(0);
    if attribute(e, "gemId").is_some_and(|id| id.contains("/SupportGem")) {
        supports.push(name);
    } else if skill.is_none() {
        *skill = Some(Skill {
            name,
            level: num("level"),
            quality: num("quality"),
            supports: Vec::new(),
        });
    }
}

impl Facts {
    /// The same character still: nothing to keep a second time. PoB's
    /// numbers don't count: they move with every PoB version.
    pub fn same(&self, other: &Facts) -> bool {
        let but_numbers = Facts {
            toughness: other.toughness,
            ..self.clone()
        };
        but_numbers == *other
    }
}

/// Something that differs between two of a character's builds.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    Level {
        from: u32,
        to: u32,
    },
    Ascendancy {
        to: String,
    },
    /// One item for another, or into or out of an empty slot.
    Item {
        slot: String,
        was: Option<String>,
        now: Option<String>,
    },
    /// The same item, worked on: a rune put in, a mod added.
    Reworked {
        slot: String,
        item: String,
        gone: Vec<String>,
        new: Vec<String>,
    },
    SkillNew {
        skill: String,
    },
    SkillGone {
        skill: String,
    },
    /// A skill kept, with another level, quality or supports.
    Skill {
        skill: String,
        level: Option<(u32, u32)>,
        quality: Option<(u32, u32)>,
        gone: Vec<String>,
        new: Vec<String>,
    },
    Passives {
        taken: Vec<u32>,
        refunded: Vec<u32>,
    },
}

/// What is in `a` and not in `b`, each as often as it is there more.
fn beyond<T: PartialEq + Clone>(a: &[T], b: &[T]) -> Vec<T> {
    let mut rest: Vec<&T> = b.iter().collect();
    a.iter()
        .filter(|x| match rest.iter().position(|r| r == x) {
            Some(at) => {
                rest.swap_remove(at);
                false
            }
            None => true,
        })
        .cloned()
        .collect()
}

/// What changed from `a` to `b`, the gear first: it is what most changes
/// are, and what's looked for.
pub fn changes(a: &Facts, b: &Facts) -> Vec<Change> {
    let mut out = Vec::new();
    if a.level != b.level {
        out.push(Change::Level {
            from: a.level,
            to: b.level,
        });
    }
    if a.ascendancy != b.ascendancy
        && let Some(to) = &b.ascendancy
    {
        out.push(Change::Ascendancy { to: to.clone() });
    }
    gear_changes(a, b, &mut out);
    skill_changes(a, b, &mut out);
    let taken: Vec<u32> = b.passives.difference(&a.passives).copied().collect();
    let refunded: Vec<u32> = a.passives.difference(&b.passives).copied().collect();
    if !taken.is_empty() || !refunded.is_empty() {
        out.push(Change::Passives { taken, refunded });
    }
    out
}

fn gear_changes(a: &Facts, b: &Facts, out: &mut Vec<Change>) {
    let mut gone = beyond(&a.gear, &b.gear);
    let new = beyond(&b.gear, &a.gear);
    for (slot, item) in new {
        let title = item.title();
        // The item it was, before the one it took the place of.
        let same = gone
            .iter()
            .position(|(s, i)| *s == slot && i.title() == title);
        if let Some(at) = same {
            let (_, was) = gone.remove(at);
            let lines = |i: &PobItem| i.lines().map(str::to_owned).collect::<Vec<_>>();
            let mut gone_lines = beyond(&lines(&was), &lines(&item));
            let mut new_lines = beyond(&lines(&item), &lines(&was));
            if was.quality != item.quality {
                let of = |q: Option<u32>| format!("{}% quality", q.unwrap_or(0));
                gone_lines.push(of(was.quality));
                new_lines.push(of(item.quality));
            }
            if item.corrupted && !was.corrupted {
                new_lines.push("Corrupted".to_owned());
            }
            // Only PoB's reading of it (an armour value) moved.
            if gone_lines.is_empty() && new_lines.is_empty() {
                continue;
            }
            out.push(Change::Reworked {
                slot,
                item: title,
                gone: gone_lines,
                new: new_lines,
            });
            continue;
        }
        let at = gone.iter().position(|(s, i)| {
            // Not one that is still worn, reworked: that is its own change.
            *s == slot
                && !b
                    .gear
                    .iter()
                    .any(|(bs, bi)| bs == s && bi.title() == i.title())
        });
        out.push(Change::Item {
            slot,
            was: at.map(|at| gone.remove(at).1.title()),
            now: Some(title),
        });
    }
    for (slot, item) in gone {
        out.push(Change::Item {
            slot,
            was: Some(item.title()),
            now: None,
        });
    }
}

fn skill_changes(a: &Facts, b: &Facts, out: &mut Vec<Change>) {
    let mut gone = beyond(&a.skills, &b.skills);
    let mut fresh = Vec::new();
    for skill in beyond(&b.skills, &a.skills) {
        let Some(at) = gone.iter().position(|s| s.name == skill.name) else {
            fresh.push(skill.name);
            continue;
        };
        let was = gone.remove(at);
        let moved = |from, to| (from != to).then_some((from, to));
        out.push(Change::Skill {
            level: moved(was.level, skill.level),
            quality: moved(was.quality, skill.quality),
            gone: beyond(&was.supports, &skill.supports),
            new: beyond(&skill.supports, &was.supports),
            skill: skill.name,
        });
    }
    out.extend(fresh.into_iter().map(|skill| Change::SkillNew { skill }));
    out.extend(
        gone.into_iter()
            .map(|s| Change::SkillGone { skill: s.name }),
    );
}

/// `2 passives`.
fn count(n: usize, what: &str) -> String {
    match n {
        1 => format!("1 {what}"),
        n => format!("{n} {what}s"),
    }
}

/// The changes in a few words, for a line of the list: `Level 92, new Ring,
/// Viper Strike changed, 2 passives taken`. Many of a kind are counted: two
/// builds a week apart gave a line of thirty names, and the comparison has
/// them all.
pub fn gist(changes: &[Change]) -> String {
    let mut parts: Vec<String> = Vec::new();
    // Two new rings are one "new Ring" said once.
    let mut add = |part: String| {
        if !parts.contains(&part) {
            parts.push(part);
        }
    };
    const NAMED: usize = 3;
    let of = |test: fn(&Change) -> bool| changes.iter().filter(|c| test(c)).count();
    let items = of(|c| matches!(c, Change::Item { .. } | Change::Reworked { .. }));
    let skills = of(|c| {
        matches!(
            c,
            Change::Skill { .. } | Change::SkillNew { .. } | Change::SkillGone { .. }
        )
    });
    for c in changes {
        match c {
            Change::Item { .. } | Change::Reworked { .. } if items > NAMED => {
                add(format!("{items} items new or changed"));
            }
            Change::Skill { .. } | Change::SkillNew { .. } | Change::SkillGone { .. }
                if skills > NAMED =>
            {
                add(format!("{skills} skills new or changed"));
            }
            Change::Level { to, .. } => add(format!("level {to}")),
            Change::Ascendancy { to } => add(to.clone()),
            Change::Item {
                slot, now: Some(_), ..
            } => add(format!("new {slot}")),
            Change::Item { slot, .. } => add(format!("{slot} taken off")),
            Change::Reworked { slot, .. } => add(format!("{slot} improved or changed")),
            Change::SkillNew { skill } => add(format!("{skill} added")),
            Change::SkillGone { skill } => add(format!("{skill} removed")),
            Change::Skill { skill, .. } => add(format!("{skill} changed")),
            Change::Passives { taken, refunded } => {
                if !taken.is_empty() {
                    add(format!("{} taken", count(taken.len(), "passive")));
                }
                if !refunded.is_empty() {
                    add(format!("{} refunded", count(refunded.len(), "passive")));
                }
            }
        }
    }
    let text = parts.join(", ");
    // A sentence of its own.
    let mut letters = text.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => text,
    }
}

/// `xml` with the settings (PoB's Configuration tab) of `from`.
///
/// The settings say how to count, not what the character was: a box ticked
/// today would otherwise make a jump on the chart at today's date. Either
/// without settings: `xml` as it is.
pub fn with_settings_of(xml: &str, from: &str) -> String {
    match (settings(xml), settings(from)) {
        (Some(at), Some(new)) => {
            format!("{}{}{}", &xml[..at.start], &from[new], &xml[at.end..])
        }
        _ => xml.to_owned(),
    }
}

/// Where the settings are in a build's text.
fn settings(xml: &str) -> Option<std::ops::Range<usize>> {
    const END: &str = "</Config>";
    let start = xml.find("<Config ").or_else(|| xml.find("<Config>"))?;
    let end = start + xml[start..].find(END)? + END.len();
    Some(start..end)
}

/// The settings alone, for telling whether they changed.
pub fn settings_text(xml: &str) -> &str {
    settings(xml).map_or("", |at| &xml[at])
}

/// The numbers worked out for one entry, and by what.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Measure {
    /// Path of Building's version, the rotation, the settings and the skill
    /// in one word ([`Ruler::by`]): another one, and the number doesn't
    /// compare with today's.
    pub by: String,
    /// The app's version. Apart from `by`, as most releases change no
    /// number: see [`Ruler::settle`].
    pub app: String,
    /// Damage per second; none with `problem` saying why.
    pub damage: Option<f64>,
    /// PoB's effective hit pool.
    pub toughness: Option<f64>,
    pub problem: Option<String>,
}

impl Measure {
    /// The same numbers, but for rounding.
    fn agrees(&self, other: &Measure) -> bool {
        let near = |a: Option<f64>, b: Option<f64>| match (a, b) {
            (Some(a), Some(b)) => (a - b).abs() <= a.abs().max(b.abs()) * 1e-6,
            (None, None) => true,
            _ => false,
        };
        near(self.damage, other.damage) && near(self.toughness, other.toughness)
    }
}

/// The character at one import.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// When (unix seconds); its build's text is kept under this.
    pub at: u64,
    pub level: u32,
    pub ascendancy: Option<String>,
    pub league: Option<String>,
    /// What changed since the entry before ([`gist`]); empty for the first.
    pub changed: String,
    /// PoB's effective hit pool as it was imported.
    pub toughness: Option<f64>,
    /// Its numbers by what the damage is of: a skill rotation's name, or
    /// `main skill` for that skill's own.
    pub measures: BTreeMap<String, Measure>,
}

/// A character's history, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    pub name: String,
    pub entries: Vec<Entry>,
}

/// What the numbers are worked out by now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ruler {
    /// The rotation's name, or `main skill`.
    pub damage_of: String,
    pub by: String,
    pub app: String,
}

impl Ruler {
    /// Whether an entry's numbers are today's.
    pub fn fits(&self, entry: &Entry) -> bool {
        entry
            .measures
            .get(&self.damage_of)
            .is_some_and(|m| m.by == self.by && m.app == self.app)
    }

    /// The next entry to work out: the newest first, then the last of each
    /// day going back, then the rest. A day's last says what the day came
    /// to, and a rotation can take ten seconds and more an entry, so the
    /// chart has its shape long before every point is done.
    ///
    /// `day`: an entry's day, by the player's clock.
    pub fn next(&self, history: &History, day: impl Fn(u64) -> i64) -> Option<u64> {
        let newest_first = || history.entries.iter().rev();
        let mut seen = BTreeSet::new();
        newest_first()
            .filter(|e| seen.insert(day(e.at)))
            .find(|e| !self.fits(e))
            .or_else(|| newest_first().find(|e| !self.fits(e)))
            .map(|e| e.at)
    }

    /// Takes in the numbers worked out for the entry at `at`.
    ///
    /// When only the app is another version than the numbers there before,
    /// and it says the same, the other entries' numbers are taken as this
    /// version's too: the app is released several times a day, most of them
    /// changing no number, and working a season out again for each would
    /// keep the PC busy for nothing. Where it says something else, they
    /// stay old and are worked out again in turn.
    pub fn settle(&self, history: &mut History, at: u64, measure: Measure) {
        let Some(entry) = history.entries.iter_mut().find(|e| e.at == at) else {
            return;
        };
        let was = entry.measures.insert(self.damage_of.clone(), measure);
        let now = &entry.measures[&self.damage_of];
        let Some(was) = was.filter(|w| w.by == now.by && w.app != now.app && w.agrees(now)) else {
            return;
        };
        for m in history
            .entries
            .iter_mut()
            .filter_map(|e| e.measures.get_mut(&self.damage_of))
            .filter(|m| m.by == was.by && m.app == was.app)
        {
            m.app.clone_from(&self.app);
        }
    }
}

/// `at` (unix seconds, already moved to the player's clock) as a day count
/// and its date and time: `(20813, "26 Dec", "14:05")`.
pub fn day_and_time(at: i64) -> (i64, String, String) {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let day = at.div_euclid(86_400);
    let secs = at.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days, the year left out: a history is one
    // season's.
    let z = day + 719_468;
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let date = doy - (153 * mp + 2) / 5 + 1;
    let month = MONTHS[usize::try_from((mp + 2) % 12).unwrap_or(0)];
    (
        day,
        format!("{date} {month}"),
        format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUILD: &str = include_str!("../../../fixtures/pob/build.xml");

    fn read(xml: &str) -> Facts {
        facts(xml).unwrap()
    }

    #[test]
    fn a_build_reads_its_gear_gems_and_passives() {
        let f = read(BUILD);
        assert_eq!(f.level, 90);
        let slots: Vec<_> = f
            .gear
            .iter()
            .map(|(s, i)| (s.as_str(), i.title()))
            .collect();
        assert!(slots.contains(&("Gloves", "Grim Grasp, Cultist Gauntlets".into())));
        assert_eq!(slots.iter().filter(|(s, _)| *s == "Ring").count(), 2);
        assert!(
            f.skills
                .iter()
                .any(|s| s.name == "High Velocity Rounds" && s.level == 20)
        );
        // A tree and its jewels, and only the skills and tree in use.
        let more = BUILD.replace(
            "</PathOfBuilding2>",
            "<Tree activeSpec=\"2\"><Spec nodes=\"7\"/><Spec nodes=\"535,722\"><Sockets>\
             <Socket itemId=\"5\" nodeId=\"9\"/><Socket itemId=\"0\" nodeId=\"8\"/></Sockets></Spec>\
             </Tree></PathOfBuilding2>",
        );
        let f = read(&more);
        assert_eq!(f.passives, [535, 722].into());
        assert_eq!(f.gear.iter().filter(|(s, _)| s == JEWEL).count(), 1);
    }

    /// PoB writes its numbers and its window's state at every save, and a
    /// ring moved to the other hand is the same character.
    #[test]
    fn only_the_character_makes_a_new_entry() {
        let saved = BUILD
            .replace("value=\"2450\"", "value=\"2460\"")
            .replace("viewMode=\"ITEMS\"", "viewMode=\"TREE\"");
        assert!(read(BUILD).same(&read(&saved)));
        let swapped = BUILD
            .replace(
                "name=\"Ring 1\" itemId=\"22\"",
                "name=\"Ring 1\" itemId=\"5\"",
            )
            .replace(
                "name=\"Ring 2\" itemId=\"5\"",
                "name=\"Ring 2\" itemId=\"22\"",
            );
        assert_ne!(BUILD, swapped);
        assert!(read(BUILD).same(&read(&swapped)));
        assert!(!read(BUILD).same(&read(&BUILD.replace("level=\"90\"", "level=\"91\""))));
    }

    #[test]
    fn what_changed_is_told_by_what_it_is() {
        let after = BUILD
            .replace("level=\"90\"", "level=\"92\"")
            // One ring for another, and the gloves worked on.
            .replace(
                "name=\"Ring 1\" itemId=\"22\"",
                "name=\"Ring 1\" itemId=\"30\"",
            )
            .replace("+60 to maximum Life", "+80 to maximum Life");
        let (a, b) = (read(BUILD), read(&after));
        let found = changes(&a, &b);
        assert_eq!(
            found,
            [
                Change::Level { from: 90, to: 92 },
                Change::Reworked {
                    slot: "Gloves".into(),
                    item: "Grim Grasp, Cultist Gauntlets".into(),
                    gone: vec!["+60 to maximum Life".into()],
                    new: vec!["+80 to maximum Life".into()],
                },
                Change::Item {
                    slot: "Ring".into(),
                    was: Some("Doom Loop, Breach Ring".into()),
                    now: Some("Frostbound Band, Ruby Ring".into()),
                },
            ]
        );
        assert_eq!(
            gist(&found),
            "Level 92, Gloves improved or changed, new Ring"
        );
        assert!(changes(&b, &b).is_empty());
        assert_eq!(gist(&[]), "");
    }

    #[test]
    fn many_changes_of_a_kind_are_counted() {
        let new = |skill: &str| Change::SkillNew {
            skill: skill.into(),
        };
        let few = [new("A"), new("B"), new("C")];
        assert_eq!(gist(&few), "A added, B added, C added");
        let many = [new("A"), new("B"), new("C"), new("D")];
        assert_eq!(gist(&many), "4 skills new or changed");
    }

    #[test]
    fn gems_and_passives_are_compared_by_name_and_id() {
        let skill = |name: &str, level, supports: &[&str]| Skill {
            name: name.into(),
            level,
            quality: 0,
            supports: supports.iter().map(|s| (*s).to_owned()).collect(),
        };
        let a = Facts {
            skills: vec![
                skill("Shroud", 1, &[]),
                skill("Viper Strike", 19, &["Brutality I"]),
            ],
            passives: [1, 2, 3].into(),
            ..Facts::default()
        };
        let b = Facts {
            skills: vec![
                skill("Poison Trap", 1, &[]),
                skill("Viper Strike", 20, &["Heft"]),
            ],
            passives: [2, 3, 4, 5].into(),
            ..Facts::default()
        };
        let found = changes(&a, &b);
        assert_eq!(
            found[0],
            Change::Skill {
                skill: "Viper Strike".into(),
                level: Some((19, 20)),
                quality: None,
                gone: vec!["Brutality I".into()],
                new: vec!["Heft".into()],
            }
        );
        assert_eq!(
            gist(&found),
            "Viper Strike changed, Poison Trap added, Shroud removed, 2 passives taken, \
             1 passive refunded"
        );
    }

    #[test]
    fn an_old_build_is_counted_under_todays_settings() {
        let old = "<P><Config activeConfigSet=\"1\"><Input a=\"1\"/></Config><Items/></P>";
        let new = "<P><Notes/><Config activeConfigSet=\"1\"><Input b=\"2\"/></Config></P>";
        assert_eq!(
            with_settings_of(old, new),
            "<P><Config activeConfigSet=\"1\"><Input b=\"2\"/></Config><Items/></P>"
        );
        assert_eq!(with_settings_of(old, "<P/>"), old);
    }

    fn measure(by: &str, app: &str, damage: f64) -> Measure {
        Measure {
            by: by.into(),
            app: app.into(),
            damage: Some(damage),
            ..Measure::default()
        }
    }

    fn history(entries: &[(u64, Option<Measure>)]) -> History {
        History {
            entries: entries
                .iter()
                .map(|(at, m)| Entry {
                    at: *at,
                    measures: m.iter().map(|m| ("Boss".into(), m.clone())).collect(),
                    ..Entry::default()
                })
                .collect(),
            ..History::default()
        }
    }

    fn ruler(by: &str, app: &str) -> Ruler {
        Ruler {
            damage_of: "Boss".into(),
            by: by.into(),
            app: app.into(),
        }
    }

    #[test]
    fn the_last_of_each_day_is_worked_out_first() {
        let mut h = history(&[(10, None), (11, None), (20, None), (30, None), (31, None)]);
        let now = ruler("a", "1");
        let mut order = Vec::new();
        while let Some(at) = now.next(&h, |at| (at / 10) as i64) {
            order.push(at);
            now.settle(&mut h, at, measure("a", "1", 5.0));
        }
        assert_eq!(order, [31, 20, 11, 30, 10]);
    }

    /// A release that changes no number costs one entry; one that does is
    /// noticed at the first, and another rotation or PoB redoes them all.
    #[test]
    fn a_release_that_says_the_same_takes_the_old_numbers_over() {
        let old = |d| Some(measure("a", "1", d));
        let kept = history(&[(1, old(5.0)), (2, old(6.0)), (3, old(7.0))]);
        let now = ruler("a", "2");
        let day = |at: u64| at as i64;

        let mut same = kept.clone();
        now.settle(&mut same, 3, measure("a", "2", 7.0));
        assert_eq!(now.next(&same, day), None);

        let mut other = kept.clone();
        now.settle(&mut other, 3, measure("a", "2", 9.0));
        assert_eq!(now.next(&other, day), Some(2));

        let mut rotation = kept;
        let now = ruler("b", "2");
        now.settle(&mut rotation, 3, measure("b", "2", 7.0));
        assert_eq!(now.next(&rotation, day), Some(2));
    }

    #[test]
    fn times_are_told_by_day() {
        let at = 1_797_684_585;
        assert_eq!(
            day_and_time(at),
            (at / 86_400, "19 Dec".into(), "12:49".into())
        );
        assert_eq!(day_and_time(0), (0, "1 Jan".into(), "00:00".into()));
        assert_eq!(day_and_time(1_709_208_000).1, "29 Feb");
    }
}
