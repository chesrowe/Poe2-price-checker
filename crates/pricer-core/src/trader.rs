//! The Trader: Path of Building's "Trade for these items" screen, in the
//! app. For each gear slot of the PoB build, PoB's own TradeQueryGenerator
//! (run in the `pob-calc` helper) makes a weighted search: every mod the
//! slot can roll, weighted by how much PoB says it adds to the build. The
//! app sends it to the trade site, and PoB scores each listing found
//! against the build.
//!
//! This module holds the pure parts: the helper's answers, a listing as
//! PoB's item text, how the search's least weight is moved when too few or
//! too many items match (PoB's `SearchWithQueryWeightAdjusted`, held to
//! [`MAX_SEARCHES`]), and the sort orders of PoB's "Sort By".

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::pob::{CalcBuild, CalcLine};
use crate::price::Rates;
use crate::trade::{FetchResult, FetchedItem, ModText, plain_text};

/// Searches one "Find best" may send: the first, and up to two with the
/// least weight moved (PoB allows five; the price check's limit is three).
pub const MAX_SEARCHES: usize = 3;
/// The listings fetched for a slot by default (PoB's two pages of ten),
/// and the most (EE2's ceiling, as the price check's).
pub const DEFAULT_LISTINGS: usize = 20;
pub const MAX_LISTINGS: usize = 100;
/// The trade site stops counting matches here: a search this big only saw
/// part of what matches, so its least weight is raised (PoB's rule).
pub const SEARCH_CAP: u64 = 10_000;

/// The helper's answer to `trader`: the build's slots and the stats a
/// search can be told by.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TraderInfo {
    #[serde(default)]
    pub slots: Vec<TraderSlot>,
    #[serde(default)]
    pub stats: Vec<StatChoice>,
    /// The character's level in the build (the Trader's "Highest level"
    /// starts at it).
    #[serde(default)]
    pub level: Option<u32>,
    /// How many weapon sets the build has (2; PoB 0.27's third comes with
    /// a passive): the Trader's "Weapon set" picker offers them.
    #[serde(default)]
    pub weapon_sets: Option<u8>,
    /// The weapon set PoB's numbers (and the weapon slots listed) are for.
    #[serde(default)]
    pub weapon_set: Option<u8>,
    /// The weapon set the build has in use (PoB's Items tab's I / II).
    #[serde(default)]
    pub weapon_set_in_use: Option<u8>,
    /// The main skill, when the build has it ticked for only some of its
    /// weapon sets; `None` for one used in them all.
    #[serde(default)]
    pub skill_sets: Option<SkillSets>,
    /// The build's kept skill rotations (the app's, not PoB's): what the
    /// "Skill rotation DPS" weight can play out, the Skill rotation
    /// window's picked one first.
    #[serde(default)]
    pub rotations: Vec<RotationChoice>,
    #[serde(flatten)]
    pub build: CalcBuild,
}

/// A skill the build keeps to some of its weapon sets, by the ticks of its
/// group (`set1` to `set3` in the build file).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillSets {
    pub skill: String,
    pub sets: Vec<u8>,
}

/// A weapon set as PoB numbers it on its buttons: I, II, III.
pub fn roman(set: u8) -> &'static str {
    match set {
        2 => "II",
        3 => "III",
        _ => "I",
    }
}

impl TraderInfo {
    /// The weapon set whose slots are listed: the one `picked`, else the
    /// one the helper opened on (the main skill's, which need not be the
    /// one the build has in use).
    pub fn shown_set(&self, picked: Option<u8>) -> u8 {
        picked
            .or(self.weapon_set)
            .or(self.weapon_set_in_use)
            .unwrap_or(1)
    }

    /// What to say beside the weapon set picker when the set shown and the
    /// main skill don't simply agree; `None` when there is nothing to
    /// explain.
    ///
    /// The set comes from ticks in the build, which GGG's data can't correct
    /// (it doesn't say which set a skill is used in), so someone who has
    /// since moved the skill to the other set in game sees the app name the
    /// "wrong" one (Ches, 2026-12-23: Cyclone). So this names the skill and
    /// the set the build has it on, and where in the app to change that,
    /// rather than only that numbers differ.
    pub fn weapon_set_note(&self, picked: Option<u8>) -> Option<String> {
        let shown = self.shown_set(picked);
        let in_use = self.weapon_set_in_use.unwrap_or(1);
        // PoB fell back to another set: nothing in the build works in the
        // one shown.
        let elsewhere = self.weapon_set.filter(|w| *w != shown);
        let Some(kept) = &self.skill_sets else {
            return elsewhere.map(|w| {
                format!(
                    "No skill of the build can be used in set {}: numbers are for set {}.",
                    roman(shown),
                    roman(w)
                )
            });
        };
        // Shown on its own set, which is also the build's: as expected.
        if elsewhere.is_none() && kept.sets.contains(&shown) && shown == in_use {
            return None;
        }
        let skill = &kept.skill;
        let sets = kept
            .sets
            .iter()
            .map(|s| roman(*s))
            .collect::<Vec<_>>()
            .join(" and ");
        let numbers = if let Some(w) = elsewhere {
            format!(" Numbers are for set {}.", roman(w))
        } else if kept.sets.contains(&shown) {
            String::new()
        } else {
            let other = self.build.main_name().unwrap_or("another skill");
            format!(" Numbers here are for {other}.")
        };
        Some(format!(
            "Your build has {skill} on weapon set {sets} only.{numbers} \
             Change it on My character's Skills tab."
        ))
    }
}

/// A slot of the build and what it wears.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TraderSlot {
    pub slot: String,
    /// The worn item's name, as PoB names it.
    #[serde(default)]
    pub item: Option<String>,
    #[serde(default)]
    pub rarity: Option<String>,
    #[serde(default)]
    pub corrupted: bool,
    /// What to call the slot, where PoB's name for it doesn't read
    /// ("Jewel 60735": the socket's number on the tree).
    #[serde(default)]
    pub label: Option<String>,
    /// For a jewel socket (on the tree or in an item): which jewels.
    #[serde(default)]
    pub jewel: Option<JewelSlot>,
    /// For an off-hand: which kinds of item can go there.
    #[serde(default)]
    pub hand: Option<HandSlot>,
}

/// An off-hand the Trader can search for more than one kind of item (Ches,
/// 2026-12-24, whose shield nothing beat: "I wonder if I should expand to
/// focus' and other offhands?"). PoB's own Trader looks only for the kind
/// worn.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HandSlot {
    /// The kinds the hand can hold beside the main hand's weapon: PoB's
    /// base types, with bucklers apart from shields as the trade site has
    /// them.
    #[serde(default)]
    pub kinds: Vec<String>,
    /// The kind it holds (empty: the first it can).
    #[serde(default)]
    pub worn: String,
    /// The kinds that are held rather than attacked with (shield, buckler,
    /// focus...): what "Every kind" searches for, one after the other. The
    /// weapons aren't in it: they are another way to play the build, and
    /// too many for the trade site's limits in one go.
    #[serde(default)]
    pub every: Vec<String>,
}

impl TraderSlot {
    pub fn name(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.slot)
    }
}

/// A jewel socket the Trader can search for (Ches, 2026-12-23: "search for
/// your best jewel socket items").
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct JewelSlot {
    /// The kinds of jewel the socket takes.
    #[serde(default)]
    pub kinds: Vec<JewelKind>,
    /// The kind it holds, when that is another than a regular one.
    #[serde(default)]
    pub worn: JewelKind,
    /// The notable nearest it on the tree: which socket this is.
    #[serde(default)]
    pub near: Option<String>,
}

/// The kinds of jewel PoB's Trader searches for: its two "Jewel Type"s
/// (the trade site can't filter by them, and their mods have nothing in
/// common, so one search can't do both), and the four uniques whose mods
/// differ from one to the next, so that "the best one" is a search of its
/// own. The names sent are PoB's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum JewelKind {
    #[default]
    #[serde(rename = "Base")]
    Regular,
    #[serde(rename = "Radius")]
    TimeLost,
    Megalomaniac,
    #[serde(rename = "Heart of the Well")]
    HeartOfTheWell,
    #[serde(rename = "Against the Darkness")]
    AgainstTheDarkness,
    #[serde(rename = "Pale Sovereign's Demand")]
    PaleSovereignsDemand,
}

impl JewelKind {
    pub const ALL: [JewelKind; 6] = [
        JewelKind::Regular,
        JewelKind::TimeLost,
        JewelKind::Megalomaniac,
        JewelKind::HeartOfTheWell,
        JewelKind::AgainstTheDarkness,
        JewelKind::PaleSovereignsDemand,
    ];

