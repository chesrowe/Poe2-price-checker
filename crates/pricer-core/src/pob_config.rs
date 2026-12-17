//! The Configuration window: Path of Building's Configuration tab for the
//! build in use (the character being played). PoB's own code says which
//! options apply to the build (`pob-calc`'s `config`); this reads its
//! answer, and says how each option's value reads.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::pob::{CalcBuild, Edits};

/// The helper's answer to `config`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConfigInfo {
    #[serde(flatten)]
    pub build: CalcBuild,
    #[serde(default)]
    pub sections: Vec<ConfigSection>,
    /// The Custom Modifiers box's groups.
    #[serde(default)]
    pub custom_mods: Vec<CustomMods>,
    /// The app's patches to PoB, and what each reads in the build.
    #[serde(default)]
    pub patches: Vec<Patch>,
    #[serde(default)]
    pub edits: Edits,
}

/// One of the app's patches to Path of Building: lines PoB doesn't read
/// yet (Ambushing, Darkness, Shades...), read by the app until PoB does.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Patch {
    pub name: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub about: String,
    #[serde(default = "yes")]
    pub on: bool,
    /// Path of Building reads the patch's lines itself now: not used.
    #[serde(default)]
    pub aside: bool,
    /// The build's lines it reads now (its gear, tree, skills, Custom
    /// Modifiers), as the last calculation took them.
    #[serde(default)]
    pub lines: Vec<String>,
}

/// A group of Custom Modifiers as the build holds it, with each line and
/// whether PoB reads it (a line it can't read does nothing).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CustomMods {
    pub title: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub lines: Vec<CustomLine>,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CustomLine {
    pub text: String,
    #[serde(default)]
    pub ok: bool,
}

impl CustomMods {
    /// The group as a change sends it.
    pub fn group(&self) -> crate::pob::CustomModGroup {
        crate::pob::CustomModGroup {
            title: self.title.clone(),
            enabled: self.enabled,
            text: self.text.clone(),
        }
    }

    /// The lines PoB can't read.
    pub fn unread(&self) -> impl Iterator<Item = &str> {
        self.lines.iter().filter(|l| !l.ok).map(|l| l.text.as_str())
    }
}

/// A box of the tab (General, When In Combat, For Effective DPS, Enemy
/// Stats...), with the options PoB shows for the build.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConfigSection {
    pub section: String,
    /// PoB's column (1 to 3).
    #[serde(default)]
    pub col: Option<u32>,
    #[serde(default)]
    pub options: Vec<ConfigOption>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConfigOption {
    /// PoB's name for it (`conditionEnemyPoisoned`).
    pub var: String,
    /// `check`, `count`, `integer`, `countAllowZero`, `float`, `list`,
    /// `text`.
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub label: String,
    /// Its value; `None`: not set (the default holds).
    #[serde(default)]
    pub value: Option<Value>,
    #[serde(default)]
    pub default: Option<Value>,
    /// A list's choices.
    #[serde(default)]
    pub list: Option<Vec<Choice>>,
    #[serde(default)]
    pub tooltip: Option<String>,
    /// Set away from its default, though PoB says it doesn't apply to the
    /// build now (PoB shows these in red).
    #[serde(default)]
    pub unused: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub val: Value,
    pub label: String,
}

impl ConfigOption {
    /// The value in force: its own, or the default.
    pub fn current(&self) -> Option<&Value> {
        self.value
            .as_ref()
            .filter(|v| !v.is_null())
            .or(self.default.as_ref())
    }

    /// Whether it is set away from its default.
    pub fn changed(&self) -> bool {
        match (self.value.as_ref().filter(|v| !v.is_null()), &self.default) {
            (None, _) => false,
            (Some(v), Some(d)) => !same(v, d),
            (Some(v), None) => !(v == &Value::Bool(false) || v == &Value::from(0)),
        }
    }

    /// A check's state.
    pub fn on(&self) -> bool {
        self.current().and_then(Value::as_bool).unwrap_or(false)
    }

    /// A number's value (0 when not set).
    pub fn number(&self) -> f64 {
        self.current().and_then(Value::as_f64).unwrap_or(0.0)
    }

    /// A list's choice in force, by its label.
    pub fn choice_label(&self) -> Option<&str> {
        let now = self.current()?;
        self.list
            .as_ref()?
            .iter()
            .find(|c| same(&c.val, now))
            .map(|c| c.label.as_str())
    }

    /// The value as words: `on`, `off`, `82`, `Pinnacle`.
    pub fn shown(&self) -> String {
        match self.kind.as_str() {
            "check" => if self.on() { "on" } else { "off" }.to_owned(),
            "list" => self
                .choice_label()
                .map(str::to_owned)
                .or_else(|| self.current().map(plain_value))
                .unwrap_or_default(),
            _ => self.current().map(plain_value).unwrap_or_default(),
        }
    }
}

/// Two values the same, numbers by value (PoB's 1 and 1.0).
fn same(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => (x - y).abs() < 1e-9,
        _ => a == b,
    }
}

fn plain_value(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 => format!("{f:.0}"),
            _ => n.to_string(),
        },
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn info() -> ConfigInfo {
        serde_json::from_value(json!({
            "ok": true, "skill": "Viper Strike",
            "sections": [
                {"section": "For Effective DPS", "col": 1, "options": [
                    {"var": "conditionEnemyPoisoned", "kind": "check", "label": "Is the enemy Poisoned?", "default": false},
                    {"var": "enemyDistance", "kind": "count", "label": "Distance to enemy", "default": 20, "value": 35}
                ]},
                {"section": "Enemy Stats", "col": 2, "options": [
                    {"var": "enemyIsBoss", "kind": "list", "label": "Is the enemy a Boss?", "value": "Pinnacle", "default": "Pinnacle",
                     "list": [{"val": "None", "label": "No"}, {"val": "Pinnacle", "label": "Pinnacle Boss"}]},
                    {"var": "resistancePenalty", "kind": "list", "label": "Elemental Resistance penalty", "value": -60.0, "default": -60,
                     "list": [{"val": 0, "label": "Act 1 (0%)"}, {"val": -60, "label": "Endgame (-60%)"}]},
                    {"var": "conditionEnemyBlinded", "kind": "check", "label": "Is the enemy Blinded?", "value": true, "default": false, "unused": true}
                ]}
            ]
        }))
        .unwrap()
    }

    #[test]
    fn the_tabs_options_read_as_pob_shows_them() {
        let i = info();
        let poisoned = &i.sections[0].options[0];
        assert!(!poisoned.on() && !poisoned.changed());
        assert_eq!(poisoned.shown(), "off");
        let distance = &i.sections[0].options[1];
        assert!(distance.changed());
        assert_eq!(distance.number(), 35.0);
        assert_eq!(distance.shown(), "35");
        let boss = &i.sections[1].options[0];
        assert_eq!(boss.choice_label(), Some("Pinnacle Boss"));
        assert!(!boss.changed());
        // -60.0 and -60 are one value.
        let penalty = &i.sections[1].options[1];
        assert_eq!(penalty.shown(), "Endgame (-60%)");
        assert!(!penalty.changed());
        let blinded = &i.sections[1].options[2];
        assert!(blinded.on() && blinded.changed() && blinded.unused);
    }
}
