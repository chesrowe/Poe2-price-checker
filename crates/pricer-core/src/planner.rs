//! PoE2's in-game Build Planner files.
//!
//! Since 0.5 the game's passive tree has a "Build Planner" button: it lists
//! the `*.build` files in `Documents\My Games\Path of Exile 2\BuildPlanner`
//! (a file watcher picks up new ones while the game runs) and highlights
//! the chosen build's passives on the tree, its skills and its gear hints.
//! GGG documents the format for third-party tools to write ("File Formats",
//! Build Planner, version 1, marked experimental): one JSON `Build` object.
//! poe.ninja exports to it too.
//!
//! The app writes one from the Path of Building build it has (plan
//! included), so a plan made in the app (the optimizer's, say) shows in the
//! game's own tree. The helper's driver makes the object, by the game ids
//! PoB's data carries; this module holds its shape, checks it against the
//! docs' rules before anything is written, and names the file. Writing is
//! the app's (`pricer-app`'s `planner`), as this crate does no I/O.
//!
//! Everything is read leniently from the driver (a field it leaves out is
//! simply absent) and written with only what's set, so the file holds
//! nothing the docs don't define.

use serde::{Deserialize, Serialize};

/// The folder (under the game's `Documents\My Games\Path of Exile 2`) the
/// game lists planner builds from.
pub const DIR_NAME: &str = "BuildPlanner";

/// The file extension the game looks for.
pub const EXTENSION: &str = "build";

/// The `author` every file the app writes carries. It is how the app
/// knows a file in the game's folder is its own: "Remove" only ever deletes
/// a file that says this (a build from poe.ninja, or one the player put
/// there, is never touched). Set when writing, so no file goes out without
/// it.
pub const AUTHOR: &str = "poe2-pricer";

/// Whether a planner file's text is one the app wrote ([`AUTHOR`]). A file
/// that doesn't read as a build at all isn't the app's either.
pub fn written_by_app(text: &str) -> bool {
    serde_json::from_str::<Build>(text).is_ok_and(|b| b.author.as_deref() == Some(AUTHOR))
}

/// The docs' weapon-set index runs 0 to 2 inclusive.
const MAX_WEAPON_SET: u8 = 2;

/// A build for the planner: the docs' `Build` object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Build {
    /// Required: the name the game's drop-down shows.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The ascendancy's internal id (`Warrior1`), as PoB's tree names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ascendancy: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passives: Vec<Passive>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<Skill>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inventory_slots: Vec<InventorySlot>,
}

/// A passive (`BuildPassive`): its `PassiveSkills` id (`melee17`,
/// `AscendancyWarrior1Notable4`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Passive {
    pub id: String,
    /// 1 or 2: a weapon set's passive (PoB's weapon-set allocation).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon_set: Option<u8>,
    /// The hover note: an attribute passive's pick, a socket's jewel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub additional_text: Option<String>,
}

/// A skill gem (`BuildSkill`), by its `BaseItemTypes` id
/// (`Metadata/Items/Gems/SkillGemEarthquake`), with its supports.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Skill {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub additional_text: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub support_skills: Vec<Support>,
}

/// A support gem (`BuildSupport`), by its `BaseItemTypes` id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Support {
    pub id: String,
}

/// A gear slot's hint (`BuildInventorySlot`): by the game's inventory id
/// (`Weapon1`, `Helm1`, `Ring2`), a unique's name or a note.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InventorySlot {
    pub inventory_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unique_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub additional_text: Option<String>,
}

/// What the helper answers: the build, and how many allocated passives
/// had no game id in PoB's data (left out of the file; the app says so).
#[derive(Debug, Clone, Deserialize)]
pub struct Made {
    pub build: Build,
    #[serde(default)]
    pub missing: u32,
}

impl Build {
    /// The docs' rules a file must meet, checked before it's written: a
    /// file the game can't read would just be missing from its list, with
    /// no word why. Returns what's wrong, if anything.
    pub fn problem(&self) -> Option<String> {
        if self.name.trim().is_empty() {
            return Some("the build has no name".into());
        }
        if let Some(p) = self.passives.iter().find(|p| p.id.trim().is_empty()) {
            return Some(format!("a passive has no id ({p:?})"));
        }
        if let Some(p) = self
            .passives
            .iter()
            .find(|p| p.weapon_set.is_some_and(|w| w > MAX_WEAPON_SET))
        {
            return Some(format!("{} is in weapon set {:?}", p.id, p.weapon_set));
        }
        let gem_ids = self
            .skills
            .iter()
            .flat_map(|s| std::iter::once(&s.id).chain(s.support_skills.iter().map(|x| &x.id)));
        for id in gem_ids {
            // A gem is named by its item: `Metadata/Items/Gems/...`.
            if !id.starts_with("Metadata/Items/") {
                return Some(format!("{id} isn't a gem's item id"));
            }
        }
        if let Some(s) = self
            .inventory_slots
            .iter()
            .find(|s| s.inventory_id.trim().is_empty())
        {
            return Some(format!("a gear slot has no inventory id ({s:?})"));
        }
        None
    }

