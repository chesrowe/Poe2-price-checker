//! Craft of Exile's PoE2 data: which mods each base can roll, and the
//! weights the community worked out for them (with recombinators for gear;
//! from trade listings for charms, jewels, tablets and waystones). Its
//! site names the data file in its page (`json/poe2/<patch>/data.json`),
//! a script that assigns one JSON object (`coedata={...};`).
//!
//! Only what the simulator needs is kept: each base's class, and each
//! class's mods (by the game's mod id) with their weights. The data stays
//! on the person's PC (the app fetches it); none of it is in the repo.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// The site's page, which names the current data file.
pub const PAGE: &str = "https://beta.craftofexile.com/?game=poe2";
pub const SITE: &str = "https://beta.craftofexile.com/";

/// What the simulator keeps of Craft of Exile's data.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoeData {
    /// The game patch the data is for, e.g. `1.0.0.1`.
    pub patch: String,
    /// The class of each base, by the game's base id.
    pub base_class: HashMap<String, u32>,
    /// Each class's mods: the game's mod id and its weight.
    pub class_mods: HashMap<u32, Vec<(String, u32)>>,
    /// Each mod's tags as the game shows them (`attribute`, `life`,
    /// `elemental`...), by the game's mod id: what the Homogenising omens
    /// match on.
    #[serde(default)]
    pub mod_tags: HashMap<String, Vec<String>>,
    /// The essences (and alloys): each one's mods by class.
    #[serde(default)]
    pub essences: Vec<CoeEssence>,
    /// Each mod's kind, by the game's mod id: what adds it ([`ModKind`]).
    #[serde(default)]
    pub mod_kinds: HashMap<String, ModKind>,
    /// The group of each class (`5`: amulets, rings and belts), which
    /// says which bone desecrates it.
    #[serde(default)]
    pub class_group: HashMap<u32, u32>,
    /// What an Orb of Sacrifice makes of each corruption enchantment it
    /// can upgrade, by the game's mod ids.
    #[serde(default)]
    pub corruption_upgrades: HashMap<String, String>,
}

/// Where a mod comes from, as Craft of Exile groups it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModKind {
    /// A prefix or suffix the base rolls: what orbs add.
    Affix,
    /// A prefix or suffix only a Desecration reveals (Craft of Exile's
    /// "Desecrated" influence); `lich` names the Abyssal lord of
    /// Ulaman's, Amanamu's and Kurgal's own.
    Desecrated { lich: Option<Lich> },
    /// A corruption enchantment (a Vaal Orb's).
    Corruption,
    /// A Breach "otherworldly" mod (an Altered Collarbone may offer one).
    Otherworldly,
    /// Anything else (Breach's otherworldly mods, other mechanics').
    Other,
}

/// The three Abyssal lords whose mods only desecration gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Lich {
    Ulaman,
    Amanamu,
    Kurgal,
}

impl Lich {
    pub fn name(self) -> &'static str {
        match self {
            Lich::Ulaman => "Ulaman",
            Lich::Amanamu => "Amanamu",
            Lich::Kurgal => "Kurgal",
        }
    }
}

/// Which bone desecrates an item (by its class's group, as Craft of
/// Exile's simulator decides it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BoneSlot {
    /// Weapons and quivers.
    Jawbone,
    /// Armour: body armours, helmets, gloves, boots, shields and foci.
    Rib,
    /// Amulets, rings and belts.
    Collarbone,
}

/// The class Craft of Exile has for quivers (its group is armour's, but a
/// jawbone desecrates them).
const QUIVER_CLASS: u32 = 36;

/// An essence as Craft of Exile has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoeEssence {
    /// The game's base item id: `Metadata/Items/Currency/CurrencyEssenceLife`.
    pub item: String,
    /// Lesser, Normal and Greater ones make a Magic item Rare; Perfect,
    /// Corrupted ones and alloys remove a mod from a Rare item first.
    pub removes: bool,
    /// The mods it adds (the game's ids), by class: one is picked evenly
    /// among those the item can take.
    pub mods: HashMap<u32, Vec<String>>,
}

impl CoeData {
    /// The mods a base can roll, with their weights (empty: Craft of Exile
    /// doesn't know the base).
    pub fn mods_of(&self, base_id: &str) -> &[(String, u32)] {
        self.base_class
            .get(base_id)
            .and_then(|c| self.class_mods.get(c))
            .map_or(&[], Vec::as_slice)
    }

    /// A mod's shown tags (empty: none known).
    pub fn tags_of(&self, mod_id: &str) -> &[String] {
        self.mod_tags.get(mod_id).map_or(&[], Vec::as_slice)
    }

    /// The essence with this game id.
    pub fn essence(&self, item: &str) -> Option<&CoeEssence> {
        self.essences.iter().find(|e| e.item == item)
    }

