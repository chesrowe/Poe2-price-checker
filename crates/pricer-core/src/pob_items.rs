//! The Items window: Path of Building's Items tab for the build in use
//! (the character being played): what each slot wears, and every item the
//! build has with the slots it can go in, as `pob-calc`'s `items` answers.

use serde::{Deserialize, Serialize};

use crate::pob::{CalcBuild, Edits};

/// The helper's answer to `items`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ItemsInfo {
    #[serde(flatten)]
    pub build: CalcBuild,
    /// The slots PoB shows, in its order.
    #[serde(default)]
    pub slots: Vec<SlotWorn>,
    /// Every item the build has.
    #[serde(default)]
    pub items: Vec<BuildItem>,
    #[serde(default)]
    pub edits: Edits,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SlotWorn {
    pub slot: String,
    #[serde(default)]
    pub item: Option<BuildItem>,
}

/// An item of the build, by PoB's id.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BuildItem {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    /// `NORMAL`, `MAGIC`, `RARE`, `UNIQUE`, `RELIC`.
    #[serde(default)]
    pub rarity: Option<String>,
    #[serde(default)]
    pub base: Option<String>,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    /// The slots (of those shown) it can go in.
    #[serde(default)]
    pub slots: Vec<String>,
    /// Its text, as PoB's "Edit..." shows it.
    #[serde(default)]
    pub raw: String,
}

impl ItemsInfo {
    /// The build's items that can go in `slot`, but the one worn there.
    pub fn for_slot(&self, slot: &str) -> Vec<&BuildItem> {
        let worn = self
            .slots
            .iter()
            .find(|s| s.slot == slot)
            .and_then(|s| s.item.as_ref())
            .map(|i| i.id);
        self.items
            .iter()
            .filter(|i| Some(i.id) != worn && i.slots.iter().any(|s| s == slot))
            .collect()
    }

    /// The slot an item is worn in, if any.
    pub fn worn_in(&self, id: u32) -> Option<&str> {
        self.slots
            .iter()
            .find(|s| s.item.as_ref().is_some_and(|i| i.id == id))
            .map(|s| s.slot.as_str())
    }
}

/// The kind of slot an item's class (the game's "Item Class:" line) goes
/// in, as PoB names its slots without their number.
fn slot_kind(class: &str) -> &'static str {
    let class = class.trim().to_lowercase();
    match class.as_str() {
        "rings" => "Ring",
        "amulets" => "Amulet",
        "belts" => "Belt",
        "helmets" => "Helmet",
        "body armours" => "Body Armour",
        "gloves" => "Gloves",
        "boots" => "Boots",
        "charms" => "Charm",
        c if c.ends_with("flasks") => "Flask",
        "shields" | "bucklers" | "foci" | "quivers" => "Weapon 2",
        _ => "Weapon 1",
    }
}

impl ItemsInfo {
    /// The slot an item copied from the game most likely goes in, by its
    /// "Item Class:" line: the first empty one of its kind, or the first
    /// of its kind. `None` when the text names no class.
    pub fn slot_for_text(&self, text: &str) -> Option<&str> {
        let class = text
            .lines()
            .find_map(|l| l.trim().strip_prefix("Item Class:"))?;
        let kind = slot_kind(class);
        let of_kind = |s: &&SlotWorn| {
            s.slot == kind
                || s.slot
                    .strip_prefix(kind)
                    .is_some_and(|n| n.trim().parse::<u32>().is_ok())
        };
        self.slots
            .iter()
            .filter(of_kind)
            .find(|s| s.item.is_none())
            .or_else(|| self.slots.iter().find(of_kind))
            .map(|s| s.slot.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copied_item_goes_in_a_slot_of_its_class() {
        let info: ItemsInfo = serde_json::from_str(
            r#"{"slots":[{"slot":"Weapon 1","item":{"id":1}},{"slot":"Weapon 2"},
                {"slot":"Ring 1","item":{"id":2}},{"slot":"Ring 2"},{"slot":"Ring 3"},
                {"slot":"Body Armour","item":{"id":3}},{"slot":"Flask 1","item":{"id":4}},
                {"slot":"Flask 2","item":{"id":5}}]}"#,
        )
        .unwrap();
        let slot =
            |class: &str| info.slot_for_text(&format!("Item Class: {class}\nRarity: Rare\n"));
        assert_eq!(slot("Rings"), Some("Ring 2"));
        assert_eq!(slot("Body Armours"), Some("Body Armour"));
        assert_eq!(slot("Life Flasks"), Some("Flask 1"));
        assert_eq!(slot("Quivers"), Some("Weapon 2"));
        assert_eq!(slot("Crossbows"), Some("Weapon 1"));
        assert_eq!(slot("Amulets"), None);
        assert_eq!(info.slot_for_text("Rarity: Rare"), None);
    }

