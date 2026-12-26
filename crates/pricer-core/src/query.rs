//! Building a trade search for an item.
//!
//! [`build`] makes a [`QueryPlan`]: every stat filter with its default bounds
//! and whether it is on, plus the item filters. The overlay edits the plan
//! (toggling stats, changing bounds); [`QueryPlan::to_request`] turns it into
//! the JSON the trade site takes. Pure: no I/O.

use serde::Serialize;

use crate::category;
use crate::config::{Config, ListingStatus};
use crate::filler;
use crate::item::{Affix, ModKind, ParsedItem, Rarity};
use crate::matching::{self, MatchedStat, Part};
use crate::pseudo;
use crate::quick;
use crate::socketables;
use crate::trade::*;

/// What a search is built from besides the item.
#[derive(Debug, Clone, Copy)]
pub struct QueryOptions<'a> {
    /// How far a stat filter's bound sits from the rolled value, in percent.
    pub stat_range_pct: u32,
    pub listing_status: ListingStatus,
    /// Add the base type to searches for rare and magic items.
    pub match_base_type: bool,
    /// One listing a seller (`trade_filters.collapse`).
    pub collapse_listings: bool,
    /// The live trade stat list, to choose a stat's local or global id.
    /// Without it, a stat with several ids matches any of them.
    pub trade_stats: Option<&'a TradeStatList>,
    /// Start a magic or rare item on its top mods ([`crate::quick`]).
    pub quick_mods: bool,
}

impl<'a> QueryOptions<'a> {
    pub fn from_config(config: &Config, trade_stats: Option<&'a TradeStatList>) -> Self {
        Self {
            stat_range_pct: config.stat_range_pct,
            listing_status: config.listing_status,
            match_base_type: config.match_base_type,
            collapse_listings: config.collapse_listings,
            trade_stats,
            quick_mods: config.quick_mods,
        }
    }
}

/// A trade search the user can still adjust.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QueryPlan {
    pub status: ListingStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The base type (`query.type`), when the search names one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// The item's own base, when the search may name it or not (gear): the
    /// overlay toggles `base_type` between this and nothing (the category).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_base: Option<String>,
    /// `nonunique`, `unique`, or `normal` (an identified normal item: only
    /// other normal ones are its price, not magic or rare ones on its base).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rarity: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corrupted: Option<FlagFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identified: Option<bool>,
    /// A weapon's physical and elemental DPS, each kind it has, the larger
    /// first. Only the larger starts on (the full search, as before); the
    /// top-mods search (`crate::quick`) also turns the other on when it is
    /// a real share of the damage, as mrw-overlay-poe2 does, since with the
    /// damage lines left out it is the only thing saying a hybrid weapon's
    /// second kind of damage is there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dps: Vec<DpsFilter>,
    /// An armour piece's armour, evasion and energy shield, at 20% quality.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub defences: Vec<DefenceFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_tier: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_level: Option<MinFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gem_level: Option<MinFilter>,
    /// The area a trial's Djinn Barya or Inscribed Ultimatum opens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area_level: Option<MinFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quality: Option<MinFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rune_sockets: Option<MinFilter>,
    /// How recently the listings were made.
    #[serde(skip_serializing_if = "Listed::is_any")]
    pub listed: Listed,
    /// Which currency the price must be in.
    #[serde(skip_serializing_if = "PriceIn::is_any")]
    pub price_in: PriceIn,
    /// One listing a seller.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub collapse: bool,
    /// Made a base search by "Price as a base" (`base::as_base`): its answer
    /// is the base's worth, not the item's. Not part of the request.
    #[serde(skip)]
    pub as_base: bool,
    pub stats: Vec<StatFilter>,
    /// Which selection of mods is on ([`crate::quick`]): `None` for an
    /// item that has only the one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<quick::Selection>,
    /// Both selections' filters, to swap between (`QueryPlan::select`).
    /// Not part of the request, nor of the panel's state dump.
    #[serde(skip)]
    pub selections: Option<quick::Selections>,
    /// Each pseudo total's place in `stats` with its parts' places
    /// (`crate::quick` ranks a total by its parts). Not part of the request.
    #[serde(skip)]
    pub totals: Vec<(usize, Vec<usize>)>,
    /// Mod lines no stat matched, shown greyed out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unmatched: Vec<String>,
}

/// A filter on one of the item's numbers: at least `min`, when on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct MinFilter {
    /// The item's own value.
    pub value: u32,
    pub min: u32,
    pub enabled: bool,
}

impl MinFilter {
    fn new(value: u32, enabled: bool) -> Self {
        Self {
            value,
            min: value,
            enabled,
        }
    }

    fn range(self) -> Option<Range> {
        self.enabled.then(|| Range::at_least(f64::from(self.min)))
    }
}

/// A yes/no filter (corrupted): the item's own state, when on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FlagFilter {
    pub value: bool,
    pub enabled: bool,
}

/// How recently listings were made (`trade_filters.indexed`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Listed {
    #[default]
    Any,
    Day,
    ThreeDays,
    Week,
    TwoWeeks,
    Month,
    TwoMonths,
}

impl Listed {
    pub const ALL: [Self; 7] = [
        Self::Any,
        Self::Day,
        Self::ThreeDays,
        Self::Week,
        Self::TwoWeeks,
        Self::Month,
        Self::TwoMonths,
    ];

    fn is_any(&self) -> bool {
        *self == Self::Any
    }

    /// The trade site's option.
    pub fn option(self) -> Option<&'static str> {
        Some(match self {
            Self::Any => return None,
            Self::Day => "1day",
            Self::ThreeDays => "3days",
            Self::Week => "1week",
            Self::TwoWeeks => "2weeks",
            Self::Month => "1month",
            Self::TwoMonths => "2months",
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Any => "any time",
            Self::Day => "1 day",
            Self::ThreeDays => "3 days",
            Self::Week => "1 week",
            Self::TwoWeeks => "2 weeks",
            Self::Month => "1 month",
            Self::TwoMonths => "2 months",
        }
    }
}

/// Which currency listings must be priced in (`trade_filters.price.option`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PriceIn {
    #[default]
    Any,
    Exalted,
    Chaos,
    Divine,
    ExaltedDivine,
}

impl PriceIn {
    pub const ALL: [Self; 5] = [
        Self::Any,
        Self::Exalted,
        Self::Chaos,
        Self::Divine,
        Self::ExaltedDivine,
    ];

    fn is_any(&self) -> bool {
        *self == Self::Any
    }

    /// The trade site's option.
    pub fn option(self) -> Option<&'static str> {
        Some(match self {
            Self::Any => return None,
            Self::Exalted => "exalted",
            Self::Chaos => "chaos",
            Self::Divine => "divine",
            Self::ExaltedDivine => "exalted_divine",
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Any => "any currency",
            Self::Exalted => "exalted",
            Self::Chaos => "chaos",
            Self::Divine => "divine",
            Self::ExaltedDivine => "exalted or divine",
        }
    }
}

/// A weapon's damage-per-second filter.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct DpsFilter {
    pub kind: DpsKind,
    /// The item's own value.
    pub value: f64,
    pub min: f64,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DpsKind {
    Pdps,
    Edps,
}

/// An armour piece's defence, as the trade site compares it: at 20%
/// quality (EE2's `propAt20Quality`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct DefenceFilter {
    pub kind: Defence,
    /// The item's value at 20% quality (or its own quality, past 20 or when
    /// it can't be changed).
    pub value: f64,
    pub min: f64,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Defence {
    Armour,
    Evasion,
    EnergyShield,
}

impl Defence {
    pub fn name(self) -> &'static str {
        match self {
            Self::Armour => "Armour",
            Self::Evasion => "Evasion",
            Self::EnergyShield => "Energy Shield",
        }
    }
}

/// One stat the search can filter on.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StatFilter {
    /// The line(s) as the item shows them.
    pub text: String,
    pub kind: ModKind,
    pub mod_index: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub affix: Option<Affix>,
    /// The ids to search; several mean "any of them".
    pub trade_ids: Vec<String>,
    /// The item's value, in the stat's own terms.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// For a stat chosen by name (`Allocates #`), the option's id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub option: Option<i64>,
    /// The trade site counts this stat the other way round.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub inverted: bool,
    pub enabled: bool,
    /// Why this mod rarely adds to the price, and how it could be removed
    /// (`filler::of`); such a filter starts off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filler: Option<filler::Filler>,
    /// For a stat summed from several mods, each mod's share.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merged: Option<Merged>,
    /// What buyers pay for this mod, 0 to 10, at its tier
    /// ([`crate::quick`]): how the top-mods search picks. Gear only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worth: Option<f64>,
}

/// A filter summed from several mods (`sum_repeats`): each mod's share,
/// and how its bounds were made, so that one mod can be taken out of it
/// (`QueryPlan::drop_lowest_tier`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Merged {
    pub parts: Vec<Part>,
    #[serde(skip)]
    better: i8,
    #[serde(skip)]
    pct: u32,
    #[serde(skip)]
    dp: bool,
}

impl StatFilter {
    /// Whether the trade site can search for this stat at all.
    pub fn searchable(&self) -> bool {
        !self.trade_ids.is_empty()
    }
}