    /// The mod's kind (an orb's affix when Craft of Exile doesn't say).
    pub fn kind_of(&self, mod_id: &str) -> ModKind {
        self.mod_kinds
            .get(mod_id)
            .copied()
            .unwrap_or(ModKind::Affix)
    }

    /// Which bone desecrates `base` (none: it can't be desecrated).
    pub fn bone_slot(&self, base_id: &str) -> Option<BoneSlot> {
        let class = *self.base_class.get(base_id)?;
        if class == QUIVER_CLASS {
            return Some(BoneSlot::Jawbone);
        }
        match self.class_group.get(&class)? {
            1..=4 | 6 => Some(BoneSlot::Rib),
            5 => Some(BoneSlot::Collarbone),
            7 | 8 => Some(BoneSlot::Jawbone),
            _ => None,
        }
    }

    /// The mods `essence` adds to `base` (none: it can't be used on it).
    pub fn essence_mods<'a>(&self, essence: &'a CoeEssence, base: &str) -> &'a [String] {
        self.base_class
            .get(base)
            .and_then(|c| essence.mods.get(c))
            .map_or(&[], Vec::as_slice)
    }
}

/// The data file the page names: `json/poe2/1.0.0.1/data.json?v=…` (to put
/// after [`SITE`]) and its patch.
pub fn data_path(page: &str) -> Option<(String, String)> {
    page.match_indices("json/poe2/").find_map(|(start, _)| {
        let rest = &page[start..];
        let path = &rest[..rest.find(['"', '\'', ' ', ')', '<'])?];
        let patch = path.strip_prefix("json/poe2/")?.split('/').next()?;
        let file = path.split('?').next()?;
        (file == format!("json/poe2/{patch}/data.json") && !patch.is_empty())
            .then(|| (path.to_owned(), patch.to_owned()))
    })
}

#[derive(Deserialize)]
struct Raw {
    items: Entries<RawItem>,
    mods: RawMods,
    #[serde(default)]
    modgroups: Option<Entries<RawGroup>>,
    #[serde(default)]
    tags: Option<Entries<RawTag>>,
    #[serde(default)]
    essences: Option<RawEssences>,
    #[serde(default)]
    classes: Option<Entries<RawClass>>,
    /// Class → mod (Craft of Exile's id) → weight.
    classmods: HashMap<String, HashMap<String, serde_json::Value>>,
}

#[derive(Deserialize)]
struct Entries<T> {
    entries: Vec<T>,
}

#[derive(Deserialize)]
struct RawMods {
    entries: Vec<RawMod>,
    /// A corruption enchantment's id → its upgrade's (Craft of Exile's ids).
    #[serde(default)]
    corruption_upgrades: HashMap<String, u32>,
}

#[derive(Deserialize)]
struct RawItem {
    #[serde(default)]
    id: Option<u32>,
    key: String,
    class: Option<u32>,
}

#[derive(Deserialize)]
struct RawMod {
    id: u32,
    key: String,
    #[serde(default)]
    group: Option<u32>,
}

/// A class, and the item class it belongs to (what essences go by: rings
/// are one, whatever the base).
#[derive(Deserialize)]
struct RawClass {
    id: u32,
    #[serde(default)]
    class: Option<u32>,
    #[serde(default)]
    group: Option<u32>,
}

/// The essences: each one's item and type, and (by essence, then class)
/// the mods it adds, by Craft of Exile's ids.
#[derive(Deserialize)]
struct RawEssences {
    entries: Vec<RawEssence>,
    #[serde(default)]
    byessences: HashMap<String, HashMap<String, Vec<u32>>>,
}

#[derive(Deserialize)]
struct RawEssence {
    id: u32,
    item: u32,
    /// 0 Lesser, 1 Normal, 2 Greater, 3 Perfect, 4 Corrupted, 5 Alloy.
    #[serde(rename = "type")]
    kind: u32,
}

/// A group of mods: their tags (Craft of Exile's ids).
#[derive(Deserialize)]
struct RawGroup {
    id: u32,
    #[serde(default)]
    tags: Vec<u32>,
    /// 1 prefix, 2 suffix, 5 corruption enchantment...
    #[serde(default, rename = "type")]
    kind: Option<u32>,
    /// 6 the base's own; 1000 desecrated; others other mechanics'.
    #[serde(default)]
    influence: Option<u32>,
}

/// A tag; only those with a label are shown in game (the advanced copy's
/// "— Elemental, Fire, Resistance").
#[derive(Deserialize)]
struct RawTag {
    id: u32,
    key: String,
    #[serde(default)]
    label: Option<serde_json::Value>,
}