    pub fn label(self) -> &'static str {
        match self {
            JewelKind::Regular => "Regular",
            JewelKind::TimeLost => "Time-Lost",
            JewelKind::Megalomaniac => "Megalomaniac",
            JewelKind::HeartOfTheWell => "Heart of the Well",
            JewelKind::AgainstTheDarkness => "Against the Darkness",
            JewelKind::PaleSovereignsDemand => "Pale Sovereign's Demand",
        }
    }

    /// The kind called `name`, in any case (the command line's `--jewel`).
    pub fn named(name: &str) -> Option<JewelKind> {
        let name = name.trim();
        JewelKind::ALL
            .into_iter()
            .find(|k| k.label().eq_ignore_ascii_case(name))
    }
}

/// One of PoB's power stats (`FullDPS`, "Full DPS").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatChoice {
    pub stat: String,
    pub label: String,
}

impl StatChoice {
    /// Whether the stat's name (or PoB's id for it) holds every word of
    /// `search`, in any case: the "Add a stat" search box.
    pub fn matches(&self, search: &str) -> bool {
        let label = self.label.to_lowercase();
        let stat = self.stat.to_lowercase();
        search
            .split_whitespace()
            .map(str::to_lowercase)
            .all(|w| label.contains(&w) || stat.contains(&w))
    }
}

/// The Trader's own stat beside PoB's power stats: the DPS of the build's
/// skill rotation (the Skill rotation window's picked one), played out by
/// the app for every calculation PoB's Trader makes (Ches, 2026-12-21:
/// search "by skill rotation dps"). A build whose damage comes from
/// several skills used in turn isn't served by PoB's Full DPS, which adds
/// each skill up as if all were used at once; the rotation is what the
/// app already plays out for the optimizer and Next passives, so the
/// same number weighs a search's mods and scores its listings.
///
/// It goes in the weights by this id (kept in `trader_weights` like any
/// other), and driver.lua's Trader ops put it in each of PoB's outputs.
pub const ROTATION_STAT: &str = "RotationDPS";

/// The rotation's stat as the "Add a stat" list offers it. Which of the
/// build's rotations it plays out is picked beside it (a build can keep
/// several: mapping, bossing), as in the Next passives window.
pub fn rotation_choice() -> StatChoice {
    StatChoice {
        stat: ROTATION_STAT.to_owned(),
        label: "Skill rotation DPS".to_owned(),
    }
}

/// One of the build's kept rotations, as the Trader offers it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RotationChoice {
    pub name: String,
    /// Its enemies die (the Skill rotation window's "Enemies die"): its
    /// DPS is a clear speed, averaged over a range of enemy lives. The
    /// window says so beside the pick.
    pub kills: bool,
    /// Its DPS is over a boss fight of about so many seconds
    /// ([`crate::rotation::Rotation::fight`]), said beside the pick too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fight: Option<f64>,
}

/// A stat and how much it counts in a search and in the scores.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatWeight {
    pub stat: String,
    pub weight: f64,
}

/// PoB's default: Full DPS 1, Effective Hit Pool 0.5.
pub fn default_weights() -> Vec<StatWeight> {
    vec![
        StatWeight {
            stat: "FullDPS".into(),
            weight: 1.0,
        },
        StatWeight {
            stat: "TotalEHP".into(),
            weight: 0.5,
        },
    ]
}

/// The weights as the config keeps them: `FullDPS:1, TotalEHP:0.5`. Bad
/// or zero entries are left out; none left: PoB's default.
pub fn parse_weights(text: &str) -> Vec<StatWeight> {
    let list: Vec<StatWeight> = text
        .split(',')
        .filter_map(|part| {
            let (stat, weight) = part.split_once(':')?;
            let stat = stat.trim();
            let weight: f64 = weight.trim().parse().ok()?;
            let ok = !stat.is_empty()
                && stat.chars().all(|c| c.is_ascii_alphanumeric())
                && weight.is_finite()
                && weight > 0.0;
            ok.then(|| StatWeight {
                stat: stat.to_owned(),
                weight: weight.min(1.0),
            })
        })
        .collect();
    if list.is_empty() {
        default_weights()
    } else {
        list
    }
}

/// [`parse_weights`]' text for a list.
pub fn weights_text(weights: &[StatWeight]) -> String {
    weights
        .iter()
        .filter(|w| w.weight > 0.0)
        .map(|w| format!("{}:{}", w.stat, (w.weight * 100.0).round() / 100.0))
        .collect::<Vec<_>>()
        .join(", ")
}

/// What to do with augments (runes) and anoints on the listings, as PoB's
/// "Rune Behaviour": put the worn item's on them (the default), keep the
/// listing's (and count runes in the search's weights), or take them off.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Augments {
    #[default]
    #[serde(rename = "Copy Current")]
    CopyCurrent,
    Keep,
    Remove,
}

impl Augments {
    pub const ALL: [Augments; 3] = [Augments::CopyCurrent, Augments::Keep, Augments::Remove];

    pub fn label(self) -> &'static str {
        match self {
            Augments::CopyCurrent => "Copy yours",
            Augments::Keep => "Keep theirs",
            Augments::Remove => "Remove",
        }
    }

    /// PoB's name, as the helper takes it.
    pub fn pob_name(self) -> &'static str {
        match self {
            Augments::CopyCurrent => "Copy Current",
            Augments::Keep => "Keep",
            Augments::Remove => "Remove",
        }
    }
}

/// What a "Find best" asks PoB for, beside the slot.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SearchOptions {
    /// The trade site's status: `securable` (instant buyout), `available`...
    pub status: String,
    pub weights: Vec<StatWeight>,
    /// Corruption implicits counted in the weights.
    pub corrupted: bool,
    pub mirrored: bool,
    pub augments: Augments,
    /// The most to pay, in `max_price_type` (none: the site's "exalted
    /// equivalent").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_price: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_price_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_level: Option<u32>,
    /// The weapon set to search and score in (none: the one the build has
    /// in use): its weapon slots, and PoB's numbers worked out in it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weapon_set: Option<u8>,
    /// With the rotation's stat weighed: which of the build's kept
    /// rotations, by name (none, or one it no longer has: the Skill
    /// rotation window's picked one). Read by the app, not sent to PoB.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation: Option<String>,
    /// For a jewel socket: the kind of jewel to look for (none: regular).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jewel: Option<JewelKind>,
    /// For a weapon slot: the kind of item to look for, one of
    /// [`HandSlot::kinds`] (none: the kind worn).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

impl SearchOptions {
    /// Whether the weights count the skill rotation's DPS: the search and
    /// the scores then need the build's rotation (and take longer: every
    /// calculation plays it out, one PoB pass per step).
    pub fn wants_rotation(&self) -> bool {
        self.weights
            .iter()
            .any(|w| w.stat == ROTATION_STAT && w.weight > 0.0)
    }

    /// The helper's request for the slot's search.
    pub fn query_request(&self, slot: &str) -> Value {
        let mut v = json!({
            "op": "trade_query",
            "slot": slot,
            "status": self.status,
            "weights": self.weights,
            "corrupted": self.corrupted,
            "mirrored": self.mirrored,
            "augments": self.augments.pob_name(),
        });
        if let Some(p) = self.max_price {
            v["max_price"] = json!(p);
            v["max_price_type"] = json!(self.max_price_type);
        }
        if let Some(l) = self.max_level {
            v["max_level"] = json!(l);
        }
        if let Some(w) = self.weapon_set {
            v["weapon_set"] = json!(w);
        }
        if let Some(j) = self.jewel {
            v["jewel"] = json!(j);
        }
        if let Some(k) = &self.kind {
            v["kind"] = json!(k);
        }
        v
    }
}

/// PoB's score for one listing in a slot.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Score {
    /// PoB's weighted sum of the stats' ratios (what "Stat Value" sorts by).
    #[serde(default)]
    pub weight: Option<f64>,
    /// The weighted change in percent (`+68.5%` in PoB's list).
    #[serde(default)]
    pub score: Option<f64>,
    #[serde(default)]
    pub details: Vec<ScoreDetail>,
    /// PoB's tooltip lines for it (`+5.1% Total DPS`...).
    #[serde(default)]
    pub lines: Vec<CalcLine>,
    /// PoB's text for it as scored (your augments on it, when copied).
    #[serde(default)]
    pub text: Option<String>,
    /// Why PoB couldn't score it (it doesn't go in the slot...).
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreDetail {
    pub label: String,
    #[serde(default)]
    pub stat: String,
    /// In percent.
    pub change: f64,
    #[serde(default)]
    pub weight: f64,
}

