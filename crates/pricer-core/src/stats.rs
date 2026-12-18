//! The stat templates the game's mod lines are matched against (EE2's
//! `stats.ndjson`), indexed by template once at first use.
//!
//! A template is a mod line with its numbers replaced by `#`:
//! `+57 to Accuracy Rating` is `# to Accuracy Rating`. Some stats span lines;
//! their templates hold `\n`. Templates are indexed with each line trimmed, so
//! a stray leading space on a continuation line doesn't hide a match.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

use crate::data;
use crate::item::ModKind;

/// One stat: what the trade site calls it and how its value reads.
#[derive(Debug, Clone, PartialEq)]
pub struct Stat {
    /// The canonical template, e.g. `#% increased Armour`.
    pub reference: String,
    /// 1 if a higher value is better, -1 if lower is better, 0 if neither.
    pub better: i8,
    /// The value is a decimal.
    pub dp: bool,
    /// Trade ids by mod kind (`explicit`, `implicit`, `rune`...).
    pub trade_ids: HashMap<String, Vec<String>>,
    /// Filtered by an option (a named choice) rather than a number.
    pub option: bool,
    /// The trade site counts this stat the other way round (`reduced` for `increased`).
    pub inverted: bool,
    pub matchers: Vec<Matcher>,
}

impl Stat {
    /// The trade ids for a mod of this kind; empty if the trade site has none.
    pub fn ids_for(&self, kind: ModKind) -> &[String] {
        self.trade_ids
            .get(kind_key(kind))
            .map_or(&[], Vec::as_slice)
    }
}

/// One way the game writes a stat.
#[derive(Debug, Clone, PartialEq)]
pub struct Matcher {
    pub string: String,
    /// The form only the advanced copy shows, when it differs.
    pub advanced: Option<String>,
    /// The value this wording implies when it shows no number.
    pub value: Option<f64>,
    /// The wording says the opposite of the stat ("reduced" for "increased").
    pub negate: bool,
}

/// The trade id prefix and `trade.ids` key for a mod kind.
pub fn kind_key(kind: ModKind) -> &'static str {
    match kind {
        ModKind::Explicit => "explicit",
        ModKind::Implicit => "implicit",
        ModKind::Rune => "rune",
        ModKind::Enchant => "enchant",
        ModKind::Desecrated => "desecrated",
        ModKind::Crafted => "crafted",
        ModKind::Fractured => "fractured",
        ModKind::Pseudo => "pseudo",
    }
}

pub struct StatIndex {
    stats: Vec<Stat>,
    /// Normalized template -> (stat, matcher) pairs that write it.
    by_template: HashMap<String, Vec<(usize, usize)>>,
}

/// The index of the embedded stats, built on first use.
pub fn index() -> &'static StatIndex {
    static INDEX: OnceLock<StatIndex> = OnceLock::new();
    INDEX.get_or_init(|| StatIndex::from_ndjson(data::STATS_NDJSON))
}

/// A template as the index keys it: each line trimmed.
pub fn normalize(template: &str) -> String {
    template
        .split('\n')
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Deserialize)]
struct RawStat {
    #[serde(rename = "ref")]
    reference: String,
    #[serde(default)]
    better: i8,
    #[serde(default)]
    dp: bool,
    matchers: Vec<RawMatcher>,
    #[serde(default)]
    trade: RawTrade,
}

#[derive(Deserialize)]
struct RawMatcher {
    string: String,
    advanced: Option<String>,
    value: Option<f64>,
    #[serde(default)]
    negate: bool,
}

#[derive(Deserialize, Default)]
struct RawTrade {
    ids: Option<HashMap<String, Vec<String>>>,
    #[serde(default)]
    option: bool,
    #[serde(default)]
    inverted: bool,
}

