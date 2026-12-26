//! The backtest: how well the pricer prices real rares.
//!
//! A [`Sample`] is a few thousand real rare listings taken from the trade
//! site at one moment (`poe2-pricer backtest collect`), with the currency
//! rates of that moment. [`replay`] prices each listed item as a check
//! would, but against the rest of the sample instead of the live site: it
//! rebuilds the item's copy text ([`game_text`]), builds the same search
//! ([`crate::query::build`], top mods or all mods), finds the sample's
//! listings that search would match ([`Pool::matching`]), widens to
//! in-person listings and drops the lowest-tier mod as a check does (spec
//! rule 8), "fetches" them in tens until ten sellers, and runs the same
//! summary and estimate ([`crate::price::summarize`]). [`score`] then says
//! how close the estimates came to what each item is listed for.
//!
//! Why replay against the sample and not the live site: a live replay costs
//! one to three searches and a few fetches an item and mode, an hour or
//! more of GGG's limits for a few hundred items, and gives different
//! answers every run. The sample is fetched once (about 60 searches), kept,
//! and replayed in a second as often as tuning needs; the same sample
//! before and after a change is a fair comparison. The cost: the sample is
//! smaller than the market, so searches with many filters find fewer
//! listings than they would live (all-mods searches most of all). Compare
//! modes and changes on the same sample; don't read the coverage as the
//! live site's.
//!
//! What the score measures against: the listing's asking price. The trade
//! site shows asks, not sales, and an ask can be wishful. So no model scores
//! perfectly; what matters is beating the plain baselines ([`baseline`]) and
//! ordering items by worth (the rank correlation).

use std::collections::{HashMap, HashSet};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::config::{Config, ListingStatus};
use crate::matching::MatchedStat;
use crate::price::{Rates, Summary};
use crate::pseudo::{Total, totals};
use crate::query::{self, Defence, DpsKind, QueryOptions, QueryPlan};
use crate::trade::{FetchResult, FetchedItem, ItemDetails, ModGroup, ModText, TradeStatList};
use crate::{category, estimate::SearchFacts, price, versus};

/// Instant buyout finding fewer than this widens to in-person listings
/// (the pricer's `MIN_SECURABLE`, spec rule 8).
const MIN_SECURABLE: usize = 5;
/// A fetch is ten listings (`FETCH_BATCH`); fetching stops at ten sellers
/// (`TARGET_SELLERS`) or a hundred listings (`MAX_LISTINGS`), as a check's.
const FETCH_BATCH: usize = 10;
const TARGET_SELLERS: usize = 10;
const MAX_LISTINGS: usize = 100;

/// Real listings taken at one moment, to replay checks against.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Sample {
    pub league: String,
    /// When it was taken, in seconds since 1970: listings' ages are
    /// counted to here, as a check counts them to "now".
    pub taken_at: u64,
    /// The currency rates then (poe.ninja's), to convert every price.
    pub rates: Option<Rates>,
    pub entries: Vec<Entry>,
    /// The collector's searches already made (category and price
    /// bracket), so a stopped collection carries on where it stopped.
    #[serde(default)]
    pub done: Vec<String>,
}

/// A sample folder's files: the sample (or, for observed listings, only
/// its league, time and rates), and listings kept one a line by the
/// overlay's own checks (`Pricer::observe`).
pub const SAMPLE_FILE: &str = "sample.json";
pub const OBSERVED_FILE: &str = "observed.jsonl";

impl Sample {
    /// Adds listings kept one a line (`observed.jsonl`), each once: a
    /// listing seen by several checks, or seen again after a change of
    /// price, counts once, at its latest.
    pub fn add_lines(&mut self, text: &str) {
        let mut at: HashMap<String, usize> = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.result.id.clone(), i))
            .collect();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let Ok(entry) = serde_json::from_str::<Entry>(line) else {
                continue;
            };
            match at.get(&entry.result.id) {
                Some(&i) => self.entries[i] = entry,
                None => {
                    at.insert(entry.result.id.clone(), self.entries.len());
                    self.entries.push(entry);
                }
            }
        }
    }
}

/// One listing of the sample, with the trade category it was searched as
/// (the fetch answer doesn't say the item's class).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub category: String,
    pub result: FetchResult,
}

impl Sample {
    pub fn now(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(self.taken_at)
    }
}

/// The text the game would copy for a listed item (advanced copy: mod
/// headers with tiers), rebuilt from the fetch answer, so that a sampled
/// item is parsed and searched exactly as one the user copies. `None` for
/// an item it can't stand for (no class for the category).
///
/// What's lost on the way: roll ranges (the site gives the tier's range
/// per mod, not per line, and the parser needs neither) and tags. A hybrid
/// mod's lines come as separate entries naming the same mod; consecutive
/// lines of one mod are put back under one header.
pub fn game_text(category: &str, item: &FetchedItem) -> Option<String> {
    let class = category::class_for(category)?;
    let rarity = item.rarity.as_deref().unwrap_or("Rare");
    Some(copy_text(Some(class), rarity, item))
}