/// The trade site's request for PoB's query: its weight group sorted on,
/// heaviest first. `None` when it isn't the weighted search PoB makes.
pub fn search_body(query: &Value) -> Option<Value> {
    let stats = query.get("stats")?.as_array()?;
    let first = stats.first()?;
    if first.get("type")?.as_str()? != "weight" {
        return None;
    }
    if first.get("filters")?.as_array()?.is_empty() {
        return None;
    }
    Some(json!({ "query": query, "sort": { "statgroup.0": "desc" } }))
}

/// The query with its most-to-pay, set in `from` (`chaos`, `divine`),
/// put in exalted: the trade site reads a price filter with no currency
/// `option` as "exalted orb equivalent", so a limit typed as 2 divines
/// must reach it as 2 divines' worth of exalted (Ches, 2026-12-22: the
/// Trader's "Most to pay" in chaos or divines, not only exalted). The
/// site's own "chaos only" / "divine only" options are different: they
/// drop listings priced in any other currency, which is not what "up to
/// 2 div" means, so a limit with an `option` is left as it is.
///
/// A query with no price filter comes back unchanged; `None` when the
/// rates can't convert `from` (better no search than one that reads 2
/// divines as 2 exalted).
pub fn price_worth_in_exalted(query: &Value, from: &str, rates: &Rates) -> Option<Value> {
    let mut q = query.clone();
    let Some(price) = q.pointer_mut("/filters/trade_filters/filters/price") else {
        return Some(q);
    };
    let has_option = price
        .get("option")
        .and_then(Value::as_str)
        .is_some_and(|o| !o.is_empty());
    if has_option || from == "exalted" {
        return Some(q);
    }
    for bound in ["min", "max"] {
        if let Some(v) = price.get(bound).and_then(Value::as_f64) {
            // Conversion lives in Rates (CLAUDE.md: one source of truth).
            let ex = rates
                .from_primary(rates.to_primary(v, from)?, "exalted")?
                .amount;
            price[bound] = json!(ex);
        }
    }
    Some(q)
}

/// A mod every Trader search must have (the trade site's stat id and
/// text), with at least `min` when given: "at least 10 Dexterity".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Required {
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
}

impl Required {
    /// The kind of mod, from its id's prefix (`pseudo.` -> "Pseudo").
    pub fn kind(&self) -> String {
        stat_kind(&self.id)
    }
}

/// The required mods kept in the config (`trader_required`); none when
/// the text doesn't read.
pub fn parse_required(text: &str) -> Vec<Required> {
    let list: Vec<Required> = serde_json::from_str(text).unwrap_or_default();
    list.into_iter()
        .filter(|r| !r.id.is_empty() && r.min.is_none_or(f64::is_finite))
        .collect()
}

/// [`parse_required`]'s text for a list (empty for none).
pub fn required_text(required: &[Required]) -> String {
    if required.is_empty() {
        return String::new();
    }
    serde_json::to_string(required).unwrap_or_default()
}

/// The kind of mod a trade stat id is (`explicit.stat_1` -> "Explicit").
pub fn stat_kind(id: &str) -> String {
    let prefix = id.split_once('.').map_or(id, |(p, _)| p);
    let mut chars = prefix.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// Whether a trade stat (its id and text) holds every word of `search`,
/// in any case (the kind counts too: "pseudo dex").
pub fn stat_matches(id: &str, text: &str, search: &str) -> bool {
    let text = text.to_lowercase();
    let kind = stat_kind(id).to_lowercase();
    search
        .split_whitespace()
        .map(str::to_lowercase)
        .all(|w| text.contains(&w) || kind.contains(&w))
}

/// PoB's query with the mods every search must have: a group the
/// listings must all match (`and`), each at least its `min`.
pub fn with_required(query: &Value, required: &[Required]) -> Value {
    let mut q = query.clone();
    if required.is_empty() {
        return q;
    }
    let filters: Vec<Value> = required
        .iter()
        .map(|r| match r.min {
            Some(min) => json!({ "id": r.id, "value": { "min": min } }),
            None => json!({ "id": r.id }),
        })
        .collect();
    let group = json!({ "type": "and", "filters": filters });
    match q.get_mut("stats").and_then(Value::as_array_mut) {
        Some(stats) => stats.push(group),
        None => q["stats"] = json!([group]),
    }
    q
}

/// A unique worth looking for in a slot: one of PoB's that helps the build
/// there (driver.lua's `trade_uniques`), best first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UniquePick {
    pub name: String,
    pub base: String,
    /// What PoB's copy, at the middle of its rolls, gains (as
    /// [`Score::score`]).
    pub score: f64,
}

/// The most uniques looked up for a slot. The trade site takes one name a
/// search, so each is a search and a fetch of its own, on top of the
/// weighted search's: a few keep a "Find best" well inside the site's
/// limits, and what comes after the best three is seldom bought.
pub const UNIQUES_LOOKED_UP: usize = 3;
/// The listings fetched of each: the cheapest, enough for their rolls to
/// differ without the copies burying the rares.
pub const LISTINGS_PER_UNIQUE: usize = 5;

/// The search for a unique's listings, with the options a slot's weighted
/// search has: the same sellers, price and "Must have" mods. One listing a
/// seller, so five are five sellers' and not one's five copies. The inner
/// query, as PoB's is: [`price_worth_in_exalted`] and [`with_required`]
/// work on it alike. [`unique_search_body`] is what's sent.
pub fn unique_query(pick: &UniquePick, options: &SearchOptions, required: &[Required]) -> Value {
    let mut trade = json!({ "collapse": { "option": "true" } });
    if let Some(max) = options.max_price {
        trade["price"] = json!({ "max": max });
        if let Some(currency) = &options.max_price_type {
            trade["price"]["option"] = json!(currency);
        }
    }
    let mut filters = json!({ "trade_filters": { "filters": trade } });
    // As the weighted search: mirrored items only when asked for.
    if !options.mirrored {
        filters["misc_filters"] = json!({ "filters": { "mirrored": { "option": "false" } } });
    }
    let query = json!({
        "status": { "option": options.status },
        "name": pick.name,
        "type": pick.base,
        "stats": [],
        "filters": filters,
    });
    with_required(&query, required)
}

/// One copy of a unique whose copies differ (Pale Sovereign's Demand's
/// affinities, Megalomaniac's notables): the one the optimizer worked its
/// numbers out with, as the driver sends it (`W.copy_of`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct UniqueCopy {
    pub name: String,
    pub base: String,
    /// The mods that make it that copy, as rolled in PoB's.
    #[serde(default)]
    pub traits: Vec<String>,
    /// The listing status searched for (`securable`...).
    pub status: String,
}

/// The kinds a unique's mod may be listed under: PoB calls Megalomaniac's
/// notables enchants, the site has them as explicit mods too. Heart of the
/// Well's are desecrated mods and a skill it grants is a kind of its own:
/// until both were here, no such copy was ever found for sale.
const COPY_KINDS: [&str; 5] = ["explicit", "enchant", "implicit", "desecrated", "skill"];

/// A mod's text with its numbers out (`#`), so PoB's and the site's can be
/// compared, and what stood in each place: a number, or `None` where the
/// text itself has a `#`. Case, line breaks and a plus sign aside, as the
/// two aren't of one mind about them, and without the site's " (Jewel)".
fn mod_template(text: &str) -> (String, Vec<Option<f64>>) {
    let text = text.trim().to_lowercase().replace('\n', " ");
    let text = text.strip_suffix(" (jewel)").unwrap_or(&text);
    let (mut out, mut slots, mut number) = (String::new(), Vec::new(), String::new());
    for c in text.chars().chain(['\n']) {
        if c.is_ascii_digit() || (c == '.' && !number.is_empty()) {
            number.push(c);
            continue;
        }
        if !number.is_empty() {
            // A full stop after a number isn't part of it.
            let whole = number.trim_end_matches('.');
            let mut value = whole.parse::<f64>().unwrap_or(0.0);
            // "-7% to": a sign, not the dash of a word or a range.
            if out == "-" || out.ends_with(" -") {
                out.pop();
                value = -value;
            }
            slots.push(Some(value));
            out.push('#');
            out.push_str(&number[whole.len()..]);
            number.clear();
        }
        if c == '#' {
            slots.push(None);
        }
        out.push(c);
    }
    (out.replace("+#", "#").trim().to_owned(), slots)
}

/// The numbers `text` has where the site's `listed` has a `#`, if they are
/// the same mod: one written into the site's ("Life Flask in the past 10
/// seconds") has to be the same, and isn't a roll.
fn mod_rolls(text: &str, listed: &str) -> Option<Vec<f64>> {
    let ((wanted, values), (site, slots)) = (mod_template(text), mod_template(listed));
    if wanted != site || values.len() != slots.len() {
        return None;
    }
    let mut rolls = Vec::new();
    for (value, slot) in values.iter().zip(&slots) {
        match slot {
            None => rolls.extend(*value),
            Some(_) if value == slot => {}
            Some(_) => return None,
        }
    }
    Some(rolls)
}