/// Reads the data file's text (`coedata={...};`).
pub fn parse(text: &str, patch: &str) -> Result<CoeData, String> {
    let start = text
        .find('{')
        .ok_or("no JSON object in Craft of Exile's data")?;
    let mut de = serde_json::Deserializer::from_str(&text[start..]);
    let raw = Raw::deserialize(&mut de).map_err(|e| format!("Craft of Exile's data: {e}"))?;
    let keys: HashMap<u32, &str> = raw
        .mods
        .entries
        .iter()
        .map(|m| (m.id, m.key.as_str()))
        .collect();
    let base_class = raw
        .items
        .entries
        .iter()
        .filter_map(|i| Some((i.key.clone(), i.class?)))
        .collect();
    let mut class_mods = HashMap::new();
    for (class, mods) in &raw.classmods {
        let Ok(class) = class.parse::<u32>() else {
            continue;
        };
        let mut list: Vec<(String, u32)> = mods
            .iter()
            .filter_map(|(id, w)| {
                let key = keys.get(&id.parse::<u32>().ok()?)?;
                let weight = match w {
                    serde_json::Value::Number(n) => n.as_u64()?,
                    serde_json::Value::String(s) => s.parse().ok()?,
                    _ => return None,
                };
                Some(((*key).to_owned(), u32::try_from(weight).ok()?))
            })
            .collect();
        list.sort();
        class_mods.insert(class, list);
    }
    if class_mods.is_empty() {
        return Err("Craft of Exile's data has no mods for any class".into());
    }
    let tag_keys: HashMap<u32, &str> = raw
        .tags
        .iter()
        .flat_map(|t| &t.entries)
        .map(|t| (t.id, t.key.as_str()))
        .collect();
    let group_kinds: HashMap<u32, ModKind> = raw
        .modgroups
        .iter()
        .flat_map(|g| &g.entries)
        .filter_map(|g| {
            let kind = match (g.kind?, g.influence?) {
                (1 | 2, 6) => ModKind::Affix,
                (1 | 2, 1000) => ModKind::Desecrated {
                    lich: g.tags.iter().find_map(|t| match *tag_keys.get(t)? {
                        "ulaman_mod" => Some(Lich::Ulaman),
                        "amanamu_mod" => Some(Lich::Amanamu),
                        "kurgal_mod" => Some(Lich::Kurgal),
                        _ => None,
                    }),
                },
                (1 | 2, 1010) => ModKind::Otherworldly,
                (5, _) => ModKind::Corruption,
                _ => ModKind::Other,
            };
            Some((g.id, kind))
        })
        .collect();
    let mod_kinds = raw
        .mods
        .entries
        .iter()
        .filter_map(|m| Some((m.key.clone(), *group_kinds.get(&m.group?)?)))
        .collect();
    let corruption_upgrades = raw
        .mods
        .corruption_upgrades
        .iter()
        .filter_map(|(from, to)| {
            let from = keys.get(&from.parse::<u32>().ok()?)?;
            Some(((*from).to_owned(), (*keys.get(to)?).to_owned()))
        })
        .collect();
    let class_group = raw
        .classes
        .iter()
        .flat_map(|c| &c.entries)
        .filter_map(|c| Some((c.id, c.group?)))
        .collect();
    let shown: HashMap<u32, &str> = raw
        .tags
        .iter()
        .flat_map(|t| &t.entries)
        .filter(|t| t.label.as_ref().is_some_and(|l| !l.is_null()))
        .map(|t| (t.id, t.key.as_str()))
        .collect();
    let groups: HashMap<u32, Vec<String>> = raw
        .modgroups
        .iter()
        .flat_map(|g| &g.entries)
        .map(|g| {
            let tags = g
                .tags
                .iter()
                .filter_map(|t| shown.get(t).map(|k| (*k).to_owned()))
                .collect();
            (g.id, tags)
        })
        .collect();
    let mod_tags = raw
        .mods
        .entries
        .iter()
        .filter_map(|m| {
            let tags = groups.get(&m.group?)?;
            (!tags.is_empty()).then(|| (m.key.clone(), tags.clone()))
        })
        .collect();
    let item_keys: HashMap<u32, &str> = raw
        .items
        .entries
        .iter()
        .filter_map(|i| Some((i.id?, i.key.as_str())))
        .collect();
    let classes: Vec<(u32, u32)> = raw
        .classes
        .iter()
        .flat_map(|c| &c.entries)
        .filter_map(|c| Some((c.id, c.class?)))
        .collect();
    let none = HashMap::new();
    let by_essence = raw.essences.as_ref().map_or(&none, |e| &e.byessences);
    let mut essences: Vec<CoeEssence> = raw
        .essences
        .iter()
        .flat_map(|e| &e.entries)
        .filter_map(|e| {
            let item = item_keys.get(&e.item)?;
            let by_class = by_essence.get(&e.id.to_string())?;
            // By the class the bases have (essences go by item class).
            let mods = classes
                .iter()
                .filter_map(|&(class, item_class)| {
                    let ids = by_class.get(&item_class.to_string())?;
                    let list: Vec<String> = ids
                        .iter()
                        .filter_map(|id| keys.get(id).map(|k| (*k).to_owned()))
                        .collect();
                    Some((class, list))
                })
                .collect();
            Some(CoeEssence {
                item: (*item).to_owned(),
                removes: e.kind >= 3,
                mods,
            })
        })
        .collect();
    essences.sort_by(|a, b| a.item.cmp(&b.item));
    Ok(CoeData {
        patch: patch.to_owned(),
        base_class,
        class_mods,
        mod_tags,
        essences,
        mod_kinds,
        class_group,
        corruption_upgrades,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATA: &str = r#"coedata={"categories":{"entries":[]},
        "items":{"entries":[
            {"id":1,"key":"Metadata/Items/Rings/FourRing1","class":33,"domain":1},
            {"id":2,"key":"Metadata/Items/Weapons/TwoHandWeapons/Bows/FourBow1","class":57,"domain":1},
            {"id":9,"key":"Metadata/Items/Currency/CurrencyLesserEssenceAttribute"},
            {"id":10,"key":"Metadata/Items/Currency/CurrencyCorruptedEssenceAbyss"}]},
        "mods":{"entries":[
            {"id":0,"key":"Strength1","minlvl":1,"group":4},
            {"id":520,"key":"LocalAddedFireDamage9","minlvl":75},
            {"id":7,"key":"EssenceAbyssPrefix","minlvl":1}]},
        "classes":{"entries":[{"id":33,"class":5},{"id":57,"class":9}]},
        "essences":{"entries":[
            {"id":0,"item":9,"type":0},{"id":60,"item":10,"type":4}],
            "byessences":{"0":{"5":[0]},"60":{"9":[7,520]}}},
        "modgroups":{"entries":[{"id":4,"tags":[1,2]}]},
        "tags":{"entries":[{"id":1,"key":"default","label":null},{"id":2,"key":"attribute","label":5538}]},
        "classmods":{"33":{"0":1000},"57":{"520":"200","999":5}}};"#;

    #[test]
    fn classes_and_weights_are_read_by_the_games_ids() {
        let d = parse(DATA, "1.0.0.1").unwrap();
        assert_eq!(d.patch, "1.0.0.1");
        assert_eq!(
            d.mods_of("Metadata/Items/Rings/FourRing1"),
            [("Strength1".to_owned(), 1000)]
        );
        // A weight given as text reads; a mod id it doesn't list is dropped.
        assert_eq!(
            d.mods_of("Metadata/Items/Weapons/TwoHandWeapons/Bows/FourBow1"),
            [("LocalAddedFireDamage9".to_owned(), 200)]
        );
        assert!(d.mods_of("Metadata/Items/Unknown").is_empty());
        // Only the tags the game shows.
        assert_eq!(d.tags_of("Strength1"), ["attribute"]);
        assert!(d.tags_of("LocalAddedFireDamage9").is_empty());
        // Essences: their mods by class, and whether they remove one first.
        let ring = "Metadata/Items/Rings/FourRing1";
        let bow = "Metadata/Items/Weapons/TwoHandWeapons/Bows/FourBow1";
        let lesser = d
            .essence("Metadata/Items/Currency/CurrencyLesserEssenceAttribute")
            .unwrap();
        assert!(!lesser.removes);
        assert_eq!(d.essence_mods(lesser, ring), ["Strength1"]);
        assert!(d.essence_mods(lesser, bow).is_empty());
        let abyss = d
            .essence("Metadata/Items/Currency/CurrencyCorruptedEssenceAbyss")
            .unwrap();
        assert!(abyss.removes);
        assert_eq!(
            d.essence_mods(abyss, bow),
            ["EssenceAbyssPrefix", "LocalAddedFireDamage9"]
        );
        assert!(parse("coedata=1;", "x").is_err());
        assert!(
            parse(
                r#"coedata={"items":{"entries":[]},"mods":{"entries":[]},"classmods":{}};"#,
                "x"
            )
            .is_err()
        );
    }

    #[test]
    fn the_page_names_the_data_file() {
        let page = r#"<script>var x={"currentPatch":"1.0.0.1"};</script>
            <script src="json/poe2/1.0.0.1/localization/english.json?v=17"></script>
            <script src="json/poe2/1.0.0.1/data.json?v=1797119469"></script>"#;
        assert_eq!(
            data_path(page),
            Some((
                "json/poe2/1.0.0.1/data.json?v=1797119469".to_owned(),
                "1.0.0.1".to_owned()
            ))
        );
        assert_eq!(data_path("<html>nothing</html>"), None);
    }
}