/// Builds the default search for an item.
pub fn build(item: &ParsedItem, options: &QueryOptions) -> QueryPlan {
    let mut matched = matching::match_item(item);
    matched.stats = sum_repeats(matched.stats);
    let category = category::trade_category(item);
    let local = category::local_stats(category);
    let unique = item.rarity == Rarity::Unique;
    let gem = item.rarity == Rarity::Gem || category.is_some_and(|c| c.starts_with("gem."));
    let gear = matches!(item.rarity, Rarity::Normal | Rarity::Magic | Rarity::Rare);

    let mut plan = QueryPlan {
        as_base: false,
        status: options.listing_status,
        name: None,
        base_type: None,
        item_base: None,
        category: category.map(str::to_owned),
        rarity: None,
        corrupted: None,
        identified: None,
        dps: Vec::new(),
        defences: Vec::new(),
        map_tier: None,
        item_level: None,
        gem_level: None,
        area_level: None,
        quality: None,
        rune_sockets: None,
        listed: Listed::Any,
        price_in: PriceIn::Any,
        collapse: options.collapse_listings,
        stats: matched
            .stats
            .iter()
            .map(|s| stat_filter(s, item, options, local))
            .collect(),
        selection: None,
        selections: None,
        totals: Vec::new(),
        unmatched: matched.unmatched.into_iter().map(|u| u.text).collect(),
    };

    let corrupted = Some(FlagFilter {
        value: item.flags.corrupted,
        enabled: true,
    });
    let quality = item.quality.as_ref().map(|q| q.value).filter(|q| *q > 0);
    let waystone = category.is_some_and(|c| c == "map.waystone");
    // EE2: gear's quality counts once past the usual 20%, except on rares,
    // whose mods matter more.
    let gear_quality = |q: u32| MinFilter::new(q, q > 20 && item.rarity != Rarity::Rare);
    let rune_sockets = item
        .properties
        .rune_sockets
        .map(|n| MinFilter::new(n, false));
    if unique {
        plan.rarity = Some("unique");
        plan.base_type = item.base_type.clone();
        if item.flags.unidentified {
            // What it sells for as it is: other unidentified ones (the
            // uniques it could be are priced apart, `could_be`).
            plan.identified = Some(false);
        } else {
            plan.name = Some(item.name.clone());
        }
        plan.corrupted = corrupted;
        plan.quality = quality.map(gear_quality);
        plan.rune_sockets = rune_sockets;
    } else if gem {
        plan.base_type = Some(item.name.clone());
        plan.gem_level = item.properties.gem_level.map(|l| MinFilter::new(l, true));
        // EE2: a gem's quality counts from 16%.
        plan.quality = quality.map(|q| MinFilter::new(q, q >= 16));
        plan.corrupted = corrupted;
    } else if gear && category.is_some() {
        // A normal item is priced against normal ones: a magic or rare item
        // on its base has mods it lacks. (An unidentified one may be any.)
        let normal = item.rarity == Rarity::Normal && !item.flags.unidentified;
        plan.rarity = Some(if normal { "normal" } else { "nonunique" });
        plan.corrupted = corrupted;
        // Without mods to go on, the base is what's being priced.
        let no_mods = item.rarity == Rarity::Normal || item.flags.unidentified;
        if !waystone {
            plan.item_base = item.base_type.clone();
            if options.match_base_type || no_mods {
                plan.base_type = item.base_type.clone();
            }
        }
        // The item level matters for a base to craft on; flasks, charms and
        // waystones don't have one worth searching.
        let levelled = !category.is_some_and(|c| c.starts_with("flask") || c.starts_with("map."));
        if levelled {
            plan.item_level = item.item_level.map(|l| MinFilter::new(l, no_mods));
        }
        plan.quality = quality.map(gear_quality);
        plan.rune_sockets = rune_sockets;
        if item.flags.unidentified {
            plan.identified = Some(false);
        }
        if category.is_some_and(|c| c == "map.waystone") {
            plan.map_tier = item.properties.waystone_tier;
        }
        plan.dps = dps_filters(item);
        if category.is_some_and(|c| c.starts_with("armour.")) {
            plan.defences = defence_filters(item, options);
        }
        let totals = add_totals(&mut plan, &matched.stats, options);
        add_empty_affixes(&mut plan, item, category, options);
        socketed_off(&mut plan, item);
        if no_mods {
            // A normal or unidentified item is priced as its base: its
            // implicit (and a total made of it), its DPS and its defences
            // are the base's own, and on they would also match items with
            // mods, and hide the good-base verdict. They stay listed, to be
            // turned on by hand.
            for s in &mut plan.stats {
                s.enabled = false;
            }
            for d in &mut plan.dps {
                d.enabled = false;
            }
            for d in &mut plan.defences {
                d.enabled = false;
            }
        }
        // Last, once every filter has its default: each mod's worth, and
        // the top mods (`crate::quick`) with the full search kept beside.
        quick::apply(&mut plan, item, &totals, options.quick_mods);
    } else {
        // Currency and the like: the base type is the item. One that opens
        // an area (a trial's Djinn Barya or Inscribed Ultimatum) is worth
        // what that area is: without its level, an endgame one was priced
        // among the campaign's.
        plan.base_type = item.base_type.clone();
        plan.area_level = item.properties.area_level.map(|l| MinFilter::new(l, true));
    }
    plan
}

/// A rune line that socketables the item holds add up to starts off: the
/// same ones can be bought and socketed into any listing (over what's
/// there), so asking for them only narrows the listings. The panel names
/// them and their prices apart. A rune line no socketable explains stays on.
fn socketed_off(plan: &mut QueryPlan, item: &ParsedItem) {
    let Some(socketed) = socketables::identify(item) else {
        return;
    };
    for s in plan
        .stats
        .iter_mut()
        .filter(|s| s.kind == ModKind::Rune && socketed.explained.contains(&s.text))
    {
        s.enabled = false;
    }
    // A weapon's physical DPS holds those runes' "increased Physical
    // Damage", which a listing without them lacks: its minimum is taken
    // from the DPS without it (the local increases add up, so the rune's
    // share comes off their sum).
    let local_phys = |s: &&StatFilter| {
        s.kind != ModKind::Pseudo && s.trade_ids.iter().any(|id| id.ends_with(LOCAL_PHYSICAL))
    };
    let increased: f64 = plan
        .stats
        .iter()
        .filter(local_phys)
        .filter_map(|s| s.value)
        .sum();
    let from_runes: f64 = plan
        .stats
        .iter()
        .filter(local_phys)
        .filter(|s| s.kind == ModKind::Rune && socketed.explained.contains(&s.text))
        .filter_map(|s| s.value)
        .sum();
    if let Some(d) = plan.dps.iter_mut().find(|d| d.kind == DpsKind::Pdps)
        && from_runes > 0.0
        && increased > -100.0
    {
        let without = d.value * (100.0 + increased - from_runes) / (100.0 + increased);
        d.min = (without * DPS_SHARE + EPSILON).floor();
    }
}

/// The local "#% increased Physical Damage" stat's trade id, after its kind.
const LOCAL_PHYSICAL: &str = ".stat_1509134228";

/// One stat on two mods of a kind (a hybrid "Physical Damage and Accuracy"
/// prefix beside a plain "Physical Damage" one) is one filter, its values
/// summed: the trade site sums them too, so two filters would each ask for
/// only a part. The merged stat keeps the first mod's place and the worse
/// tier (the one the retry drops first); its text is both lines, and its
/// `parts` each mod's share.
fn sum_repeats(stats: Vec<MatchedStat>) -> Vec<MatchedStat> {
    let mut out: Vec<MatchedStat> = Vec::with_capacity(stats.len());
    for s in stats {
        let same = out.iter_mut().find(|o| {
            !s.trade_ids.is_empty()
                && !s.option
                && !o.option
                && o.kind == s.kind
                && o.trade_ids == s.trade_ids
                && o.value.is_some()
                && s.value.is_some()
        });
        match same {
            Some(o) => {
                if o.parts.is_empty() {
                    o.parts.push(part_of(o));
                }
                o.parts.push(part_of(&s));
                o.text = format!("{}\n{}", o.text, s.text);
                o.value = o.value.zip(s.value).map(|(a, b)| a + b);
                o.range = o.range.zip(s.range).map(|(a, b)| (a.0 + b.0, a.1 + b.1));
                o.tier = worst_tier(o.parts.iter().map(|p| p.tier));
            }
            None => out.push(s),
        }
    }
    out
}

/// A one-mod stat's share, as a part of a summed one.
fn part_of(s: &MatchedStat) -> Part {
    Part {
        text: s.text.clone(),
        mod_index: s.mod_index,
        tier: s.tier,
        value: s.value.unwrap_or_default(),
    }
}

/// The worst (highest-numbered) of some tiers; none when none has one.
fn worst_tier(tiers: impl Iterator<Item = Option<u32>>) -> Option<u32> {
    tiers.flatten().max()
}

/// Puts the item's pseudo totals first, on as EE2 starts them, and turns
/// off the stats a total that starts on sums (EE2 drops those; here they
/// stay, to be chosen by hand). A total that starts off leaves its stats as
/// they were, so mana or strength is still searched by its own mod.
/// Returns each total's place in `plan.stats` with its parts' places, for
/// the top-mods ranking (a total is worth what its parts are).
fn add_totals(
    plan: &mut QueryPlan,
    stats: &[MatchedStat],
    options: &QueryOptions,
) -> Vec<(usize, Vec<usize>)> {
    let mut totals: Vec<pseudo::Total> = pseudo::totals(stats)
        .into_iter()
        .filter(|t| options.trade_stats.is_none_or(|list| list.has(t.rule.id)))
        .collect();
    pseudo::prune_attributes(&mut totals);
    for t in totals.iter().filter(|t| t.starts_on(stats)) {
        for &i in &t.parts {
            plan.stats[i].enabled = false;
        }
    }
    let filters = totals.iter().enumerate().map(|(n, t)| {
        let (min, max) = bounds(t.value, 1, options.stat_range_pct, false);
        StatFilter {
            text: t.text(),
            kind: ModKind::Pseudo,
            // Apart from the item's own mods.
            mod_index: usize::MAX - n,
            tier: None,
            affix: None,
            trade_ids: vec![t.rule.id.to_owned()],
            value: Some(t.value),
            min,
            max,
            option: None,
            inverted: false,
            enabled: t.starts_on(stats),
            filler: None,
            merged: None,
            worth: None,
        }
    });
    plan.stats.splice(0..0, filters);
    // The totals went in front, so every part moved down by their number.
    let n = totals.len();
    totals
        .iter()
        .enumerate()
        .map(|(at, t)| (at, t.parts.iter().map(|&i| i + n).collect()))
        .collect()
}