/// [`game_text`] for any listed item, its class and rarity as given: the
/// shop helper's items ([`crate::shop`]) can be stackables or coins, which
/// have no trade category and so no class to name.
pub fn copy_text(class: Option<&str>, rarity: &str, item: &FetchedItem) -> String {
    let mut out: Vec<String> = class
        .map(|c| format!("Item Class: {c}"))
        .into_iter()
        .collect();
    out.push(format!("Rarity: {rarity}"));
    if !item.name.trim().is_empty() {
        out.push(item.name.trim().to_owned());
    }
    out.push(item.type_line.trim().to_owned());
    // Always, as the game does: with no properties to follow, the next line
    // ("Item Level: 81") was read as the item's base, and the trade site
    // refused the search for it (a Prospero's Coin in Ches's shop).
    out.push(SEPARATOR.into());

    let mut section = Vec::new();
    for p in item.properties.iter().filter(|p| !p.values.is_empty()) {
        section.push(property_line(p));
    }
    push_section(&mut out, &mut section);

    let level = item
        .requirements
        .iter()
        .find(|r| crate::trade::plain_text(&r.name) == "Level")
        .and_then(|r| r.values.first())
        .map(|(v, _)| v.clone());
    if let Some(level) = level {
        out.push(format!("Requires: Level {level}"));
        out.push(SEPARATOR.into());
    }
    if !item.sockets.is_empty() {
        out.push(format!(
            "Sockets: {}",
            vec!["S"; item.sockets.len()].join(" ")
        ));
        out.push(SEPARATOR.into());
    }
    if let Some(ilvl) = item.ilvl {
        out.push(format!("Item Level: {ilvl}"));
        out.push(SEPARATOR.into());
    }

    // Enchants and runes carry their kind at the line's end, as the game
    // copies them; implicits and the rest go under headers.
    for (mods, suffix) in [(&item.enchant_mods, "enchant"), (&item.rune_mods, "rune")] {
        section.extend(
            mods.iter()
                .map(|m| format!("{} ({suffix})", crate::trade::plain_text(m.text()))),
        );
        push_section(&mut out, &mut section);
    }
    if !item.implicit_mods.is_empty() {
        section.push("{ Implicit Modifier }".into());
        section.extend(
            item.implicit_mods
                .iter()
                .map(|m| crate::trade::plain_text(m.text())),
        );
        push_section(&mut out, &mut section);
    }
    for (group, mods) in [
        (ModGroup::Fractured, &item.fractured_mods),
        (ModGroup::Explicit, &item.explicit_mods),
        (ModGroup::Desecrated, &item.desecrated_mods),
        (ModGroup::Crafted, &item.crafted_mods),
    ] {
        let mut last: Option<(String, Option<String>)> = None;
        for m in mods {
            let who = mod_identity(m);
            // A hybrid's second line: same mod as the line before.
            if who.0.is_empty() || last.as_ref() != Some(&who) {
                section.push(header(group, &who));
            }
            section.push(crate::trade::plain_text(m.text()));
            last = Some(who);
        }
    }
    push_section(&mut out, &mut section);
    if item.identified == Some(false) {
        out.push("Unidentified".into());
        out.push(SEPARATOR.into());
    }
    if item.corrupted {
        out.push("Corrupted".into());
        out.push(SEPARATOR.into());
    }
    if out.last().map(String::as_str) == Some(SEPARATOR) {
        out.pop();
    }
    out.join("\n")
}

const SEPARATOR: &str = "--------";

fn push_section(out: &mut Vec<String>, section: &mut Vec<String>) {
    if section.is_empty() {
        return;
    }
    if out.last().map(String::as_str) != Some(SEPARATOR) {
        out.push(SEPARATOR.into());
    }
    out.append(section);
    out.push(SEPARATOR.into());
}

/// A property as the game copies it. The site gives elemental damage as one
/// property with a value per element, told apart by display type (4 fire,
/// 5 cold, 6 lightning), which the game writes after each range.
fn property_line(p: &crate::trade::Property) -> String {
    let name = crate::trade::plain_text(&p.name);
    if name == "Elemental Damage" {
        let values: Vec<String> = p
            .values
            .iter()
            .map(|(v, kind)| match kind.as_u64() {
                Some(4) => format!("{v} (fire)"),
                Some(5) => format!("{v} (cold)"),
                Some(6) => format!("{v} (lightning)"),
                _ => v.clone(),
            })
            .collect();
        return format!("{name}: {}", values.join(", "));
    }
    p.text()
}

/// The mod behind a line: its name and tier (`P8`), empty for a plain line.
fn mod_identity(m: &ModText) -> (String, Option<String>) {
    match m {
        ModText::Text(_) => (String::new(), None),
        ModText::Rich { mods, .. } => mods
            .first()
            .map(|i| (i.name.clone(), i.tier.clone()))
            .unwrap_or_default(),
    }
}

/// `{ Fractured Prefix Modifier "Name" (Tier: 3) }`. The site's tier is
/// `P3` or `S3`; a mod without one (an essence's) is written without it,
/// as the game does.
fn header(group: ModGroup, (name, tier): &(String, Option<String>)) -> String {
    let kind = match group {
        ModGroup::Fractured => "Fractured ",
        ModGroup::Desecrated => "Desecrated ",
        ModGroup::Crafted => "Crafted ",
        _ => "",
    };
    let (affix, number) = match tier.as_deref() {
        Some(t) if t.starts_with('P') => ("Prefix", t[1..].parse::<u32>().ok()),
        Some(t) if t.starts_with('S') => ("Suffix", t[1..].parse::<u32>().ok()),
        // No tier given: the site still says which side by the name's form
        // ("of ..." is a suffix), which is all the parser needs.
        _ if name.starts_with("of ") => ("Suffix", None),
        _ => ("Prefix", None),
    };
    let name = if name.is_empty() {
        String::new()
    } else {
        format!(" \"{name}\"")
    };
    match number {
        Some(n) => format!("{{ {kind}{affix} Modifier{name} (Tier: {n}) }}"),
        None => format!("{{ {kind}{affix} Modifier{name} }}"),
    }
}

