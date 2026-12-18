//! The Skills window: Path of Building's Skills tab for the build in use
//! (the character being played): its socket groups and their gems, as
//! `pob-calc`'s `skills` answers, and every gem PoB knows (for adding).

use serde::{Deserialize, Serialize};

use crate::pob::{CalcBuild, Edits};

/// The helper's answer to `skills`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SkillsInfo {
    #[serde(flatten)]
    pub build: CalcBuild,
    #[serde(default)]
    pub groups: Vec<SkillGroup>,
    /// Every gem PoB knows, by name.
    #[serde(default)]
    pub catalogue: Vec<GemEntry>,
    #[serde(default)]
    pub edits: Edits,
}

/// A socket group, as PoB's Skills tab lists it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SkillGroup {
    /// PoB's label for it (its own, or its first skill's).
    #[serde(default)]
    pub label: String,
    /// The label set on the group ("" = none).
    #[serde(default)]
    pub own_label: String,
    #[serde(default)]
    pub slot: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Counted in PoB's Full DPS.
    #[serde(default)]
    pub full_dps: bool,
    /// The main skill's group.
    #[serde(default)]
    pub main: bool,
    /// What gives it, when an item or the weapon does (it can't be edited
    /// then, as in PoB).
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub gems: Vec<SkillGem>,
    /// Its active skills, by PoB's names.
    #[serde(default)]
    pub skills: Vec<String>,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SkillGem {
    pub name: String,
    #[serde(default)]
    pub level: u32,
    #[serde(default)]
    pub quality: u32,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub support: bool,
    /// `str`, `dex`, `int`, or none (white).
    #[serde(default)]
    pub colour: Option<String>,
    #[serde(default)]
    pub max_level: Option<u32>,
    /// PoB's word on it ("Unrecognised gem name ...").
    #[serde(default)]
    pub error: Option<String>,
}

/// A gem PoB knows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GemEntry {
    pub name: String,
    #[serde(default)]
    pub support: bool,
    #[serde(default)]
    pub colour: Option<String>,
    #[serde(default)]
    pub tier: Option<u32>,
    #[serde(default)]
    pub lineage: Option<bool>,
    #[serde(default)]
    pub tags: Option<String>,
}

impl SkillGroup {
    /// Whether the app may change it (PoB doesn't let an item's be).
    pub fn editable(&self) -> bool {
        self.source.is_none()
    }

    /// The group's title, as PoB's list shows it.
    pub fn title(&self) -> String {
        let label = if self.label.trim().is_empty() {
            "<No active skills>"
        } else {
            self.label.trim()
        };
        match &self.slot {
            Some(slot) if !slot.is_empty() => format!("{label} ({slot})"),
            _ => label.to_owned(),
        }
    }
}

/// Where the group at `i` (from 0) is once the group at `removed` is
/// taken out: a place up when it was after it, `None` for that group.
pub fn after_removal(i: usize, removed: usize) -> Option<usize> {
    match i.cmp(&removed) {
        std::cmp::Ordering::Less => Some(i),
        std::cmp::Ordering::Equal => None,
        std::cmp::Ordering::Greater => Some(i - 1),
    }
}

impl SkillsInfo {
    /// Gems whose name holds `find` (any case), supports or actives, best
    /// matches (starting with it) first, at most `max`.
    pub fn find_gems(&self, find: &str, support: Option<bool>, max: usize) -> Vec<&GemEntry> {
        let find = find.trim().to_lowercase();
        if find.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<&GemEntry> = self
            .catalogue
            .iter()
            .filter(|g| support.is_none_or(|s| g.support == s))
            .filter(|g| g.name.to_lowercase().contains(&find))
            .collect();
        found.sort_by_key(|g| (!g.name.to_lowercase().starts_with(&find), g.name.clone()));
        found.truncate(max);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_after_one_removed_move_up_a_place() {
        assert_eq!(after_removal(0, 1), Some(0));
        assert_eq!(after_removal(1, 1), None);
        assert_eq!(after_removal(2, 1), Some(1));
    }

    fn info() -> SkillsInfo {
        serde_json::from_str(
            r#"{"ok":true,"skill":"Fragmentation Rounds","dps":93.7,"dps_stat":"CombinedDPS",
                "groups":[{"label":"Fragmentation Rounds","own_label":"","enabled":true,
                  "full_dps":false,"main":true,"gems":[{"name":"Fragmentation Rounds",
                  "level":20,"quality":0,"enabled":true,"support":false,"colour":"str",
                  "max_level":20}],"skills":["Fragmentation Rounds"]},
                  {"label":"Crossbow Shot","slot":"Weapon 1","source":"Default Attack",
                  "gems":[{"name":"Crossbow Shot","level":20}],"skills":[]}],
                "catalogue":[{"name":"Brutality I","support":true,"colour":"str","tier":1},
                  {"name":"Lightning Arrow","support":false,"colour":"dex"},
                  {"name":"Arrow Brutality","support":true}],
                "edits":{"undo":0,"redo":0,"unsaved":false}}"#,
        )
        .unwrap()
    }

    #[test]
    fn groups_read_as_pobs_skills_tab_lists_them() {
        let i = info();
        assert!(i.groups[0].main && i.groups[0].editable());
        assert_eq!(i.groups[0].gems[0].colour.as_deref(), Some("str"));
        assert!(!i.groups[1].editable());
        assert_eq!(i.groups[1].title(), "Crossbow Shot (Weapon 1)");
        // Missing fields take PoB's defaults.
        assert!(i.groups[1].enabled && i.groups[1].gems[0].enabled);
    }

    #[test]
    fn gems_are_found_by_name_starting_matches_first() {
        let i = info();
        let names = |v: Vec<&GemEntry>| v.iter().map(|g| g.name.clone()).collect::<Vec<_>>();
        assert_eq!(
            names(i.find_gems("brutal", None, 10)),
            ["Brutality I", "Arrow Brutality"]
        );
        assert_eq!(
            names(i.find_gems("ARROW", Some(false), 10)),
            ["Lightning Arrow"]
        );
        assert!(i.find_gems(" ", None, 10).is_empty());
        assert_eq!(i.find_gems("r", None, 1).len(), 1);
    }
}