/// Whether the trade site counts a stat by its "reduced"/"less" wording:
/// the stat's reference (the site's own text) is the negated wording of an
/// "increased"/"more" pair, so "30% reduced" is +30 there, not -30. EE2's
/// data marks only some of these `inverted` ("#% less Damage" is, "#% less
/// maximum Life" isn't); the site stores all of them positive (checked live
/// on 2026-12-14 for chill on you, less maximum Life and a waystone's less
/// recovery: `min 1` finds them, `max -1` finds none).
fn counted_as_reduced(raw: &RawStat) -> bool {
    let wording = |negate: bool| {
        raw.matchers
            .iter()
            .filter(move |m| m.negate == negate)
            .map(|m| m.string.as_str())
    };
    raw.reference.contains('#')
        && wording(true).any(|w| w == raw.reference)
        && wording(false).next().is_some()
        && !wording(false).any(|w| w == raw.reference)
}

/// Stats EE2's data marks `better: 1` though less of them is better: a
/// reduction of something that hurts you ("reduced effect of Curses on
/// you"), or the "increased" form of one ("increased Duration of Ailments
/// on You", "increased Strength Requirement"). Their sign is turned round,
/// so a reduction starts on and asks for at least as much reduction.
const LESS_IS_BETTER: &[&str] = &[
    "#% reduced effect of Curses on you",
    "#% reduced Slowing Potency of Debuffs on You if you've used a Charm Recently",
    "Undead Minions have #% reduced Reservation",
    "#% increased Duration of Ailments on You",
    "#% increased Effect of Non-Damaging Ailments on you",
    "#% increased Poison Duration on you",
    "#% increased Strength Requirement",
    "Equipment and Skill Gems have #% increased Attribute Requirements",
    "#% increased Cost of Skills for each 200 total Mana Spent Recently",
    "Bonded: #% increased Effect of Non-Damaging Ailments on you",
    "Bonded: #% increased Magnitude of Bleeding on You",
    "Bonded: #% increased Slowing Potency of Debuffs on You",
    "Notable Passive Skills in Radius also grant #% increased Slowing Potency of Debuffs on You",
    "# Physical Damage taken from Attack Hits",
    "# Physical Damage taken from Hits",
    "# Physical damage taken from Projectile Attacks",
    "# Strength Requirement",
    "# Dexterity Requirement",
    "# Intelligence Requirement",
    // Enemies' hits crit you less often: wanted (audit 2026-12-18; it was
    // taken as a downside, off and searching `>= -22`).
    "Hits have #% increased Critical Hit Chance against you",
    "Notable Passive Skills in Radius also grant Hits have #% increased Critical Hit Chance against you",
];

/// Trade ids the vendored data lacks, added to the stat with that `ref`:
/// 1.0's weapons have a local `#% increased Critical Hit Chance` ("of
/// Menace" on a Longsword), which this copy of EE2's data only knows as the
/// global stat. The ids are EE2's newer `local_critical_strike_chance_+%`;
/// which of a stat's ids an item has is [`crate::query`]'s choice, by the
/// live list's locality.
const ADDED_IDS: &[(&str, &[(&str, &str)])] = &[(
    "#% increased Critical Hit Chance",
    &[
        ("explicit", "explicit.stat_2375316951"),
        ("fractured", "fractured.stat_2375316951"),
        ("desecrated", "desecrated.stat_2375316951"),
        ("crafted", "crafted.stat_2375316951"),
    ],
)];

fn with_added_ids(
    reference: &str,
    mut ids: HashMap<String, Vec<String>>,
) -> HashMap<String, Vec<String>> {
    for (_, added) in ADDED_IDS.iter().filter(|(r, _)| *r == reference) {
        for (kind, id) in *added {
            let list = ids.entry((*kind).to_owned()).or_default();
            if !list.iter().any(|i| i == id) {
                list.push((*id).to_owned());
            }
        }
    }
    ids
}

/// A stat's `better`, EE2's own but for [`LESS_IS_BETTER`].
fn better_of(raw: &RawStat) -> i8 {
    if raw.better > 0 && LESS_IS_BETTER.contains(&raw.reference.as_str()) {
        -1
    } else {
        raw.better.signum()
    }
}