/// A sampled listing ready to be matched against searches: its mods
/// matched to stats once, not once per search.
struct Candidate<'a> {
    entry: &'a Entry,
    details: ItemDetails,
    stats: Vec<MatchedStat>,
    totals: Vec<Total>,
    /// Its price in the rates' primary currency.
    value: Option<f64>,
    instant: bool,
}

impl Candidate<'_> {
    /// Its value for a stat key, as the site compares it: a pseudo total,
    /// or every roll of the stat summed (`versus::compare` does the same).
    fn stat(&self, key: &str) -> Option<f64> {
        if key.starts_with("pseudo.") {
            return self
                .totals
                .iter()
                .find(|t| t.rule.id == key)
                .map(|t| t.value);
        }
        let values: Vec<f64> = self
            .stats
            .iter()
            .filter(|m| m.trade_ids.iter().any(|t| versus::stat_key(t) == key))
            .filter_map(|m| m.value)
            .collect();
        (!values.is_empty()).then(|| values.iter().sum())
    }
}

/// The sample's listings, matched once, by category.
pub struct Pool<'a> {
    by_category: HashMap<&'a str, Vec<Candidate<'a>>>,
}

impl<'a> Pool<'a> {
    pub fn new(sample: &'a Sample) -> Self {
        let mut by_category: HashMap<&str, Vec<Candidate>> = HashMap::new();
        for entry in &sample.entries {
            let details = entry.result.item.details();
            let stats = versus::listing_stats(&details);
            let totals = totals(&stats);
            let value = entry.result.listing.price.as_ref().and_then(|p| {
                sample
                    .rates
                    .as_ref()
                    .and_then(|r| r.to_primary(p.amount, &p.currency))
            });
            by_category
                .entry(entry.category.as_str())
                .or_default()
                .push(Candidate {
                    entry,
                    details,
                    stats,
                    totals,
                    value,
                    instant: entry.result.listing.fee.is_some(),
                });
        }
        // The site sorts by price: cheapest first, unpriceable last.
        for list in by_category.values_mut() {
            list.sort_by(|a, b| {
                a.value
                    .unwrap_or(f64::INFINITY)
                    .total_cmp(&b.value.unwrap_or(f64::INFINITY))
            });
        }
        Self { by_category }
    }

    /// The listings `plan` would find, cheapest first, leaving out the item
    /// itself and every listing of its seller. (A seller often lists alike
    /// items at one price: counting them would let the item's own ask leak
    /// into its estimate.)
    fn matching(&self, plan: &QueryPlan, own: &Entry) -> Vec<&Candidate<'a>> {
        let seller = &own.result.listing.account.name;
        let Some(list) = plan
            .category
            .as_deref()
            .and_then(|c| self.by_category.get(c))
        else {
            return Vec::new();
        };
        list.iter()
            .filter(|c| c.entry.result.id != own.result.id)
            .filter(|c| seller.is_empty() || &c.entry.result.listing.account.name != seller)
            .filter(|c| plan.status != ListingStatus::Securable || c.instant)
            .filter(|c| matches(plan, c))
            .collect()
    }
}

/// Whether the trade site would return a listing for `plan`: every enabled
/// filter of the search, checked as the site checks it.
fn matches(plan: &QueryPlan, c: &Candidate) -> bool {
    let item = &c.entry.result.item;
    if let Some(base) = &plan.base_type
        && base.as_str() != item.base_type.trim()
        && base.as_str() != item.type_line.trim()
    {
        return false;
    }
    if let Some(corrupted) = plan.corrupted.filter(|f| f.enabled)
        && corrupted.value != item.corrupted
    {
        return false;
    }
    if let Some(ilvl) = plan.item_level.filter(|f| f.enabled)
        && item.ilvl.unwrap_or(0) < ilvl.min
    {
        return false;
    }
    if let Some(sockets) = plan.rune_sockets.filter(|f| f.enabled)
        && (item.sockets.len() as u32) < sockets.min
    {
        return false;
    }
    for d in plan.dps.iter().filter(|d| d.enabled) {
        let theirs = match d.kind {
            DpsKind::Pdps => c.details.pdps,
            DpsKind::Edps => c.details.edps,
        };
        if theirs.unwrap_or(0.0) < d.min {
            return false;
        }
    }
    for d in plan.defences.iter().filter(|d| d.enabled) {
        let theirs = match d.kind {
            Defence::Armour => c.details.ar,
            Defence::Evasion => c.details.ev,
            Defence::EnergyShield => c.details.es,
        };
        if theirs.unwrap_or(0.0) < d.min {
            return false;
        }
    }
    plan.stats
        .iter()
        .filter(|s| s.enabled && s.searchable())
        .all(|s| {
            // Several ids mean "any of them" (a count group of one).
            s.trade_ids.iter().any(|id| {
                let Some(theirs) = c.stat(versus::stat_key(id)) else {
                    return false;
                };
                s.min.is_none_or(|min| theirs >= min - 1e-9)
                    && s.max.is_none_or(|max| theirs <= max + 1e-9)
            })
        })
}

/// Which mods a replayed check searches by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// The top-mods pick ([`crate::quick`]), the default since PR 139.
    Top,
    /// Every mod that isn't filler.
    All,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Top => "top mods",
            Self::All => "all mods",
        }
    }
}