/// The search (inner query) for listings of `copy`: its name and base, and
/// every one of its mods, a rolled one at least as high. `Err` is a mod the
/// site's list (`stats`) doesn't have: without it the search would find
/// other copies, at other prices, which is what this is there to avoid.
pub fn copy_query(copy: &UniqueCopy, stats: &crate::trade::TradeStatList) -> Result<Value, String> {
    let listed: Vec<(String, String)> = stats
        .entries()
        .into_iter()
        .filter(|(id, _)| {
            id.split_once('.')
                .is_some_and(|(kind, _)| COPY_KINDS.contains(&kind))
        })
        .collect();
    let find = |matches: &dyn Fn(&str) -> Option<Vec<f64>>| -> Vec<(&String, &String, Vec<f64>)> {
        listed
            .iter()
            .filter_map(|(id, t)| matches(t).map(|rolls| (id, t, rolls)))
            .collect()
    };
    let mut groups = Vec::new();
    // The further lines of the mods found: the site has a mod of two lines
    // as one, PoB as two.
    let mut said: Vec<String> = Vec::new();
    for text in &copy.traits {
        // As written first: "Legacy of Ruby" and the like are mods of
        // their own, and a number may be part of a name.
        let mut found = find(&|t| (t == text).then(Vec::new));
        if found.is_empty() {
            found = find(&|t| mod_rolls(text, t));
        }
        if found.is_empty() && said.iter().any(|line| mod_rolls(text, line).is_some()) {
            continue;
        }
        if found.is_empty() {
            // The first line of several.
            found = find(&|t| mod_rolls(text, t.split_once('\n')?.0));
        }
        if found.is_empty() {
            // The site has "reduced" as "increased" by less than nothing.
            for (from, to) in [(" reduced ", " increased "), (" increased ", " reduced ")] {
                let other = text.replacen(from, to, 1);
                if found.is_empty() && other != *text {
                    found = find(&|t| {
                        mod_rolls(&other, t).map(|rolls| rolls.iter().map(|n| -n).collect())
                    });
                }
            }
        }
        if found.is_empty() {
            return Err(text.clone());
        }
        let mut filters = Vec::new();
        for (id, t, rolls) in found {
            said.extend(t.lines().skip(1).map(str::to_owned));
            // A granted skill's level goes by the item's, not by a roll.
            if rolls.is_empty() || id.starts_with("skill.") {
                filters.push(json!({ "id": id }));
                continue;
            }
            // "Adds 5 to 10": the site counts the middle.
            let roll = rolls.iter().sum::<f64>() / rolls.len() as f64;
            let value = if t.contains("Conquered by") {
                // A timeless jewel's number is which jewel it is: what it
                // turns the passives into goes by it alone.
                json!({ "min": roll, "max": roll })
            } else if roll < 0.0 {
                json!({ "max": roll })
            } else {
                json!({ "min": roll })
            };
            filters.push(json!({ "id": id, "value": value }));
        }
        // Any one of the kinds it may be listed under.
        groups.push(json!({ "type": "count", "value": { "min": 1 }, "filters": filters }));
    }
    // One listing a seller and none mirrored, as [`unique_query`].
    Ok(json!({
        "status": { "option": copy.status },
        "name": copy.name,
        "type": copy.base,
        "stats": groups,
        "filters": {
            "trade_filters": { "filters": { "collapse": { "option": "true" } } },
            "misc_filters": { "filters": { "mirrored": { "option": "false" } } },
        },
    }))
}

/// The trade site's request for [`unique_query`]'s: the cheapest first.
pub fn unique_search_body(query: &Value) -> Value {
    json!({ "query": query, "sort": { "price": "asc" } })
}

/// The uniques poe.ninja prices above the most to pay (`max`, in
/// `currency`): not worth trying, as the site would find none in reach.
/// One with no price is tried (jewels, flasks and charms have none here):
/// the search has the limit too. None when nothing converts the limit.
pub fn too_dear(prices: &crate::optimize::UniquePrices, max: f64, currency: &str) -> Vec<String> {
    let Some(limit) = prices.budget_from(max, Some(currency)) else {
        return Vec::new();
    };
    prices
        .prices
        .iter()
        .filter(|(_, price)| **price > limit)
        .map(|(name, _)| name.clone())
        .collect()
}

/// The query asking only for listings up to `max` exalted (the site's
/// "Exalted Orb Equivalent": no currency named, so a listing in divines
/// counts by its worth, not left out), as PoB's Trader's "Max Price" sets
/// it. Any price filter it had is replaced.
pub fn with_max_price(query: &Value, max: f64) -> Value {
    let mut q = query.clone();
    // Indexing a missing key on a JSON null makes the object on the way.
    q["filters"]["trade_filters"]["filters"]["price"] = json!({ "max": max });
    q
}

/// The weighted mods an anonymous search starts with: the site refuses a
/// search too complex for one not logged in ("Query is too complex"; PoB
/// counts on a logged-in user's room, 22 mods were refused on 2026-12-16).
/// PoB lists them heaviest first, so the ones left out add the least.
pub const START_MODS: usize = 12;
/// Fewer than this isn't worth a search.
pub const MIN_MODS: usize = 3;

/// The query with only its first `keep` weighted mods, and without the
/// empty `and` and `not` groups PoB adds (each counts against the site's
/// limit too).
pub fn trimmed(query: &Value, keep: usize) -> Value {
    let mut q = query.clone();
    if let Some(stats) = q.get_mut("stats").and_then(Value::as_array_mut) {
        stats.retain(|g| {
            g.get("type").and_then(Value::as_str) == Some("weight")
                || g.get("filters")
                    .and_then(Value::as_array)
                    .is_some_and(|f| !f.is_empty())
        });
        if let Some(filters) = stats
            .get_mut(0)
            .and_then(|g| g.get_mut("filters"))
            .and_then(Value::as_array_mut)
        {
            filters.truncate(keep.max(1));
        }
    }
    q
}

/// The weighted mods in a query.
pub fn mod_count(query: &Value) -> usize {
    query["stats"][0]["filters"].as_array().map_or(0, Vec::len)
}

/// Fewer mods to try after a "too complex" answer with `tried` (none left
/// to try: `None`).
pub fn fewer_mods(tried: usize) -> Option<usize> {
    let next = tried * 2 / 3;
    (next >= MIN_MODS && next < tried).then_some(next)
}

/// The weight group's least sum.
pub fn min_weight(query: &Value) -> f64 {
    query["stats"][0]["value"]["min"].as_f64().unwrap_or(0.0)
}

/// The query with the weight group's least sum set.
pub fn with_min_weight(query: &Value, min: f64) -> Value {
    let mut q = query.clone();
    if let Some(group) = q
        .get_mut("stats")
        .and_then(|s| s.get_mut(0))
        .and_then(Value::as_object_mut)
    {
        group.insert("value".into(), json!({ "min": round_weight(min) }));
    }
    q
}

fn round_weight(w: f64) -> f64 {
    (w * 100.0).round() / 100.0
}

/// What to do after a search found `total`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Next {
    /// Fetch what it found.
    Fetch,
    /// Too few: search again with this least weight (half).
    Lower(f64),
    /// Too many for the site to have looked at them all: fetch the first
    /// ten, and search again with the least weight raised halfway to the
    /// best of them.
    Raise,
}

/// PoB's rule for a weighted search's answer, with `done` searches sent.
pub fn after_search(total: u64, want: usize, min: f64, done: usize) -> Next {
    if done >= MAX_SEARCHES {
        return Next::Fetch;
    }
    if total < want as u64 {
        if min > 0.01 {
            return Next::Lower(min / 2.0);
        }
        return Next::Fetch;
    }
    if total >= SEARCH_CAP {
        return Next::Raise;
    }
    Next::Fetch
}

/// The least weight after a capped search whose best listing weighs `top`.
pub fn raised_min(min: f64, top: f64) -> f64 {
    (top + min) / 2.0
}

/// A listing's weighted sum, as the site gives it (`Sum: 41.2`).
pub fn listed_weight(item: &FetchedItem) -> Option<f64> {
    item.pseudo_mods.iter().find_map(|m| {
        plain_text(m.text())
            .trim()
            .strip_prefix("Sum:")
            .and_then(|v| v.trim().parse().ok())
    })
}