    #[test]
    fn items_for_a_slot_are_the_ones_that_fit_but_the_one_worn() {
        let info: ItemsInfo = serde_json::from_str(
            r#"{"ok":true,"slots":[{"slot":"Ring 1","item":{"id":22,"name":"Doom Loop, Breach Ring",
                  "rarity":"RARE","type":"Ring"}},{"slot":"Ring 2"},{"slot":"Helmet"}],
                "items":[{"id":22,"name":"Doom Loop, Breach Ring","rarity":"RARE","type":"Ring",
                  "slots":["Ring 1","Ring 2"]},
                  {"id":5,"name":"Sapphire Ring of the Penguin","rarity":"MAGIC","slots":["Ring 1","Ring 2"]},
                  {"id":11,"name":"Grim Grasp","slots":["Gloves"]}]}"#,
        )
        .unwrap();
        let ids = |slot| info.for_slot(slot).iter().map(|i| i.id).collect::<Vec<_>>();
        assert_eq!(ids("Ring 1"), [5]);
        assert_eq!(ids("Ring 2"), [22, 5]);
        assert!(ids("Helmet").is_empty());
        assert_eq!(info.worn_in(22), Some("Ring 1"));
        assert_eq!(info.worn_in(5), None);
        assert_eq!(
            info.slots[0].item.as_ref().unwrap().kind.as_deref(),
            Some("Ring")
        );
    }
}

/// PoB's unique database or base lists, as found: up to the asked number
/// of entries, how many matched, and every type there is.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ItemDb {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub items: Vec<DbEntry>,
    #[serde(default)]
    pub count: usize,
    #[serde(default)]
    pub types: Vec<String>,
}

/// A unique (its name in PoB's database, its title) or a base (PoB's
/// label), its base, type, the slot it goes in and the level it needs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DbEntry {
    pub name: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub base: Option<String>,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub slot: Option<String>,
    #[serde(default)]
    pub level: Option<u32>,
    #[serde(default)]
    pub source: Option<String>,
}

/// The mods PoB's "Add modifier..." offers for an item, by source
/// (Prefix, Suffix, Essence, Desecrated, Rune-Influenced).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ItemMods {
    #[serde(default)]
    pub sources: Vec<ModSource>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ModSource {
    /// PoB's id for it (`PREFIX`, `ESSENCE`...).
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub mods: Vec<ItemMod>,
}

/// One mod on offer: its id within its source, PoB's label (the affix's
/// name and its lines), its lines, prefix or suffix, its level.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ItemMod {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub lines: Vec<String>,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub level: Option<u32>,
}

impl ItemMod {
    /// Whether it matches what's typed in the finder: every word in its
    /// label, case aside.
    pub fn matches(&self, find: &str) -> bool {
        let label = self.label.to_lowercase();
        find.to_lowercase()
            .split_whitespace()
            .all(|w| label.contains(w))
    }
}

/// What an item can be anointed with: the notables the game's recipes
/// give (PoB's tree for the build), and what it's anointed with now.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ItemAnoints {
    /// PoB lets this item be anointed (an amulet, or a base that can be).
    #[serde(default)]
    pub anointable: bool,
    /// The game's recipes were found (read from its files; none without
    /// the game installed).
    #[serde(default)]
    pub recipes: bool,
    /// The notables it's anointed with now.
    #[serde(default)]
    pub current: Vec<String>,
    #[serde(default)]
    pub notables: Vec<Notable>,
}

/// A notable an anoint gives: its name, the three Distilled Emotions, its
/// lines, and whether the build has it allocated already.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Notable {
    pub name: String,
    #[serde(default)]
    pub emotions: Vec<String>,
    #[serde(default)]
    pub lines: Vec<String>,
    #[serde(default)]
    pub allocated: bool,
}

impl Notable {
    /// Whether every word of `find` is in its name, lines or emotions.
    pub fn matches(&self, find: &str) -> bool {
        let text = format!(
            "{} {} {}",
            self.name,
            self.lines.join(" "),
            self.emotions.join(" ")
        )
        .to_lowercase();
        find.split_whitespace()
            .all(|w| text.contains(&w.to_lowercase()))
    }
}