/// One replayed check.
#[derive(Debug, Clone, Serialize)]
pub struct Outcome {
    pub id: String,
    pub category: String,
    pub title: String,
    /// What the item is listed for, in the primary currency.
    pub ask: f64,
    /// The estimate's fair and fast prices, in the primary currency.
    pub fair: Option<f64>,
    pub fast: Option<f64>,
    /// How many searches the check took (1 to 3).
    pub searches: u8,
    /// How many listings the last search matched.
    pub matched: usize,
    pub sellers: usize,
    pub widened: bool,
    pub relaxed: bool,
    pub worthless: bool,
    /// The item itself is on instant buyout (its ask is firmer).
    pub instant: bool,
    /// How many stat filters the search used (after any drop).
    pub filters: usize,
}

/// Replays a check for every priced item of the sample. `config` is the
/// user's settings (stat range, listing status...); `mode` overrides its
/// `quick_mods`.
pub fn replay(
    sample: &Sample,
    trade_stats: Option<&TradeStatList>,
    config: &Config,
    mode: Mode,
) -> Vec<Outcome> {
    let pool = Pool::new(sample);
    let mut options = QueryOptions::from_config(config, trade_stats);
    options.quick_mods = mode == Mode::Top;
    let now = sample.now();
    let rates = sample.rates.as_ref();
    let mut out = Vec::new();
    for entry in &sample.entries {
        let Some(ask) = entry
            .result
            .listing
            .price
            .as_ref()
            .and_then(|p| rates.and_then(|r| r.to_primary(p.amount, &p.currency)))
        else {
            continue;
        };
        let Some(text) = game_text(&entry.category, &entry.result.item) else {
            continue;
        };
        let Ok(item) = crate::parse(&text) else {
            continue;
        };
        let mut plan = query::build(&item, &options);
        // Only stats this sample can tell: the search's category must be
        // the one sampled, or nothing would match.
        if plan.category.as_deref() != Some(entry.category.as_str()) {
            continue;
        }
        let (found, searches, widened, relaxed) = search(&pool, &mut plan, entry);
        let fetched = fetch(&found, plan.collapse);
        let results: Vec<FetchResult> = fetched.iter().map(|c| c.entry.result.clone()).collect();
        let summary: Summary = price::summarize(
            &results,
            found.len() as u64,
            false,
            rates,
            &config.display_currency,
            now,
            SearchFacts {
                plan: Some(&plan),
                widened,
                relaxed,
            },
        );
        let estimate = summary.estimate.as_ref();
        let to_primary =
            |m: &crate::price::Money| rates.and_then(|r| r.to_primary(m.amount, &m.currency));
        out.push(Outcome {
            id: entry.result.id.clone(),
            category: entry.category.clone(),
            title: entry.result.item.details().title,
            ask,
            fair: estimate.and_then(|e| to_primary(&e.fair)),
            fast: estimate.and_then(|e| to_primary(&e.fast)),
            searches,
            matched: found.len(),
            sellers: estimate.map_or(0, |e| e.sellers),
            widened,
            relaxed,
            worthless: summary.worthless,
            instant: entry.result.listing.fee.is_some(),
            filters: plan
                .stats
                .iter()
                .filter(|s| s.enabled && s.searchable())
                .count()
                + plan.dps.iter().filter(|d| d.enabled).count()
                + plan.defences.iter().filter(|d| d.enabled).count(),
        });
    }
    out
}

/// A check's searches, as the pricer runs them (`Pricer::search_in`): the
/// plan; again as `available` when instant buyout finds too few; again
/// without the lowest-tier mod when nothing matches.
fn search<'p, 'a>(
    pool: &'p Pool<'a>,
    plan: &mut QueryPlan,
    own: &Entry,
) -> (Vec<&'p Candidate<'a>>, u8, bool, bool) {
    let mut found = pool.matching(plan, own);
    let mut searches = 1;
    let widened = plan.status == ListingStatus::Securable && found.len() < MIN_SECURABLE;
    if widened {
        plan.status = ListingStatus::Available;
        found = pool.matching(plan, own);
        searches += 1;
    }
    let mut relaxed = false;
    if found.is_empty() && !plan.drop_lowest_tier().is_empty() {
        found = pool.matching(plan, own);
        searches += 1;
        relaxed = true;
    }
    (found, searches, widened, relaxed)
}

/// What a check fetches of what its search found: tens, in order, until
/// ten sellers or a hundred listings. With `collapse` the site sends one
/// listing a seller, and `found` here is all of them, so dedupe first.
fn fetch<'p, 'a>(found: &[&'p Candidate<'a>], collapse: bool) -> Vec<&'p Candidate<'a>> {
    let mut seen = HashSet::new();
    let found: Vec<&Candidate> = found
        .iter()
        .copied()
        .filter(|c| !collapse || seen.insert(c.entry.result.listing.account.name.as_str()))
        .collect();
    let mut out = Vec::new();
    let mut sellers = HashSet::new();
    for batch in found.chunks(FETCH_BATCH) {
        if out.len() >= MAX_LISTINGS || sellers.len() >= TARGET_SELLERS {
            break;
        }
        for c in batch {
            sellers.insert(c.entry.result.listing.account.name.as_str());
            out.push(*c);
        }
    }
    out
}

