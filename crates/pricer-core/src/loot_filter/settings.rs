//! The loot filter's settings, as the Loot filter window edits them and the
//! app keeps them (`loot_filter.json` beside the config).
//!
//! They are not in `config.toml` (`config::KEYS`): they hold lists (the
//! player's groups and their items) that TOML keys with comments would make
//! hard to read and edit by hand, and nothing outside the loot filter reads
//! them. Every field has a default, so a file from an older version (or
//! one edited by hand with fields missing) still reads.
//!
//! The meanings follow MrW Overlay's `filter.Config` (see `mod.rs`), with
//! its legacy fields and migrations left out: we start at its version 5.

use serde::{Deserialize, Serialize};

/// The most groups the player can make (MrW's limit: more makes the window
/// and the filter hard to follow).
pub const MAX_GROUPS: usize = 12;
/// The largest stack a list entry can ask for ("Verisium|x500"); larger
/// stacks don't drop.
pub const MAX_MIN_STACK: u32 = 5000;
/// The slider ranges: the game's `UnidentifiedItemTier`, `GemLevel` of
/// skill/spirit and support gems, and `WaystoneTier`.
pub const MAX_RARE_TIER: u8 = 5;
pub const MAX_UNCUT_GEM_LEVEL: u8 = 20;
pub const MAX_SUPPORT_GEM_LEVEL: u8 = 5;
pub const MAX_WAYSTONE_TIER: u8 = 15;
/// NeverSink's strictness levels, softest first (its file names).
pub const STRICTNESS: [&str; 7] = [
    "0-SOFT",
    "1-REGULAR",
    "2-SEMI-STRICT",
    "3-STRICT",
    "4-VERY-STRICT",
    "5-UBER-STRICT",
    "6-UBER-PLUS-STRICT",
];
/// The hours between automatic updates the window offers the least and most
/// of. Prices on poe.ninja move by the hour at most, and each update asks
/// poe.ninja for ~20 answers of its 30-an-hour budget (CLAUDE.md rule 6),
/// so more often than hourly would only spend that budget.
pub const MIN_UPDATE_HOURS: u32 = 1;
pub const MAX_UPDATE_HOURS: u32 = 24;

/// A currency a threshold is given in. Only the three the game's players
/// price in; the rest would make the setting harder to read than it helps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    #[default]
    Exalted,
    Chaos,
    Divine,
}

impl Unit {
    pub const ALL: [Unit; 3] = [Unit::Exalted, Unit::Chaos, Unit::Divine];

    /// The trade site's id of the currency (what `price::Rates` knows it by).
    pub fn id(self) -> &'static str {
        match self {
            Unit::Exalted => "exalted",
            Unit::Chaos => "chaos",
            Unit::Divine => "divine",
        }
    }

    /// Its short name in the window and the filter's comments.
    pub fn short(self) -> &'static str {
        match self {
            Unit::Exalted => "ex",
            Unit::Chaos => "c",
            Unit::Divine => "div",
        }
    }
}

/// What happens to a drop worth less than the threshold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cheap {
    /// Hidden (the game's Hide: it shows while Alt is held).
    #[default]
    Hide,
    /// Shown small and grey.
    Dim,
    /// Left to NeverSink: only the valuable ones are marked.
    Leave,
}

impl Cheap {
    pub const ALL: [Cheap; 3] = [Cheap::Hide, Cheap::Dim, Cheap::Leave];

    pub fn label(self) -> &'static str {
        match self {
            Cheap::Hide => "Hide",
            Cheap::Dim => "Dim",
            Cheap::Leave => "Leave to NeverSink",
        }
    }
}

/// A slider that starts with two stops before its numbers: "Off" writes no
/// rule (NeverSink decides), "Hide" hides that kind outright, and a number
/// shows that tier or level and above and hides the rest.
///
/// Kept in the file as MrW's numbers (-1 off, -2 hide, else the number), so
/// a hand edit reads the way MrW's documentation says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(from = "i32", into = "i32")]
pub enum Slider {
    #[default]
    Off,
    Hide,
    From(u8),
}

impl From<i32> for Slider {
    fn from(n: i32) -> Self {
        match n {
            -2 => Slider::Hide,
            n if n <= 0 => Slider::Off,
            n => Slider::From(u8::try_from(n).unwrap_or(u8::MAX)),
        }
    }
}

impl From<Slider> for i32 {
    fn from(s: Slider) -> Self {
        match s {
            Slider::Off => -1,
            Slider::Hide => -2,
            Slider::From(n) => i32::from(n),
        }
    }
}