/// The trade site's counts of open affixes (EE2's "has empty prefix/suffix").
const EMPTY_PREFIXES: &str = "pseudo.pseudo_number_of_empty_prefix_mods";
const EMPTY_SUFFIXES: &str = "pseudo.pseudo_number_of_empty_suffix_mods";

/// The most prefixes (and suffixes) an item of this rarity and category
/// can have: magic one, rare three, a rare jewel two.
fn affix_limit(rarity: &Rarity, category: Option<&str>) -> Option<usize> {
    match rarity {
        Rarity::Magic => Some(1),
        Rarity::Rare if category == Some("jewel") => Some(2),
        Rarity::Rare => Some(3),
        _ => None,
    }
}

/// For a magic or rare item that can still be crafted on, a filter for each
/// kind of affix it has room for: "at least one empty prefix" and the like,
/// off at first (EE2's buttons). Waystones and tablets, and copies that
/// don't say which mods are prefixes, get none.
fn add_empty_affixes(
    plan: &mut QueryPlan,
    item: &ParsedItem,
    category: Option<&str>,
    options: &QueryOptions,
) {
    let f = &item.flags;
    let fixed = f.corrupted || f.mirrored || f.unidentified || f.unmodifiable || f.sanctified;
    if fixed || category.is_none_or(|c| c.starts_with("map.")) {
        return;
    }
    let Some(limit) = affix_limit(&item.rarity, category) else {
        return;
    };
    let count = |affix: Affix| item.mods.iter().filter(|m| m.affix == Some(affix)).count();
    let (prefixes, suffixes) = (count(Affix::Prefix), count(Affix::Suffix));
    if prefixes + suffixes == 0 {
        return;
    }
    for (n, (open, id, kind)) in [
        (limit.saturating_sub(prefixes), EMPTY_PREFIXES, "Prefix"),
        (limit.saturating_sub(suffixes), EMPTY_SUFFIXES, "Suffix"),
    ]
    .into_iter()
    .enumerate()
    {
        if open == 0 || options.trade_stats.is_some_and(|list| !list.has(id)) {
            continue;
        }
        plan.stats.push(StatFilter {
            text: format!(
                "{open} Empty {kind} Modifier{}",
                if open == 1 { "" } else { "s" }
            ),
            kind: ModKind::Pseudo,
            // Apart from the item's own mods and its totals.
            mod_index: usize::MAX - 100 - n,
            tier: None,
            affix: None,
            trade_ids: vec![id.to_owned()],
            value: Some(open as f64),
            // At least one open, as EE2's button asks.
            min: Some(1.0),
            max: None,
            option: None,
            inverted: false,
            enabled: false,
            worth: None,
            filler: None,
            merged: None,
        });
    }
}

/// The mod kinds a rare's default search includes (spec: explicit, implicit,
/// fractured, desecrated and rune). Crafted and enchant mods are listed but
/// off, and so are rune lines known socketables add (`socketed_off`).
fn on_by_default(kind: ModKind) -> bool {
    matches!(
        kind,
        ModKind::Explicit
            | ModKind::Implicit
            | ModKind::Fractured
            | ModKind::Desecrated
            | ModKind::Rune
    )
}

fn stat_filter(
    s: &MatchedStat,
    item: &ParsedItem,
    options: &QueryOptions,
    local: category::LocalStats,
) -> StatFilter {
    let trade_ids = pick_ids(&s.trade_ids, options.trade_stats, local);
    let gear = matches!(item.rarity, Rarity::Normal | Rarity::Magic | Rarity::Rare);
    let (option, (min, max)) = if s.option {
        (s.choice, (None, None))
    } else {
        (
            None,
            s.value.map_or((None, None), |v| {
                bounds(v, s.better, options.stat_range_pct, s.dp)
            }),
        )
    };
    let filler = filler::of(&s.reference, s.value, &s.text, item, s.mod_index);
    // A downside ("-10% to Chaos Resistance", where more is better) isn't
    // what the item is wanted for, and on it would leave out every listing
    // without the stat at all.
    let downside = s.value.is_some_and(|v| v * f64::from(s.better) < 0.0);
    StatFilter {
        text: s.text.clone(),
        kind: s.kind,
        mod_index: s.mod_index,
        tier: s.tier,
        affix: s.affix,
        enabled: gear
            && on_by_default(s.kind)
            && !trade_ids.is_empty()
            && filler.is_none()
            && !downside,
        filler,
        trade_ids,
        value: s.value,
        min,
        max,
        option,
        inverted: s.inverted,
        merged: (s.parts.len() > 1).then(|| Merged {
            parts: s.parts.clone(),
            better: s.better,
            pct: options.stat_range_pct,
            dp: s.dp,
        }),
        worth: None,
    }
}

/// Narrows a stat's candidate ids with the live list: ids the site doesn't
/// have go, and of a local/global pair the one that fits the item stays.
fn pick_ids(
    candidates: &[String],
    list: Option<&TradeStatList>,
    local: category::LocalStats,
) -> Vec<String> {
    use category::LocalStats;
    let Some(list) = list else {
        return candidates.to_vec();
    };
    let existing: Vec<&String> = candidates.iter().filter(|id| list.has(id)).collect();
    // Only a local/global pair is narrowed: ids of one locality (EE2's
    // `# to all Attributes` has two globals) can't be told apart, so all
    // are searched.
    let mixed =
        existing.iter().any(|id| list.is_local(id)) && existing.iter().any(|id| !list.is_local(id));
    if mixed {
        // The pair's local id is the item's own when the item has that kind
        // of local stat: any on a weapon, defences and block on armour.
        let wanted = existing.iter().any(|id| match local {
            LocalStats::None => false,
            LocalStats::Weapon => list.is_local(id),
            LocalStats::Armour => list.is_armour_local(id),
        });
        return existing
            .into_iter()
            .filter(|id| list.is_local(id) == wanted)
            .cloned()
            .collect();
    }
    existing.into_iter().cloned().collect()
}

/// A stat filter's default bounds: `pct` percent of the value below it when
/// higher is better, above it when lower is better, both when neither.
/// Bounds round toward the value, so the tolerance never exceeds `pct` (a
/// value of 1 stays 1, where rounding away would ask for 0, i.e. anything).
pub fn bounds(value: f64, better: i8, pct: u32, dp: bool) -> (Option<f64>, Option<f64>) {
    let delta = value.abs() * f64::from(pct) / 100.0;
    // Never past the value itself (an averaged 69.5 must not round to 70).
    let low = round_up(value - delta, dp).min(value);
    let high = round_down(value + delta, dp).max(value);
    match better {
        1 => (Some(low), None),
        -1 => (None, Some(high)),
        _ => (Some(low), Some(high)),
    }
}

/// Float noise (`57 * 0.9 = 51.300000000000004`) must not move a bound.
const EPSILON: f64 = 1e-9;

fn round_down(v: f64, dp: bool) -> f64 {
    let scale = if dp { 100.0 } else { 1.0 };
    ((v * scale) + EPSILON).floor() / scale
}

fn round_up(v: f64, dp: bool) -> f64 {
    let scale = if dp { 100.0 } else { 1.0 };
    ((v * scale) - EPSILON).ceil() / scale
}

/// The share of its own DPS a weapon's DPS filter asks for.
const DPS_SHARE: f64 = 0.9;

/// A weapon's physical and elemental DPS, from its property lines, as the
/// trade site counts them (`extended.pdps`, `extended.edps`): physical at
/// 20% quality, each end of the damage scaled as [`at_quality_20`] scales a
/// defence and rounded (a Glass Shank's 9-18 at 0% is 11-22 on the site:
/// 30.53 at 1.85 APS, recorded in `fixtures/http/trade/fetch_recorded.json`;
/// 6-10 is 7-12, 17.58), elemental as it is.
pub fn weapon_dps(item: &ParsedItem) -> Option<(f64, f64)> {
    let p = &item.properties;
    let aps = p.attacks_per_second.filter(|a| *a > 0.0)?;
    let f = &item.flags;
    let modifiable = !(f.corrupted || f.mirrored || f.unmodifiable || f.sanctified);
    let quality = item.quality.as_ref().map_or(0, |q| q.value);
    let mean = |min: u32, max: u32| f64::from(min + max) / 2.0;
    let pdps = p.physical_damage.map_or(0.0, |d| {
        let q20 = |v: u32| at_quality_20(f64::from(v), quality, modifiable);
        (q20(d.min) + q20(d.max)) / 2.0
    }) * aps;
    let edps = p
        .elemental_damage
        .iter()
        .map(|d| mean(d.min, d.max))
        .sum::<f64>()
        * aps;
    // To two decimals, as the trade site gives DPS.
    let hundredth = |v: f64| (v * 100.0).round() / 100.0;
    (pdps > 0.0 || edps > 0.0).then_some((hundredth(pdps), hundredth(edps)))
}