/// What one mod wording does to asking prices in one category, beside
/// the rating the top-mods pick gives it ([`crate::quick`]). The ratings
/// are the user's to tune (Ches, 2026-12-19: never changed automatically),
/// so this is evidence to read, not a fit: a mod whose items ask far more
/// than the rest but rates low (or the reverse) is worth a look.
#[derive(Debug, Clone, Serialize)]
pub struct ModEvidence {
    pub category: String,
    /// The mod's lines without their rolls: "+# to maximum Life".
    pub wording: String,
    /// Priced items of the category with the mod.
    pub items: usize,
    /// Median ask with it and without it, in the primary currency.
    pub with: f64,
    pub without: f64,
    /// `with / without`: above 1, items with the mod ask more.
    pub lift: f64,
    /// Median ask with it at tier 1 or 2 over with it at a lower tier,
    /// when both have at least [`TIER_MIN`] items: does the tier matter?
    pub top_tier_lift: Option<f64>,
    /// The rating table's worth for it at its best tier, 0 to 10.
    pub rating: f64,
}

/// The fewest items a mod needs for its evidence to be listed.
pub const EVIDENCE_MIN: usize = 8;
/// The fewest items on each side of a tier comparison.
const TIER_MIN: usize = 4;

/// A sampled item, parsed, with its ask: what the evidence is drawn from.
struct Priced {
    category: String,
    ask: f64,
    item: crate::ParsedItem,
}

fn priced_items(sample: &Sample) -> Vec<Priced> {
    let rates = sample.rates.as_ref();
    sample
        .entries
        .iter()
        .filter_map(|e| {
            let p = e.result.listing.price.as_ref()?;
            let ask = rates?.to_primary(p.amount, &p.currency)?;
            let item = crate::parse(&game_text(&e.category, &e.result.item)?).ok()?;
            Some(Priced {
                category: e.category.clone(),
                ask,
                item,
            })
        })
        .collect()
}

/// An item's ask and the tier of one of its mods.
type AskAndTier = (f64, Option<u32>);

/// Every rolled mod's evidence, per category, highest lift first. Only
/// explicit mods (fractured and desecrated ones too): implicits come with
/// the base, runes are socketed.
pub fn mod_evidence(sample: &Sample) -> Vec<ModEvidence> {
    use crate::item::ModKind;
    let items = priced_items(sample);
    // category -> wording -> (ask, tier) of each item with it
    let mut seen: HashMap<&str, HashMap<String, Vec<AskAndTier>>> = HashMap::new();
    let mut asks: HashMap<&str, Vec<f64>> = HashMap::new();
    for p in &items {
        asks.entry(&p.category).or_default().push(p.ask);
        let mut on_item = HashSet::new();
        for m in &p.item.mods {
            if !matches!(
                m.kind,
                ModKind::Explicit | ModKind::Fractured | ModKind::Desecrated
            ) {
                continue;
            }
            let lines: Vec<&str> = m.lines.iter().map(|l| l.text.as_str()).collect();
            let wording = crate::quick::mod_wording(&lines);
            // An item with the mod twice counts once.
            if on_item.insert(wording.clone()) {
                seen.entry(&p.category)
                    .or_default()
                    .entry(wording)
                    .or_default()
                    .push((p.ask, m.tier));
            }
        }
    }
    let mut out = Vec::new();
    for (category, mods) in seen {
        let all = &asks[category];
        for (wording, with) in mods {
            if with.len() < EVIDENCE_MIN || with.len() == all.len() {
                continue;
            }
            // The asks without: all of the category's, less those with
            // (by value: removing one equal ask per item with is exact for
            // the median).
            let mut without = all.clone();
            for (ask, _) in &with {
                if let Some(i) = without.iter().position(|a| a == ask) {
                    without.swap_remove(i);
                }
            }
            let with_asks: Vec<f64> = with.iter().map(|(a, _)| *a).collect();
            let (m_with, m_without) = (median(&with_asks), median(&without));
            let top: Vec<f64> = with
                .iter()
                .filter(|(_, t)| t.is_some_and(|t| t <= 2))
                .map(|(a, _)| *a)
                .collect();
            let lower: Vec<f64> = with
                .iter()
                .filter(|(_, t)| t.is_some_and(|t| t > 2))
                .map(|(a, _)| *a)
                .collect();
            let top_tier_lift = (top.len() >= TIER_MIN && lower.len() >= TIER_MIN)
                .then(|| median(&top) / median(&lower));
            let rating = crate::quick::base_worth(&wording.replace(" / ", "\n"), category);
            out.push(ModEvidence {
                category: category.to_owned(),
                items: with.len(),
                with: m_with,
                without: m_without,
                lift: if m_without > 0.0 {
                    m_with / m_without
                } else {
                    0.0
                },
                top_tier_lift,
                rating,
                wording,
            });
        }
    }
    out.sort_by(|a, b| a.category.cmp(&b.category).then(b.lift.total_cmp(&a.lift)));
    out
}

/// How well single numbers order a category's items by ask (Spearman):
/// the sum of the top-mods ratings (`quick::rated`, the best four), and a
/// weapon's physical and elemental DPS. A rating table that values the
/// right mods orders items about as well as their asks do.
#[derive(Debug, Clone, Serialize)]
pub struct Signals {
    pub category: String,
    pub items: usize,
    /// The best four ratings summed, against the ask.
    pub rating_sum: f64,
    pub pdps: Option<f64>,
    pub edps: Option<f64>,
}