impl Slider {
    /// The slider kept within `1..=max` (a number past it is `max`).
    fn clamped(self, max: u8) -> Self {
        match self {
            Slider::From(n) => Slider::From(n.clamp(1, max)),
            other => other,
        }
    }

    /// How a section heading names it: "none", "hidden", "3+" or "T14+".
    pub fn label(self, prefix: &str) -> String {
        match self {
            Slider::Off => "none".into(),
            Slider::Hide => "hidden".into(),
            Slider::From(n) => format!("{prefix}{n}+"),
        }
    }
}

/// What a group of the player's does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupMode {
    /// Its items are always shown, in its look.
    #[default]
    Show,
    /// Its items are always hidden (before any price rule).
    Hide,
    /// Every priced item worth its threshold or more gets its look: a
    /// second, higher tier above the main threshold ("1 divine and up").
    Value,
}

impl GroupMode {
    pub const ALL: [GroupMode; 3] = [GroupMode::Show, GroupMode::Hide, GroupMode::Value];

    pub fn label(self) -> &'static str {
        match self {
            GroupMode::Show => "Show",
            GroupMode::Hide => "Hide",
            GroupMode::Value => "Worth at least",
        }
    }
}

/// One of the player's own groups.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Group {
    pub name: String,
    pub mode: GroupMode,
    /// Show and hide groups' items: base types, unique names, or a base
    /// with a suffix (see [`ListEntry::parse`]).
    pub items: Vec<String>,
    /// A show group that beats the price looks: without it, an item that is
    /// valuable anyway keeps its louder price look.
    pub always: bool,
    /// A value group's threshold.
    pub threshold: f64,
    pub unit: Unit,
}

impl Default for Group {
    fn default() -> Self {
        Self {
            name: "My group".into(),
            mode: GroupMode::Show,
            items: Vec::new(),
            always: false,
            threshold: 1.0,
            unit: Unit::Divine,
        }
    }
}

/// Which rarities of a base a list entry covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    All,
    /// "Sapphire|unique": its unique items only.
    Unique,
    /// "Utility Belt|nonunique": every rarity but unique (Mageblood stays).
    NonUnique,
}

/// A list entry, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListEntry<'a> {
    pub name: &'a str,
    pub scope: Scope,
    /// "Simulacrum Splinter|x15": only stacks of at least this many (0:
    /// any).
    pub min_stack: u32,
}

impl<'a> ListEntry<'a> {
    /// Reads an entry as MrW writes them: a name, optionally followed by
    /// `|unique`, `|nonunique` or `|x<stack>`.
    pub fn parse(raw: &'a str) -> Self {
        let raw = raw.trim();
        if let Some(n) = raw.strip_suffix("|nonunique") {
            return Self {
                name: n.trim(),
                scope: Scope::NonUnique,
                min_stack: 0,
            };
        }
        if let Some(n) = raw.strip_suffix("|unique") {
            return Self {
                name: n.trim(),
                scope: Scope::Unique,
                min_stack: 0,
            };
        }
        if let Some(i) = raw.rfind("|x")
            && i > 0
            && let Ok(n) = raw[i + 2..].parse::<u32>()
            && n > 0
        {
            return Self {
                name: raw[..i].trim(),
                scope: Scope::All,
                min_stack: n.min(MAX_MIN_STACK),
            };
        }
        Self {
            name: raw,
            scope: Scope::All,
            min_stack: 0,
        }
    }
}

/// Everything the Loot filter window sets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Write the filter, and keep it up to date while the app runs. Off by
    /// default: the app writes nothing to the game's folder until asked.
    pub enabled: bool,
    /// NeverSink's strictness, an index into [`STRICTNESS`].
    pub strictness: u8,
    /// The file's name in the game's filter folder, without `.filter`.
    pub filter_name: String,
    /// The value threshold: items worth less are hidden or dimmed
    /// ([`Self::cheap`]), items worth more are marked.
    pub min_value: f64,
    pub unit: Unit,
    /// Switches the threshold off (keeping its value): no item is marked or
    /// hidden for its price, the value groups aside.
    pub threshold_off: bool,
    pub cheap: Cheap,
    /// Hide every normal, magic and rare piece of equipment the rules above
    /// it didn't show (a strict end-game filter).
    pub hide_other_gear: bool,
    /// Unidentified rare equipment from this tier up (`UnidentifiedItemTier`).
    pub rare_tier: Slider,
    /// The same for rare jewels.
    pub rare_jewel_tier: Slider,
    /// Show normal/magic/rare equipment with at least this quality (0: off).
    pub quality: u8,
    pub waystone_tier: Slider,
    /// Uncut skill and spirit gems from this level up.
    pub uncut_gem_level: Slider,
    /// Uncut support gems, which drop far more often, have their own.
    pub uncut_support_level: Slider,
    pub pinnacle_keys: bool,
    pub hide_exalted: bool,
    pub hide_gold: bool,
    /// Repeat NeverSink's exotic gear rules (valuable bases, identified
    /// items with valuable mods) ahead of ours, so our hides can't swallow
    /// them.
    pub show_exotics: bool,
    /// Never hidden, but plain: "always show this".
    pub always_show: Vec<String>,
    /// Bases worth an Orb of Chance (their uniques): normal ones shown.
    pub chance_bases: Vec<String>,
    pub groups: Vec<Group>,
    /// Hours between automatic updates while the app runs.
    pub update_hours: u32,
    /// After a new filter is written, type `/reloaditemfilter` into the
    /// game's chat once the next loading screen ends, so the game reads the
    /// new prices without the player picking the filter again. Ches chose
    /// this on 2026-12-19 ("if it's only refreshing every so often, I don't
    /// really care about that technically being a macro"), as MrW Overlay
    /// does; on by default, and it can be switched off here.
    pub reload_in_game: bool,
}