/// What can go in an item's sockets (PoB's rune lists), and how many
/// sockets its base can have.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ItemRunes {
    #[serde(default)]
    pub runes: Vec<Rune>,
    #[serde(default)]
    pub socket_limit: usize,
}

/// A rune, soul core or idol: PoB's name for it (as `Rune:` lines have
/// it), its label, its lines for this item.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Rune {
    pub name: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub lines: Vec<String>,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
}

/// A line of an item's text (as PoB writes it) with a roll range, such
/// as `{range:0.5}+(42-49) to maximum Life`: which line, its text without
/// PoB's `{...}` marks, and where in its range it rolled (0 to 1; PoB's
/// 0.5 when the line doesn't say).
#[derive(Debug, Clone, PartialEq)]
pub struct Ranged {
    pub line: usize,
    pub text: String,
    pub range: f32,
}

/// PoB's `{...}` marks at a line's start, and the rest.
fn marks(line: &str) -> (Vec<&str>, &str) {
    let mut rest = line;
    let mut found = Vec::new();
    while rest.starts_with('{') {
        let Some(end) = rest.find('}') else { break };
        found.push(&rest[1..end]);
        rest = &rest[end + 1..];
    }
    (found, rest)
}

/// Whether a mod's text has a roll range: `(a-b)`, with numbers.
fn has_range(text: &str) -> bool {
    text.split('(').skip(1).any(|part| {
        let Some(inner) = part.split(')').next() else {
            return false;
        };
        let inner = inner.strip_prefix('-').unwrap_or(inner);
        let Some((a, b)) = inner.split_once('-') else {
            return false;
        };
        let number = |s: &str| !s.is_empty() && s.parse::<f64>().is_ok();
        number(a) && number(b.strip_prefix('-').unwrap_or(b))
    })
}

/// The lines of an item's text with a roll range, past its name and base.
pub fn ranged_lines(text: &str) -> Vec<Ranged> {
    text.lines()
        .enumerate()
        .filter_map(|(i, line)| {
            let (found, rest) = marks(line);
            if !has_range(rest) {
                return None;
            }
            let range = found
                .iter()
                .find_map(|m| m.strip_prefix("range:"))
                .and_then(|r| r.parse::<f32>().ok())
                .unwrap_or(0.5);
            Some(Ranged {
                line: i,
                text: rest.to_owned(),
                range: range.clamp(0.0, 1.0),
            })
        })
        .collect()
}

/// The item's text with one line's roll set (0 to 1), as PoB's range
/// slider writes it: `{range:...}` after its other marks.
pub fn set_range(text: &str, line: usize, range: f32) -> String {
    let range = range.clamp(0.0, 1.0);
    let mut out: Vec<String> = Vec::new();
    for (i, l) in text.lines().enumerate() {
        if i != line {
            out.push(l.to_owned());
            continue;
        }
        let (found, rest) = marks(l);
        let mut new = String::new();
        for m in found.iter().filter(|m| !m.starts_with("range:")) {
            new.push('{');
            new.push_str(m);
            new.push('}');
        }
        let r = format!("{range:.3}");
        let r = r.trim_end_matches('0').trim_end_matches('.');
        new.push_str(&format!("{{range:{}}}", if r.is_empty() { "0" } else { r }));
        new.push_str(rest);
        out.push(new);
    }
    rejoin(text, out)
}

/// A unique's variants as PoB writes them (`Variant: ...` lines), and the
/// one picked (`Selected Variant: n`, from 1); `None` without variants.
pub fn variants(text: &str) -> Option<(Vec<String>, usize)> {
    let names: Vec<String> = text
        .lines()
        .filter_map(|l| l.strip_prefix("Variant: "))
        .map(str::to_owned)
        .collect();
    if names.is_empty() {
        return None;
    }
    let picked = text
        .lines()
        .find_map(|l| l.strip_prefix("Selected Variant: "))
        .and_then(|n| n.trim().parse::<usize>().ok())
        .unwrap_or(names.len())
        .clamp(1, names.len());
    Some((names, picked))
}

/// The text with another variant picked (from 1).
pub fn set_variant(text: &str, picked: usize) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let line = format!("Selected Variant: {picked}");
    match lines
        .iter()
        .position(|l| l.starts_with("Selected Variant: "))
    {
        Some(i) => lines[i] = line,
        None => {
            let last = lines.iter().rposition(|l| l.starts_with("Variant: "));
            lines.insert(last.map_or(lines.len(), |i| i + 1), line);
        }
    }
    rejoin(text, lines)
}