/// A search that finds one listing: its seller's, of its base (and name,
/// for a unique), at its item level and price, any status. The trade site
/// has no page for a single listing, so "Open" sends this and opens its
/// page, where the listing is the one found (or one of the seller's few
/// alike).
pub fn listing_search(result: &FetchResult) -> Value {
    let item = &result.item;
    let base = plain_text(&item.base_type);
    let base = if base.is_empty() {
        plain_text(&item.type_line)
    } else {
        base
    };
    let mut query = json!({ "status": { "option": "any" } });
    if !base.is_empty() {
        query["type"] = json!(base);
    }
    let name = plain_text(&item.name);
    if item.rarity.as_deref() == Some("Unique") && !name.is_empty() {
        query["name"] = json!(name);
    }
    let mut trade = serde_json::Map::new();
    let seller = &result.listing.account.name;
    if !seller.is_empty() {
        trade.insert("account".into(), json!({ "input": seller }));
    }
    if let Some(p) = &result.listing.price {
        trade.insert(
            "price".into(),
            json!({ "option": p.currency, "min": p.amount, "max": p.amount }),
        );
    }
    let mut filters = serde_json::Map::new();
    if !trade.is_empty() {
        filters.insert("trade_filters".into(), json!({ "filters": trade }));
    }
    if let Some(ilvl) = item.ilvl {
        filters.insert(
            "type_filters".into(),
            json!({ "filters": { "ilvl": { "min": ilvl, "max": ilvl } } }),
        );
    }
    if !filters.is_empty() {
        query["filters"] = Value::Object(filters);
    }
    json!({ "query": query, "sort": { "price": "asc" } })
}

/// A listing as Path of Building's item text (what PoB's Trader builds from
/// the fetch answer, `TradeQueryRequests:FetchResultBlock`).
pub fn pob_text(item: &FetchedItem) -> String {
    let mut lines = Vec::new();
    let rarity = item
        .rarity
        .as_deref()
        .map(str::to_uppercase)
        .unwrap_or_else(|| "RARE".into());
    lines.push(format!("Rarity: {rarity}"));
    if !item.name.is_empty() {
        lines.push(plain_text(&item.name));
    }
    lines.push(plain_text(&item.type_line));
    let property = |want: &str| {
        item.properties
            .iter()
            .find(|p| plain_text(&p.name) == want)
            .and_then(|p| p.values.first())
            .map(|(v, _)| v.clone())
    };
    if let Some(v) = property("Charm Slots") {
        lines.push(format!("Charm Slots: {v}"));
    }
    if let Some(v) = property("Spirit") {
        lines.push(format!("Spirit: {v}"));
    }
    if let Some(v) = property("Armour") {
        lines.push(format!("Armour: {v}"));
    }
    if let Some(v) = property("Evasion Rating") {
        lines.push(format!("Evasion: {v}"));
    }
    if let Some(v) = property("Energy Shield") {
        lines.push(format!("Energy Shield: {v}"));
    }
    if let Some(ilvl) = item.ilvl {
        lines.push(format!("Item Level: {ilvl}"));
    }
    if let Some(q) = property("Quality") {
        lines.push(format!(
            "Quality: {}",
            q.trim_start_matches('+').trim_end_matches('%')
        ));
    }
    if !item.sockets.is_empty() {
        lines.push(format!(
            "Sockets: {}",
            vec!["S"; item.sockets.len()].join(" ")
        ));
    }
    if let Some(level) = item
        .requirements
        .iter()
        .find(|r| plain_text(&r.name) == "Level")
        .and_then(|r| r.values.first())
    {
        lines.push(format!("LevelReq: {}", level.0));
    }
    if let Some(v) = property("Radius") {
        lines.push(format!("Radius: {v}"));
    }
    if let Some(v) = property("Limited to") {
        lines.push(format!("Limited to: {v}"));
    }
    let line = |m: &ModText| plain_text(m.text());
    lines.push(format!(
        "Implicits: {}",
        item.enchant_mods.len() + item.rune_mods.len() + item.implicit_mods.len()
    ));
    for m in &item.enchant_mods {
        lines.push(format!("{{enchant}}{}", line(m)));
    }
    for m in &item.rune_mods {
        lines.push(format!("{{enchant}}{{rune}}{}", line(m)));
    }
    for m in &item.implicit_mods {
        lines.push(line(m));
    }
    for m in &item.fractured_mods {
        lines.push(format!("{{fractured}}{}", line(m)));
    }
    for m in &item.explicit_mods {
        lines.push(line(m));
    }
    for m in &item.desecrated_mods {
        lines.push(format!("{{desecrated}}{}", line(m)));
    }
    for m in &item.crafted_mods {
        lines.push(format!("{{crafted}}{}", line(m)));
    }
    if item.mirrored {
        lines.push("Mirrored".into());
    }
    if item.double_corrupted {
        lines.push("Twice Corrupted".into());
    } else if item.corrupted {
        lines.push("Corrupted".into());
    }
    if item.sanctified {
        lines.push("Sanctified".into());
    }
    // A mod line may span lines (`\n` in a hybrid's text): each its own.
    lines.join("\n")
}

/// PoB's "Sort By".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortBy {
    /// The most the build gains first.
    #[default]
    StatValue,
    /// Gain less a little for price: PoB's `weight - 0.1 * log10(price)`.
    ValuePerPrice,
    /// The cheapest first.
    Price,
    /// As the site sent them (its weighted sum, heaviest first).
    Weight,
}

impl SortBy {
    pub const ALL: [SortBy; 4] = [
        SortBy::StatValue,
        SortBy::ValuePerPrice,
        SortBy::Price,
        SortBy::Weight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SortBy::StatValue => "Most gain",
            SortBy::ValuePerPrice => "Gain for the price",
            SortBy::Price => "Cheapest",
            SortBy::Weight => "Search weight",
        }
    }
}

/// One listing found for a slot, with PoB's score once it has one.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Found {
    pub result: FetchResult,
    /// PoB's text for it, as scored (with your augments, when copied).
    pub text: String,
    pub score: Option<Score>,
}

impl Found {
    pub fn new(result: FetchResult) -> Found {
        let text = pob_text(&result.item);
        Found {
            result,
            text,
            score: None,
        }
    }

    /// PoB's score, its text as scored taking the place of the listing's.
    pub fn scored(&mut self, score: Score) {
        if let Some(text) = score.text.as_ref().filter(|t| !t.trim().is_empty()) {
            self.text = text.clone();
        }
        self.score = Some(score);
    }

    /// `Sol Knot, Prismatic Ring`, or the base alone.
    pub fn title(&self) -> String {
        let item = &self.result.item;
        let (name, base) = (plain_text(&item.name), plain_text(&item.type_line));
        if name.is_empty() {
            base
        } else {
            format!("{name}, {base}")
        }
    }

    /// The price in the rates' primary currency.
    pub fn value(&self, rates: Option<&Rates>) -> Option<f64> {
        let price = self.result.listing.price.as_ref()?;
        rates?.to_primary(price.amount, &price.currency)
    }

    /// PoB's weighted sum: none for one it couldn't score.
    pub fn weight(&self) -> Option<f64> {
        self.score
            .as_ref()
            .filter(|s| s.error.is_none())
            .and_then(|s| s.weight)
    }
}

/// The order to show `found` in: indexes into it. Listings PoB couldn't
/// score go last; without rates, the price sorts fall back to gain. With
/// rates, a listing in a currency they don't know goes last in the price
/// sorts.
pub fn sorted(found: &[Found], by: SortBy, rates: Option<&Rates>) -> Vec<usize> {
    let mut order: Vec<usize> = (0..found.len()).collect();
    let by = match by {
        SortBy::ValuePerPrice | SortBy::Price if rates.is_none() => SortBy::StatValue,
        other => other,
    };
    let key = |i: usize| -> Option<f64> {
        let f = &found[i];
        match by {
            SortBy::StatValue => f.weight(),
            SortBy::ValuePerPrice => {
                let w = f.weight()?;
                let v = f.value(rates)?.max(1e-6);
                Some(w - 0.1 * v.log10())
            }
            // Lower first: negated.
            SortBy::Price => f.value(rates).map(|v| -v),
            SortBy::Weight => Some(-(i as f64)),
        }
    };
    order.sort_by(|&a, &b| {
        let (ka, kb) = (key(a), key(b));
        match (ka, kb) {
            (Some(x), Some(y)) => y.total_cmp(&x),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.cmp(&b),
        }
    });
    order
}

/// `+68.5%`: PoB's score for a listing.
pub fn score_text(score: f64) -> String {
    if score.abs() < 0.05 {
        return "+0.0%".into();
    }
    format!("{score:+.1}%")
}