pub fn signals(sample: &Sample) -> Vec<Signals> {
    let items = priced_items(sample);
    let mut categories: Vec<&str> = items.iter().map(|p| p.category.as_str()).collect();
    categories.sort_unstable();
    categories.dedup();
    categories
        .into_iter()
        .map(|category| {
            let of: Vec<&Priced> = items.iter().filter(|p| p.category == category).collect();
            let rating: Vec<(f64, f64)> = of
                .iter()
                .map(|p| {
                    let sum: f64 = crate::quick::rated(&p.item)
                        .iter()
                        .take(4)
                        .map(|r| r.worth)
                        .sum();
                    (sum, p.ask)
                })
                .collect();
            let dps = |pick: fn((f64, f64)) -> f64| -> Option<f64> {
                let pairs: Vec<(f64, f64)> = of
                    .iter()
                    .filter_map(|p| Some((pick(query::weapon_dps(&p.item)?), p.ask)))
                    .collect();
                (pairs.len() >= 3).then(|| spearman(&pairs))
            };
            Signals {
                category: category.to_owned(),
                items: of.len(),
                rating_sum: spearman(&rating),
                pdps: dps(|(p, _)| p),
                edps: dps(|(_, e)| e),
            }
        })
        .collect()
}

/// The evidence as plain text: each category's signals, then its mods.
pub fn evidence_report(signals: &[Signals], mods: &[ModEvidence]) -> String {
    let mut out = String::new();
    for s in signals {
        let opt = |v: Option<f64>| v.map_or("-".to_owned(), |v| format!("{v:.2}"));
        out.push_str(&format!(
            "\n{} ({} items): ordering by ask (Spearman) - rating sum {:.2}, pDPS {}, eDPS {}\n",
            s.category,
            s.items,
            s.rating_sum,
            opt(s.pdps),
            opt(s.edps)
        ));
        out.push_str(&format!(
            "  {:<60} {:>5} {:>6} {:>8} {:>8} {:>8}\n",
            "mod", "items", "rating", "lift", "T1-2 vs", "median"
        ));
        for m in mods.iter().filter(|m| m.category == s.category) {
            let mut wording = m.wording.clone();
            if wording.chars().count() > 60 {
                wording = wording.chars().take(59).collect::<String>() + "…";
            }
            out.push_str(&format!(
                "  {:<60} {:>5} {:>6.1} {:>7.2}x {:>8} {:>8.3}\n",
                wording,
                m.items,
                m.rating,
                m.lift,
                m.top_tier_lift
                    .map_or("-".to_owned(), |l| format!("{l:.2}x")),
                m.with,
            ));
        }
    }
    out
}

/// How close a set of estimates came to the asks.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Score {
    /// Items replayed.
    pub items: usize,
    /// Items that got an estimate.
    pub estimated: usize,
    /// The median of |log2(estimate / ask)|: 1.0 means typically off by 2x.
    pub median_error: f64,
    /// Share of estimated items within 2x of their ask (either way).
    pub within_2x: f64,
    /// Share within 1.5x.
    pub within_1_5x: f64,
    /// The median of log2(estimate / ask): below 0, estimates run low.
    pub bias: f64,
    /// Spearman's rank correlation between estimates and asks: does the
    /// model order items by worth? 1 is perfect order, 0 none.
    pub rank: f64,
    /// Average searches a check took.
    pub searches: f64,
}

/// Scores estimates (`pick` chooses fair or fast) against the asks.
pub fn score(outcomes: &[Outcome], pick: impl Fn(&Outcome) -> Option<f64>) -> Score {
    let pairs: Vec<(f64, f64)> = outcomes
        .iter()
        .filter_map(|o| Some((pick(o).filter(|v| *v > 0.0)?, o.ask)))
        .filter(|&(_, ask)| ask > 0.0)
        .collect();
    let errors: Vec<f64> = pairs.iter().map(|(e, a)| (e / a).log2()).collect();
    let abs: Vec<f64> = errors.iter().map(|e| e.abs()).collect();
    let share = |limit: f64| {
        if abs.is_empty() {
            0.0
        } else {
            abs.iter().filter(|e| **e <= limit + 1e-12).count() as f64 / abs.len() as f64
        }
    };
    Score {
        items: outcomes.len(),
        estimated: pairs.len(),
        median_error: median(&abs),
        within_2x: share(1.0),
        within_1_5x: share(1.5f64.log2()),
        bias: median(&errors),
        rank: spearman(&pairs),
        searches: if outcomes.is_empty() {
            0.0
        } else {
            outcomes.iter().map(|o| f64::from(o.searches)).sum::<f64>() / outcomes.len() as f64
        },
    }
}

/// The plain guess to beat: every item of a category priced at the
/// category's median ask. A model that can't beat this tells nothing the
/// category doesn't. (Not each item's others' median: leaving the item out
/// lowers the guess for dear items and raises it for cheap ones, which
/// orders them backwards and showed a rank of -0.87 on the first sample.
/// One guess a category ranks nothing: 0.)
pub fn baseline(outcomes: &[Outcome]) -> Vec<Outcome> {
    let mut by_category: HashMap<&str, Vec<f64>> = HashMap::new();
    for o in outcomes {
        by_category
            .entry(o.category.as_str())
            .or_default()
            .push(o.ask);
    }
    let guesses: HashMap<&str, f64> = by_category
        .iter()
        .map(|(c, asks)| (*c, median(asks)))
        .collect();
    outcomes
        .iter()
        .map(|o| {
            let guess = guesses.get(o.category.as_str()).copied();
            Outcome {
                fair: guess,
                fast: guess,
                searches: 0,
                ..o.clone()
            }
        })
        .collect()
}

fn median(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let mid = v.len() / 2;
    if v.len() % 2 == 1 {
        v[mid]
    } else {
        (v[mid - 1] + v[mid]) / 2.0
    }
}

