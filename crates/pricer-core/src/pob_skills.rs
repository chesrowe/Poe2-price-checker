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
    /// The build's weapon sets (two, or three with what gives a third) and
    /// whether the group is used in each: PoB's "Set 1" and "Set 2" boxes.
    #[serde(default)]
    pub weapon_sets: Vec<SetTick>,
    /// Why those can't be chosen, when they can't.
    #[serde(default)]
    pub sets_fixed: Option<SetsFixed>,
}

/// One weapon set's box on a group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetTick {
    pub set: u32,
    pub on: bool,
    /// The set's weapon can use the group's skill. PoB keeps the box off,
    /// and greyed out, while it can't.
    #[serde(default = "yes")]
    pub fits: bool,
}

/// A group whose weapon sets PoB decides itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SetsFixed {
    /// The skill comes with a weapon (its default attack, or one it
    /// grants): used in that weapon's set only.
    Weapon,
    /// It reserves Spirit in every set: on in all of them.
    Spirit,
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

    /// Whether the box of a weapon set can be clicked: not one PoB decides,
    /// not one whose weapon can't use the skill, and not the only set the
    /// group is on (PoB never leaves a group on none; "Enabled" is what
    /// turns a skill off).
    pub fn set_editable(&self, set: u32) -> bool {
        self.sets_fixed.is_none()
            && self.weapon_sets.iter().any(|t| t.set == set && t.fits)
            && (self.weapon_sets.iter()).any(|t| (t.set == set && !t.on) || (t.set != set && t.on))
    }

    /// The sets the group is on once the box of `set` is clicked, for
    /// `Change::Group`'s `weapon_sets`.
    pub fn sets_with(&self, set: u32, on: bool) -> Vec<u32> {
        (self.weapon_sets.iter())
            .filter(|t| if t.set == set { on } else { t.on })
            .map(|t| t.set)
            .collect()
    }

    /// "Set 2" for a group not on every weapon set, so that a skill left
    /// off one (a friend's Cyclone, 2026-12-23) is seen on its closed row;
    /// `None` for one on all of them, the usual case, which needs no word.
    pub fn sets_label(&self) -> Option<String> {
        let on: Vec<String> = (self.weapon_sets.iter())
            .filter(|t| t.on)
            .map(|t| t.set.to_string())
            .collect();
        if on.is_empty() || on.len() == self.weapon_sets.len() {
            return None;
        }
        let word = if on.len() == 1 { "Set" } else { "Sets" };
        Some(format!("{word} {}", on.join(", ")))
    }

    /// Why a box can't be clicked, in words beside the boxes: a greyed box
    /// alone doesn't say.
    pub fn sets_note(&self) -> Option<String> {
        match self.sets_fixed {
            Some(SetsFixed::Weapon) => {
                return Some("Comes with the weapon, so it's on that weapon's set only.".into());
            }
            Some(SetsFixed::Spirit) => {
                return Some("Reserves Spirit in every set, so it's on in all of them.".into());
            }
            None => {}
        }
        let unfit: Vec<u32> = (self.weapon_sets.iter())
            .filter(|t| !t.fits)
            .map(|t| t.set)
            .collect();
        match unfit[..] {
            [] => None,
            [set] => Some(format!("Set {set}'s weapon can't use this skill.")),
            _ if unfit.len() == self.weapon_sets.len() => {
                Some("None of your weapons can use this skill.".into())
            }
            _ => Some("The other sets' weapons can't use this skill.".into()),
        }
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

    fn with_sets(ticks: &[(bool, bool)]) -> SkillGroup {
        SkillGroup {
            weapon_sets: (1..)
                .zip(ticks)
                .map(|(set, &(on, fits))| SetTick { set, on, fits })
                .collect(),
            ..SkillGroup::default()
        }
    }

    #[test]
    fn a_groups_weapon_sets_are_ticked_as_pobs_boxes_are() {
        // On both: either can go, and there's nothing to say.
        let both = with_sets(&[(true, true), (true, true)]);
        assert!(both.set_editable(1) && both.set_editable(2));
        assert_eq!(both.sets_with(1, false), [2]);
        assert_eq!((both.sets_label(), both.sets_note()), (None, None));
        // The friend's Cyclone: on set 2 only, set 1's weapon fits.
        let two = with_sets(&[(false, true), (true, true)]);
        assert!(two.set_editable(1));
        assert!(!two.set_editable(2), "the last set stays on");
        assert_eq!(two.sets_with(1, true), [1, 2]);
        assert_eq!(two.sets_label().as_deref(), Some("Set 2"));
        // A set whose weapon can't use it.
        let unfit = with_sets(&[(false, false), (true, true)]);
        assert!(!unfit.set_editable(1));
        assert_eq!(
            unfit.sets_note().as_deref(),
            Some("Set 1's weapon can't use this skill.")
        );
        // Three sets.
        let three = with_sets(&[(true, true), (false, true), (true, true)]);
        assert_eq!(three.sets_label().as_deref(), Some("Sets 1, 3"));
        // An answer without them (an older PoB): no boxes, no words.
        let none = SkillGroup::default();
        assert!(!none.set_editable(1));
        assert_eq!((none.sets_label(), none.sets_note()), (None, None));
    }

    #[test]
    fn sets_pob_decides_cant_be_changed_and_say_why() {
        for (word, why) in [("weapon", "Comes with"), ("spirit", "Reserves Spirit")] {
            let g: SkillGroup = serde_json::from_value(serde_json::json!({
                "sets_fixed": word,
                "weapon_sets": [{"set": 1, "on": true}, {"set": 2, "on": true}],
            }))
            .unwrap();
            assert!(!g.set_editable(1) && !g.set_editable(2));
            assert!(g.sets_note().unwrap().starts_with(why));
        }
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