impl StatIndex {
    /// Builds an index from EE2's ndjson; lines that don't parse are skipped.
    pub fn from_ndjson(ndjson: &str) -> Self {
        let stats: Vec<Stat> = data::lines(ndjson)
            .filter_map(|line| serde_json::from_str::<RawStat>(line).ok())
            .map(|raw| Stat {
                inverted: raw.trade.inverted || counted_as_reduced(&raw),
                better: better_of(&raw),
                trade_ids: with_added_ids(&raw.reference, raw.trade.ids.unwrap_or_default()),
                reference: raw.reference,
                dp: raw.dp,
                option: raw.trade.option,
                matchers: raw
                    .matchers
                    .into_iter()
                    .map(|m| Matcher {
                        string: m.string,
                        advanced: m.advanced,
                        value: m.value,
                        negate: m.negate,
                    })
                    .collect(),
            })
            .collect();
        let mut by_template: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
        for (s, stat) in stats.iter().enumerate() {
            for (m, matcher) in stat.matchers.iter().enumerate() {
                for template in std::iter::once(&matcher.string).chain(&matcher.advanced) {
                    let entry = by_template.entry(normalize(template)).or_default();
                    if !entry.contains(&(s, m)) {
                        entry.push((s, m));
                    }
                }
            }
        }
        Self { stats, by_template }
    }

    pub fn len(&self) -> usize {
        self.stats.len()
    }

    pub fn is_empty(&self) -> bool {
        self.stats.is_empty()
    }

    /// Whether a stat has this canonical template (its `ref`).
    pub fn has_reference(&self, reference: &str) -> bool {
        self.stats.iter().any(|s| s.reference == reference)
    }

    /// The stats a template could be, with the matcher that wrote it.
    pub fn lookup(&self, template: &str) -> impl Iterator<Item = (&Stat, &Matcher)> {
        self.by_template
            .get(&normalize(template))
            .into_iter()
            .flatten()
            .map(|&(s, m)| (&self.stats[s], &self.stats[s].matchers[m]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_stat_is_read() {
        assert!(index().len() > 2500, "{}", index().len());
    }

    #[test]
    fn stats_the_site_counts_by_their_reduced_wording_are_inverted() {
        let inverted = |reference: &str| {
            index()
                .stats
                .iter()
                .find(|s| s.reference == reference)
                .unwrap_or_else(|| panic!("{reference}"))
                .inverted
        };
        // Marked in EE2's data, and not.
        assert!(inverted("#% less Damage"));
        assert!(inverted("#% reduced Charm Charges used"));
        assert!(inverted("#% reduced Effect of Chill on you"));
        assert!(inverted("#% less maximum Life"));
        assert!(inverted(
            "Players have #% less Recovery Rate of Life and Energy Shield"
        ));
        // Counted by their "increased" wording, or with no pair: as they are.
        assert!(!inverted("#% increased Accuracy Rating"));
        assert!(!inverted("#% faster Curse Activation"));
        assert!(!inverted(
            "Damage of Enemies Hitting you is Unlucky while you are on Low Life"
        ));
        let count = index().stats.iter().filter(|s| s.inverted).count();
        assert_eq!(count, 20, "the four EE2 marks and sixteen more");
    }

    #[test]
    fn templates_find_their_stat_and_wording() {
        let (stat, matcher) = index().lookup("#% reduced Accuracy Rating").next().unwrap();
        assert_eq!(stat.reference, "#% increased Accuracy Rating");
        assert!(matcher.negate);
        assert_eq!(stat.better, 1);
        let (stat, _) = index().lookup("# to Accuracy Rating").next().unwrap();
        assert_eq!(stat.ids_for(ModKind::Explicit).len(), 2, "local and global");
        assert_eq!(stat.ids_for(ModKind::Implicit), ["implicit.stat_803737631"]);
    }

    #[test]
    fn two_line_templates_ignore_edge_spaces() {
        let template = "#% chance to gain Onslaught for 3 seconds when you kill an\nenemy affected by Abyssal Wasting";
        assert!(index().lookup(template).next().is_some());
    }
}