    /// The file's text: pretty JSON (a person may open it), ending in a
    /// newline.
    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).unwrap_or_default();
        text.push('\n');
        text
    }

    /// How the app sums it up: "120 passives, 6 skills, 9 gear slots".
    pub fn summary(&self) -> String {
        fn n(count: usize, one: &str) -> String {
            format!("{count} {one}{}", if count == 1 { "" } else { "s" })
        }
        format!(
            "{}, {}, {}",
            n(self.passives.len(), "passive"),
            n(self.skills.len(), "skill"),
            n(self.inventory_slots.len(), "gear slot")
        )
    }
}

/// The file's name for a build: its name, with what Windows refuses in a
/// file name (and control characters) made `_`, trimmed of the dots and
/// spaces Windows drops at the end, `.build` added. A name with nothing
/// left is "Build". The same name always gives the same file, so sending
/// a build again replaces it in the game's list rather than adding one.
pub fn file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let clean = clean.trim().trim_end_matches(['.', ' ']).trim();
    // Kept short: a long build name shouldn't make a path Windows refuses.
    let clean: String = clean.chars().take(80).collect();
    let stem = if clean.trim().is_empty() {
        "Build"
    } else {
        clean.trim()
    };
    format!("{stem}.{EXTENSION}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the driver answers, as the docs' example has it (trimmed).
    fn made() -> Made {
        serde_json::from_str(
            r#"{"ok":true,"missing":1,"build":{
                "name":"Titan Warrior","author":"poe2-pricer",
                "ascendancy":"Warrior1",
                "passives":[{"id":"melee17"},
                    {"id":"strength89","additional_text":"<b>{Strength}"},
                    {"id":"AscendancyWarrior1Notable4"},
                    {"id":"duration_spells5","weapon_set":2}],
                "skills":[{"id":"Metadata/Items/Gems/SkillGemEarthquake",
                    "support_skills":[{"id":"Metadata/Items/Gems/SupportGemAftershock"}]},
                    {"id":"Metadata/Items/Gems/SkillGemBoneshatter","support_skills":[]}],
                "inventory_slots":[{"inventory_id":"Weapon1","unique_name":"Hrimnor's Hymn"},
                    {"inventory_id":"Ring1","additional_text":"<silver>{Ruby Ring}\n+30 to maximum Life"}]}}"#,
        )
        .unwrap()
    }

    #[test]
    fn the_drivers_answer_reads_and_passes_the_docs_rules() {
        let m = made();
        assert_eq!(m.missing, 1);
        assert_eq!(m.build.problem(), None);
        assert_eq!(m.build.summary(), "4 passives, 2 skills, 2 gear slots");
    }

    #[test]
    fn the_file_holds_only_what_is_set() {
        let text = made().build.to_json();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        // Unset fields are left out, not written as null or [].
        assert!(v.get("link").is_none());
        assert!(v["passives"][0].get("weapon_set").is_none());
        assert_eq!(v["passives"][3]["weapon_set"], 2);
        assert!(v["skills"][1].get("support_skills").is_none());
        assert_eq!(v["ascendancy"], "Warrior1");
        assert!(text.ends_with("}\n"));
        // And it reads back the same.
        let back: Build = serde_json::from_str(&text).unwrap();
        assert_eq!(back, made().build);
    }

    #[test]
    fn a_build_the_game_couldnt_read_is_refused() {
        let mut b = made().build;
        b.name = "  ".into();
        assert!(b.problem().unwrap().contains("no name"));

        let mut b = made().build;
        b.passives[0].weapon_set = Some(3);
        assert!(b.problem().unwrap().contains("weapon set"));

        let mut b = made().build;
        b.passives[1].id.clear();
        assert!(b.problem().unwrap().contains("no id"));

        // PoB's own build files name gems `Metadata/Items/Gem/...`, but a
        // gem's skill id (`EarthquakePlayer`) isn't an item at all.
        let mut b = made().build;
        b.skills[0].support_skills[0].id = "SupportAftershockPlayer".into();
        assert!(b.problem().unwrap().contains("isn't a gem's item id"));

        let mut b = made().build;
        b.inventory_slots[0].inventory_id.clear();
        assert!(b.problem().unwrap().contains("inventory id"));
    }

    #[test]
    fn only_the_apps_own_files_are_its_own() {
        let mut b = made().build;
        b.author = Some(AUTHOR.into());
        assert!(written_by_app(&b.to_json()));
        b.author = Some("poe.ninja".into());
        assert!(!written_by_app(&b.to_json()));
        b.author = None;
        assert!(!written_by_app(&b.to_json()));
        assert!(!written_by_app("not json"));
    }

    #[test]
    fn file_names_are_ones_windows_takes() {
        assert_eq!(file_name("Poison Shadow"), "Poison Shadow.build");
        assert_eq!(file_name("a/b: c?"), "a_b_ c_.build");
        assert_eq!(file_name("Trailing. . "), "Trailing.build");
        assert_eq!(file_name("  "), "Build.build");
        assert_eq!(file_name("..."), "Build.build");
        assert_eq!(file_name("tab\there"), "tab_here.build");
        let long = "x".repeat(300);
        assert_eq!(file_name(&long), format!("{}.build", "x".repeat(80)));
    }
}