/// A filter on the weapon's main kind of damage at 90% of its own.
/// A defence at 20% quality, as EE2 works it out: quality multiplies the
/// rest, so the value is scaled from the item's quality to 20 (never down;
/// an item that can't be changed keeps its own).
///
/// The item's own "increased Energy Shield" (or Armour, Evasion) mods don't
/// come into it: quality multiplies the rest rather than adding to those
/// increases, so the trade site's filter value (`extended.es`) is the shown
/// value x 1.2 / (1 + q). Checked live on 2026-12-14
/// (`defences_at_quality_20`), e.g. 302 ES at 5% with 101% increased is 345
/// on the site, not the 324 an additive quality would give. (The crafting
/// simulator's `craft::priced::again` works the same way.)
pub fn at_quality_20(value: f64, quality: u32, modifiable: bool) -> f64 {
    let q = f64::from(quality);
    let target = if modifiable { q.max(20.0) } else { q };
    (value * (1.0 + target / 100.0) / (1.0 + q / 100.0)).round()
}

/// Armour, evasion and energy shield filters for a magic or rare armour
/// piece, on at first as EE2 has them (a normal base's defence is its base's,
/// a unique's comes with its mods).
fn defence_filters(item: &ParsedItem, options: &QueryOptions) -> Vec<DefenceFilter> {
    if !matches!(item.rarity, Rarity::Magic | Rarity::Rare) {
        return Vec::new();
    }
    let f = &item.flags;
    let modifiable = !(f.corrupted || f.mirrored || f.unmodifiable || f.sanctified);
    let quality = item.quality.as_ref().map_or(0, |q| q.value);
    let p = &item.properties;
    [
        (Defence::Armour, p.armour),
        (Defence::Evasion, p.evasion),
        (Defence::EnergyShield, p.energy_shield),
    ]
    .into_iter()
    .filter_map(|(kind, shown)| {
        let value = at_quality_20(f64::from(shown?), quality, modifiable);
        let (min, _) = bounds(value, 1, options.stat_range_pct, false);
        Some(DefenceFilter {
            kind,
            value,
            min: min.unwrap_or(value),
            enabled: true,
        })
    })
    .filter(|d| d.value > 0.0)
    .collect()
}

/// A weapon's DPS filters: each kind of damage it has, the larger first
/// and on, the other listed but off (see [`QueryPlan::dps`]). Physical wins
/// a tie, as it did when only one was kept.
fn dps_filters(item: &ParsedItem) -> Vec<DpsFilter> {
    let Some((pdps, edps)) = weapon_dps(item) else {
        return Vec::new();
    };
    let mut kinds = [(DpsKind::Pdps, pdps), (DpsKind::Edps, edps)];
    if edps > pdps {
        kinds.swap(0, 1);
    }
    kinds
        .into_iter()
        .filter(|(_, value)| *value > 0.0)
        .enumerate()
        .map(|(i, (kind, value))| DpsFilter {
            kind,
            value,
            min: (value * DPS_SHARE + EPSILON).floor(),
            enabled: i == 0,
        })
        .collect()
}

impl QueryPlan {
    /// Turns off the enabled mod of the lowest tier (the highest tier number),
    /// all of its lines: what to try when a search finds nothing. Mods
    /// without a tier (of any kind: an implicit too) go only when no tiered
    /// mod is left, and pseudo totals only when nothing else is. A filter
    /// summed from several mods loses only that mod's share, and goes when
    /// none is left. Never leaves a search of implicits alone (or of
    /// nothing): that would price every base of the kind. Returns the lines
    /// dropped; none when nothing changed.
    pub fn drop_lowest_tier(&mut self) -> Vec<String> {
        // Each enabled filter's mods, with their tiers.
        fn mods(s: &StatFilter) -> Vec<(usize, Option<u32>)> {
            match &s.merged {
                Some(m) => m.parts.iter().map(|p| (p.mod_index, p.tier)).collect(),
                None => vec![(s.mod_index, s.tier)],
            }
        }
        let enabled = || self.stats.iter().filter(|s| s.enabled);
        let target = enabled()
            .flat_map(mods)
            .filter(|(_, tier)| tier.is_some())
            .max_by_key(|&(i, tier)| (tier, i))
            .map(|(i, _)| i)
            .or_else(|| {
                enabled()
                    .rfind(|s| s.tier.is_none() && s.kind != ModKind::Pseudo)
                    .map(|s| s.mod_index)
            })
            // A search of pseudo totals only: the last of them.
            .or_else(|| {
                enabled()
                    .rfind(|s| s.kind == ModKind::Pseudo)
                    .map(|s| s.mod_index)
            });
        let Some(target) = target else {
            return Vec::new();
        };
        // Never the last filter: a search without any stat (or with the
        // base's implicits alone) would price every base of the kind, not
        // this item.
        let left = self.stats.iter().any(|s| {
            s.enabled
                && s.searchable()
                && s.kind != ModKind::Implicit
                && mods(s).iter().any(|&(i, _)| i != target)
        });
        if !left {
            return Vec::new();
        }
        let mut dropped = Vec::new();
        for s in self.stats.iter_mut().filter(|s| s.enabled) {
            match &mut s.merged {
                Some(m) if m.parts.iter().any(|p| p.mod_index == target) => {
                    let (gone, kept): (Vec<Part>, Vec<Part>) =
                        m.parts.drain(..).partition(|p| p.mod_index == target);
                    dropped.extend(gone.into_iter().map(|p| p.text));
                    m.parts = kept;
                    let Some(first) = m.parts.first() else {
                        s.enabled = false;
                        continue;
                    };
                    let value: f64 = m.parts.iter().map(|p| p.value).sum();
                    (s.min, s.max) = bounds(value, m.better, m.pct, m.dp);
                    s.value = Some(value);
                    s.mod_index = first.mod_index;
                    s.tier = worst_tier(m.parts.iter().map(|p| p.tier));
                    s.text = m
                        .parts
                        .iter()
                        .map(|p| p.text.as_str())
                        .collect::<Vec<_>>()
                        .join("\n");
                    if m.parts.len() == 1 {
                        s.merged = None;
                    }
                }
                None if s.mod_index == target => {
                    s.enabled = false;
                    dropped.push(s.text.clone());
                }
                _ => {}
            }
        }
        dropped
    }

    /// The JSON body for `POST /api/trade2/search/...`. Only enabled filters go in.
    pub fn to_request(&self) -> TradeRequest {
        let mut and = StatGroup {
            kind: StatGroupKind::And,
            value: None,
            filters: Vec::new(),
        };
        let mut groups = Vec::new();
        for s in self.stats.iter().filter(|s| s.enabled && s.searchable()) {
            let filters: Vec<StatFilterJson> =
                s.trade_ids.iter().map(|id| stat_json(id, s)).collect();
            if filters.len() == 1 {
                and.filters.extend(filters);
            } else {
                groups.push(StatGroup {
                    kind: StatGroupKind::Count,
                    value: Some(Range::at_least(1.0)),
                    filters,
                });
            }
        }
        let mut stats = vec![and];
        stats.extend(groups);

        let type_filters = TypeFilters {
            rarity: self.rarity.map(Choice::new),
            category: self.category.clone().map(Choice::new),
            ilvl: self.item_level.and_then(MinFilter::range),
            quality: self.quality.and_then(MinFilter::range),
        };
        let mut equipment = EquipmentFilters {
            rune_sockets: self.rune_sockets.and_then(MinFilter::range),
            ..Default::default()
        };
        for d in self.dps.iter().filter(|d| d.enabled) {
            let range = Some(Range::at_least(d.min));
            match d.kind {
                DpsKind::Pdps => equipment.pdps = range,
                DpsKind::Edps => equipment.edps = range,
            }
        }
        for d in self.defences.iter().filter(|d| d.enabled) {
            let range = Some(Range::at_least(d.min));
            match d.kind {
                Defence::Armour => equipment.ar = range,
                Defence::Evasion => equipment.ev = range,
                Defence::EnergyShield => equipment.es = range,
            }
        }
        let misc = MiscFilters {
            corrupted: self
                .corrupted
                .filter(|c| c.enabled)
                .map(|c| Choice::flag(c.value)),
            identified: self.identified.map(Choice::flag),
            gem_level: self.gem_level.and_then(MinFilter::range),
            area_level: self.area_level.and_then(MinFilter::range),
            ..Default::default()
        };
        let trade = TradeFilters {
            collapse: self.collapse.then(|| Choice::flag(true)),
            indexed: self.listed.option().map(Choice::new),
            price: self.price_in.option().map(|o| PriceFilter {
                option: Some(o.to_owned()),
                ..Default::default()
            }),
        };
        let filters = Filters {
            type_filters: (type_filters != TypeFilters::default()).then_some(Group {
                filters: type_filters,
            }),
            equipment_filters: (equipment != EquipmentFilters::default())
                .then_some(Group { filters: equipment }),
            req_filters: None,
            map_filters: self.map_tier.map(|t| Group {
                filters: MapFilters {
                    map_tier: Some(Range::exactly(f64::from(t))),
                },
            }),
            misc_filters: (misc != MiscFilters::default()).then_some(Group { filters: misc }),
            trade_filters: (trade != TradeFilters::default()).then_some(Group { filters: trade }),
        };
        TradeRequest {
            query: Query {
                status: Choice::new(status_option(self.status)),
                name: self.name.clone(),
                type_: self.base_type.clone(),
                stats,
                filters,
            },
            sort: Sort::default(),
        }
    }
}

pub fn status_option(status: ListingStatus) -> &'static str {
    match status {
        ListingStatus::Securable => "securable",
        ListingStatus::Available => "available",
        ListingStatus::Online => "online",
        ListingStatus::Any => "any",
    }
}

