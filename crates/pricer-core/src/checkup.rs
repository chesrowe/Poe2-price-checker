//! The Check-up window: what is wrong with the character right now, worst
//! first, each with how to put it right.
//!
//! The facts are Path of Building's (`pob-calc`'s `checkup`, [`Facts`]) and
//! the campaign tracker's ([`missed`]); what counts as wrong is decided
//! here, so that it can be tested without either. The rules must suit any
//! class (Ches, 2026-12-26: other people use the app, a Duelist among
//! them), so nothing here is a matter of taste: no "too little life", no
//! "too little damage". Only what is switched off, empty, unspent, or
//! under a limit the game itself sets. The optimizer is for the rest.
//!
//! A character still in the campaign wears whatever drops, so what only
//! pays off on gear that is kept (quality, sockets to add, the anoint) is
//! left out until the endgame ([`ENDGAME`]).

use serde::{Deserialize, Serialize};

use crate::campaign::{CampaignData, Character};
use crate::pob::{CalcBuild, Edits};

/// The level the campaign is over by: maps start here, and Path of
/// Building counts every campaign reward from here on.
pub const ENDGAME: u32 = 65;

/// Ascendancy points a character can have in all.
const ASCENDANCY_POINTS: u32 = 8;

/// The least Spirit a support that reserves any takes (Path of Building's
/// gem data: 10 to 40).
const LEAST_SUPPORT_SPIRIT: f64 = 10.0;

/// The helper's answer to `checkup`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Facts {
    #[serde(flatten)]
    pub build: CalcBuild,
    #[serde(default)]
    pub level: u32,
    #[serde(default)]
    pub class: Option<String>,
    #[serde(default)]
    pub ascendancy: Option<String>,
    /// The weapon set PoB worked the numbers out in.
    #[serde(default)]
    pub weapon_set: u32,
    #[serde(default)]
    pub slots: Vec<SlotFact>,
    /// The build's own lines about an empty hand or a missing item ("while
    /// your Off Hand is empty"): a slot empty on purpose.
    #[serde(default)]
    pub bare: Vec<String>,
    #[serde(default)]
    pub attributes: Vec<Attribute>,
    #[serde(default)]
    pub resists: Vec<Resist>,
    #[serde(default)]
    pub chaos_immune: bool,
    /// The skill gems. Not called `skills`: the build's own list for the
    /// skill picker, flattened in above, goes by that name.
    #[serde(default)]
    pub gems: Vec<SkillFact>,
    /// Spirit not reserved; below 0, more is reserved than there is.
    #[serde(default)]
    pub spirit_free: Option<f64>,
    #[serde(default)]
    pub empty_charms: u32,
    /// Jewel sockets taken on the passive tree with nothing in them.
    #[serde(default)]
    pub empty_jewel_sockets: u32,
    #[serde(default)]
    pub spare_points: u32,
    #[serde(default)]
    pub ascendancy_used: u32,
    /// The passives each weapon set has of its own.
    #[serde(default)]
    pub set_points: Vec<u32>,
    /// PoB's own warnings.
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub edits: Edits,
}

/// A slot, and what is in it (`name` none: nothing).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SlotFact {
    pub slot: String,
    #[serde(default)]
    pub weapon_set: Option<u32>,
    /// The item's slot, for a jewel socket in an item.
    #[serde(default)]
    pub within: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub base: Option<String>,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub two_handed: bool,
    /// A weapon or a piece of armour: what quality and runes are for.
    #[serde(default)]
    pub gear: bool,
    /// Corrupted or mirrored: it can't be worked on any more.
    #[serde(default)]
    pub corrupted: bool,
    #[serde(default)]
    pub quality: u32,
    /// Rune sockets: there are, empty, and the most it can be given. None
    /// for an item that takes no runes.
    #[serde(default)]
    pub sockets: Option<u32>,
    #[serde(default)]
    pub empty_sockets: u32,
    #[serde(default)]
    pub most_sockets: u32,
    #[serde(default)]
    pub anointable: bool,
    #[serde(default)]
    pub anointed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Attribute {
    pub name: String,
    pub have: f64,
    pub need: f64,
    /// What needs more than there is.
    #[serde(default)]
    pub needs: Vec<Need>,
    /// What the weapons of the weapon set not worked out need.
    #[serde(default)]
    pub other_set: f64,
    /// The attribute passives set to this one.
    #[serde(default)]
    pub passives: u32,
    /// What each gives, with "increased" counted, and as written.
    #[serde(default)]
    pub passive_gives: f64,
    #[serde(default)]
    pub flat: f64,
}

impl Attribute {
    fn short(&self) -> f64 {
        (self.need - self.have).max(0.0)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Need {
    /// `item`, `gem` or `supports` (every support of the colour together).
    pub kind: String,
    #[serde(default)]
    pub name: String,
    pub need: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Resist {
    pub name: String,
    pub have: f64,
    /// How far under its cap.
    pub short: f64,
}

/// A skill gem of the character's own (not one an item grants).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SkillFact {
    pub name: String,
    #[serde(default)]
    pub level: u32,
    /// The highest level of the gem the character's level and attributes
    /// allow.
    #[serde(default)]
    pub best_level: u32,
    /// The level with what gear and passives add, as the game shows it.
    #[serde(default)]
    pub shown_level: Option<u32>,
    /// It stays on and reserves Spirit.
    #[serde(default)]
    pub reserves: bool,
    #[serde(default)]
    pub main: bool,
    #[serde(default)]
    pub supports: u32,
    /// Its support sockets, when the character import noted them.
    #[serde(default)]
    pub sockets: Option<u32>,
    /// Supports in it that do nothing.
    #[serde(default)]
    pub idle: Vec<IdleSupport>,
    /// Some weapon worn can use it.
    #[serde(default)]
    pub usable: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IdleSupport {
    pub name: String,
    /// `superseded` (a stronger one of its kind is there) or `no_effect`.
    pub why: String,
}

/// How bad it is, worst first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Weight {
    /// Something you have isn't working, or a gap that gets you killed.
    Broken,
    /// Power left lying about.
    Missing,
    /// Worth doing some day.
    Polish,
}

impl Weight {
    pub const ALL: [Weight; 3] = [Weight::Broken, Weight::Missing, Weight::Polish];

    /// The heading over the ones of this weight.
    pub fn label(self) -> &'static str {
        match self {
            Weight::Broken => "Fix first",
            Weight::Missing => "Worth fixing",
            Weight::Polish => "Small improvements",
        }
    }
}

/// The window the fix is made in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Tree,
    Skills,
    Items,
    Optimizer,
    Trader,
    Campaign,
}

