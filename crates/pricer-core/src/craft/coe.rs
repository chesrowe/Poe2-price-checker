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
    mods: Entries<RawMod>,
    #[serde(default)]
    modgroups: Option<Entries<RawGroup>>,
    #[serde(default)]
    tags: Option<Entries<RawTag>>,
    /// Class → mod (Craft of Exile's id) → weight.
    classmods: HashMap<String, HashMap<String, serde_json::Value>>,
}

#[derive(Deserialize)]
struct Entries<T> {
    entries: Vec<T>,
}

#[derive(Deserialize)]
struct RawItem {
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

/// A group of mods: their tags (Craft of Exile's ids).
#[derive(Deserialize)]
struct RawGroup {
    id: u32,
    #[serde(default)]
    tags: Vec<u32>,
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
    Ok(CoeData {
        patch: patch.to_owned(),
        base_class,
        class_mods,
        mod_tags,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATA: &str = r#"coedata={"categories":{"entries":[]},
        "items":{"entries":[
            {"id":1,"key":"Metadata/Items/Rings/FourRing1","class":33,"domain":1},
            {"id":2,"key":"Metadata/Items/Weapons/TwoHandWeapons/Bows/FourBow1","class":57,"domain":1}]},
        "mods":{"entries":[
            {"id":0,"key":"Strength1","minlvl":1,"group":4},
            {"id":520,"key":"LocalAddedFireDamage9","minlvl":75}]},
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