fn stat_json(id: &str, s: &StatFilter) -> StatFilterJson {
    // A stat chosen by name carries its option in the id (EE2's `tradeIdToQuery`).
    if let Some(option) = s.option {
        return StatFilterJson {
            id: format!("{id}|{option}"),
            value: None,
        };
    }
    let (min, max) = if s.inverted {
        (s.max.map(|v| -v), s.min.map(|v| -v))
    } else {
        (s.min, s.max)
    };
    let range = Range::new(min, max);
    StatFilterJson {
        id: id.to_owned(),
        value: (!range.is_empty()).then_some(range),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn options() -> QueryOptions<'static> {
        QueryOptions {
            stat_range_pct: 10,
            listing_status: ListingStatus::Securable,
            match_base_type: false,
            collapse_listings: false,
            trade_stats: None,
            quick_mods: false,
        }
    }

    fn plan(text: &str) -> QueryPlan {
        build(&parse(text).unwrap(), &options())
    }

    const BOW: &str = "Item Class: Bows\nRarity: Rare\nX\nRider Bow\n--------\nPhysical Damage: 36-61\nAttacks per Second: 1.20\n--------\n";

    #[test]
    fn bounds_follow_better_and_the_percentage() {
        assert_eq!(bounds(57.0, 1, 10, false), (Some(52.0), None));
        assert_eq!(bounds(-50.0, 1, 10, false), (Some(-55.0), None));
        assert_eq!(bounds(48.0, -1, 10, false), (None, Some(52.0)));
        assert_eq!(bounds(-48.0, -1, 10, false), (None, Some(-44.0)));
        assert_eq!(bounds(3.45, 1, 10, true), (Some(3.11), None));
        assert_eq!(bounds(20.0, 0, 10, false), (Some(18.0), Some(22.0)));
        assert_eq!(bounds(57.0, 1, 0, false), (Some(57.0), None));
        assert_eq!(bounds(57.0, 1, 25, false), (Some(43.0), None));
    }

    #[test]
    fn small_values_keep_their_bound() {
        assert_eq!(bounds(1.0, 1, 10, false), (Some(1.0), None));
        assert_eq!(bounds(2.0, 1, 10, false), (Some(2.0), None));
        assert_eq!(bounds(2.0, 1, 50, false), (Some(1.0), None));
        assert_eq!(bounds(69.5, 1, 0, false), (Some(69.5), None));
    }

    #[test]
    fn a_rare_bow_searches_its_mods_category_and_damage() {
        let p = plan(&format!(
            "{BOW}{{ Suffix Modifier \"of Radiance\" (Tier: 1) }}\n+57(41-60) to Accuracy Rating"
        ));
        assert_eq!(
            (
                p.category.as_deref(),
                p.rarity,
                p.corrupted.map(|c| c.value),
                p.base_type.as_deref()
            ),
            (Some("weapon.bow"), Some("nonunique"), Some(false), None)
        );
        let s = &p.stats[0];
        assert!(s.enabled);
        assert_eq!(s.min, Some(52.0));
        let dps = p.dps[0];
        // 36-61 at 0% quality is 43-73 at 20%, as the site counts it.
        assert_eq!((dps.kind, dps.value, dps.min), (DpsKind::Pdps, 69.6, 62.0));
    }

    #[test]
    fn a_local_global_pair_is_any_of_without_the_live_list_and_local_with_it() {
        let text = format!("{BOW}{{ Suffix Modifier \"x\" }}\n+57(41-60) to Accuracy Rating");
        let request = serde_json::to_value(plan(&text).to_request()).unwrap();
        assert_eq!(request["query"]["stats"][1]["type"], "count");
        assert_eq!(
            request["query"]["stats"][1]["filters"]
                .as_array()
                .unwrap()
                .len(),
            2
        );

        let list = TradeStatList::from_json(
            r#"{"result":[{"entries":[{"id":"explicit.stat_691932474","text":"+# to Accuracy Rating (Local)"},{"id":"explicit.stat_803737631","text":"+# to Accuracy Rating"}]}]}"#,
        )
        .unwrap();
        let with_list = QueryOptions {
            trade_stats: Some(&list),
            quick_mods: false,
            ..options()
        };
        let p = build(&parse(&text).unwrap(), &with_list);
        assert_eq!(p.stats[0].trade_ids, ["explicit.stat_691932474"]);
        let ring = "Item Class: Rings\nRarity: Rare\nX\nPrismatic Ring\n--------\n{ Suffix Modifier \"x\" }\n+57(41-60) to Accuracy Rating";
        let p = build(&parse(ring).unwrap(), &with_list);
        assert_eq!(p.stats[0].trade_ids, ["explicit.stat_803737631"]);
    }

    /// A weapon's `#% increased Critical Hit Chance` is local (1.0's "of
    /// Menace" on a Longsword): the site lists its id (`stat_2375316951`)
    /// beside the global one under the same text, with no `(Local)` mark,
    /// and the global id alone found nothing for a crafted Longsword.
    #[test]
    fn a_weapons_critical_hit_chance_is_its_local_stat() {
        let text = format!(
            "{BOW}{{ Suffix Modifier \"of Menace\" }}\n16(10-16)% increased Critical Hit Chance"
        );
        let list = TradeStatList::from_json(
            r##"{"result":[{"entries":[{"id":"explicit.stat_587431675","text":"#% increased Critical Hit Chance"},{"id":"explicit.stat_2375316951","text":"#% increased Critical Hit Chance"}]}]}"##,
        )
        .unwrap();
        let with_list = QueryOptions {
            trade_stats: Some(&list),
            quick_mods: false,
            ..options()
        };
        let ids = |text: &str| {
            build(&parse(text).unwrap(), &with_list)
                .stats
                .into_iter()
                .find(|s| s.text.contains("Critical Hit Chance"))
                .unwrap()
                .trade_ids
        };
        assert_eq!(ids(&text), ["explicit.stat_2375316951"]);
        let helmet = "Item Class: Helmets\nRarity: Rare\nX\nIron Greathelm\n--------\n{ Suffix Modifier \"x\" }\n16(10-16)% increased Critical Hit Chance";
        assert_eq!(ids(helmet), ["explicit.stat_587431675"]);
    }

    /// Two ids for one stat that aren't a local/global pair (EE2 has about
    /// twenty, `# to all Attributes` among them): which an item carries can't
    /// be told, so both are searched, with the live list as without it.
    /// Fifth audit, finding 6.
    #[test]
    fn two_ids_of_one_locality_are_both_searched() {
        let ring = "Item Class: Rings\nRarity: Rare\nX\nPrismatic Ring\n--------\n{ Suffix Modifier \"x\" }\n+7(5-8) to all Attributes";
        let list = TradeStatList::from_json(
            r#"{"result":[{"entries":[{"id":"explicit.stat_1379411836","text":"+# to all Attributes"},{"id":"explicit.stat_2897413282","text":"+# to all Attributes"}]}]}"#,
        )
        .unwrap();
        let with_list = QueryOptions {
            trade_stats: Some(&list),
            quick_mods: false,
            ..options()
        };
        let ids = |p: QueryPlan| {
            p.stats
                .into_iter()
                .find(|s| s.text.contains("all Attributes") && s.kind == ModKind::Explicit)
                .unwrap()
                .trade_ids
        };
        let both = ["explicit.stat_1379411836", "explicit.stat_2897413282"];
        assert_eq!(ids(plan(ring)), both, "without the list");
        assert_eq!(
            ids(build(&parse(ring).unwrap(), &with_list)),
            both,
            "with it"
        );
        // On a weapon too: neither is local, so neither fits better.
        let bow = format!("{BOW}{{ Suffix Modifier \"x\" }}\n+7(5-8) to all Attributes");
        assert_eq!(ids(build(&parse(&bow).unwrap(), &with_list)), both, "a bow");
    }

    #[test]
    fn a_normal_item_is_searched_as_its_base() {
        let ring = "Item Class: Rings\nRarity: Normal\nSapphire Ring\n--------\n\
                    Item Level: 80\n--------\n{ Implicit Modifier }\n+25(20-30)% to Cold Resistance (implicit)";
        let p = plan(ring);
        assert!(!p.stats.is_empty(), "the implicit is listed");
        assert!(
            p.stats.iter().all(|s| !s.enabled),
            "its implicit and totals start off: {:?}",
            p.stats
        );
        assert!(crate::base::is_base_search(&p));
        assert_eq!(p.rarity, Some("normal"), "only normal listings");
    }

    /// A white item is priced against white listings only: a magic or rare
    /// one on its base has mods it lacks, and asks more for them.
    #[test]
    fn a_normal_item_searches_only_normal_listings() {
        let belt = "Item Class: Belts\nRarity: Normal\nHeavy Belt\n--------\nItem Level: 82\n--------\n\
                    { Implicit Modifier }\n+30(20-30) to Strength (implicit)";
        let p = plan(belt);
        assert_eq!(p.rarity, Some("normal"));
        let json = serde_json::to_value(p.to_request()).unwrap();
        assert_eq!(
            json.pointer("/query/filters/type_filters/filters/rarity/option"),
            Some(&serde_json::json!("normal")),
            "{json:#}"
        );
        // A magic or rare item keeps looking at every non-unique.
        let magic = belt.replace(
            "Rarity: Normal\nHeavy Belt",
            "Rarity: Magic\nHeavy Belt of the Bear",
        );
        assert_eq!(plan(&magic).rarity, Some("nonunique"));
    }

    /// An item with no mods of its own (normal, or unidentified) is
    /// searched as its base: its DPS, defences and implicit totals are the
    /// base's, so they start off and the good-base verdict can be given.
    /// Fifth audit, finding 11.
    #[test]
    fn an_item_without_mods_of_its_own_is_a_base_search() {
        let normal_bow = BOW.replace("Rarity: Rare\nX\n", "Rarity: Normal\n") + "Item Level: 80\n";
        let unid_chest = "Item Class: Body Armours\nRarity: Rare\nSilk Robe\n--------\nEnergy Shield: 110\n--------\nItem Level: 80\n--------\nUnidentified\n";
        let unid_ring = "Item Class: Rings\nRarity: Magic\nSapphire Ring\n--------\nItem Level: 54\n--------\n{ Implicit Modifier }\n+23(20-30)% to Cold Resistance (implicit)\n--------\nUnidentified\n";
        for text in [normal_bow.as_str(), unid_chest, unid_ring] {
            let p = plan(text);
            assert!(crate::base::is_base_search(&p), "{text}\n{p:#?}");
        }
    }

    #[test]
    fn a_rune_line_socketables_explain_starts_off_and_others_stay_on() {
        let p = plan(&format!(
            "{BOW}Sockets: S S \n--------\nItem Level: 80\n--------\n\
             18% increased Physical Damage (rune)\n17% increased Projectile Speed (rune)\n\
             --------\n{{ Prefix Modifier \"x\" }}\n+50(40-60) to Accuracy Rating\n"
        ));
        let rune = |t: &str| {
            p.stats
                .iter()
                .find(|s| s.kind == ModKind::Rune && s.text.contains(t))
                .unwrap()
        };
        // A Greater Iron Rune: buy one and socket it into any listing.
        assert!(!rune("Physical Damage").enabled);
        // No socketable adds 17%: it stays a search term.
        assert!(rune("Projectile Speed").enabled);
    }

    #[test]
    fn a_weapon_s_dps_minimum_leaves_out_its_runes_increase() {
        let bow = "Item Class: Bows\nRarity: Rare\nX\nRider Bow\n--------\n\
                   Physical Damage: 100-100\nAttacks per Second: 1.00\n--------\n\
                   Sockets: S \n--------\nItem Level: 80\n--------\n";
        let with_rune = plan(&format!(
            "{bow}18% increased Physical Damage (rune)\n--------\n\
             {{ Prefix Modifier \"x\" (Tier: 1) }}\n100(90-110)% increased Physical Damage\n"
        ));
        let d = with_rune.dps[0];
        assert_eq!(d.value, 120.0, "at 20% quality");
        // 120 at 218% (100 + 100 + 18) is 110.09 at 200%: 90% of it.
        assert_eq!(d.min, 99.0, "{d:?}");
        // An unexplained rune line (17%) counts as the item's own.
        let odd = plan(&format!(
            "{bow}17% increased Physical Damage (rune)\n--------\n\
             {{ Prefix Modifier \"x\" (Tier: 1) }}\n100(90-110)% increased Physical Damage\n"
        ));
        assert_eq!(odd.dps[0].min, 108.0);
    }

    #[test]
    fn a_downside_starts_off() {
        let p = plan(&format!(
            "{BOW}{{ Suffix Modifier \"x\" }}\n-10(-15--5)% to Chaos Resistance"
        ));
        let chaos = p
            .stats
            .iter()
            .find(|s| s.text.contains("Chaos Resistance") && s.kind == ModKind::Explicit)
            .unwrap();
        assert!(!chaos.enabled, "{chaos:?}");
    }

    #[test]
    fn a_stat_on_two_mods_is_one_filter_of_their_sum() {
        let path = format!(
            "{}/../../fixtures/items/ee2_high_damage_rare_item.txt",
            env!("CARGO_MANIFEST_DIR")
        );
        let p = plan(&std::fs::read_to_string(path).unwrap());
        let phys: Vec<&StatFilter> = p
            .stats
            .iter()
            .filter(|s| s.kind == ModKind::Explicit && s.text.contains("increased Physical Damage"))
            .collect();
        // 173% (a hybrid prefix) and 78% (a plain one): the site sums them.
        assert_eq!(phys.len(), 1, "{phys:?}");
        assert_eq!(phys[0].value, Some(251.0));
        assert!(phys[0].min.is_some_and(|m| m > 200.0), "{:?}", phys[0].min);
        // The rune's 36% is a mod of its own kind: apart.
        assert!(
            p.stats
                .iter()
                .any(|s| s.kind == ModKind::Rune && s.value == Some(36.0))
        );
    }

    #[test]
    fn armour_takes_the_local_id_only_for_its_defences() {
        let list = TradeStatList::from_json(
            r##"{"result":[{"entries":[
                {"id":"explicit.stat_691932474","text":"+# to Accuracy Rating (Local)"},
                {"id":"explicit.stat_803737631","text":"+# to Accuracy Rating"},
                {"id":"explicit.stat_1062208444","text":"#% increased Armour (Local)"},
                {"id":"explicit.stat_2866361420","text":"#% increased Armour"}]}]}"##,
        )
        .unwrap();
        let with_list = QueryOptions {
            trade_stats: Some(&list),
            quick_mods: false,
            ..options()
        };
        let gloves = "Item Class: Gloves\nRarity: Rare\nX\nPlated Gauntlets\n--------\n\
                      { Prefix Modifier \"x\" }\n40(36-45)% increased Armour\n\
                      { Suffix Modifier \"y\" }\n+57(41-60) to Accuracy Rating";
        let p = build(&parse(gloves).unwrap(), &with_list);
        let ids: Vec<&str> = p.stats.iter().map(|s| s.trade_ids[0].as_str()).collect();
        assert!(
            ids.contains(&"explicit.stat_1062208444"),
            "the gloves' armour is local: {ids:?}"
        );
        assert!(
            ids.contains(&"explicit.stat_803737631"),
            "accuracy on gloves is global (the local one is weapons'): {ids:?}"
        );
    }

    #[test]
    fn negated_and_inverted_stats_reach_the_site_the_right_way_round() {
        let p = plan(&format!(
            "{BOW}{{ Implicit Modifier }}\n14(10-15)% reduced Charm Charges used"
        ));
        let s = &p.stats[0];
        // The stat is "#% reduced Charm Charges used", lower is better, and the
        // site counts it inverted.
        assert!(s.inverted);
        let json = stat_json(&s.trade_ids[0], s);
        assert_eq!((s.value, s.max), (Some(-14.0), Some(-13.0)));
        assert_eq!(json.value, Some(Range::new(Some(13.0), None)));
    }

    #[test]
    fn reduced_and_less_stats_go_to_the_site_as_positive_numbers() {
        // The site stores "30% reduced Effect of Chill on you" as +30 and
        // "15% less maximum Life" as +15 (live, 2026-12-14: `min 1` finds
        // them, `max -1` finds none), though EE2's data doesn't mark these
        // inverted.
        let sent = |line: &str| {
            let p = plan(&format!(
                "Item Class: Helmets\nRarity: Rare\nX\nHorned Crown\n--------\nItem Level: 80\n--------\n{{ Suffix Modifier \"a\" }}\n{line}"
            ));
            let s = &p.stats[0];
            assert!(s.inverted, "{line}");
            stat_json(&s.trade_ids[0], s).value
        };
        // Lower chill is better: at least 27% reduced.
        assert_eq!(
            sent("30(26-30)% reduced Effect of Chill on you"),
            Some(Range::new(Some(27.0), None))
        );
        // Less life is worse: at most 16% less (15 x 1.1, whole numbers).
        assert_eq!(
            sent("15% less maximum Life"),
            Some(Range::new(None, Some(16.0)))
        );
    }

    /// Stats EE2's data marks `better: 1` though less of them is better:
    /// reduced curses on you start on and ask for at least as much
    /// reduction, as reduced chill does; the "increased" form of a stat that
    /// hurts (ailment duration on you) asks for at most as much. Fifth
    /// audit, finding 9 and the suspected list.
    #[test]
    fn stats_where_less_is_better_ask_the_right_way_round() {
        let helmet = |line: &str| {
            let p = plan(&format!(
                "Item Class: Helmets\nRarity: Rare\nX\nHorned Crown\n--------\nItem Level: 80\n--------\n{{ Suffix Modifier \"a\" }}\n{line}"
            ));
            let s = p.stats[0].clone();
            (s.enabled, stat_json(&s.trade_ids[0], &s).value)
        };
        for (line, range) in [
            (
                "30(26-30)% reduced effect of Curses on you",
                Range::new(Some(27.0), None),
            ),
            (
                "30(26-30)% reduced Effect of Chill on you",
                Range::new(Some(27.0), None),
            ),
            (
                "Undead Minions have 30% reduced Reservation",
                Range::new(Some(27.0), None),
            ),
            (
                "30% reduced Duration of Ailments on You",
                Range::new(None, Some(-27.0)),
            ),
        ] {
            assert_eq!(helmet(line), (true, Some(range)), "{line}");
        }
        // (A filler mod, so it starts off, but ticked asks the right way.)
        assert_eq!(
            helmet("30% reduced Poison Duration on you").1,
            Some(Range::new(None, Some(-27.0)))
        );
        // More of a stat that hurts is a downside: off, and at most as much.
        assert_eq!(
            helmet("20% increased Duration of Ailments on You"),
            (false, Some(Range::new(None, Some(22.0))))
        );
    }

    /// Audit (2026-12-18): "Hits have N% reduced Critical Hit Chance
    /// against you" (EE2 marks it `better: 1`) was taken as a downside: off,
    /// searching `>= -22`. Less of it is better, as with curses on you.
    #[test]
    fn reduced_critical_hit_chance_against_you_is_wanted() {
        let p = plan(
            "Item Class: Body Armours\nRarity: Rare\nX\nGarment\n--------\nItem Level: 80\n--------\n{ Suffix Modifier \"a\" }\nHits have 22% reduced Critical Hit Chance against you",
        );
        let s = p.stats[0].clone();
        let range = stat_json(&s.trade_ids[0], &s).value.unwrap();
        assert!(s.enabled, "{s:?}");
        assert_eq!(range.min, None, "{range:?}");
        assert!(range.max.is_some_and(|m| m.0 < 0.0), "{range:?}");
    }

    /// "+2 to Level of all Blink Skills": the 2 is the roll, Blink (3 in
    /// EE2's list) the option; the roll must not be sent as the option.
    /// Fifth audit, finding 10.
    #[test]
    fn a_skill_level_stat_sends_the_skill_not_the_level() {
        let p = plan(
            "Item Class: Amulets\nRarity: Rare\nX\nGold Amulet\n--------\nItem Level: 80\n--------\n{ Prefix Modifier \"a\" }\n+2 to Level of all Blink Skills",
        );
        let s = &p.stats[0];
        assert_eq!(s.option, Some(3), "{s:?}");
        assert!(stat_json(&s.trade_ids[0], s).id.ends_with("|3"));
    }

    #[test]
    fn option_stats_put_the_option_in_the_id() {
        let p = plan(
            "Item Class: Amulets\nRarity: Rare\nX\nGold Amulet\n--------\nAllocates Cooked (enchant)",
        );
        let s = &p.stats[0];
        assert_eq!(s.option, Some(56776));
        assert!(!s.enabled, "enchants are off by default");
        assert_eq!(
            stat_json(&s.trade_ids[0], s).id,
            "enchant.stat_2954116742|56776"
        );
    }

    #[test]
    fn dropping_the_lowest_tier_takes_its_whole_mod() {
        let mut p = plan(&format!(
            "{BOW}{{ Prefix Modifier \"a\" (Tier: 1) }}\nAdds 5(4-6) to 10(9-11) Fire Damage\n{{ Prefix Modifier \"b\" (Tier: 4) }}\n54(45-54)% increased Physical Damage\n+113(98-123) to Accuracy Rating\n{{ Suffix Modifier \"c\" (Tier: 2) }}\n10% increased Attack Speed"
        ));
        assert!(!p.drop_lowest_tier().is_empty());
        let off: Vec<_> = p
            .stats
            .iter()
            .filter(|s| !s.enabled && s.kind != ModKind::Pseudo)
            .map(|s| s.mod_index)
            .collect();
        assert_eq!(off, [1, 1]);
        assert!(!p.drop_lowest_tier().is_empty());
        // The last mod stays: without it the search would be any bow.
        assert!(p.drop_lowest_tier().is_empty());
        let mods: std::collections::BTreeSet<usize> = p
            .stats
            .iter()
            .filter(|s| s.enabled)
            .map(|s| s.mod_index)
            .collect();
        assert_eq!(mods.len(), 1, "{:?}", p.stats);
    }

    /// The enabled Physical Damage filters: (text, min).
    fn phys_on(p: &QueryPlan) -> Vec<(String, Option<f64>)> {
        p.stats
            .iter()
            .filter(|s| s.enabled && s.text.contains("Physical Damage"))
            .map(|s| (s.text.clone(), s.min))
            .collect()
    }

    /// A T6 hybrid "Physical Damage and Accuracy" first, a T1 Physical
    /// Damage second: one filter of 210%. Dropping the hybrid keeps asking
    /// for the T1 mod's 170% (153 at 10% under).
    #[test]
    fn drop_lowest_tier_keeps_a_better_mod_merged_into_a_hybrid() {
        let mut p = plan(&format!(
            "{BOW}{{ Prefix Modifier \"a\" (Tier: 6) }}\n40(35-44)% increased Physical Damage\n+30(25-40) to Accuracy Rating\n\
             {{ Prefix Modifier \"b\" (Tier: 1) }}\n170(155-179)% increased Physical Damage\n\
             {{ Suffix Modifier \"c\" (Tier: 2) }}\n18(17-19)% increased Attack Speed"
        ));
        // The lines the panel says were dropped: the hybrid's two.
        assert_eq!(
            p.drop_lowest_tier(),
            ["40% increased Physical Damage", "+30 to Accuracy Rating"]
        );
        assert_eq!(
            phys_on(&p),
            [("170% increased Physical Damage".to_owned(), Some(153.0))],
            "{:#?}",
            p.stats
        );
    }

    /// The other order: the T1 mod first, the T6 hybrid second. The hybrid
    /// is dropped, so its 40% is no longer asked for.
    #[test]
    fn drop_lowest_tier_stops_asking_for_the_dropped_mods_share() {
        let mut p = plan(&format!(
            "{BOW}{{ Prefix Modifier \"b\" (Tier: 1) }}\n170(155-179)% increased Physical Damage\n\
             {{ Prefix Modifier \"a\" (Tier: 6) }}\n40(35-44)% increased Physical Damage\n+30(25-40) to Accuracy Rating\n\
             {{ Suffix Modifier \"c\" (Tier: 2) }}\n18(17-19)% increased Attack Speed"
        ));
        // The lines the panel says were dropped: the hybrid's two.
        assert_eq!(
            p.drop_lowest_tier(),
            ["40% increased Physical Damage", "+30 to Accuracy Rating"]
        );
        assert_eq!(
            phys_on(&p),
            [("170% increased Physical Damage".to_owned(), Some(153.0))],
            "{:#?}",
            p.stats
        );
    }

    /// "Mods without a tier go only when no tiered mod is left, and pseudo
    /// totals only when nothing else is": an untiered implicit is something
    /// else, so it goes before the resistance total.
    #[test]
    fn drop_lowest_tier_keeps_the_total_while_an_untiered_implicit_is_left() {
        let mut p = plan(
            "Item Class: Amulets\nRarity: Rare\nX\nGold Amulet\n--------\nItem Level: 80\n--------\n\
             { Implicit Modifier }\n12(12-20)% increased Rarity of Items found\n--------\n\
             { Suffix Modifier \"of the Furnace\" (Tier: 2) }\n+37(36-40)% to Fire Resistance",
        );
        let on = |p: &QueryPlan| -> Vec<String> {
            p.stats
                .iter()
                .filter(|s| s.enabled)
                .map(|s| s.text.clone())
                .collect()
        };
        assert!(!p.drop_lowest_tier().is_empty(), "{:?}", on(&p));
        assert!(
            p.stats
                .iter()
                .any(|s| s.enabled && s.trade_ids[0].starts_with("pseudo.")),
            "the resistance total went while the untiered implicit stayed: {:?}",
            on(&p)
        );
    }

    /// A retry that would leave only the implicit searches every base of
    /// the kind: it is refused.
    #[test]
    fn drop_lowest_tier_never_leaves_only_implicits() {
        let mut p = plan(
            "Item Class: Amulets\nRarity: Rare\nX\nGold Amulet\n--------\nItem Level: 80\n--------\n\
             { Implicit Modifier }\n12(12-20)% increased Rarity of Items found\n--------\n\
             { Prefix Modifier \"a\" (Tier: 2) }\n+80(70-89) to maximum Life",
        );
        while !p.drop_lowest_tier().is_empty() {}
        assert!(
            p.stats
                .iter()
                .any(|s| s.enabled && s.searchable() && s.kind != ModKind::Implicit),
            "{:#?}",
            p.stats
        );
    }

    #[test]
    fn a_search_of_one_total_keeps_it() {
        let mut p = plan(
            "Item Class: Rings\nRarity: Rare\nX\nPrismatic Ring\n--------\n\
             { Suffix Modifier \"a\" }\n+40(36-40)% to Fire Resistance",
        );
        let before: Vec<bool> = p.stats.iter().map(|s| s.enabled).collect();
        assert!(before.iter().any(|on| *on), "{:?}", p.stats);
        // Whatever is on, dropping it all would search every rare ring.
        while !p.drop_lowest_tier().is_empty() {}
        assert!(
            p.stats.iter().any(|s| s.enabled && s.searchable()),
            "{:?}",
            p.stats
        );
    }

    #[test]
    fn uniques_name_themselves_and_leave_stats_off() {
        let p = plan(
            "Item Class: Belts\nRarity: Unique\nHeadhunter\nHeavy Belt\n--------\n{ Unique Modifier }\n+52(40-60) to Strength\n--------\nCorrupted",
        );
        assert_eq!(
            (
                p.name.as_deref(),
                p.base_type.as_deref(),
                p.rarity,
                p.corrupted.map(|c| c.value)
            ),
            (
                Some("Headhunter"),
                Some("Heavy Belt"),
                Some("unique"),
                Some(true)
            )
        );
        assert!(p.stats.iter().all(|s| !s.enabled));
    }

    #[test]
    fn item_filters_start_as_ee2_has_them_and_reach_the_request() {
        let base = "Item Class: Bows\nRarity: Normal\nRider Bow\n--------\nQuality: +23% (augmented)\nSockets: S S \n--------\nItem Level: 81\n--------\n";
        let mut p = plan(base);
        let on = |f: Option<MinFilter>| f.map(|f| (f.value, f.enabled));
        assert_eq!(
            on(p.item_level),
            Some((81, true)),
            "a plain base: its level counts"
        );
        assert_eq!(on(p.quality), Some((23, true)), "past 20% on a non-rare");
        assert_eq!(on(p.rune_sockets), Some((2, false)));
        assert_eq!(p.item_base.as_deref(), Some("Rider Bow"));
        assert_eq!(p.base_type.as_deref(), Some("Rider Bow"));

        p.rune_sockets.as_mut().unwrap().enabled = true;
        p.corrupted.as_mut().unwrap().enabled = false;
        p.listed = Listed::ThreeDays;
        p.price_in = PriceIn::ExaltedDivine;
        p.base_type = None;
        let r = serde_json::to_value(p.to_request()).unwrap();
        let f = &r["query"]["filters"];
        assert_eq!(f["type_filters"]["filters"]["ilvl"]["min"], 81);
        assert_eq!(f["type_filters"]["filters"]["quality"]["min"], 23);
        assert_eq!(f["equipment_filters"]["filters"]["rune_sockets"]["min"], 2);
        assert_eq!(f["trade_filters"]["filters"]["indexed"]["option"], "3days");
        assert_eq!(
            f["trade_filters"]["filters"]["price"]["option"],
            "exalted_divine"
        );
        assert!(f.get("misc_filters").is_none(), "corrupted was turned off");
        assert!(r["query"].get("type").is_none(), "searching the category");

        let rare = plan(&format!(
            "{BOW}Quality: +23% (augmented)\n--------\nItem Level: 81\n--------\n{{ Suffix Modifier \"x\" }}\n+8(5-8) to Strength"
        ));
        assert_eq!(
            on(rare.item_level),
            Some((81, false)),
            "a rare's mods matter more"
        );
        assert_eq!(on(rare.quality), Some((23, false)));
        assert_eq!(rare.base_type, None);
        let r = serde_json::to_value(rare.to_request()).unwrap();
        assert!(
            r["query"]["filters"]["type_filters"]["filters"]
                .get("ilvl")
                .is_none()
        );
        assert!(r["query"]["filters"].get("trade_filters").is_none());

        let gem = plan(
            "Item Class: Skill Gems\nRarity: Gem\nFireball\n--------\nLevel: 20\nQuality: +12%\n",
        );
        assert_eq!(on(gem.gem_level), Some((20, true)));
        assert_eq!(
            on(gem.quality),
            Some((12, false)),
            "a gem's quality counts from 16%"
        );
        assert_eq!((gem.item_level, gem.item_base), (None, None));
    }

    #[test]
    fn match_base_type_adds_the_type() {
        let text = format!("{BOW}{{ Suffix Modifier \"x\" }}\n+8(5-8) to Strength");
        let p = build(
            &parse(&text).unwrap(),
            &QueryOptions {
                match_base_type: true,
                ..options()
            },
        );
        assert_eq!(p.base_type.as_deref(), Some("Rider Bow"));
    }

    #[test]
    fn collapse_asks_for_one_listing_a_seller() {
        let options = QueryOptions {
            collapse_listings: true,
            ..options()
        };
        let p = build(&parse(BOW).unwrap(), &options);
        assert!(p.collapse);
        let r = serde_json::to_value(p.to_request()).unwrap();
        assert_eq!(
            r["query"]["filters"]["trade_filters"]["filters"]["collapse"]["option"],
            "true"
        );
    }

    #[test]
    fn totals_that_start_off_leave_their_mods_on() {
        let p = plan(
            "Item Class: Rings\nRarity: Rare\nX\nSapphire Ring\n--------\nItem Level: 80\n--------\n{ Prefix Modifier \"a\" }\n+40(35-44) to maximum Mana\n{ Suffix Modifier \"b\" }\n+30(26-30)% to Fire Resistance",
        );
        let on: Vec<(&str, bool)> = p
            .stats
            .iter()
            .filter(|s| !s.text.contains("Empty"))
            .map(|s| (s.text.as_str(), s.enabled))
            .collect();
        assert_eq!(
            on,
            [
                ("+30% total Elemental Resistance", true),
                ("+40 total maximum Mana", false),
                ("+40 to maximum Mana", true),
                ("+30% to Fire Resistance", false),
            ]
        );
    }

    /// Physical DPS as the site counts it, at 20% quality; elemental as it
    /// is. Fifth audit, finding 5.
    #[test]
    fn physical_dps_is_filtered_at_20_quality() {
        let dagger = |quality: &str, flags: &str| {
            plan(&format!(
                "Item Class: Daggers\nRarity: Rare\nX\nGlass Shank\n--------\n{quality}Physical Damage: 9-18 (augmented)\nCold Damage: 2-3 (augmented)\nAttacks per Second: 1.85\n--------\nItem Level: 10\n--------\nAdds 5 to 11 Physical Damage\n{flags}"
            ))
            .dps
            .first()
            .map(|d| (d.kind, d.value, d.min))
            .unwrap()
        };
        // 11-22 on the site: 30.53, and 90% of it.
        assert_eq!(dagger("", ""), (DpsKind::Pdps, 30.53, 27.0));
        // 9-18 at 10%: 9.8-19.6 at 20%, so 10-20.
        assert_eq!(
            dagger("Quality: +10% (augmented)\n", ""),
            (DpsKind::Pdps, 27.75, 24.0)
        );
        // Corrupted: as it is.
        assert_eq!(
            dagger("", "--------\nCorrupted\n"),
            (DpsKind::Pdps, 24.98, 22.0)
        );
    }

    #[test]
    fn defences_are_compared_at_20_quality() {
        assert_eq!(at_quality_20(58.0, 0, true), 70.0, "58 x 1.2");
        assert_eq!(at_quality_20(110.0, 10, true), 120.0, "110 / 1.1 x 1.2");
        assert_eq!(at_quality_20(3075.0, 20, true), 3075.0);
        assert_eq!(at_quality_20(130.0, 30, true), 130.0, "never down");
        assert_eq!(at_quality_20(58.0, 0, false), 58.0, "corrupted stays");

        let chest = |rarity: &str, extra: &str| {
            plan(&format!(
                "Item Class: Body Armours\nRarity: {rarity}\nX\nSilk Robe\n--------\nQuality: +10% (augmented)\nEnergy Shield: 110 (augmented)\nEvasion Rating: 55\n--------\nItem Level: 80\n--------\n{{ Prefix Modifier \"a\" }}\n+40 to maximum Life\n{extra}"
            ))
        };
        let rare = chest("Rare", "");
        let found: Vec<(Defence, f64, f64, bool)> = rare
            .defences
            .iter()
            .map(|d| (d.kind, d.value, d.min, d.enabled))
            .collect();
        assert_eq!(
            found,
            [
                (Defence::Evasion, 60.0, 54.0, true),
                (Defence::EnergyShield, 120.0, 108.0, true)
            ]
        );
        let sent = serde_json::to_value(rare.to_request()).unwrap();
        let equipment = &sent["query"]["filters"]["equipment_filters"]["filters"];
        assert_eq!(equipment["es"]["min"], 108.0);
        assert_eq!(equipment["ev"]["min"], 54.0);
        let corrupted = chest("Rare", "--------\nCorrupted\n");
        assert_eq!(corrupted.defences[1].value, 110.0, "can't be raised");
        assert!(
            chest("Normal", "").defences.is_empty(),
            "a base is its base"
        );
    }

    #[test]
    fn open_affixes_can_be_searched_for() {
        let empties = |text: &str| -> Vec<(String, bool, Option<f64>)> {
            plan(text)
                .stats
                .iter()
                .filter(|s| s.trade_ids[0].contains("empty"))
                .map(|s| (s.text.clone(), s.enabled, s.min))
                .collect()
        };
        let ring = "Item Class: Rings\nRarity: Rare\nX\nSapphire Ring\n--------\nItem Level: 80\n--------\n{ Prefix Modifier \"a\" }\n+60(50-69) to maximum Life\n{ Suffix Modifier \"b\" }\n+30(26-30)% to Fire Resistance\n";
        assert_eq!(
            empties(ring),
            [
                ("2 Empty Prefix Modifiers".to_owned(), false, Some(1.0)),
                ("2 Empty Suffix Modifiers".to_owned(), false, Some(1.0)),
            ],
            "off at first, asking for at least one"
        );
        let full_prefixes = ring.replace(
            "{ Suffix",
            "{ Prefix Modifier \"c\" }\n+20 to maximum Mana\n{ Prefix Modifier \"d\" }\n+10 to Armour\n{ Suffix",
        );
        assert_eq!(
            empties(&full_prefixes),
            [("2 Empty Suffix Modifiers".to_owned(), false, Some(1.0))]
        );
        let mut ticked = plan(ring);
        for s in &mut ticked.stats {
            s.enabled = s.trade_ids[0] == EMPTY_SUFFIXES;
        }
        let sent = serde_json::to_value(ticked.to_request()).unwrap();
        assert_eq!(
            sent["query"]["stats"][0]["filters"][0],
            serde_json::json!({"id": EMPTY_SUFFIXES, "value": {"min": 1}})
        );
        let corrupted = format!("{ring}--------\nCorrupted\n");
        assert!(
            empties(&corrupted).is_empty(),
            "a corrupted item can't be crafted on"
        );
        let magic = include_str!("../../../fixtures/items/ee2_magic_item.txt");
        assert!(
            empties(magic).is_empty(),
            "a magic item with both its affixes"
        );
        let plain = "Item Class: Rings\nRarity: Rare\nX\nSapphire Ring\n--------\nItem Level: 80\n--------\n+60 to maximum Life\n";
        assert!(
            empties(plain).is_empty(),
            "a copy without affix headers says nothing"
        );
    }

    #[test]
    fn a_search_of_totals_alone_can_still_drop_one() {
        let mut p = plan(
            "Item Class: Rings\nRarity: Rare\nX\nSapphire Ring\n--------\nItem Level: 80\n--------\n{ Prefix Modifier \"a\" }\n+60(50-69) to maximum Life\n{ Suffix Modifier \"b\" }\n+30(26-30)% to Fire Resistance",
        );
        let on = |p: &QueryPlan| -> Vec<String> {
            p.stats
                .iter()
                .filter(|s| s.enabled)
                .map(|s| s.text.clone())
                .collect()
        };
        assert_eq!(
            on(&p),
            ["+30% total Elemental Resistance", "+60 total maximum Life"]
        );
        assert!(!p.drop_lowest_tier().is_empty());
        assert_eq!(on(&p), ["+30% total Elemental Resistance"]);
    }
}