impl Default for Settings {
    /// MrW's recommended start: a 10 ex threshold that hides the cheap,
    /// NeverSink's Strict, the sliders off (NeverSink decides until the
    /// player picks a tier).
    fn default() -> Self {
        Self {
            enabled: false,
            strictness: 3,
            filter_name: "poe2-pricer".into(),
            min_value: 10.0,
            unit: Unit::Exalted,
            threshold_off: false,
            cheap: Cheap::Hide,
            hide_other_gear: false,
            rare_tier: Slider::Off,
            rare_jewel_tier: Slider::Off,
            quality: 0,
            waystone_tier: Slider::Off,
            uncut_gem_level: Slider::Off,
            uncut_support_level: Slider::Off,
            pinnacle_keys: true,
            hide_exalted: false,
            hide_gold: false,
            show_exotics: true,
            always_show: vec!["Mirror of Kalandra".into(), "Albino Rhoa Feather".into()],
            chance_bases: vec!["Heavy Belt".into(), "Utility Belt".into()],
            groups: Vec::new(),
            update_hours: 4,
            reload_in_game: true,
        }
    }
}

impl Settings {
    /// Reads a kept file; a file that doesn't read gives the defaults (the
    /// caller says so: the player's settings are then not lost on disk until
    /// saved over).
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        let mut s: Settings = serde_json::from_str(text)?;
        s.normalize();
        Ok(s)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Brings every value into its range: a hand-edited file, or a window
    /// slider past its end, can't make the filter the game refuses.
    pub fn normalize(&mut self) {
        self.strictness = self.strictness.min(STRICTNESS.len() as u8 - 1);
        self.filter_name = clean_file_name(&self.filter_name);
        if self.filter_name.is_empty() {
            self.filter_name = Settings::default().filter_name;
        }
        if !self.min_value.is_finite() || self.min_value < 0.0 {
            self.min_value = 0.0;
        }
        self.rare_tier = self.rare_tier.clamped(MAX_RARE_TIER);
        self.rare_jewel_tier = self.rare_jewel_tier.clamped(MAX_RARE_TIER);
        self.waystone_tier = self.waystone_tier.clamped(MAX_WAYSTONE_TIER);
        self.uncut_gem_level = self.uncut_gem_level.clamped(MAX_UNCUT_GEM_LEVEL);
        self.uncut_support_level = self.uncut_support_level.clamped(MAX_SUPPORT_GEM_LEVEL);
        // The game's quality caps at 20% on normal items; MrW's slider stops
        // at 30 for corrupted or exceptional ones.
        self.quality = self.quality.min(30);
        self.update_hours = self.update_hours.clamp(MIN_UPDATE_HOURS, MAX_UPDATE_HOURS);
        self.groups.truncate(MAX_GROUPS);
        for g in &mut self.groups {
            g.name = clean_text(&g.name);
            if !g.threshold.is_finite() || g.threshold < 0.0 {
                g.threshold = 0.0;
            }
            g.items = clean_list(&g.items);
        }
        self.always_show = clean_list(&self.always_show);
        self.chance_bases = clean_list(&self.chance_bases);
    }

    /// The threshold in exalted orbs, by `ex_per` (what one of a unit is
    /// worth in exalted).
    pub fn threshold_ex(&self, ex_per: impl Fn(Unit) -> Option<f64>) -> f64 {
        to_ex(self.min_value, self.unit, ex_per)
    }