/// Ranks, ties sharing their average rank.
fn ranks(values: &[f64]) -> Vec<f64> {
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by(|&a, &b| values[a].total_cmp(&values[b]));
    let mut out = vec![0.0; values.len()];
    let mut i = 0;
    while i < order.len() {
        let mut j = i;
        while j + 1 < order.len() && values[order[j + 1]] == values[order[i]] {
            j += 1;
        }
        let rank = (i + j) as f64 / 2.0;
        for &k in &order[i..=j] {
            out[k] = rank;
        }
        i = j + 1;
    }
    out
}

fn spearman(pairs: &[(f64, f64)]) -> f64 {
    if pairs.len() < 3 {
        return 0.0;
    }
    let a = ranks(&pairs.iter().map(|p| p.0).collect::<Vec<_>>());
    let b = ranks(&pairs.iter().map(|p| p.1).collect::<Vec<_>>());
    let n = a.len() as f64;
    let (ma, mb) = (a.iter().sum::<f64>() / n, b.iter().sum::<f64>() / n);
    let cov: f64 = a.iter().zip(&b).map(|(x, y)| (x - ma) * (y - mb)).sum();
    let va: f64 = a.iter().map(|x| (x - ma).powi(2)).sum();
    let vb: f64 = b.iter().map(|y| (y - mb).powi(2)).sum();
    if va == 0.0 || vb == 0.0 {
        0.0
    } else {
        cov / (va * vb).sqrt()
    }
}

/// The report: for each way of pricing, its score over all items and per
/// category, as a plain-text table. Errors and bias are in doublings
/// (log2), so the table needs no currency.
pub fn report(rows: &[(&str, &[Outcome])]) -> String {
    let mut categories: Vec<&str> = rows
        .iter()
        .flat_map(|(_, o)| o.iter().map(|o| o.category.as_str()))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    categories.sort_unstable();
    let mut out = String::new();
    let line = |out: &mut String, name: &str, group: &str, s: &Score| {
        out.push_str(&format!(
            "{name:<22} {group:<18} {:>5} {:>5.0}% {:>6.2} {:>6.0}% {:>6.0}% {:>+6.2} {:>5.2} {:>5.2}\n",
            s.items,
            pct(s.estimated, s.items),
            s.median_error,
            s.within_2x * 100.0,
            s.within_1_5x * 100.0,
            s.bias,
            s.rank,
            s.searches,
        ));
    };
    out.push_str(&format!(
        "{:<22} {:<18} {:>5} {:>6} {:>6} {:>7} {:>7} {:>6} {:>5} {:>5}\n",
        "model", "category", "items", "est'd", "err", "in 2x", "in 1.5x", "bias", "rank", "srch"
    ));
    for (name, outcomes) in rows {
        line(&mut out, name, "all", &score(outcomes, |o| o.fair));
        for c in &categories {
            let of: Vec<Outcome> = outcomes
                .iter()
                .filter(|o| o.category == *c)
                .cloned()
                .collect();
            if !of.is_empty() {
                line(&mut out, name, c, &score(&of, |o| o.fair));
            }
        }
    }
    out
}