impl Place {
    /// Its button.
    pub fn label(self) -> &'static str {
        match self {
            Place::Tree => "Open the passive tree",
            Place::Skills => "Open Skills",
            Place::Items => "Open Items",
            Place::Optimizer => "Open the optimizer",
            Place::Trader => "Open Trade for items",
            Place::Campaign => "Open the Campaign tracker",
        }
    }
}

/// A line under a finding: which item, which skill.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detail {
    /// The skill or support it is about: its icon goes before the line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    pub text: String,
}

impl Detail {
    fn plain(text: impl Into<String>) -> Detail {
        Detail {
            skill: None,
            text: text.into(),
        }
    }

    fn skill(name: &str, text: impl Into<String>) -> Detail {
        Detail {
            skill: Some(name.to_owned()),
            text: text.into(),
        }
    }
}

/// One thing wrong, and its fix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// Which it is, the same from one check to the next: what "Hide" is
    /// kept by.
    pub id: String,
    pub weight: Weight,
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<Detail>,
    pub fix: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
}

/// The check-up's answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// Worst first.
    pub findings: Vec<Finding>,
    /// What was looked at and is fine, in a word or two each.
    pub fine: Vec<String>,
}

/// A campaign reward not collected ([`missed`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missed {
    pub id: String,
    pub name: String,
    pub act: u32,
    /// What it gives ("+30 to Spirit").
    pub gives: String,
    /// Passive points in it (0: another bonus).
    pub points: u32,
    pub hint: String,
}

/// The rewards of the campaign the character went past. An act's count
/// once the character is in a later one, or past the campaign.
///
/// The books are known only from the game's log, and the bonuses only from
/// GGG's account answer (`campaign::used_rewards`). When a character has
/// none at all of a kind, that source most likely never told (played on
/// another PC, not signed in), and a list of everything would be wrong: that
/// kind is left out.
pub fn missed(data: &CampaignData, c: &Character) -> Vec<Missed> {
    let past = |act: u32| act > 0 && (act < c.act || c.level >= ENDGAME);
    let mut out = Vec::new();
    if data.bonuses.iter().any(|b| c.done(&b.id)) {
        for b in data
            .bonuses
            .iter()
            .filter(|b| past(b.act) && !c.done(&b.id))
        {
            let gives = match b.options.as_slice() {
                [one] => one.lines.join(", "),
                many => format!("a choice of {}", many.len()),
            };
            out.push(Missed {
                id: b.id.clone(),
                name: b.name.clone(),
                act: b.act,
                gives,
                points: 0,
                hint: b.hint.clone(),
            });
        }
    }
    if data.books.iter().any(|b| c.done(&b.id)) {
        for b in data.books.iter().filter(|b| past(b.act) && !c.done(&b.id)) {
            out.push(Missed {
                id: b.id.clone(),
                name: b.item.clone(),
                act: b.act,
                gives: format!("{} weapon set passive points", b.points),
                points: b.points,
                hint: b.hint.clone(),
            });
        }
    }
    out.sort_by_key(|m| m.act);
    out
}