#[cfg(test)]
mod tests {
    /// A unique's search: by name, with the slot search's own limits, and
    /// a limit in divines converted as the weighted search's is.
    #[test]
    fn a_unique_is_searched_by_name_with_the_slots_own_limits() {
        use super::*;
        let pick = UniquePick {
            name: "Andvarius".into(),
            base: "Gold Ring".into(),
            score: 4.0,
        };
        let mut options = SearchOptions {
            status: "securable".into(),
            weights: default_weights(),
            corrupted: true,
            mirrored: false,
            augments: Augments::CopyCurrent,
            max_price: None,
            max_price_type: None,
            max_level: None,
            weapon_set: None,
            rotation: None,
            jewel: None,
            kind: None,
        };
        let free = unique_query(&pick, &options, &[]);
        assert_eq!(free["name"], "Andvarius");
        assert_eq!(free["type"], "Gold Ring");
        assert_eq!(free["stats"], json!([]));
        assert!(
            free.pointer("/filters/trade_filters/filters/price")
                .is_none()
        );
        options.max_price = Some(2.0);
        options.max_price_type = Some("divine".into());
        let must = Required {
            id: "pseudo.pseudo_total_life".into(),
            text: "life".into(),
            min: Some(10.0),
        };
        let limited = unique_query(&pick, &options, &[must]);
        assert_eq!(
            limited["filters"]["trade_filters"]["filters"]["price"],
            json!({ "max": 2.0, "option": "divine" })
        );
        assert_eq!(
            limited["stats"][0]["filters"][0]["id"],
            "pseudo.pseudo_total_life"
        );
        let body = unique_search_body(&limited);
        assert_eq!(body["sort"], json!({ "price": "asc" }));
    }

    /// The search for one copy of a unique, by the trade site's own mod
    /// list: each mod found as written or by its numbers, and a mod the
    /// site doesn't have refused rather than left out.
    #[test]
    fn a_unique_copys_search_asks_for_its_own_mods() {
        let stats = crate::trade::TradeStatList::from_json(include_str!(
            "../../../fixtures/http/lists/stats-recorded.json"
        ))
        .unwrap();
        let copy = |name: &str, traits: &[&str]| UniqueCopy {
            name: name.into(),
            base: "Diamond".into(),
            traits: traits.iter().map(|t| (*t).to_owned()).collect(),
            status: "securable".into(),
        };
        let q = copy_query(
            &copy(
                "Pale Sovereign's Demand",
                &[
                    "Grants Lesser Agility Affinity",
                    "Grants Moderate Marksman Affinity",
                ],
            ),
            &stats,
        )
        .unwrap();
        assert_eq!(q["name"], "Pale Sovereign's Demand");
        assert_eq!(q["type"], "Diamond");
        assert_eq!(q["status"]["option"], "securable");
        assert_eq!(q["stats"].as_array().unwrap().len(), 2);
        assert_eq!(
            q["stats"][0],
            json!({ "type": "count", "value": { "min": 1 },
                    "filters": [{ "id": "explicit.stat_1867001943|13" }] })
        );
        // A rolled one: at least as high.
        let q = copy_query(
            &copy("Prism of Belief", &["+2 to Level of all Fireball Skills"]),
            &stats,
        )
        .unwrap();
        assert_eq!(
            q["stats"][0]["filters"][0],
            json!({ "id": "explicit.stat_448592698|57", "value": { "min": 2.0 } })
        );
        // A desecrated mod is searched for as one too.
        let q = copy_query(
            &copy("Heart of the Well", &["9% increased Critical Damage Bonus"]),
            &stats,
        )
        .unwrap();
        assert!(
            q["stats"][0]["filters"]
                .as_array()
                .unwrap()
                .contains(&json!({ "id": "desecrated.stat_3556824919", "value": { "min": 9.0 } })),
            "{q}"
        );
        // One the site writes over two lines, with the second line's own
        // trait; and one whose further line PoB has in no trait. A skill
        // it grants. One the site turns round, one with a sign, and one
        // with a number of its own beside the roll. A timeless jewel, which
        // is its number.
        let first = |traits: &[&str]| {
            let q = copy_query(&copy("X", traits), &stats).unwrap();
            assert_eq!(q["stats"].as_array().unwrap().len(), 1, "{q}");
            q["stats"][0]["filters"][0].clone()
        };
        assert_eq!(
            first(&[
                "Ignites you inflict spread to other Enemies that",
                "stay within 1.5 metres for 0.5 seconds"
            ]),
            json!({ "id": "explicit.stat_3314057862" })
        );
        assert_eq!(
            first(&[
                "Passives in radius of Ancestral Bond can be Allocated without being connected to your tree"
            ]),
            json!({ "id": "explicit.stat_2422708892|45202" })
        );
        assert_eq!(
            first(&["Grants Skill: Level 11 Purity of Lightning"]),
            json!({ "id": "skill.purity_of_lightning" })
        );
        assert_eq!(
            first(&["8% reduced Slowing Potency of Debuffs on You"])["value"],
            json!({ "max": -8.0 })
        );
        assert_eq!(
            first(&["Enemies you Curse have -7% to Chaos Resistance"])["value"],
            json!({ "max": -7.0 })
        );
        assert_eq!(
            first(&[
                "Regenerate 1.3% of maximum Life per Second if you've used a Life Flask in the past 10 seconds"
            ])["value"],
            json!({ "min": 1.3 })
        );
        assert_eq!(
            first(&["Remembrancing 4050 songworthy deeds by the line of Olroth"])["value"],
            json!({ "min": 4050.0, "max": 4050.0 })
        );
        let none = copy_query(&copy("X", &["Grants Imaginary Affinity"]), &stats);
        assert_eq!(none, Err("Grants Imaginary Affinity".to_owned()));
    }

    /// Over the limit by poe.ninja: left out. No price, or no way to
    /// convert the limit: tried.
    #[test]
    fn uniques_over_the_most_to_pay_are_too_dear() {
        let prices = crate::optimize::UniquePrices {
            currency: "exalted".into(),
            per_divine: Some(100.0),
            prices: [("Cheap".to_owned(), 5.0), ("Dear".to_owned(), 300.0)].into(),
            rates: None,
        };
        assert_eq!(super::too_dear(&prices, 2.0, "divine"), ["Dear"]);
        assert_eq!(super::too_dear(&prices, 1.0, "exalted"), ["Cheap", "Dear"]);
        assert!(super::too_dear(&prices, 1.0, "chaos").is_empty());
    }

    /// The line beside the weapon set picker (Ches, 2026-12-23: Cyclone
    /// ticked for set II in the build, used on set I in game, and the
    /// window only said "no skill of the build can be used in set I").
    #[test]
    fn the_weapon_set_note_names_the_skill_and_the_set_it_is_kept_to() {
        use super::{SkillSets, TraderInfo};
        let mut info = TraderInfo {
            weapon_sets: Some(2),
            weapon_set: Some(2),
            weapon_set_in_use: Some(1),
            skill_sets: Some(SkillSets {
                skill: "Cyclone".into(),
                sets: vec![2],
            }),
            ..TraderInfo::default()
        };
        // Opened on Cyclone's own set, not the build's: which and why.
        assert_eq!(info.shown_set(None), 2);
        let note = info.weapon_set_note(None).unwrap();
        assert!(
            note.starts_with("Your build has Cyclone on weapon set II only."),
            "{note}"
        );
        assert!(!note.contains("Numbers"), "{note}");
        assert!(
            note.ends_with("Change it on My character's Skills tab."),
            "{note}"
        );
        // Set I picked: another skill's numbers, named.
        info.weapon_set = Some(1);
        info.build.skill = Some("Whirling Slash".into());
        let note = info.weapon_set_note(Some(1)).unwrap();
        assert!(
            note.contains("Numbers here are for Whirling Slash."),
            "{note}"
        );
        // Nothing at all works in set I: PoB fell back to II.
        info.weapon_set = Some(2);
        let note = info.weapon_set_note(Some(1)).unwrap();
        assert!(note.contains("Numbers are for set II."), "{note}");
        // The build is on Cyclone's set: nothing to explain.
        info.weapon_set_in_use = Some(2);
        assert_eq!(info.weapon_set_note(None), None);
        // A skill used in both sets.
        info.skill_sets = None;
        assert_eq!(info.weapon_set_note(None), None);
        info.weapon_set = Some(1);
        assert_eq!(
            info.weapon_set_note(Some(2)).as_deref(),
            Some("No skill of the build can be used in set II: numbers are for set I.")
        );
    }