fn pct(part: usize, whole: usize) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 * 100.0 / whole as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorded() -> Vec<FetchResult> {
        let json = include_str!("../../../fixtures/http/trade/fetch_recorded.json");
        let r: crate::trade::FetchResponse = serde_json::from_str(json).unwrap();
        r.result.into_iter().flatten().collect()
    }

    #[test]
    fn a_listing_becomes_copy_text_the_parser_reads_with_tiers() {
        let item = &recorded()[0].item;
        let text = game_text("weapon.dagger", item).unwrap();
        assert!(text.starts_with("Item Class: Daggers\nRarity: Rare\nGrim Sever\nGlass Shank\n"));
        let parsed = crate::parse(&text).unwrap();
        assert!(
            parsed.unparsed_lines.is_empty(),
            "{:?}",
            parsed.unparsed_lines
        );
        assert_eq!(parsed.item_level, Some(10));
        let tiers: Vec<Option<u32>> = parsed.mods.iter().map(|m| m.tier).collect();
        assert_eq!(tiers, [Some(8), Some(10), Some(9), Some(8)]);
        assert_eq!(category::trade_category(&parsed), Some("weapon.dagger"));
    }

    /// Gloves with life and cold resistance, from `seller`, on instant
    /// buyout for `ex` exalted.
    fn gloves(id: &str, seller: &str, ex: f64, life: u32, cold: u32) -> Entry {
        let result = serde_json::json!({
            "id": id,
            "listing": {
                "indexed": "2026-12-18T00:00:00Z",
                "account": {"name": seller, "online": {"league": "L"}},
                "price": {"amount": ex, "currency": "exalted", "type": "~price"},
                "fee": 10
            },
            "item": {
                "name": "Kraken Hold", "typeLine": "Cultist Gauntlets",
                "baseType": "Cultist Gauntlets", "rarity": "Rare", "ilvl": 81,
                "properties": [{"name": "[Armour]", "values": [["200", 0]], "displayMode": 0}],
                "extended": {"ar": 240},
                "requirements": [{"name": "Level", "values": [["70", 0]], "displayMode": 0}],
                "explicitMods": [
                    {"description": format!("+{life} to maximum Life"),
                     "mods": [{"name": "Hale", "tier": "P3"}]},
                    {"description": format!("+{cold}% to [Cold|Cold] Resistance"),
                     "mods": [{"name": "of the Seal", "tier": "S5"}]}
                ]
            }
        });
        Entry {
            category: "armour.gloves".into(),
            result: serde_json::from_value(result).unwrap(),
        }
    }

    fn sample(entries: Vec<Entry>) -> Sample {
        let overview: crate::ninja::ExchangeOverview = serde_json::from_str(
            r#"{"core":{"primary":"divine","rates":{"exalted":400,"chaos":20},
                "items":[{"id":"divine","name":"Divine Orb"},{"id":"exalted","name":"Exalted Orb"}]},
                "lines":[],"items":[]}"#,
        )
        .unwrap();
        Sample {
            league: "L".into(),
            taken_at: 1_797_638_400, // 2026-12-19
            rates: Rates::from_overview(&overview),
            entries,
            done: Vec::new(),
        }
    }

    #[test]
    fn a_replayed_check_prices_from_the_others_and_never_its_own_seller() {
        let mut entries = vec![gloves("me", "Me#1", 20.0, 90, 20)];
        // The seller's own twin, cheap: must not count.
        entries.push(gloves("twin", "Me#1", 1.0, 90, 20));
        for (i, ex) in [12.0, 15.0, 18.0, 22.0, 25.0, 30.0].into_iter().enumerate() {
            entries.push(gloves(&format!("o{i}"), &format!("Other#{i}"), ex, 90, 20));
        }
        let sample = sample(entries);
        let outcomes = replay(&sample, None, &Config::default(), Mode::All);
        let me = outcomes.iter().find(|o| o.id == "me").unwrap();
        assert_eq!(me.searches, 1, "six instant-buyout matches: no widening");
        assert_eq!(me.matched, 6, "the item and its seller's twin left out");
        let fair_ex = me.fair.unwrap() * 400.0;
        assert!((12.0..=30.0).contains(&fair_ex), "{fair_ex}");
        // Every priced item is replayed, and the baseline guesses each
        // from the others' median.
        assert_eq!(outcomes.len(), 8);
        let base = baseline(&outcomes);
        assert!(base.iter().all(|o| o.fair.is_some()));
    }

    #[test]
    fn a_sample_reads_back_as_written() {
        let sample = sample(vec![gloves("a", "A#1", 5.0, 80, 15)]);
        let text = serde_json::to_string(&sample).unwrap();
        let back: Sample = serde_json::from_str(&text).unwrap();
        assert_eq!(back.entries[0].result, sample.entries[0].result);
        assert_eq!(back.rates, sample.rates);
    }

    #[test]
    fn observed_lines_count_each_listing_once_at_its_latest() {
        let line = |e: &Entry| serde_json::to_string(e).unwrap();
        let text = [
            line(&gloves("a", "A#1", 5.0, 80, 15)),
            "not json".to_owned(),
            line(&gloves("b", "B#1", 6.0, 80, 15)),
            line(&gloves("a", "A#1", 4.0, 80, 15)),
        ]
        .join("\n");
        let mut s = sample(Vec::new());
        s.add_lines(&text);
        assert_eq!(s.entries.len(), 2);
        assert_eq!(
            s.entries[0].result.listing.price.as_ref().unwrap().amount,
            4.0
        );
    }

    #[test]
    fn a_mod_on_the_dearer_items_shows_a_lift() {
        let mut entries = Vec::new();
        for i in 0..10 {
            // Life on the dear ones only.
            entries.push(gloves(
                &format!("d{i}"),
                &format!("D#{i}"),
                40.0 + f64::from(i),
                90,
                20,
            ));
            let mut cheap = gloves(
                &format!("c{i}"),
                &format!("C#{i}"),
                2.0 + f64::from(i),
                90,
                20,
            );
            cheap.result.item.explicit_mods.remove(0);
            entries.push(cheap);
        }
        let evidence = mod_evidence(&sample(entries));
        let life = evidence
            .iter()
            .find(|m| m.wording == "+# to maximum Life")
            .unwrap();
        assert_eq!(life.items, 10);
        assert!(life.lift > 5.0, "{}", life.lift);
        assert!((life.rating - 6.5).abs() < 1e-9);
        // On every item: nothing to compare it with, so not listed.
        assert!(!evidence.iter().any(|m| m.wording.contains("Cold")));
    }

    #[test]
    fn spearman_orders_and_ties() {
        assert!((spearman(&[(1.0, 2.0), (2.0, 4.0), (3.0, 9.0)]) - 1.0).abs() < 1e-9);
        assert!((spearman(&[(1.0, 9.0), (2.0, 4.0), (3.0, 2.0)]) + 1.0).abs() < 1e-9);
        assert_eq!(ranks(&[5.0, 1.0, 5.0]), [1.5, 0.0, 1.5]);
    }

    #[test]
    fn errors_are_counted_in_doublings() {
        let o = |ask: f64, fair: Option<f64>| Outcome {
            id: format!("{ask}"),
            category: "x".into(),
            title: String::new(),
            ask,
            fair,
            fast: fair,
            searches: 1,
            matched: 0,
            sellers: 0,
            widened: false,
            relaxed: false,
            worthless: false,
            instant: true,
            filters: 0,
        };
        let s = score(
            &[
                o(1.0, Some(2.0)),
                o(4.0, Some(1.0)),
                o(3.0, Some(3.0)),
                o(1.0, None),
            ],
            |o| o.fair,
        );
        assert_eq!((s.items, s.estimated), (4, 3));
        assert!((s.median_error - 1.0).abs() < 1e-9);
        assert!((s.within_2x - 2.0 / 3.0).abs() < 1e-9);
        assert!((s.bias - 0.0).abs() < 1e-9);
    }
}