    /// The name of NeverSink's file at this strictness.
    pub fn neversink_file(&self) -> String {
        let level = STRICTNESS[usize::from(self.strictness.min(6))];
        format!("NeverSink's filter 2 - {level}.filter")
    }
}

/// `value` of `unit` in exalted; 0 when the unit's rate isn't known (the
/// threshold then marks everything priced, and the caller warns: a threshold
/// that hides everything would be worse).
pub fn to_ex(value: f64, unit: Unit, ex_per: impl Fn(Unit) -> Option<f64>) -> f64 {
    match unit {
        Unit::Exalted => value,
        other => ex_per(other).map_or(0.0, |r| value * r),
    }
}

/// Text the player typed, as the filter can take it: no line breaks (a
/// group name ends up in a comment, and a break would start a rule line of
/// its own) and no quotes (they would end a quoted name early).
pub fn clean_text(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .filter(|c| *c != '"')
        .collect::<String>()
        .trim()
        .to_owned()
}

/// A list's entries cleaned, without blanks or repeats (first kept).
fn clean_list(items: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in items {
        let s = clean_text(raw);
        if !s.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(&s)) {
            out.push(s);
        }
    }
    out
}

/// A file name the game's folder can take: letters, digits, spaces, `-`
/// and `_` only (Windows refuses `\/:*?"<>|`; the rest keeps it readable).
fn clean_file_name(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        .collect::<String>()
        .trim()
        .chars()
        .take(64)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_or_partial_file_reads_as_the_defaults() {
        assert_eq!(Settings::from_json("{}").unwrap(), Settings::default());
        let s = Settings::from_json(r#"{"min_value": 25, "waystone_tier": 14}"#).unwrap();
        assert_eq!(s.min_value, 25.0);
        assert_eq!(s.waystone_tier, Slider::From(14));
        assert_eq!(s.strictness, 3);
    }

    #[test]
    fn sliders_keep_mrws_numbers() {
        let mut s = Settings {
            rare_tier: Slider::Hide,
            uncut_gem_level: Slider::From(18),
            ..Settings::default()
        };
        s.normalize();
        let json = s.to_json();
        assert!(json.contains(r#""rare_tier": -2"#), "{json}");
        assert!(json.contains(r#""waystone_tier": -1"#), "{json}");
        assert!(json.contains(r#""uncut_gem_level": 18"#), "{json}");
        assert_eq!(Settings::from_json(&json).unwrap(), s);
    }

    #[test]
    fn out_of_range_values_are_brought_in() {
        let s = Settings::from_json(
            r#"{"strictness": 9, "waystone_tier": 40, "uncut_support_level": 9,
                "filter_name": "a/b:c\"d", "min_value": -3, "update_hours": 0,
                "always_show": [" Divine Orb ", "divine orb", "", "Bad\nName"]}"#,
        )
        .unwrap();
        assert_eq!(s.strictness, 6);
        assert_eq!(s.waystone_tier, Slider::From(15));
        assert_eq!(s.uncut_support_level, Slider::From(5));
        assert_eq!(s.filter_name, "abcd");
        assert_eq!(s.min_value, 0.0);
        assert_eq!(s.update_hours, 1);
        assert_eq!(s.always_show, ["Divine Orb", "Bad Name"]);
    }

    #[test]
    fn list_entries_read_their_suffixes() {
        let e = ListEntry::parse("Utility Belt|nonunique");
        assert_eq!(
            (e.name, e.scope, e.min_stack),
            ("Utility Belt", Scope::NonUnique, 0)
        );
        let e = ListEntry::parse(" Sapphire |unique");
        assert_eq!((e.name, e.scope), ("Sapphire", Scope::Unique));
        let e = ListEntry::parse("Verisium|x99999");
        assert_eq!((e.name, e.min_stack), ("Verisium", MAX_MIN_STACK));
        // Not a stack: "|x" with no number stays part of the name.
        assert_eq!(ListEntry::parse("Odd|xy").name, "Odd|xy");
    }

    #[test]
    fn a_threshold_converts_by_the_rate_given() {
        let s = Settings {
            min_value: 2.0,
            unit: Unit::Divine,
            ..Settings::default()
        };
        assert_eq!(
            s.threshold_ex(|u| (u == Unit::Divine).then_some(400.0)),
            800.0
        );
        assert_eq!(s.threshold_ex(|_| None), 0.0);
        assert_eq!(Settings::default().threshold_ex(|_| None), 10.0);
    }

    #[test]
    fn neversinks_file_is_named_by_strictness() {
        assert_eq!(
            Settings::default().neversink_file(),
            "NeverSink's filter 2 - 3-STRICT.filter"
        );
    }
}