    #[test]
    fn required_mods_go_in_a_group_every_listing_must_match() {
        let query = json!({"stats": [
            {"type": "weight", "value": {"min": 30}, "filters": [{"id": "explicit.stat_1", "value": {"weight": 1}}]},
            {"type": "and", "filters": []}
        ]});
        let required = vec![
            super::Required {
                id: "pseudo.pseudo_total_dexterity".into(),
                text: "+# total to Dexterity".into(),
                min: Some(10.0),
            },
            super::Required {
                id: "explicit.stat_2".into(),
                text: "# to Spirit".into(),
                min: None,
            },
        ];
        let q = super::with_required(&query, &required);
        assert_eq!(
            q["stats"][2],
            json!({"type": "and", "filters": [
                {"id": "pseudo.pseudo_total_dexterity", "value": {"min": 10.0}},
                {"id": "explicit.stat_2"}
            ]})
        );
        // Trimming the weights keeps it; the weight group stays first.
        let t = super::trimmed(&q, 1);
        assert_eq!(t["stats"].as_array().unwrap().len(), 2);
        assert_eq!(t["stats"][0]["type"], "weight");
        assert_eq!(t["stats"][1]["filters"][0]["value"]["min"], 10.0);
        assert!(super::search_body(&t).is_some());
        assert_eq!(super::with_required(&query, &[]), query);
        assert_eq!(
            super::parse_required(&super::required_text(&required)),
            required
        );
        assert!(super::parse_required("").is_empty());
        assert!(super::parse_required("not json").is_empty());
        assert_eq!(required[0].kind(), "Pseudo");
        assert!(super::stat_matches(
            "pseudo.x",
            "+# total to Dexterity",
            "pseudo dex"
        ));
        assert!(!super::stat_matches(
            "explicit.x",
            "+# to Dexterity",
            "pseudo dex"
        ));
    }

    #[test]
    fn a_stat_matches_every_word_searched_in_its_name_or_id() {
        let s = super::StatChoice {
            stat: "TotalEHP".into(),
            label: "Effective Hit Pool".into(),
        };
        assert!(s.matches(""));
        assert!(s.matches("hit"));
        assert!(s.matches("POOL effective"));
        assert!(s.matches("ehp"));
        assert!(!s.matches("hit dps"));
    }

    use super::*;
    use crate::trade::{Listing, Price};

    fn item(json: &str) -> FetchedItem {
        serde_json::from_str(json).unwrap()
    }

    fn listing(item_json: &str, seller: &str, price: Option<(f64, &str)>) -> FetchResult {
        FetchResult {
            id: "abc".into(),
            listing: Listing {
                account: crate::trade::Account {
                    name: seller.into(),
                    online: None,
                },
                price: price.map(|(amount, currency)| Price {
                    amount,
                    currency: currency.into(),
                    kind: None,
                }),
                ..Listing::default()
            },
            item: item(item_json),
        }
    }