fn rejoin(old: &str, lines: Vec<String>) -> String {
    let mut joined = lines.join("\n");
    if old.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

/// Whether a `Sockets:` value is an item's sockets (S), not a jewel's (J).
fn item_sockets(line: &str) -> Option<usize> {
    let value = line.strip_prefix("Sockets: ")?;
    let count = value.split_whitespace().filter(|s| *s == "S").count();
    (count > 0).then_some(count)
}

/// The notables an item's text is anointed with: its enchant lines
/// "Allocates <notable>" (`{enchant}` before them, as PoB writes them).
pub fn anointed_with(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let mut rest = l.trim();
            let mut enchant = false;
            while let Some(tag) = rest.strip_prefix('{') {
                let (name, after) = tag.split_once('}')?;
                enchant |= name == "enchant";
                rest = after;
            }
            let name = rest.strip_prefix("Allocates ")?;
            enchant.then(|| name.trim().to_owned())
        })
        .collect()
}

/// An item's sockets and the rune (or soul core, idol...) in each, as
/// PoB writes them ("None": empty).
pub fn sockets(text: &str) -> Vec<String> {
    let Some(count) = text.lines().find_map(item_sockets) else {
        return Vec::new();
    };
    let mut runes: Vec<String> = text
        .lines()
        .filter_map(|l| l.strip_prefix("Rune: "))
        .map(str::to_owned)
        .take(count)
        .collect();
    runes.resize(count, "None".to_owned());
    runes
}

/// The text with these sockets (one rune name each, "None" for empty), as
/// PoB writes them: `Sockets: S S` and a `Rune:` line per socket, where
/// the old ones were (else before its level line or implicits).
pub fn set_sockets(text: &str, runes: &[String]) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut at = None;
    for l in text.lines() {
        if item_sockets(l).is_some() {
            at.get_or_insert(lines.len());
        } else if !l.starts_with("Rune: ") {
            lines.push(l.to_owned());
        }
    }
    let at = at
        .or_else(|| {
            lines
                .iter()
                .position(|l| l.starts_with("LevelReq: ") || l.starts_with("Implicits: "))
        })
        .unwrap_or(lines.len().min(3));
    if !runes.is_empty() {
        let mut new = vec![format!("Sockets: {}", vec!["S"; runes.len()].join(" "))];
        new.extend(runes.iter().map(|r| format!("Rune: {r}")));
        lines.splice(at..at, new);
    }
    rejoin(text, lines)
}

#[cfg(test)]
mod socket_tests {
    use super::*;

    const KNIFE: &str = "Rarity: RARE\nMind Song\nEngraved Knife\nVariant: Old\nVariant: Current\n\
        Selected Variant: 2\nQuality: 20\nSockets: S S\nRune: Desert Rune\nRune: None\n\
        LevelReq: 40\nImplicits: 0\n+9 to Dexterity";

    #[test]
    fn variants_are_read_and_picked() {
        assert_eq!(
            variants(KNIFE),
            Some((vec!["Old".to_owned(), "Current".to_owned()], 2))
        );
        let old = set_variant(KNIFE, 1);
        assert_eq!(variants(&old).unwrap().1, 1);
        assert_eq!(variants("Rarity: RARE\nA\nB"), None);
    }

    #[test]
    fn sockets_and_their_runes_are_read_and_set() {
        assert_eq!(sockets(KNIFE), ["Desert Rune", "None"]);
        let three = set_sockets(
            KNIFE,
            &["Desert Rune".into(), "Iron Rune".into(), "None".into()],
        );
        assert!(
            three.contains(
                "Quality: 20\nSockets: S S S\nRune: Desert Rune\nRune: Iron Rune\nRune: None\nLevelReq: 40"
            ),
            "{three}"
        );
        let none = set_sockets(KNIFE, &[]);
        assert!(
            !none.contains("Sockets") && !none.contains("Rune:"),
            "{none}"
        );
        assert!(none.contains("Quality: 20\nLevelReq: 40"), "{none}");
        // An item without sockets gets them before its level line.
        let one = set_sockets(&none, &["None".into()]);
        assert!(
            one.contains("Quality: 20\nSockets: S\nRune: None\nLevelReq: 40"),
            "{one}"
        );
        // A jewel's sockets line isn't an item's.
        assert!(sockets("Rarity: UNIQUE\nX\nY\nSockets: J J").is_empty());
    }
}