/// `1 socket`, `3 sockets`.
fn count(n: u32, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

/// A slot as a player names it: `Weapon 1 Swap` is the second set's.
fn slot_name(s: &SlotFact) -> String {
    let hand = if s.slot.starts_with("Weapon 1") {
        "Main hand"
    } else if s.slot.starts_with("Weapon 2") {
        "Off hand"
    } else {
        // Path of Building numbers the flasks; the game keeps the first
        // slot for life and the second for mana.
        return match s.slot.as_str() {
            "Flask 1" => "Life flask".into(),
            "Flask 2" => "Mana flask".into(),
            other => other.to_owned(),
        };
    };
    match s.weapon_set {
        Some(set) if set > 1 => format!("{hand} (weapon set {set})"),
        _ => hand.to_owned(),
    }
}

/// Everything found, worst first, and what is fine.
pub fn check(facts: &Facts, missed: &[Missed]) -> Report {
    let mut r = Report::default();
    // In the order they matter within a weight.
    attributes(facts, &mut r);
    skills(facts, &mut r);
    spirit(facts, &mut r);
    resists(facts, &mut r);
    slots(facts, &mut r);
    points(facts, missed, &mut r);
    campaign(missed, &mut r);
    sockets(facts, &mut r);
    anoint(facts, &mut r);
    warnings(facts, &mut r);
    // A stable sort: the order above holds within each weight.
    r.findings.sort_by_key(|f| f.weight);
    r
}

fn attributes(facts: &Facts, r: &mut Report) {
    let before = r.findings.len();
    for a in &facts.attributes {
        let short = a.short();
        if short > 0.0 {
            let short = short.ceil() as u32;
            let mut details = Vec::new();
            for n in &a.needs {
                let need = n.need as u32;
                details.push(match n.kind.as_str() {
                    // The game adds the supports' needs up; with the total
                    // over yours some of them stop working.
                    "supports" => Detail::plain(format!(
                        "Your {} support gems need {need} together: some are switched off",
                        a.name
                    )),
                    "gem" => Detail::skill(&n.name, format!("{} needs {need}", n.name)),
                    _ => Detail::plain(format!("{} needs {need}", n.name)),
                });
            }
            r.findings.push(Finding {
                id: format!("attribute:{}", a.name),
                weight: Weight::Broken,
                title: format!("{short} {} short", a.name),
                details,
                fix: attribute_fix(facts, a, short),
                place: Some(Place::Tree),
            });
        } else if a.other_set > a.have {
            // Weaker words: passives or gear of the other set may give
            // some, and Path of Building works out one set at a time.
            let short = (a.other_set - a.have).ceil() as u32;
            r.findings.push(Finding {
                id: format!("attribute-other:{}", a.name),
                weight: Weight::Missing,
                title: format!("Your other weapon set may be {short} {} short", a.name),
                details: vec![Detail::plain(format!(
                    "Its weapon needs {}, and you have {} with weapon set {}",
                    a.other_set, a.have, facts.weapon_set
                ))],
                fix: "Swap to it in game and see that the weapon isn't red.".into(),
                place: Some(Place::Tree),
            });
        }
    }
    if r.findings.len() == before && !facts.attributes.is_empty() {
        r.fine.push("attributes".into());
    }
}

/// The cheapest way out: attribute passives already taken, set to another
/// attribute that has some to spare. Else where to get more.
fn attribute_fix(facts: &Facts, a: &Attribute, short: u32) -> String {
    let each = if a.passive_gives > 0.0 {
        a.passive_gives
    } else {
        5.0
    };
    let wanted = (f64::from(short) / each).ceil().max(1.0) as u32;
    let donor = facts
        .attributes
        .iter()
        .filter(|d| d.name != a.name && d.passives >= wanted)
        // What is left of it must still do, in both weapon sets.
        .map(|d| {
            let left = d.have - f64::from(wanted) * d.passive_gives - d.need.max(d.other_set);
            (d, left)
        })
        .filter(|(_, left)| *left >= 0.0)
        .max_by(|(_, x), (_, y)| x.total_cmp(y));
    match donor {
        Some((d, _)) => format!(
            "Change {} on your tree from {} to {}: you have {} to spare.",
            count(wanted, "attribute passive"),
            d.name,
            a.name,
            d.name,
        ),
        None => format!(
            "Take {} for {}, or get {} on a ring, amulet or belt.",
            count(wanted, "attribute passive"),
            a.name,
            a.name
        ),
    }
}

fn skills(facts: &Facts, r: &mut Report) {
    let unusable: Vec<Detail> = facts
        .gems
        .iter()
        .filter(|s| !s.usable)
        .map(|s| Detail::skill(&s.name, s.name.clone()))
        .collect();
    if !unusable.is_empty() {
        r.findings.push(Finding {
            id: "unusable-skills".into(),
            weight: Weight::Broken,
            title: format!(
                "{} your weapons can't use",
                count(unusable.len() as u32, "skill")
            ),
            details: unusable,
            fix: "Wear a weapon it works with, in either weapon set, or take the gem out.".into(),
            place: Some(Place::Skills),
        });
    }
    let mut idle = Vec::new();
    let mut idle_main = false;
    for s in facts.gems.iter().filter(|s| s.usable) {
        idle_main |= s.main && !s.idle.is_empty();
        for i in &s.idle {
            let why = if i.why == "superseded" {
                "a stronger support of the same kind is already on it"
            } else {
                "it can't support this skill"
            };
            idle.push(Detail::skill(
                &i.name,
                format!("{} on {}: {why}", i.name, s.name),
            ));
        }
    }
    if !idle.is_empty() {
        r.findings.push(Finding {
            id: "idle-supports".into(),
            weight: Weight::Missing,
            title: format!("{} doing nothing", count(idle.len() as u32, "support gem")),
            details: idle,
            fix: format!(
                "Put another support in its place. {}",
                support_help(idle_main).0
            ),
            place: Some(support_help(idle_main).1),
        });
    }
    let mut empty = Vec::new();
    let mut sockets = 0;
    let mut empty_main = false;
    // A support on a skill that stays on takes Spirit too: with none left,
    // its sockets are empty because they have to be (Ches, 2026-12-26).
    let spirit = facts
        .spirit_free
        .is_some_and(|free| free >= LEAST_SUPPORT_SPIRIT);
    for s in facts.gems.iter().filter(|s| spirit || !s.reserves) {
        let free = s.sockets.unwrap_or(0).saturating_sub(s.supports);
        if free > 0 {
            sockets += free;
            empty_main |= s.main;
            empty.push(Detail::skill(&s.name, format!("{}: {free}", s.name)));
        }
    }
    if !empty.is_empty() {
        r.findings.push(Finding {
            id: "empty-support-sockets".into(),
            weight: Weight::Missing,
            title: format!("{} empty", count(sockets, "support socket")),
            details: empty,
            fix: format!("Fill them. {}", support_help(empty_main).0),
            place: Some(support_help(empty_main).1),
        });
    }
    // One level behind is the next uncut gem not found yet; two is a gem
    // forgotten.
    let behind: Vec<Detail> = facts
        .gems
        .iter()
        .filter(|s| s.level > 0 && s.level + 2 <= s.best_level)
        .map(|s| {
            Detail::skill(
                &s.name,
                // The game shows a gem with its gear's levels on top, so a
                // level 14 gem reads 19 there: both are said, or the list
                // looks wrong.
                match s.shown_level.filter(|shown| *shown > s.level) {
                    Some(shown) => format!(
                        "{}: the gem is level {} ({shown} with your bonuses), it could be {}",
                        s.name, s.level, s.best_level
                    ),
                    None => format!(
                        "{}: level {}, it could be {}",
                        s.name, s.level, s.best_level
                    ),
                },
            )
        })
        .collect();
    if behind.is_empty() {
        if !facts.gems.is_empty() {
            r.fine.push("gem levels".into());
        }
    } else {
        // The gem everything hits with, left behind, costs real damage.
        let main = facts
            .gems
            .iter()
            .any(|s| s.main && s.level > 0 && s.level + 2 <= s.best_level);
        r.findings.push(Finding {
            id: "gem-levels".into(),
            weight: if main {
                Weight::Missing
            } else {
                Weight::Polish
            },
            title: format!(
                "{} below what you can use",
                count(behind.len() as u32, "skill gem")
            ),
            details: behind,
            fix: "Use a higher uncut skill gem on it: you have the level and the attributes."
                .into(),
            place: Some(Place::Skills),
        });
    }
}

/// Where to find a support, and what to mind. The optimizer tries supports
/// on the main skill only: sending the player there for a buff's empty
/// sockets was no help (Ches's Ghost Dance, 2026-12-26).
fn support_help(main: bool) -> (&'static str, Place) {
    if main {
        (
            "The optimizer finds the best supports for your main skill.",
            Place::Optimizer,
        )
    } else {
        (
            "On a skill that stays on, a support can reserve more Spirit.",
            Place::Skills,
        )
    }
}

fn spirit(facts: &Facts, r: &mut Report) {
    match facts.spirit_free {
        Some(free) if free < 0.0 => r.findings.push(Finding {
            id: "spirit-over".into(),
            // Not "Fix first": the game never lets this happen. An import
            // can't tell which skills are switched off in game, so most
            // often it's a skill counted here that isn't running there
            // (every one of the real builds this was tried on).
            weight: Weight::Missing,
            title: format!(
                "{} Spirit short of running every persistent skill",
                -free as i64
            ),
            details: Vec::new(),
            fix: "If one is off in game, untick it under Skills so the app's numbers are right. \
                  Otherwise get more Spirit."
                .into(),
            place: Some(Place::Skills),
        }),
        // 30 is what the cheapest persistent buffs reserve.
        Some(free) if free >= 30.0 => r.findings.push(Finding {
            id: "spirit-free".into(),
            weight: Weight::Missing,
            title: format!("{} Spirit unused", free as i64),
            details: Vec::new(),
            fix: "Room for another persistent skill, or a support on one you have.".into(),
            place: Some(Place::Skills),
        }),
        Some(_) => r.fine.push("Spirit".into()),
        None => {}
    }
}

fn resists(facts: &Facts, r: &mut Report) {
    let endgame = facts.level >= ENDGAME;
    let mut fine = !facts.resists.is_empty();
    for x in &facts.resists {
        let chaos = x.name == "Chaos";
        let weight = match (chaos, endgame) {
            // Few builds cap Chaos Resistance: only below nothing is it a
            // gap. With Chaos Inoculation it doesn't matter.
            (true, _) if facts.chaos_immune || x.have >= 0.0 || !endgame => continue,
            (true, _) => Weight::Missing,
            (false, _) if x.short <= 0.0 => continue,
            (false, true) if x.short >= 10.0 => Weight::Broken,
            (false, true) => Weight::Missing,
            // In the campaign the cap comes and goes with every act's
            // penalty: only a low one is worth stopping for.
            (false, false) if x.have < 30.0 => Weight::Missing,
            (false, false) => continue,
        };
        fine = false;
        r.findings.push(Finding {
            id: format!("resist:{}", x.name),
            weight,
            title: if chaos {
                format!("Chaos Resistance is {}%", x.have)
            } else {
                format!(
                    "{} Resistance is {}%, {}% under the cap",
                    x.name, x.have, x.short
                )
            },
            details: Vec::new(),
            fix: resist_fix(facts, &x.name),
            place: Some(Place::Trader),
        });
    }
    if fine {
        r.fine.push("resistances".into());
    }
}

fn resist_fix(facts: &Facts, resist: &str) -> String {
    // The runes that give it on armour; none is as plain for Chaos.
    let rune = match resist {
        "Fire" => Some("Desert Rune"),
        "Cold" => Some("Glacial Rune"),
        "Lightning" => Some("Storm Rune"),
        _ => None,
    };
    let free = facts
        .slots
        .iter()
        .find(|s| s.empty_sockets > 0 && s.weapon_set.is_none());
    match (rune, free) {
        (Some(rune), Some(s)) => format!(
            "Put a {rune} in the empty socket of your {}, or look for gear with {resist} Resistance.",
            slot_name(s).to_lowercase()
        ),
        _ => format!("Look for a ring, amulet, belt or boots with {resist} Resistance."),
    }
}

fn slots(facts: &Facts, r: &mut Report) {
    let of = |name: &str| facts.slots.iter().find(|s| s.slot == name);
    let two_handed = of("Weapon 1").is_some_and(|s| {
        // A bow is held in both hands and still wants its quiver.
        s.two_handed && s.kind.as_deref() != Some("Bow")
    });
    let mut empty = Vec::new();
    let mut small = 0;
    for s in facts.slots.iter().filter(|s| s.name.is_none()) {
        // The Vaal limbs of the temple go in slots nearly every character
        // leaves empty, and the game asks nobody to fill.
        if s.slot.starts_with("Arm ") || s.slot.starts_with("Leg ") {
            continue;
        }
        // Weapon set 2 is left empty by most, and Path of Building lists
        // charm slots the belt hasn't got (`empty_charms` counts those).
        if s.within.is_some() || s.weapon_set.is_some_and(|w| w != 1) || s.slot.starts_with("Charm")
        {
            continue;
        }
        let hand = s.slot.starts_with("Weapon");
        if (s.slot == "Weapon 2" && two_handed) || on_purpose(facts, s, hand) {
            continue;
        }
        if s.slot.starts_with("Flask") || s.slot.starts_with("Prospero") {
            small += 1;
        }
        empty.push(Detail::plain(slot_name(s)));
    }
    if empty.is_empty() {
        if !facts.slots.is_empty() {
            r.fine.push("gear slots".into());
        }
    } else {
        // Only a flask or a coin's slot isn't what gets one killed.
        let only_small = empty.len() == small;
        r.findings.push(Finding {
            id: "empty-slots".into(),
            weight: if only_small {
                Weight::Missing
            } else {
                Weight::Broken
            },
            // One slot is named in the title, with no list of one under it.
            title: match empty.as_slice() {
                [one] => format!("{} slot empty", one.text),
                _ => format!("Nothing worn in {}", count(empty.len() as u32, "slot")),
            },
            details: if empty.len() == 1 { Vec::new() } else { empty },
            fix: "Even a cheap item is better than none.".into(),
            place: Some(Place::Trader),
        });
    }
    if facts.empty_charms > 0 {
        r.findings.push(Finding {
            id: "empty-charms".into(),
            weight: Weight::Missing,
            title: format!("{} empty", count(facts.empty_charms, "charm slot")),
            details: Vec::new(),
            fix:
                "Wear a charm against what kills you: Thawing against freeze, Stone against stuns, \
                  Silver against slows."
                    .into(),
            place: Some(Place::Items),
        });
    }
}

/// Whether the build has a line about this slot being empty (the Hollow
/// Palm Technique, "while your Off Hand is empty", "no equipped Helmet").
fn on_purpose(facts: &Facts, s: &SlotFact, hand: bool) -> bool {
    let slot = s.slot.to_lowercase();
    let kind = slot.trim_end_matches([' ', '1', '2', '3']);
    facts.bare.iter().any(|line| {
        let line = line.to_lowercase();
        if hand {
            line.contains("unarmed")
                || line.contains("hand slots are empty")
                || (s.slot == "Weapon 2" && line.contains("off hand is empty"))
        } else {
            // "empty" alone is about charm slots or hands.
            !line.contains("empty") && !line.contains("unarmed") && line.contains(kind)
        }
    })
}

fn points(facts: &Facts, missed: &[Missed], r: &mut Report) {
    // Path of Building counts every quest's points the level could have:
    // the ones in books not collected aren't there to spend.
    let in_books: u32 = missed.iter().map(|m| m.points).sum();
    let spare = facts.spare_points.saturating_sub(in_books);
    if spare > 0 {
        r.findings.push(Finding {
            id: "spare-points".into(),
            weight: Weight::Missing,
            title: format!("{} not spent", count(spare, "passive point")),
            details: Vec::new(),
            fix: "Next passives, beside the tree, ranks where to put them. If the game shows \
                  fewer, the others are campaign rewards you haven't collected."
                .into(),
            place: Some(Place::Tree),
        });
    } else {
        r.fine.push("passive points".into());
    }
    let chosen = facts
        .ascendancy
        .as_deref()
        .is_some_and(|a| !a.is_empty() && a != "None");
    // About when each trial is within reach.
    let expected = match facts.level {
        0..=34 => 0,
        35..=49 => 2,
        50..=69 => 4,
        70..=81 => 6,
        _ => ASCENDANCY_POINTS,
    };
    if facts.ascendancy_used < expected {
        r.findings.push(Finding {
            id: "ascendancy".into(),
            weight: Weight::Missing,
            title: if chosen {
                format!(
                    "{} of {ASCENDANCY_POINTS} ascendancy points used",
                    facts.ascendancy_used
                )
            } else {
                "No ascendancy chosen".into()
            },
            details: Vec::new(),
            fix: "Spend any you have; the next Trial of Ascendancy gives two more.".into(),
            place: Some(Place::Tree),
        });
    }
    // A point spent for one weapon set only can be spent again for the
    // other. Said only when the other set has a weapon to use it with.
    if let [one, two, ..] = facts.set_points[..]
        && one != two
    {
        let (fewer, free) = if one < two {
            (1, two - one)
        } else {
            (2, one - two)
        };
        let worn = |set: u32| {
            facts
                .slots
                .iter()
                .any(|s| s.weapon_set == Some(set) && s.within.is_none() && s.name.is_some())
        };
        if worn(1) && worn(2) {
            r.findings.push(Finding {
                id: "set-points".into(),
                weight: Weight::Polish,
                title: format!(
                    "{} free for weapon set {fewer}",
                    count(free, "more passive")
                ),
                details: Vec::new(),
                fix: "Each passive taken for one weapon set only lets you take one for the other \
                      at no cost."
                    .into(),
                place: Some(Place::Tree),
            });
        }
    }
    if facts.empty_jewel_sockets > 0 {
        r.findings.push(Finding {
            id: "jewel-sockets".into(),
            weight: Weight::Missing,
            title: format!(
                "{} on your tree empty",
                count(facts.empty_jewel_sockets, "jewel socket")
            ),
            details: Vec::new(),
            fix: "You paid a point for each: put a jewel in, or take the point back.".into(),
            place: Some(Place::Trader),
        });
    }
}

fn campaign(missed: &[Missed], r: &mut Report) {
    if missed.is_empty() {
        return;
    }
    r.findings.push(Finding {
        id: "campaign".into(),
        weight: Weight::Missing,
        title: format!(
            "{} not collected",
            count(missed.len() as u32, "campaign reward")
        ),
        details: missed
            .iter()
            .map(|m| {
                let mut text = format!("Act {}: {}", m.act, m.name);
                if !m.gives.is_empty() {
                    text.push_str(&format!(", {}", m.gives));
                }
                if !m.hint.is_empty() {
                    text.push_str(&format!(". {}", m.hint));
                }
                Detail::plain(text)
            })
            .collect(),
        fix: "They are permanent, and still there to get. If you have one, tick it in the \
              Campaign tracker."
            .into(),
        place: Some(Place::Campaign),
    });
}

fn sockets(facts: &Facts, r: &mut Report) {
    let mut empty = 0;
    let mut details = Vec::new();
    for s in &facts.slots {
        if s.empty_sockets > 0
            && let Some(name) = &s.name
        {
            empty += s.empty_sockets;
            details.push(Detail::plain(format!(
                "{}: {} in {name}",
                slot_name(s),
                s.empty_sockets
            )));
        }
    }
    if empty > 0 {
        r.findings.push(Finding {
            id: "empty-sockets".into(),
            weight: Weight::Missing,
            title: format!("{} empty", count(empty, "rune socket")),
            details,
            fix:
                "A rune or soul core in each. The optimizer finds the best ones (Runes & anoints)."
                    .into(),
            place: Some(Place::Optimizer),
        });
    } else if facts.slots.iter().any(|s| s.sockets.is_some_and(|n| n > 0)) {
        r.fine.push("rune sockets".into());
    }
    let within: Vec<Detail> = facts
        .slots
        .iter()
        .filter(|s| s.name.is_none())
        .filter_map(|s| {
            let item = s.within.as_deref()?;
            let holder = facts.slots.iter().find(|h| h.slot == item)?;
            Some(Detail::plain(format!(
                "{}: {}",
                slot_name(holder),
                holder.name.as_deref()?
            )))
        })
        .collect();
    if !within.is_empty() {
        r.findings.push(Finding {
            id: "item-jewel-sockets".into(),
            weight: Weight::Missing,
            title: format!(
                "{} in your gear empty",
                count(within.len() as u32, "jewel socket")
            ),
            details: within,
            fix: "Put a jewel in each.".into(),
            place: Some(Place::Trader),
        });
    }
    if facts.level < ENDGAME {
        return;
    }
    let worked_on = || {
        facts
            .slots
            .iter()
            .filter(|s| s.name.is_some() && s.gear && !s.corrupted)
    };
    let more: Vec<Detail> = worked_on()
        .filter(|s| s.sockets.is_some_and(|n| n < s.most_sockets))
        .map(|s| {
            Detail::plain(format!(
                "{}: {} of {}",
                slot_name(s),
                s.sockets.unwrap_or(0),
                s.most_sockets
            ))
        })
        .collect();
    if !more.is_empty() {
        r.findings.push(Finding {
            id: "more-sockets".into(),
            weight: Weight::Polish,
            title: format!(
                "{} can have another rune socket",
                count(more.len() as u32, "item")
            ),
            details: more,
            fix: "An Artificer's Orb adds one.".into(),
            place: None,
        });
    }
    let low: Vec<Detail> = worked_on()
        .filter(|s| s.quality < 20)
        .map(|s| Detail::plain(format!("{}: {}%", slot_name(s), s.quality)))
        .collect();
    if low.is_empty() {
        r.fine.push("quality".into());
    } else {
        r.findings.push(Finding {
            id: "quality".into(),
            weight: Weight::Polish,
            title: format!("{} under 20% quality", count(low.len() as u32, "item")),
            details: low,
            fix: "Armourer's Scraps for armour, Blacksmith's Whetstones for weapons, Arcanist's \
                  Etchers for wands, staves and sceptres."
                .into(),
            place: None,
        });
    }
}

fn anoint(facts: &Facts, r: &mut Report) {
    if facts.level < ENDGAME {
        return;
    }
    let mut any = false;
    for s in facts
        .slots
        .iter()
        .filter(|s| s.anointable && s.name.is_some())
    {
        if s.anointed {
            any = true;
            continue;
        }
        // Whether a corrupted one still takes an anoint couldn't be
        // confirmed (2026-12-26), so it is said as a question.
        let (weight, fix) = if s.corrupted {
            (
                Weight::Polish,
                "It is corrupted, so look in game whether it still takes one.",
            )
        } else {
            (
                Weight::Missing,
                "It gives a notable passive for free. The optimizer finds the best one for your \
                 budget (Runes & anoints).",
            )
        };
        r.findings.push(Finding {
            id: format!("anoint:{}", s.slot),
            weight,
            title: format!("Your {} has no anoint", slot_name(s).to_lowercase()),
            details: Vec::new(),
            fix: fix.into(),
            place: Some(Place::Optimizer),
        });
    }
    if any {
        r.fine.push("anoint".into());
    }
}

/// PoB's own warnings that nothing above says already, in its words: a
/// limit gone over, a skill's cost not covered.
fn warnings(facts: &Facts, r: &mut Report) {
    const SAID: [&str; 4] = [
        "You do not meet the ",
        "Your unreserved Spirit",
        "Enabled charms exceed",
        // Damage over the game's limit is no fault of the build's.
        "exceeds in game limit",
    ];
    for w in &facts.warnings {
        if SAID.iter().any(|s| w.contains(s))
            || (w.starts_with("You have ") && w.contains(" passives available"))
            // An imported tree is one the game allowed, so too many points
            // is Path of Building's miscount (seen on a top player's
            // Slayer). On a plan being edited it is a real mistake.
            || (w.starts_with("You have allocated ") && !facts.edits.unsaved)
        {
            continue;
        }
        // Path of Building counts a skill an item grants among the gems when
        // it doesn't know the item grants it (Cospri's Will's Withering
        // Presence: 10 of 9 on Ches's build, 2026-12-26). The gems here are
        // the character's own.
        if let Some(rest) =
            w.strip_prefix("You have too many gem groups allocated. Max allowed is ")
        {
            let most = rest
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .and_then(|n| n.parse::<usize>().ok());
            if let Some(most) = most.filter(|most| facts.gems.len() > *most) {
                r.findings.push(Finding {
                    id: "gem-count".into(),
                    weight: Weight::Missing,
                    title: format!("{} skill gems, and only {most} fit", facts.gems.len()),
                    details: Vec::new(),
                    fix: "Take out or turn off the ones you don't use.".into(),
                    place: Some(Place::Skills),
                });
            }
            continue;
        }
        let cost = w
            .strip_prefix("You do not have enough ")
            .and_then(|rest| rest.split_once(" to use: "));
        r.findings.push(match cost {
            Some((pool, names)) => Finding {
                id: format!("cost:{pool}"),
                weight: Weight::Broken,
                title: format!("Not enough {pool} to use a skill"),
                details: names
                    .split(", ")
                    .map(|n| Detail::skill(n, n.to_owned()))
                    .collect(),
                fix: format!(
                    "It costs more {pool} than you have free. Lower its cost, or reserve less."
                ),
                place: Some(Place::Skills),
            },
            None => Finding {
                id: format!("pob:{w}"),
                weight: Weight::Missing,
                title: w.trim_end_matches('.').to_owned(),
                details: Vec::new(),
                fix: "Path of Building's own warning: its numbers may be off until this is put right."
                    .into(),
                place: None,
            },
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campaign::{Bonus, BonusOption, Book, Had};

    fn attribute(name: &str, have: f64, need: f64, passives: u32) -> Attribute {
        Attribute {
            name: name.into(),
            have,
            need,
            passives,
            passive_gives: 5.0,
            flat: 5.0,
            ..Attribute::default()
        }
    }

    fn worn(slot: &str) -> SlotFact {
        SlotFact {
            slot: slot.into(),
            name: Some(format!("Test {slot}")),
            quality: 20,
            weapon_set: slot
                .starts_with("Weapon")
                .then(|| if slot.ends_with("Swap") { 2 } else { 1 }),
            ..SlotFact::default()
        }
    }

    fn empty(slot: &str) -> SlotFact {
        SlotFact {
            name: None,
            ..worn(slot)
        }
    }

    /// A level 90 with nothing wrong.
    fn sound() -> Facts {
        Facts {
            level: 90,
            ascendancy: Some("Assassin".into()),
            ascendancy_used: 8,
            weapon_set: 1,
            slots: vec![worn("Weapon 1"), worn("Weapon 2"), worn("Helmet")],
            attributes: vec![
                attribute("Strength", 60.0, 40.0, 2),
                attribute("Dexterity", 102.0, 100.0, 3),
            ],
            resists: vec![
                Resist {
                    name: "Fire".into(),
                    have: 75.0,
                    short: 0.0,
                },
                Resist {
                    name: "Chaos".into(),
                    have: 20.0,
                    short: 55.0,
                },
            ],
            spirit_free: Some(5.0),
            ..Facts::default()
        }
    }

    fn ids(facts: &Facts) -> Vec<String> {
        check(facts, &[])
            .findings
            .into_iter()
            .map(|f| f.id)
            .collect()
    }

    #[test]
    fn a_sound_character_has_nothing_wrong() {
        let r = check(&sound(), &[]);
        assert_eq!(r.findings, vec![]);
        for fine in ["attributes", "resistances", "gear slots", "passive points"] {
            assert!(r.fine.iter().any(|f| f == fine), "{fine}: {:?}", r.fine);
        }
    }

    /// Ches's case (2026-12-25): 3 Dexterity short for the supports, with
    /// Strength to spare on the tree.
    #[test]
    fn a_short_attribute_comes_first_with_the_passive_to_change() {
        let mut f = sound();
        f.attributes[1].need = 105.0;
        f.attributes[1].needs = vec![Need {
            kind: "supports".into(),
            name: String::new(),
            need: 105.0,
        }];
        f.spare_points = 2;
        let r = check(&f, &[]);
        assert_eq!(r.findings[0].title, "3 Dexterity short");
        assert_eq!(r.findings[0].weight, Weight::Broken);
        assert!(r.findings[0].details[0].text.contains("switched off"));
        assert_eq!(
            r.findings[0].fix,
            "Change 1 attribute passive on your tree from Strength to Dexterity: \
             you have Strength to spare."
        );
        // Strength just enough: it can't give any up.
        f.attributes[0].need = 58.0;
        assert!(check(&f, &[]).findings[0].fix.starts_with("Take 1 "));
        // Nor when it's the other weapon set's weapon that needs it.
        f.attributes[0].need = 40.0;
        f.attributes[0].other_set = 58.0;
        assert!(check(&f, &[]).findings[0].fix.starts_with("Take 1 "));
    }

    #[test]
    fn an_off_hand_is_empty_only_when_it_could_be_filled() {
        let mut f = sound();
        f.slots[1] = empty("Weapon 2");
        assert_eq!(ids(&f), ["empty-slots"]);
        f.slots[0].two_handed = true;
        assert!(ids(&f).is_empty(), "both hands are on the weapon");
        f.slots[0].kind = Some("Bow".into());
        assert_eq!(ids(&f), ["empty-slots"], "a bow wants a quiver");
        f.slots[0].two_handed = false;
        f.bare = vec!["20% more Skill Speed while Off Hand is empty and...".into()];
        assert!(ids(&f).is_empty(), "left empty on purpose");
        // Nothing in either hand: only an unarmed build means that.
        f.slots[0] = empty("Weapon 1");
        assert_eq!(ids(&f), ["empty-slots"]);
        f.bare = vec![
            "Can Attack as though using a Quarterstaff while both of your hand slots are empty"
                .into(),
        ];
        assert!(ids(&f).is_empty());
        // The second weapon set may be empty.
        f.slots.push(empty("Weapon 1 Swap"));
        assert!(ids(&f).is_empty());
    }

    #[test]
    fn resistances_count_by_how_far_the_character_is() {
        let mut f = sound();
        f.resists[0].have = 60.0;
        f.resists[0].short = 15.0;
        assert_eq!(check(&f, &[]).findings[0].weight, Weight::Broken);
        f.resists[0].have = 73.0;
        f.resists[0].short = 2.0;
        assert_eq!(check(&f, &[]).findings[0].weight, Weight::Missing);
        f.level = 30;
        f.ascendancy_used = 0;
        f.resists[0].have = 40.0;
        f.resists[0].short = 35.0;
        assert!(ids(&f).is_empty(), "in the campaign 40% will do");
        f.resists[0].have = 10.0;
        assert_eq!(ids(&f), ["resist:Fire"]);
        // Chaos: only below nothing, and not when immune.
        let mut f = sound();
        f.resists[1].have = -12.0;
        assert_eq!(ids(&f), ["resist:Chaos"]);
        f.chaos_immune = true;
        assert!(ids(&f).is_empty());
    }

    #[test]
    fn an_empty_armour_socket_is_offered_to_the_resistance_that_is_short() {
        let mut f = sound();
        f.resists[0].have = 60.0;
        f.resists[0].short = 15.0;
        f.slots[2].sockets = Some(1);
        f.slots[2].most_sockets = 1;
        f.slots[2].empty_sockets = 1;
        let r = check(&f, &[]);
        assert!(
            r.findings[0]
                .fix
                .starts_with("Put a Desert Rune in the empty socket of your helmet"),
            "{}",
            r.findings[0].fix
        );
        assert!(r.findings.iter().any(|f| f.id == "empty-sockets"));
    }

    #[test]
    fn skills_say_what_is_idle_empty_or_behind() {
        let mut f = sound();
        f.gems = vec![
            SkillFact {
                name: "Viper Strike".into(),
                level: 17,
                best_level: 19,
                main: true,
                supports: 3,
                sockets: Some(5),
                shown_level: Some(22),
                reserves: false,
                idle: vec![IdleSupport {
                    name: "Fork".into(),
                    why: "no_effect".into(),
                }],
                usable: true,
            },
            SkillFact {
                name: "Shield Wall".into(),
                level: 18,
                best_level: 19,
                supports: 2,
                // Not imported: its sockets aren't known, so none is empty.
                sockets: None,
                usable: false,
                ..SkillFact::default()
            },
        ];
        let r = check(&f, &[]);
        assert_eq!(
            r.findings.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
            [
                "unusable-skills",
                "idle-supports",
                "empty-support-sockets",
                "gem-levels"
            ]
        );
        assert_eq!(r.findings[2].title, "2 support sockets empty");
        assert_eq!(r.findings[2].place, Some(Place::Optimizer));
        // Only a buff's sockets empty: the optimizer wouldn't look at it.
        let mut buff = f.clone();
        buff.gems[0].main = false;
        let empty = check(&buff, &[]).findings.remove(2);
        assert_eq!(empty.place, Some(Place::Skills));
        assert!(empty.fix.contains("Spirit"), "{}", empty.fix);
        // A buff's sockets, with no Spirit for a support in them.
        buff.gems[0].reserves = true;
        buff.spirit_free = Some(3.0);
        assert!(!ids(&buff).contains(&"empty-support-sockets".to_owned()));
        buff.spirit_free = Some(12.0);
        assert!(ids(&buff).contains(&"empty-support-sockets".to_owned()));
        assert_eq!(
            r.findings[3].details[0].text,
            "Viper Strike: the gem is level 17 (22 with your bonuses), it could be 19"
        );
        assert_eq!(r.findings[3].details.len(), 1, "one level behind is fine");
        assert_eq!(
            r.findings[1].details[0].skill.as_deref(),
            Some("Fork"),
            "drawn with its icon"
        );
    }

    #[test]
    fn polish_waits_for_the_endgame_and_leaves_corrupted_items_alone() {
        let mut f = sound();
        f.slots[2] = SlotFact {
            gear: true,
            quality: 8,
            sockets: Some(0),
            most_sockets: 1,
            ..worn("Helmet")
        };
        f.slots.push(SlotFact {
            anointable: true,
            ..worn("Amulet")
        });
        assert_eq!(ids(&f), ["anoint:Amulet", "more-sockets", "quality"]);
        f.slots[2].corrupted = true;
        assert_eq!(ids(&f), ["anoint:Amulet"]);
        f.slots[2].corrupted = false;
        f.level = 40;
        assert!(ids(&f).is_empty());
    }

    #[test]
    fn pobs_warnings_are_said_once() {
        let mut f = sound();
        f.warnings = vec![
            "You have allocated 1 too many weapon set 1 passives".into(),
            "You do not meet the Dexterity requirement of your total Dexterity support gems."
                .into(),
            "You have 4 Weapon set 2 passives available".into(),
            "Poison DPS exceeds in game limit".into(),
            "You do not have enough Mana to use: Viper Strike, Whirling Slash".into(),
            "You are exceeding jewel limit with the jewel Megalomaniac".into(),
        ];
        let r = check(&f, &[]);
        assert_eq!(r.findings.len(), 2, "{:?}", r.findings);
        assert_eq!(r.findings[0].title, "Not enough Mana to use a skill");
        assert_eq!(
            r.findings[0].details[1].skill.as_deref(),
            Some("Whirling Slash")
        );
        assert!(r.findings[1].title.contains("Megalomaniac"));
        // An item's own skill counted as a gem by Path of Building.
        let mut f = sound();
        f.warnings = vec![
            "You have too many gem groups allocated. Max allowed is 9. You have 10 non-item/non-granted gem groups allocated.".into(),
        ];
        let gem = SkillFact {
            name: "Cyclone".into(),
            usable: true,
            ..SkillFact::default()
        };
        f.gems = vec![gem.clone(); 9];
        assert!(ids(&f).is_empty());
        f.gems.push(gem);
        assert_eq!(
            check(&f, &[]).findings[0].title,
            "10 skill gems, and only 9 fit"
        );
    }

    fn campaign_data() -> CampaignData {
        let bonus = |id: &str, act| Bonus {
            id: id.into(),
            name: id.into(),
            act,
            hint: format!("Find {id}"),
            areas: Vec::new(),
            options: vec![BonusOption {
                id: id.into(),
                name: id.into(),
                lines: vec!["+30 to Spirit".into()],
                hash: 0,
            }],
            hash: 0,
        };
        let book = |id: &str, act| Book {
            id: id.into(),
            item: "Book of Specialisation".into(),
            act,
            points: 2,
            hint: String::new(),
            areas: Vec::new(),
        };
        CampaignData {
            bonuses: vec![bonus("Skull", 1), bonus("Boon", 3), bonus("Olroth", 0)],
            books: vec![book("one", 1), book("five", 5)],
            ..CampaignData::default()
        }
    }

    /// The friend's case (2026-12-24): a book skipped in act 5, which Path
    /// of Building counts as points to spend.
    #[test]
    fn a_skipped_book_is_a_missed_reward_and_not_a_spare_point() {
        let data = campaign_data();
        let mut c = Character {
            name: "Hero".into(),
            level: 92,
            act: 6,
            ..Character::default()
        };
        // Nothing known of the character: nothing said.
        assert_eq!(missed(&data, &c), vec![]);
        for id in ["Skull", "one"] {
            c.had.insert(id.into(), Had::default());
        }
        let m = missed(&data, &c);
        assert_eq!(
            m.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["Boon", "five"],
            "what comes after the campaign isn't a missed reward"
        );
        let mut f = sound();
        f.spare_points = 2;
        let r = check(&f, &m);
        assert_eq!(r.findings.len(), 1);
        assert_eq!(r.findings[0].title, "2 campaign rewards not collected");
        f.spare_points = 3;
        assert!(
            check(&f, &m)
                .findings
                .iter()
                .any(|f| f.title == "1 passive point not spent")
        );
        // Still in act 3: act 1's are behind, act 3's and 5's are not.
        c.level = 30;
        c.act = 3;
        assert_eq!(missed(&data, &c), vec![]);
        // Ticked by hand counts as had.
        c.level = 92;
        c.tick("Boon", true);
        c.tick("five", true);
        assert_eq!(missed(&data, &c), vec![]);
    }
}