    #[test]
    fn a_listing_s_search_finds_that_listing() {
        let rare = listing(
            r#"{"rarity": "Rare", "name": "Sol Knot", "typeLine": "Prismatic Ring",
                "baseType": "Prismatic Ring", "ilvl": 79}"#,
            "Seller#1234",
            Some((40.0, "divine")),
        );
        assert_eq!(
            listing_search(&rare),
            json!({
                "query": {
                    "status": {"option": "any"},
                    "type": "Prismatic Ring",
                    "filters": {
                        "trade_filters": {"filters": {
                            "account": {"input": "Seller#1234"},
                            "price": {"option": "divine", "min": 40.0, "max": 40.0}
                        }},
                        "type_filters": {"filters": {"ilvl": {"min": 79, "max": 79}}}
                    }
                },
                "sort": {"price": "asc"}
            })
        );
        // A unique is searched by name too; a magic item by its base, not
        // its affixed type line.
        let unique = listing(
            r#"{"rarity": "Unique", "name": "Andvarius", "typeLine": "Gold Ring",
                "baseType": "Gold Ring"}"#,
            "S",
            None,
        );
        let q = &listing_search(&unique)["query"];
        assert_eq!(q["name"], "Andvarius");
        assert_eq!(q["type"], "Gold Ring");
        assert!(
            q["filters"]["trade_filters"]["filters"]
                .get("price")
                .is_none()
        );
        let magic = listing(
            r#"{"rarity": "Magic", "name": "", "typeLine": "Glowing Ruby Ring of the Lynx",
                "baseType": "Ruby Ring", "ilvl": 50}"#,
            "S",
            None,
        );
        let q = &listing_search(&magic)["query"];
        assert_eq!(q["type"], "Ruby Ring");
        assert!(q.get("name").is_none());
    }

    #[test]
    fn a_listing_becomes_pobs_item_text() {
        let it = item(
            r#"{
            "rarity": "Rare", "name": "Sol Knot", "typeLine": "Prismatic Ring",
            "baseType": "Prismatic Ring", "ilvl": 79,
            "properties": [{"name": "[Quality]", "values": [["+20%", 1]], "displayMode": 0}],
            "requirements": [{"name": "Level", "values": [["56", 0]], "displayMode": 0}],
            "implicitMods": ["+9% to all [ElementalDamage|Elemental] [Resistances]"],
            "explicitMods": ["+101 to maximum Life", {"description": "+35% to [Fire] Resistance", "mods": []}],
            "runeMods": ["10% increased Armour"],
            "corrupted": true,
            "pseudoMods": ["Sum: 41.25"]
        }"#,
        );
        insta::assert_snapshot!(pob_text(&it), @r"
        Rarity: RARE
        Sol Knot
        Prismatic Ring
        Item Level: 79
        Quality: 20
        LevelReq: 56
        Implicits: 2
        {enchant}{rune}10% increased Armour
        +9% to all Elemental Resistances
        +101 to maximum Life
        +35% to Fire Resistance
        Corrupted
        ");
        assert_eq!(listed_weight(&it), Some(41.25));
    }

    #[test]
    fn a_magic_listing_has_no_name_line_and_keeps_its_defences() {
        let it = item(
            r#"{
            "rarity": "Magic", "name": "", "typeLine": "Sturdy Rope Belt of the Bear",
            "properties": [
                {"name": "[Armour]", "values": [["120", 1]], "displayMode": 0},
                {"name": "Charm Slots", "values": [["2", 0]], "displayMode": 0}
            ],
            "sockets": [{"group": 0}, {"group": 1}],
            "mirrored": true
        }"#,
        );
        let text = pob_text(&it);
        assert!(text.starts_with("Rarity: MAGIC\nSturdy Rope Belt of the Bear\n"));
        assert!(text.contains("Charm Slots: 2\nArmour: 120\n"));
        assert!(text.contains("Sockets: S S\n"));
        assert!(text.ends_with("Implicits: 0\nMirrored"));
    }

    #[test]
    fn the_rotation_stat_is_kept_like_any_weight_and_asks_for_the_rotation() {
        let weights = parse_weights("RotationDPS:1, TotalEHP:0.3");
        assert_eq!(weights[0].stat, ROTATION_STAT);
        assert_eq!(weights_text(&weights), "RotationDPS:1, TotalEHP:0.3");
        let mut options = SearchOptions {
            status: "securable".into(),
            weights,
            corrupted: true,
            mirrored: false,
            augments: Augments::CopyCurrent,
            max_price: None,
            max_price_type: None,
            max_level: None,
            weapon_set: Some(2),
            rotation: None,
            jewel: None,
            kind: None,
        };
        assert!(options.wants_rotation());
        // The weapon set goes with it.
        assert_eq!(options.query_request("Weapon 1 Swap")["weapon_set"], 2);
        // It goes to the helper as it is: driver.lua knows the id.
        assert_eq!(
            options.query_request("Helmet")["weights"][0]["stat"],
            ROTATION_STAT
        );
        options.weights = default_weights();
        assert!(!options.wants_rotation());
        let choice = rotation_choice();
        assert_eq!(choice.label, "Skill rotation DPS");
        // The "Add a stat" search finds it by its words.
        assert!(choice.matches("rotation"));
    }

    #[test]
    fn a_jewel_sockets_kind_goes_to_pob_by_pobs_name() {
        let slot: TraderSlot = serde_json::from_value(json!({
            "slot": "Jewel 60735",
            "label": "Jewel 1",
            "jewel": {"kinds": ["Base", "Radius", "Pale Sovereign's Demand"], "worn": "Radius"},
        }))
        .unwrap();
        assert_eq!(slot.name(), "Jewel 1");
        let jewel = slot.jewel.unwrap();
        assert_eq!(jewel.worn, JewelKind::TimeLost);
        assert_eq!(jewel.kinds[2], JewelKind::PaleSovereignsDemand);
        // A gear slot is called what PoB calls it.
        let helmet: TraderSlot = serde_json::from_value(json!({"slot": "Helmet"})).unwrap();
        assert_eq!((helmet.name(), &helmet.jewel), ("Helmet", &None));
        for k in JewelKind::ALL {
            assert_eq!(JewelKind::named(&k.label().to_lowercase()), Some(k));
        }
        assert_eq!(JewelKind::named("ruby"), None);
    }

    #[test]
    fn weights_round_trip_and_fall_back_to_pobs_default() {
        let w = parse_weights("FullDPS:1, TotalEHP:0.5, Life:0.25");
        assert_eq!(w.len(), 3);
        assert_eq!(weights_text(&w), "FullDPS:1, TotalEHP:0.5, Life:0.25");
        assert_eq!(parse_weights(""), default_weights());
        assert_eq!(
            parse_weights("Life:0, x y:1, :3, Mana:abc"),
            default_weights()
        );
        // A weight over 1 is held to PoB's slider's most.
        assert_eq!(parse_weights("Life:7")[0].weight, 1.0);
    }

    #[test]
    fn the_weighted_search_moves_its_least_weight_as_pob_does() {
        // Enough, under the cap: fetch.
        assert_eq!(after_search(500, 20, 30.0, 1), Next::Fetch);
        // Too few: half the least weight.
        assert_eq!(after_search(3, 20, 30.0, 1), Next::Lower(15.0));
        assert_eq!(after_search(0, 20, 30.0, 2), Next::Lower(15.0));
        // Nothing to lower: fetch what there is.
        assert_eq!(after_search(3, 20, 0.0, 1), Next::Fetch);
        // Capped: raise.
        assert_eq!(after_search(10_000, 20, 30.0, 1), Next::Raise);
        assert_eq!(raised_min(30.0, 90.0), 60.0);
        // Never more than three searches.
        assert_eq!(after_search(0, 20, 30.0, MAX_SEARCHES), Next::Fetch);
        assert_eq!(after_search(10_000, 20, 30.0, MAX_SEARCHES), Next::Fetch);
    }

    #[test]
    fn only_a_weighted_query_is_sent_and_its_minimum_can_move() {
        let q = json!({
            "status": {"option": "securable"},
            "stats": [
                {"type": "weight", "value": {"min": 40.5}, "filters": [{"id": "explicit.stat_1", "value": {"weight": 2.5}}]},
                {"type": "and", "filters": []}
            ],
            "filters": {}
        });
        let body = search_body(&q).unwrap();
        assert_eq!(body["sort"]["statgroup.0"], "desc");
        assert_eq!(min_weight(&q), 40.5);
        assert_eq!(min_weight(&with_min_weight(&q, 20.254)), 20.25);
        assert!(search_body(&json!({"stats": [{"type": "and", "filters": []}]})).is_none());
        assert!(search_body(&json!({"stats": [{"type": "weight", "filters": []}]})).is_none());
    }

    #[test]
    fn a_search_keeps_its_heaviest_mods_and_drops_empty_groups() {
        let q = json!({
            "stats": [
                {"type": "weight", "value": {"min": 10}, "filters": [
                    {"id": "a", "value": {"weight": 7}}, {"id": "b", "value": {"weight": 5}},
                    {"id": "c", "value": {"weight": 1}}
                ]},
                {"type": "and", "filters": []},
                {"type": "not", "filters": [{"id": "x"}]}
            ]
        });
        let t = trimmed(&q, 2);
        assert_eq!(mod_count(&t), 2);
        assert_eq!(t["stats"][0]["filters"][1]["id"], "b");
        // The empty `and` goes; the `not` with a filter stays.
        assert_eq!(t["stats"].as_array().unwrap().len(), 2);
        assert_eq!(t["stats"][1]["type"], "not");
        assert_eq!(fewer_mods(12), Some(8));
        assert_eq!(fewer_mods(4), None);
    }

    fn found(amount: f64, currency: &str, weight: Option<f64>) -> Found {
        let mut result = FetchResult {
            id: format!("{amount}{currency}"),
            listing: Listing::default(),
            item: FetchedItem::default(),
        };
        result.listing.price = Some(Price {
            amount,
            currency: currency.into(),
            kind: None,
        });
        Found {
            result,
            text: String::new(),
            score: Some(Score {
                weight,
                ..Score::default()
            }),
        }
    }

    #[test]
    fn listings_sort_by_gain_and_unscored_ones_go_last() {
        let list = vec![
            found(1.0, "divine", Some(1.10)),
            found(1.0, "divine", None),
            found(1.0, "divine", Some(1.40)),
        ];
        assert_eq!(sorted(&list, SortBy::StatValue, None), vec![2, 0, 1]);
        assert_eq!(sorted(&list, SortBy::Weight, None), vec![0, 1, 2]);
        // No rates: the price sorts fall back to gain.
        assert_eq!(sorted(&list, SortBy::Price, None), vec![2, 0, 1]);
    }

    /// One listing in a currency the rates don't know (a mirror) goes last
    /// in the price sorts; the others still sort by price. Before, that one
    /// listing turned "Cheapest" into "Most gain" for all of them.
    /// Seventh audit, finding 3.
    #[test]
    fn a_listing_in_an_unknown_currency_doesnt_stop_the_price_sort() {
        let rates = crate::price::tests::rates();
        let list = vec![
            found(300.0, "exalted", Some(3.0)),
            found(1.0, "mirror", Some(9.0)),
            found(100.0, "exalted", Some(1.0)),
        ];
        assert_eq!(sorted(&list, SortBy::Price, Some(&rates)), vec![2, 0, 1]);
        // Gain for the price: the unknown one last as well.
        assert_eq!(
            sorted(&list, SortBy::ValuePerPrice, Some(&rates))[2],
            1,
            "{:?}",
            sorted(&list, SortBy::ValuePerPrice, Some(&rates))
        );
    }
    #[test]
    fn a_max_price_goes_in_the_trade_filters_and_keeps_the_rest() {
        let query = json!({
            "status": { "option": "securable" },
            "stats": [{ "type": "weight", "filters": [{ "id": "explicit.a" }] }],
            "filters": { "type_filters": { "filters": { "category": { "option": "weapon.dagger" } } } },
        });
        let q = with_max_price(&query, 50.0);
        assert_eq!(
            q["filters"]["trade_filters"]["filters"]["price"],
            json!({ "max": 50.0 })
        );
        assert_eq!(
            q["filters"]["type_filters"],
            query["filters"]["type_filters"]
        );
        assert_eq!(q["stats"], query["stats"]);
        // Again: replaced, not added to.
        let again = with_max_price(&q, 20.0);
        assert_eq!(
            again["filters"]["trade_filters"]["filters"]["price"]["max"],
            20.0
        );
        // A query with no filters at all gets them made.
        let bare = with_max_price(&json!({ "stats": [] }), 5.0);
        assert_eq!(
            bare["filters"]["trade_filters"]["filters"]["price"]["max"],
            5.0
        );
    }

    /// Ches (2026-12-22): "Most to pay" in chaos or divines. The site
    /// reads a bare price as exalted, so 2 divines at 400 exalted each go
    /// as 800; a "divine only" limit, or one in exalted, is left alone.
    #[test]
    fn a_most_to_pay_in_divines_goes_as_exalted() {
        let rates: crate::ninja::ExchangeOverview = serde_json::from_str(
            r#"{"core": {"primary": "divine", "secondary": "exalted", "items": [],
                         "rates": {"exalted": 400, "chaos": 20}},
                "lines": [], "items": []}"#,
        )
        .unwrap();
        let rates = Rates::from_overview(&rates).unwrap();
        let q = |price: Value| json!({"stats": [], "filters": {"trade_filters": {"filters": {"price": price}}}});
        let max = |v: &Value| v["filters"]["trade_filters"]["filters"]["price"]["max"].as_f64();
        let out = price_worth_in_exalted(&q(json!({"max": 2.0})), "divine", &rates).unwrap();
        assert!((max(&out).unwrap() - 800.0).abs() < 1e-9);
        let out = price_worth_in_exalted(&q(json!({"max": 10.0})), "chaos", &rates).unwrap();
        assert!((max(&out).unwrap() - 200.0).abs() < 1e-9);
        // The site's own currency filter, or exalted: as they were.
        let only = q(json!({"option": "divine", "max": 2.0}));
        assert_eq!(
            price_worth_in_exalted(&only, "divine", &rates).unwrap(),
            only
        );
        let ex = q(json!({"max": 50.0}));
        assert_eq!(price_worth_in_exalted(&ex, "exalted", &rates).unwrap(), ex);
        // No price filter: nothing to convert.
        let none = json!({"stats": []});
        assert_eq!(
            price_worth_in_exalted(&none, "divine", &rates).unwrap(),
            none
        );
        // A currency the rates don't know: no search rather than a wrong one.
        assert_eq!(
            price_worth_in_exalted(&q(json!({"max": 1.0})), "mirror", &rates),
            None
        );
    }
}