#[cfg(test)]
mod range_tests {
    use super::*;

    const GLOVES: &str = "Rarity: RARE\nHarness Grip\nCultist Gauntlets\nQuality: 0\n\
        +40 to maximum Life\n\
        {tags:life}{range:0.25}+(42-49) to maximum Life\n\
        (39-42)% increased Armour and Evasion\n\
        Adds (-3--1) to (5-8) Cold Damage";

    #[test]
    fn lines_with_a_roll_range_are_found_with_where_they_rolled() {
        let ranged = ranged_lines(GLOVES);
        assert_eq!(
            ranged,
            vec![
                Ranged {
                    line: 5,
                    text: "+(42-49) to maximum Life".into(),
                    range: 0.25
                },
                Ranged {
                    line: 6,
                    text: "(39-42)% increased Armour and Evasion".into(),
                    range: 0.5
                },
                Ranged {
                    line: 7,
                    text: "Adds (-3--1) to (5-8) Cold Damage".into(),
                    range: 0.5
                },
            ]
        );
    }

    #[test]
    fn a_roll_is_set_after_the_lines_other_marks() {
        let set = set_range(GLOVES, 5, 1.0);
        assert!(
            set.contains("\n{tags:life}{range:1}+(42-49) to maximum Life\n"),
            "{set}"
        );
        let set = set_range(&set, 6, 0.125);
        assert!(set.contains("\n{range:0.125}(39-42)% increased"), "{set}");
        assert_eq!(ranged_lines(&set)[1].range, 0.125);
        // Other lines as they were.
        assert!(set.starts_with("Rarity: RARE\nHarness Grip\n"));
        assert_eq!(set.lines().count(), GLOVES.lines().count());
    }
}

#[cfg(test)]
mod db_tests {
    use super::*;

    #[test]
    fn a_mod_matches_every_word_typed() {
        let m = ItemMod {
            id: "x".into(),
            label: "Hale   [+(10-19) to maximum Life]".into(),
            ..ItemMod::default()
        };
        assert!(m.matches("maximum life"));
        assert!(m.matches("  HALE "));
        assert!(!m.matches("life mana"));
    }
    use crate::pob::{Change, NewItem};

    #[test]
    fn the_item_database_reads_as_pob_gives_it() {
        let db: ItemDb = serde_json::from_str(
            r#"{"kind":"unique","count":68,"types":["Ring"],"items":[{"name":"Andvarius, Gold Ring",
               "title":"Andvarius","base":"Gold Ring","type":"Ring","slot":"Ring 1","level":40}]}"#,
        )
        .unwrap();
        assert_eq!(db.items[0].title.as_deref(), Some("Andvarius"));
        assert_eq!(db.items[0].level, Some(40));
    }

    #[test]
    fn a_new_item_is_asked_for_as_pob_reads_it() {
        let c = Change::AddItem {
            item: NewItem::Unique {
                name: "Andvarius, Gold Ring".into(),
            },
            wear: true,
            slot: None,
            active: false,
        };
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"kind":"add_item","source":"unique",
                "name":"Andvarius, Gold Ring","wear":true})
        );
        assert_eq!(serde_json::from_value::<Change>(v).unwrap(), c);
        let t: Change = serde_json::from_str(
            r#"{"kind":"add_item","source":"text","item":"Rarity: Normal\nGold Ring"}"#,
        )
        .unwrap();
        assert!(matches!(
            t,
            Change::AddItem {
                item: NewItem::Text { .. },
                wear: false,
                ..
            }
        ));
    }

    #[test]
    fn anoints_are_read_from_the_enchant_lines() {
        let text = "Rarity: RARE\nDoom Charm\nCrimson Amulet\n{enchant}{crafted}Allocates Fast Acting Toxins\nAllocates Not An Enchant\n+50 to maximum Life";
        assert_eq!(anointed_with(text), ["Fast Acting Toxins"]);
        assert!(anointed_with("Rarity: RARE\nX\nCrimson Amulet").is_empty());
        let n = Notable {
            name: "Fast Acting Toxins".into(),
            emotions: vec!["Paranoia".into(), "Greed".into(), "Isolation".into()],
            lines: vec!["Damaging Ailments deal damage 12% faster".into()],
            allocated: false,
        };
        assert!(n.matches("toxins greed"));
        assert!(n.matches("AILMENTS"));
        assert!(!n.matches("fire"));
    }
}
