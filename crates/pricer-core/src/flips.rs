//! The flip finder: instant buyouts asking well under what others ask for
//! the same or much the same thing, to buy and sell on (Ches, 2026-12-26).
//! It is the Market window's "Flips" tab, with a note over the game when one
//! is found.
//!
//! This module holds the pure parts: what to look for and in which order
//! ([`HUNTS`], [`targets`], [`Watch::next`]), when a listing is a flip
//! ([`judge`], [`judge_rare`]), and what is kept between runs ([`Watch`]).
//!
//! **Rares first.** A unique has a known price; a rare is priced by eye, and
//! it is there that people get it wrong (Ches, 2026-12-26). So most looks go
//! to rares: one finds the cheapest new listings with several sought-after
//! mods ([`HUNTS`]), keeps the best of them by the app's own ratings
//! (`crate::quick`), and the next looks price those one by one.
//!
//! **How good a rare.** The cheapest of ten thousand rings sell for an
//! exalted each, and nobody makes a divine on those: the first eight looks at
//! the real site (2026-12-26) all went to such rings. No fixed list of rolls
//! gets this right, as prices move all league and the limits are the
//! player's own. So each hunt finds its own strictness ([`Strictness`]):
//! while the cheapest ten ask next to nothing it asks for better rolls, and
//! for lesser ones when hardly any are left.
//!
//! **What a flip is.** What an item is "worth" is an opinion; what the next
//! seller asks is not. A copy bought can be sold just under the next
//! cheapest one, and no higher while that one stands. So the price to sell
//! at is the *next* ask less [`UNDERCUT`]: for a rare, of the listings with
//! its best mods rolled as high or nearly so; for a unique, never above what
//! poe.ninja has for it too (with a few dear sellers left over after a
//! rush, the next ask alone would promise too much). The app's own estimate
//! isn't used: it is often off by half, and a guess that good would send
//! the player travelling for nothing.
//!
//! This also deals with a unique's rolls without having to judge them: the
//! cheapest copies are the worst ones, so a copy far under the others sells
//! at the worst copy's price even if it is one.
//!
//! **What isn't looked for.** Plain bases and consumables: bots travel to
//! those the moment they are listed (Ches, 2026-12-26). Nor anything sold
//! by a seller in person: everything here is an instant buyout, which the
//! seller can't refuse to sell at its price.
//!
//! **What it costs.** One look is one search and one fetch of ten listings,
//! a look every [`EVERY`] seconds at most, only while the game is open and
//! only into room the trade site's limits leave over (as the upgrade watch,
//! `crate::upgrade_watch`), so a price check never waits for it.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::item::ParsedItem;
use crate::ninja::{ExchangeOverview, ItemOverview};
use crate::price::{Money, Rates, thin_traded};
use crate::quick;
use crate::shop::{asked, exalted, is_own, parsed};
use crate::trade::{FetchResult, FetchedItem};
use crate::upgrade_watch::Budget;

/// The kept watch's file, in the cache folder.
pub const FILE: &str = "flips.json";
/// Seconds between two looks. A bargain lasts minutes, so this is faster
/// than the upgrade watch; but 40 looks an hour is 240 of the 600 searches
/// the site allows in six hours (its limits as reported, 2026-12-19), and a
/// fetch every few seconds drew a penalty from limits it doesn't publish.
pub const EVERY: u64 = 90;
/// The same item isn't looked for again within this (seconds).
pub const AGAIN: u64 = 20 * 60;
/// How long a find is listed: longer, and it has most likely been bought.
pub const FIND_KEPT: u64 = 2 * 3600;
/// How long a listing told of (or put away) isn't told of again.
pub const TOLD_KEPT: u64 = 24 * 3600;
/// To sell soon, ask this much of the next cheapest one's price.
pub const UNDERCUT: f64 = 0.95;
/// The least a flip must make, as a share of what it costs: a divine made
/// on fifty is lost again by the next small move of the price.
pub const LEAST_SHARE: f64 = 0.10;
/// The fewest *other* sellers of a unique or gem in the ten listings
/// fetched. Fewer, and "the next ask" is one person's idea of a price.
pub const LEAST_OTHERS: usize = 5;
/// The same for a rare, of sellers whose item isn't clearly better than it
/// ([`BETTER`]): "only when several similar ones are listed for clearly
/// more" (told to Ches, 2026-12-26). Not five, as few rares have five likes.
pub const LEAST_ALIKE: usize = 3;
/// A rare whose mods rate this many times another's is a better item, and
/// its price says nothing of what the lesser one sells for.
const BETTER: f64 = 1.15;
/// The mods that count in a rare's rating: as many as a top-mods search
/// asks for.
const RATED: usize = quick::LIMIT;
/// The least a rare must rate to be priced: the first look's "worth a
/// search" (`crate::triage`).
pub const LEAST_RATING: f64 = 10.0;
/// How many rares one hunt hands on to be priced: each costs a look, and
/// the hunts must come round too.
const HANDED_ON: usize = 3;
/// Fewer than this found, and a hunt is too strict.
const FEW: u64 = 10;
/// A hunt whose cheapest typically ask less than this share of the least
/// profit is among the dross. Not the whole profit: the best of the ten,
/// the ones priced, are worth more than the typical one.
const DROSS: f64 = 0.5;
/// How much each step of strictness adds to the rolls asked for, and how
/// many steps ask for one more of the mods.
const STEP: f64 = 0.12;
const STEPS_A_MOD: u32 = 3;
/// Where the hunts start, and how far they go. At 0 every kind had
/// thousands for an exalted (2026-12-26); at 8 the rolls are nearly twice
/// [`HUNTS`]', past the best there are.
const START: u32 = 2;
const STRICTEST: u32 = 8;
/// How long a rare waits its turn before it is let go: bought by then, or
/// found again by the next hunt.
const WAIT: u64 = 3600;
/// One look in this many is for a unique or a gem.
const NAMED_TURN: u64 = 5;
/// The dearer ones shown beside a find.
const SHOWN: usize = 3;
/// The fewest listings poe.ninja must have seen of a unique: something
/// hardly anyone sells, hardly anyone buys.
pub const LEAST_LISTINGS: u32 = 20;
/// The deepest discount worth looking for: an item is only searched for
/// when a copy at this share of its price would be within the spending
/// limit. And it must be worth at least [`LEAST_WORTH`] times the least
/// profit, as nobody lists one at half price for less to be made.
const DEEP_DISCOUNT: f64 = 0.6;
const LEAST_WORTH: f64 = 2.0;
/// The unique overviews looked at. Not tablets, relics and charms: they are
/// used up or bought by the handful, which is the bots' trade.
pub const UNIQUE_KINDS: [&str; 4] = [
    "UniqueWeapons",
    "UniqueArmours",
    "UniqueAccessories",
    "UniqueJewels",
];
/// The gems looked at: lineage supports, which the currency exchange takes
/// too, so poe.ninja's price for one is what it sells for at once.
pub const GEM_KIND: &str = "LineageSupportGems";

/// A sought-after mod in a hunt: the trade site's id and the least roll.
type Want = (&'static str, f64);

const LIFE: &str = "pseudo.pseudo_total_life";
const MOVEMENT_SPEED: &str = "explicit.stat_2250533757";
/// The most movement speed boots roll: asking for more would drop the best.
const TOP_SPEED: f64 = 35.0;
const RESISTANCE: &str = "pseudo.pseudo_total_elemental_resistance";
const CHAOS: &str = "pseudo.pseudo_total_chaos_resistance";
const RARITY: &str = "explicit.stat_3917489142";
const SPIRIT: &str = "explicit.stat_3981240776";
const ATTACK_SPEED: &str = "explicit.stat_681332047";
const CAST_SPEED: &str = "explicit.stat_2891184298";
const SPELL_DAMAGE: &str = "explicit.stat_2974417149";
const CRIT_DAMAGE: &str = "explicit.stat_3556824919";
const CRIT_CHANCE: &str = "explicit.stat_587431675";
const FLAT_PHYSICAL: &str = "explicit.stat_3032590688";
const ENERGY_SHIELD: &str = "explicit.stat_3489782002";
const SPELL_LEVELS: &str = "explicit.stat_124131830";
const MELEE_LEVELS: &str = "explicit.stat_9187492";
const PROJECTILE_LEVELS: &str = "explicit.stat_1202301673";
const MINION_LEVELS: &str = "explicit.stat_2162097452";

/// One kind of rare to look for bargains among.
#[derive(Debug, PartialEq)]
pub struct Hunt {
    /// The trade site's category.
    pub category: &'static str,
    /// At least `need` of these.
    pub wants: &'static [Want],
    pub need: u32,
    /// The least physical DPS (0: not asked for): a weapon for attacks is
    /// bought for that above all.
    pub pdps: f64,
}

const fn gear(category: &'static str, wants: &'static [Want], need: u32) -> Hunt {
    Hunt {
        category,
        wants,
        need,
        pdps: 0.0,
    }
}

const fn weapon(category: &'static str, pdps: f64) -> Hunt {
    Hunt {
        category,
        wants: &[],
        need: 0,
        pdps,
    }
}

/// What rares are looked for. The mods are the ones the ratings
/// (`quick::WORTHS`) put highest on each kind of gear, the rolls about a
/// third-tier one: a judgement, and only where a hunt starts from
/// ([`Strictness`]). What they are worth is never read from here.
pub const HUNTS: &[Hunt] = &[
    gear(
        "accessory.ring",
        &[
            (LIFE, 70.0),
            (RESISTANCE, 60.0),
            (CHAOS, 13.0),
            (RARITY, 15.0),
            (CAST_SPEED, 12.0),
            (FLAT_PHYSICAL, 8.0),
            (ENERGY_SHIELD, 40.0),
        ],
        3,
    ),
    gear(
        "accessory.amulet",
        &[
            (LIFE, 70.0),
            (RESISTANCE, 50.0),
            (SPIRIT, 30.0),
            (RARITY, 15.0),
            (CRIT_DAMAGE, 25.0),
            (CAST_SPEED, 12.0),
            (SPELL_LEVELS, 2.0),
            (MELEE_LEVELS, 2.0),
            (PROJECTILE_LEVELS, 2.0),
            (MINION_LEVELS, 2.0),
        ],
        3,
    ),
    gear(
        "accessory.belt",
        &[(LIFE, 100.0), (RESISTANCE, 70.0), (CHAOS, 13.0)],
        3,
    ),
    gear(
        "armour.gloves",
        &[
            (LIFE, 80.0),
            (RESISTANCE, 60.0),
            (CHAOS, 13.0),
            (ATTACK_SPEED, 10.0),
            (FLAT_PHYSICAL, 8.0),
            (MELEE_LEVELS, 2.0),
            (RARITY, 15.0),
        ],
        3,
    ),
    gear(
        "armour.boots",
        &[
            (MOVEMENT_SPEED, 30.0),
            (LIFE, 80.0),
            (RESISTANCE, 60.0),
            (CHAOS, 13.0),
            (RARITY, 15.0),
        ],
        3,
    ),
    gear(
        "armour.helmet",
        &[
            (LIFE, 80.0),
            (RESISTANCE, 60.0),
            (CHAOS, 13.0),
            (RARITY, 15.0),
            (MINION_LEVELS, 2.0),
        ],
        3,
    ),
    gear(
        "armour.chest",
        &[
            (LIFE, 100.0),
            (RESISTANCE, 70.0),
            (CHAOS, 13.0),
            (SPIRIT, 40.0),
        ],
        3,
    ),
    gear(
        "armour.focus",
        &[
            (SPELL_LEVELS, 1.0),
            (SPELL_DAMAGE, 50.0),
            (CAST_SPEED, 12.0),
            (ENERGY_SHIELD, 40.0),
            (RESISTANCE, 40.0),
        ],
        3,
    ),
    gear(
        "armour.quiver",
        &[
            (PROJECTILE_LEVELS, 1.0),
            (ATTACK_SPEED, 8.0),
            (CRIT_DAMAGE, 20.0),
            (CRIT_CHANCE, 20.0),
            (FLAT_PHYSICAL, 8.0),
        ],
        3,
    ),
    gear(
        "weapon.wand",
        &[
            (SPELL_LEVELS, 3.0),
            (SPELL_DAMAGE, 70.0),
            (CAST_SPEED, 20.0),
        ],
        2,
    ),
    gear(
        "weapon.staff",
        &[
            (SPELL_LEVELS, 4.0),
            (SPELL_DAMAGE, 120.0),
            (CAST_SPEED, 30.0),
        ],
        2,
    ),
    weapon("weapon.dagger", 250.0),
    weapon("weapon.claw", 250.0),
    weapon("weapon.spear", 300.0),
    weapon("weapon.onesword", 300.0),
    weapon("weapon.twosword", 450.0),
    weapon("weapon.bow", 350.0),
    weapon("weapon.crossbow", 450.0),
    weapon("weapon.warstaff", 400.0),
];

impl Hunt {
    /// The search: the cheapest instant buyouts of the last three days up
    /// to `spend` exalted. Three days, as a niche piece may sit a while at
    /// a bad price (Ches, 2026-12-26); no longer, as then everybody who
    /// knows better has passed it over. `level`: how strict
    /// ([`Strictness`]).
    pub fn search(&self, spend: f64, level: u32) -> Value {
        let harder = 1.0 + STEP * f64::from(level);
        let need = (self.need + level / STEPS_A_MOD).min(self.wants.len() as u32);
        let filters: Vec<Value> = self
            .wants
            .iter()
            .map(|(id, min)| {
                let mut min = min * harder;
                if *id == MOVEMENT_SPEED {
                    min = min.min(TOP_SPEED);
                }
                // To a tenth, as nobody reads 86.80000000000001.
                json!({ "id": id, "value": { "min": (min * 10.0).round() / 10.0 } })
            })
            .collect();
        let stats = if filters.is_empty() {
            json!([{ "type": "and", "filters": [] }])
        } else {
            json!([{ "type": "count", "value": { "min": need }, "filters": filters }])
        };
        let mut query = json!({
            "status": { "option": "securable" },
            "stats": stats,
            "filters": {
                "type_filters": { "filters": {
                    "category": { "option": self.category },
                    "rarity": { "option": "rare" },
                } },
                "misc_filters": { "filters": {
                    "corrupted": { "option": "false" },
                    "mirrored": { "option": "false" },
                } },
                "trade_filters": { "filters": {
                    "collapse": { "option": "true" },
                    "indexed": { "option": "3days" },
                    // No currency named: the site takes it as exalted and
                    // converts the others.
                    "price": { "max": spend.floor().max(1.0) },
                } },
            },
        });
        if self.pdps > 0.0 {
            query["filters"]["equipment_filters"] =
                json!({ "filters": { "pdps": { "min": (self.pdps * harder).round() } } });
        }
        json!({ "query": query, "sort": { "price": "asc" } })
    }
}

/// What a hunt's search found.
#[derive(Debug, Clone, Copy)]
pub struct Hunted<'a> {
    /// Those fetched.
    pub listings: &'a [FetchResult],
    /// They are the very cheapest: none was passed over as rated before,
    /// so their prices say what this strictness starts at.
    pub cheapest: bool,
    /// How many there are.
    pub total: u64,
}

/// How strict one kind's hunts are, found by trying.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Strictness {
    level: u32,
    /// The highest worth trying: one above it found hardly any, and without
    /// this the hunt would go back and forth between the two for ever.
    most: u32,
}

impl Default for Strictness {
    fn default() -> Self {
        Strictness {
            level: START,
            most: STRICTEST,
        }
    }
}

/// A rare a hunt found good for its price, waiting to be priced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    pub listing: FetchResult,
    /// The ratings of its best mods together ([`rating`]).
    pub rating: f64,
    /// What it might make, in exalted, by what the others of its hunt ask
    /// ([`Watch::hunted`]): only for whose turn is first.
    #[serde(default)]
    pub guess: f64,
    /// When it was found (unix seconds).
    pub at: u64,
}

/// A rare's best mods' ratings together, and the item as the app reads one;
/// `None` for one that can't be sold on as it is or isn't read.
pub fn rating(item: &FetchedItem) -> Option<(ParsedItem, f64)> {
    if item.corrupted || item.mirrored || item.identified == Some(false) {
        return None;
    }
    let read = parsed(item)?;
    let sum = quick::rated(&read)
        .iter()
        .take(RATED)
        .filter(|r| r.worth >= quick::FLOOR)
        .map(|r| r.worth)
        .sum();
    Some((read, sum))
}

/// What one look is for.
#[derive(Debug, Clone, PartialEq)]
pub enum Look {
    /// Cheap rares of a kind, to pick candidates from.
    Hunt(&'static Hunt),
    /// What others ask for a rare like this one.
    Rare(Box<Candidate>),
    /// A unique or gem by its name.
    Named(Target),
}

/// A unique or gem worth looking for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub name: String,
    /// A unique's base; `None` for a gem.
    pub base: Option<String>,
    /// poe.ninja's price, in exalted.
    pub worth: f64,
    /// How many poe.ninja saw for sale (0 for a gem: it doesn't say).
    pub listings: u32,
}

impl Target {
    pub fn is_gem(&self) -> bool {
        self.base.is_none()
    }

    fn key(&self) -> String {
        format!("{}|{}", self.name, self.base.as_deref().unwrap_or(""))
    }

    /// The search: instant buyouts, one listing a seller (or one seller's
    /// five copies would be "the next asks"), cheapest first. Not corrupted
    /// or mirrored ones: those are priced apart, and lower.
    pub fn search(&self) -> Value {
        let mut query = json!({
            "status": { "option": "securable" },
            "stats": [{ "type": "and", "filters": [] }],
            "filters": {
                "misc_filters": { "filters": {
                    "corrupted": { "option": "false" },
                    "mirrored": { "option": "false" },
                } },
                "trade_filters": { "filters": { "collapse": { "option": "true" } } },
            },
        });
        match &self.base {
            Some(base) => {
                query["name"] = json!(self.name);
                query["type"] = json!(base);
            }
            None => query["type"] = json!(self.name),
        }
        json!({ "query": query, "sort": { "price": "asc" } })
    }
}

/// What the player is after, in exalted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// The most one item may cost.
    pub spend: f64,
    /// The least one must make.
    pub profit: f64,
}

impl Limits {
    /// The config's texts by these rates; `None` with either not set.
    pub fn new(spend: &str, profit: &str, rates: &Rates) -> Option<Limits> {
        let of = |text: &str| exalted(&Budget::parse(text)?.0, rates);
        Some(Limits {
            spend: of(spend)?,
            profit: of(profit)?,
        })
    }
}

/// Everything worth looking for within `limits`, the most listed first: the
/// more people sell a thing, the oftener one of them gets its price wrong,
/// and the sooner a copy sells again.
pub fn targets(
    uniques: &[ItemOverview],
    gems: Option<&ExchangeOverview>,
    rates: &Rates,
    limits: Limits,
) -> Vec<Target> {
    let wanted =
        |worth: f64| worth >= LEAST_WORTH * limits.profit && worth * DEEP_DISCOUNT <= limits.spend;
    let in_exalted = |value: f64, currency: &str| {
        exalted(
            &Money {
                amount: value,
                currency: currency.to_owned(),
            },
            rates,
        )
        .filter(|v| v.is_finite() && *v > 0.0)
    };
    // One target a name and base. poe.ninja splits some by their variant,
    // which the search can't: the cheapest is what a copy surely brings.
    let mut found: BTreeMap<String, Target> = BTreeMap::new();
    for o in uniques {
        for l in &o.lines {
            let listings = l.listing_count.unwrap_or(0);
            if l.corrupted == Some(true) || l.name.is_empty() || l.base_type.is_empty() {
                continue;
            }
            let Some(worth) = in_exalted(l.primary_value, &o.core.primary) else {
                continue;
            };
            let t = Target {
                name: l.name.clone(),
                base: Some(l.base_type.clone()),
                worth,
                listings,
            };
            found
                .entry(t.key())
                .and_modify(|kept| {
                    kept.worth = kept.worth.min(worth);
                    kept.listings += listings;
                })
                .or_insert(t);
        }
    }
    found.retain(|_, t| t.listings >= LEAST_LISTINGS);
    if let Some(o) = gems {
        for item in &o.items {
            let Some(line) = o.lines.iter().find(|l| l.id == item.id) else {
                continue;
            };
            // Hardly traded: its price is a few old trades.
            if thin_traded(line.volume_primary_value, line.primary_value).is_some() {
                continue;
            }
            if let Some(worth) = in_exalted(line.primary_value, &o.core.primary) {
                let t = Target {
                    name: item.name.clone(),
                    base: None,
                    worth,
                    listings: 0,
                };
                found.insert(t.key(), t);
            }
        }
    }
    let mut out: Vec<Target> = found.into_values().filter(|t| wanted(t.worth)).collect();
    out.sort_by(|a, b| {
        b.listings
            .cmp(&a.listings)
            .then_with(|| b.worth.total_cmp(&a.worth))
    });
    out
}

/// A flip for sale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Find {
    pub listing: FetchResult,
    pub name: String,
    /// The next cheapest ones: what the player judges the find by.
    pub others: Vec<FetchResult>,
    /// What it makes in exalted, for ranking; and as shown.
    pub gain: f64,
    pub profit: Money,
    /// What to ask for it.
    pub resale: Money,
    /// What the next cheapest one asks.
    pub next: Money,
    /// Sold on the currency exchange rather than from the shop.
    #[serde(default)]
    pub exchange: bool,
    /// How many the search found, and its page on the trade site.
    pub for_sale: u64,
    pub url: String,
    /// When it was found (unix seconds).
    pub at: u64,
    /// Seen by the player: it no longer counts on the menu.
    #[serde(default)]
    pub seen: bool,
}

impl Find {
    pub fn price(&self) -> Option<Money> {
        self.listing.listing.price.as_ref().map(|p| Money {
            amount: p.amount,
            currency: p.currency.clone(),
        })
    }
}

/// How a look is judged, whatever it was for.
#[derive(Debug, Clone, Copy)]
pub struct Rules<'a> {
    pub limits: Limits,
    /// The player's account when known: their own listing is no bargain.
    pub own: Option<&'a str>,
    pub rates: &'a Rates,
    /// The display currency.
    pub display: &'a str,
    /// Unix seconds.
    pub now: u64,
}

/// The listings with a price, in exalted, cheapest first. Not trusted to
/// come sorted: the site ranks currencies by its own rates.
fn by_ask<'a>(listings: &'a [FetchResult], rates: &Rates) -> Vec<(f64, &'a FetchResult)> {
    let mut asks: Vec<(f64, &FetchResult)> = listings
        .iter()
        .filter_map(|l| Some((asked(l.listing.price.as_ref()?, rates)?, l)))
        .filter(|(ask, _)| ask.is_finite() && *ask > 0.0)
        .collect();
    asks.sort_by(|a, b| a.0.total_cmp(&b.0));
    asks
}

fn seller(l: &FetchResult) -> &str {
    &l.listing.account.name
}

/// Whether a listing can be bought and sold on. The search asked for all of
/// this; an answer that isn't it (the site ignoring a filter) mustn't send
/// the player to a hideout.
fn buyable(l: &FetchResult, own: Option<&str>) -> bool {
    crate::hideout::can_travel(l)
        && !l.item.corrupted
        && !l.item.mirrored
        && !own.is_some_and(|a| is_own(l, a))
}

impl Rules<'_> {
    /// `best`, asking `ask`, as a find if it can be sold on at a profit
    /// beside `others` (cheapest first, none of its own seller's). `top`:
    /// the most it sells for whatever they ask.
    fn deal(
        &self,
        name: String,
        (ask, best): (f64, &FetchResult),
        others: &[(f64, &FetchResult)],
        top: f64,
        exchange: bool,
        (for_sale, url): (u64, &str),
    ) -> Option<Find> {
        let next = others.first()?.0;
        let resale = (next * UNDERCUT).min(top);
        let gain = resale - ask;
        if ask > self.limits.spend || gain < self.limits.profit || gain < ask * LEAST_SHARE {
            return None;
        }
        let show = |v: f64| {
            self.rates
                .show(self.rates.to_primary(v, "exalted")?, self.display)
        };
        Some(Find {
            listing: best.clone(),
            name,
            others: others
                .iter()
                .take(SHOWN)
                .map(|(_, l)| (*l).clone())
                .collect(),
            gain,
            profit: show(gain)?,
            resale: show(resale)?,
            next: show(next)?,
            exchange,
            for_sale,
            url: url.to_owned(),
            at: self.now,
            seen: false,
        })
    }
}

/// The flip among the `listings` of a unique or gem, if the cheapest is one.
///
/// Only the cheapest: the second one's next ask is the third's, but while
/// the cheapest stands nobody buys the second for more. Once it is bought,
/// the next look judges the second in its place.
pub fn judge(
    target: &Target,
    listings: &[FetchResult],
    total: u64,
    rules: &Rules,
    url: &str,
) -> Option<Find> {
    let asks = by_ask(listings, rules.rates);
    let (&best, rest) = asks.split_first()?;
    if !buyable(best.1, rules.own) {
        return None;
    }
    let others: Vec<_> = rest
        .iter()
        .copied()
        .filter(|(_, l)| seller(l) != seller(best.1))
        .collect();
    let sellers: BTreeSet<&str> = others.iter().map(|(_, l)| seller(l)).collect();
    if sellers.len() < LEAST_OTHERS {
        return None;
    }
    rules.deal(
        target.name.clone(),
        best,
        &others,
        target.worth,
        target.is_gem(),
        (total, url),
    )
}

/// "Doom Loop, Ruby Ring": a rare's name and base.
pub fn title(item: &FetchedItem) -> String {
    [&item.name, &item.base_type]
        .into_iter()
        .filter(|s| !s.is_empty())
        .map(|s| crate::trade::plain_text(s))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The candidate as a flip, if it is one beside `listings`: the cheapest
/// ones with its best mods rolled as high or nearly so (its top-mods
/// search).
///
/// The cheapest of them sets the price even when it is the better item: who
/// would pay more for the lesser one? But several must be no better than
/// it, or their prices are of better items alone.
pub fn judge_rare(
    candidate: &Candidate,
    listings: &[FetchResult],
    total: u64,
    rules: &Rules,
    url: &str,
) -> Option<Find> {
    let best = &candidate.listing;
    if !buyable(best, rules.own) {
        return None;
    }
    let ask = asked(best.listing.price.as_ref()?, rules.rates)?;
    let others: Vec<_> = by_ask(listings, rules.rates)
        .into_iter()
        .filter(|(_, l)| seller(l) != seller(best))
        .collect();
    let alike: BTreeSet<&str> = others
        .iter()
        .filter(|(_, l)| rating(&l.item).is_some_and(|(_, r)| r <= candidate.rating * BETTER))
        .map(|(_, l)| seller(l))
        .collect();
    if alike.len() < LEAST_ALIKE {
        return None;
    }
    rules.deal(
        title(&best.item),
        (ask, best),
        &others,
        f64::INFINITY,
        false,
        (total, url),
    )
}

/// What is kept between runs: without it a restart (the app updates itself)
/// would look for everything again, and tell again of what it told.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Watch {
    /// The league setting, spending limit and least profit it is of.
    asked: String,
    /// When each hunt and target was last looked for.
    looked: BTreeMap<String, u64>,
    /// How strict each kind's hunts are, by category.
    strict: BTreeMap<String, Strictness>,
    /// Rares waiting to be priced, the best bargain first.
    candidates: Vec<Candidate>,
    /// Rares rated already, by listing id -> when: a hunt goes on to those
    /// it hasn't seen.
    rated: BTreeMap<String, u64>,
    /// Listing id -> when it was told of.
    told: BTreeMap<String, u64>,
    pub finds: Vec<Find>,
    /// When the last look was (unix seconds), and how many there were.
    pub last: Option<u64>,
    pub looks: u64,
}

impl Watch {
    /// Reads the kept file; one that doesn't read starts afresh.
    pub fn from_json(json: &str) -> Watch {
        serde_json::from_str(json).unwrap_or_default()
    }

    /// Brings what is kept in line with what is `asked` for at `now`.
    pub fn settle(&mut self, asked: &str, now: u64) {
        if self.asked != asked {
            // The pace stays: changing a number mustn't earn a look at once.
            *self = Watch {
                asked: asked.to_owned(),
                last: self.last,
                ..Watch::default()
            };
        }
        // `saturating_sub`: a clock set back mustn't age anything.
        self.finds.retain(|f| now.saturating_sub(f.at) < FIND_KEPT);
        self.candidates.retain(|c| now.saturating_sub(c.at) < WAIT);
        for kept in [&mut self.told, &mut self.rated] {
            kept.retain(|_, at| now.saturating_sub(*at) < TOLD_KEPT);
        }
    }

    /// How many seconds until the next look may be.
    pub fn due_in(&self, now: u64) -> u64 {
        match self.last {
            // A last look in the future (the clock was set back) would hold
            // the watch up until then.
            Some(last) if last <= now => (last + EVERY).saturating_sub(now),
            _ => 0,
        }
    }

    /// What was looked for longest ago, the first among equals; none that
    /// had its turn within [`AGAIN`].
    fn oldest<T>(
        &self,
        all: impl Iterator<Item = T>,
        key: impl Fn(&T) -> String,
        now: u64,
    ) -> Option<T> {
        all.map(|t| (self.looked.get(&key(&t)).copied(), t))
            .filter(|(at, _)| at.is_none_or(|at| now.saturating_sub(at) >= AGAIN))
            .min_by_key(|(at, _)| at.unwrap_or(0))
            .map(|(_, t)| t)
    }

    /// What to look for next: every fifth time a unique or gem, else a rare
    /// waiting to be priced, else more rares. `None`: everything had its
    /// turn lately.
    pub fn next(&self, targets: &[Target], now: u64) -> Option<Look> {
        let named = || {
            self.oldest(targets.iter(), |t| t.key(), now)
                .cloned()
                .map(Look::Named)
        };
        let rare = || {
            let waiting = self.candidates.first().cloned();
            waiting.map(|c| Look::Rare(Box::new(c))).or_else(|| {
                self.oldest(HUNTS.iter(), |h| h.category.to_owned(), now)
                    .map(Look::Hunt)
            })
        };
        if self.looks % NAMED_TURN == NAMED_TURN - 1 {
            named().or_else(rare)
        } else {
            rare().or_else(named)
        }
    }

    /// A look was made: the pace holds whatever came of it.
    pub fn tried(&mut self, look: &Look, now: u64) {
        self.last = Some(now);
        self.looks += 1;
        match look {
            Look::Hunt(h) => {
                self.looked.insert(h.category.to_owned(), now);
            }
            Look::Named(t) => {
                self.looked.insert(t.key(), now);
            }
            Look::Rare(c) => self.candidates.retain(|o| o.listing.id != c.listing.id),
        }
    }

    /// How strict `hunt` is now, for [`Hunt::search`].
    pub fn level(&self, hunt: &Hunt) -> u32 {
        self.strictness(hunt).level
    }

    fn strictness(&self, hunt: &Hunt) -> Strictness {
        self.strict.get(hunt.category).copied().unwrap_or_default()
    }

    /// Whether a hunt that found `total` is among the dross; it is stricter
    /// from then on, and has its turn again at once. Its `listings` are then
    /// not worth a look each.
    fn too_cheap(&mut self, hunt: &Hunt, found: &Hunted, r: &Rules) -> bool {
        let mut s = self.strictness(hunt);
        if found.total < FEW {
            // These few are still worth rating.
            if s.level > 0 {
                s.level -= 1;
                s.most = s.level;
                self.strict.insert(hunt.category.to_owned(), s);
            }
            return false;
        }
        let asks = by_ask(found.listings, r.rates);
        let typical = asks.get(asks.len() / 2).map(|(ask, _)| *ask);
        if !found.cheapest
            || s.level >= s.most
            || typical.is_none_or(|t| t >= r.limits.profit * DROSS)
        {
            return false;
        }
        s.level += 1;
        self.strict.insert(hunt.category.to_owned(), s);
        self.looked.remove(hunt.category);
        true
    }

    /// Of a hunt's listings (their ids, cheapest first), the next `want` not
    /// rated yet.
    pub fn unrated(&self, ids: &[String], want: usize) -> Vec<String> {
        ids.iter()
            .filter(|id| !self.rated.contains_key(*id))
            .take(want)
            .cloned()
            .collect()
    }

    /// Takes in what a hunt found: the few that look the best bargains wait
    /// to be priced, none when they are the dross ([`Strictness`]). How many
    /// wait.
    ///
    /// A bargain is one asking less than the hunt's typical one, a better
    /// item being worth more by its rating. By the rating alone, an amulet
    /// for a chaos was passed over for three hardly better ones at 2 to 5
    /// divines, which nobody would call cheap (2026-12-26).
    pub fn hunted(&mut self, hunt: &Hunt, hunted: &Hunted, rules: &Rules) -> usize {
        if self.too_cheap(hunt, hunted, rules) {
            return 0;
        }
        let mut good: Vec<(f64, Candidate)> = Vec::new();
        for l in hunted.listings {
            self.rated.insert(l.id.clone(), rules.now);
            let Some((_, rating)) = rating(&l.item).filter(|(_, r)| *r >= LEAST_RATING) else {
                continue;
            };
            let ask = l.listing.price.as_ref();
            let Some(ask) = ask.and_then(|p| asked(p, rules.rates)) else {
                continue;
            };
            if buyable(l, rules.own) {
                let candidate = Candidate {
                    listing: l.clone(),
                    rating,
                    guess: 0.0,
                    at: rules.now,
                };
                good.push((ask, candidate));
            }
        }
        let typical = |mut all: Vec<f64>| {
            all.sort_by(f64::total_cmp);
            all.get(all.len() / 2).copied().unwrap_or(0.0)
        };
        let usual_ask = typical(good.iter().map(|(ask, _)| *ask).collect());
        let usual_rating = typical(good.iter().map(|(_, c)| c.rating).collect());
        let mut good: Vec<Candidate> = good
            .into_iter()
            .map(|(ask, mut c)| {
                // Rated at least `LEAST_RATING`, so never divided by 0.
                c.guess = usual_ask * (c.rating / usual_rating) - ask;
                c
            })
            // Asking more than its like go for: not worth a look.
            .filter(|c| c.guess >= 0.0)
            .collect();
        good.sort_by(|a, b| b.guess.total_cmp(&a.guess));
        good.truncate(HANDED_ON);
        let found = good.len();
        self.candidates.extend(good);
        self.candidates.sort_by(|a, b| b.guess.total_cmp(&a.guess));
        found
    }

    /// Takes in what a priced `look` found. A find of the same thing from an
    /// earlier look goes: this one saw what is there now. Whether there is
    /// something new to tell.
    pub fn found(&mut self, look: &Look, find: Option<Find>, now: u64) -> bool {
        let same = |f: &Find| match look {
            Look::Named(t) => f.name == t.name,
            Look::Rare(c) => f.listing.id == c.listing.id,
            Look::Hunt(_) => false,
        };
        let before = self.finds.iter().position(same);
        let before = before.map(|i| self.finds.remove(i));
        let Some(mut find) = find else {
            return false;
        };
        let id = find.listing.id.clone();
        let listed = before.is_some_and(|f| {
            find.seen = f.seen;
            f.listing.id == id
        });
        let new = self.told.insert(id, now).is_none();
        // Told of and no longer listed: the player put it away.
        if !new && !listed {
            return false;
        }
        find.seen &= !new;
        self.finds.push(find);
        self.finds.sort_by(|a, b| b.gain.total_cmp(&a.gain));
        new
    }

    /// Brings what the player did while a look was out (on `shown`, the
    /// watch it was made from) into this one, the look's answer: what they
    /// saw is seen, what they put away stays away.
    pub fn follow(&mut self, shown: &Watch) {
        let told_then = &shown.told;
        self.finds.retain_mut(|f| {
            let kept = shown.finds.iter().find(|o| o.listing.id == f.listing.id);
            f.seen |= kept.is_some_and(|o| o.seen);
            kept.is_some() || !told_then.contains_key(&f.listing.id)
        });
    }

    /// Takes a find off the list, for good.
    pub fn dismiss(&mut self, id: &str) {
        self.finds.retain(|f| f.listing.id != id);
    }

    pub fn unseen(&self) -> usize {
        self.finds.iter().filter(|f| !f.seen).count()
    }

    pub fn see_all(&mut self) {
        for f in &mut self.finds {
            f.seen = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rates() -> Rates {
        // 1 divine = 100 exalted = 20 chaos.
        let o: ExchangeOverview = serde_json::from_value(json!({
            "core": { "primary": "divine", "secondary": "chaos",
                      "rates": { "exalted": 100.0, "chaos": 20.0 } },
            "lines": [
                { "id": "divine", "primaryValue": 1.0 },
                { "id": "exalted", "primaryValue": 0.01 },
                { "id": "chaos", "primaryValue": 0.05 },
            ],
            "items": [
                { "id": "divine", "name": "Divine Orb" },
                { "id": "exalted", "name": "Exalted Orb" },
                { "id": "chaos", "name": "Chaos Orb" },
            ],
        }))
        .unwrap();
        Rates::from_overview(&o).unwrap()
    }

    const LIMITS: Limits = Limits {
        spend: 500.0,
        profit: 100.0,
    };

    fn rules(rates: &Rates) -> Rules<'_> {
        Rules {
            limits: LIMITS,
            own: None,
            rates,
            display: "exalted",
            now: 1000,
        }
    }

    fn listing(id: &str, amount: f64, currency: &str) -> FetchResult {
        serde_json::from_value(json!({
            "id": id,
            "listing": {
                "account": { "name": format!("{id}#1") },
                "price": { "type": "~price", "amount": amount, "currency": currency },
                "fee": 9,
            },
            "item": { "name": "X", "baseType": "Heavy Belt", "rarity": "Unique" },
        }))
        .unwrap()
    }

    /// A rare ring with these mods, each at its tier.
    fn ring(id: &str, exalted: f64, mods: &[(&str, &str)]) -> FetchResult {
        let mut l = listing(id, exalted, "exalted");
        l.item = serde_json::from_value(json!({
            "name": "Mock Loop", "baseType": "Ruby Ring", "typeLine": "Ruby Ring",
            "rarity": "Rare", "ilvl": 80, "identified": true,
            "explicitMods": mods.iter().map(|(text, tier)| json!({
                "description": text, "mods": [{ "name": text, "tier": tier }],
            })).collect::<Vec<_>>(),
        }))
        .unwrap();
        l
    }

    const GOOD: [(&str, &str); 3] = [
        ("+110 to maximum Life", "P1"),
        ("+42% to Fire Resistance", "S1"),
        ("18% increased Rarity of Items found", "S1"),
    ];

    fn target(worth: f64) -> Target {
        Target {
            name: "Headhunter".into(),
            base: Some("Heavy Belt".into()),
            worth,
            listings: 100,
        }
    }

    fn asking(prices: &[f64]) -> Vec<FetchResult> {
        prices
            .iter()
            .enumerate()
            .map(|(i, p)| listing(&format!("s{i}"), *p, "exalted"))
            .collect()
    }

    #[test]
    fn a_unique_well_under_the_next_asks_is_a_flip() {
        let rates = rates();
        let mut found = asking(&[390.0, 400.0, 410.0, 420.0, 430.0]);
        // Out of order, and in another currency.
        found.push(listing("cheap", 2.0, "divine"));
        let f = judge(&target(1000.0), &found, 50, &rules(&rates), "").unwrap();
        assert_eq!(f.listing.id, "cheap");
        // 95% of 390, less the 200 it costs.
        assert!((f.gain - 170.5).abs() < 1e-9, "{}", f.gain);
        assert_eq!(f.profit.to_string(), "1.71 div");
        assert_eq!(f.next.to_string(), "3.9 div");
        assert_eq!(f.others[0].id, "s0");
        assert_eq!(f.others.len(), SHOWN);
    }

    /// Nothing sells for more than poe.ninja has, whatever a few dear
    /// sellers ask after the cheap ones are gone.
    #[test]
    fn what_a_unique_sells_for_is_capped_by_its_known_price() {
        let rates = rates();
        let found = asking(&[200.0, 900.0, 910.0, 920.0, 930.0, 940.0]);
        assert!(judge(&target(250.0), &found, 50, &rules(&rates), "").is_none());
        assert!(judge(&target(350.0), &found, 50, &rules(&rates), "").is_some());
    }

    #[test]
    fn what_cant_be_bought_or_barely_pays_is_no_flip() {
        let rates = rates();
        let good = asking(&[200.0, 400.0, 400.0, 400.0, 400.0, 400.0]);
        let t = target(1000.0);
        assert!(judge(&t, &good, 6, &rules(&rates), "").is_some());
        // The next one asks little more: whoever buys first sells for that.
        let two = asking(&[200.0, 210.0, 400.0, 400.0, 400.0, 400.0]);
        assert!(judge(&t, &two, 6, &rules(&rates), "").is_none());
        // Sold in person.
        let mut person = good.clone();
        person[0].listing.fee = None;
        assert!(judge(&t, &person, 6, &rules(&rates), "").is_none());
        // The player's own.
        let own = Rules {
            own: Some("S0#1"),
            ..rules(&rates)
        };
        assert!(judge(&t, &good, 6, &own, "").is_none());
        // Dearer than the player spends.
        let dear = asking(&[600.0, 900.0, 900.0, 900.0, 900.0, 900.0]);
        assert!(judge(&t, &dear, 6, &rules(&rates), "").is_none());
        // Few others.
        assert!(judge(&t, &good[..4], 4, &rules(&rates), "").is_none());
        // One seller's several copies are one price.
        let mut one = good.clone();
        for l in &mut one[1..] {
            l.listing.account.name = "same#1".into();
        }
        assert!(judge(&t, &one, 6, &rules(&rates), "").is_none());
        // A divine made on forty.
        let share = Rules {
            limits: Limits {
                spend: 9000.0,
                profit: 100.0,
            },
            ..rules(&rates)
        };
        let big = asking(&[4000.0, 4400.0, 4400.0, 4400.0, 4400.0, 4400.0]);
        assert!(judge(&target(9000.0), &big, 6, &share, "").is_none());
    }

    fn of(listings: &[FetchResult]) -> Hunted<'_> {
        Hunted {
            listings,
            cheapest: true,
            total: listings.len() as u64,
        }
    }

    /// The first real looks (2026-12-26): thousands of rings for an exalted.
    #[test]
    fn a_hunt_gets_stricter_until_the_cheapest_cost_something() {
        let rates = rates();
        let r = rules(&rates);
        let hunt = &HUNTS[0];
        let rings = |tag: &str, price: f64| -> Vec<FetchResult> {
            (0..10)
                .map(|i| ring(&format!("{tag}{i}"), price, &GOOD))
                .collect()
        };
        let found = |listings, cheapest, total| Hunted {
            listings,
            cheapest,
            total,
        };
        let mut w = Watch::default();
        let look = w.next(&[], 1000).unwrap();
        assert_eq!(look, Look::Hunt(hunt));
        w.tried(&look, 1000);
        let dross = rings("a", 1.0);
        assert_eq!(w.hunted(hunt, &found(&dross, true, 10_000), &r), 0);
        assert_eq!(w.level(hunt), START + 1);
        assert_eq!(
            w.next(&[], 1000),
            Some(look),
            "again at once, no candidates"
        );
        // Half the least profit: worth pricing.
        let good = rings("b", 60.0);
        assert_eq!(w.hunted(hunt, &found(&good, true, 200), &r), HANDED_ON);
        assert_eq!(w.level(hunt), START + 1);
        // Cheap, but not the cheapest there are: no reason to be stricter.
        assert_eq!(w.hunted(hunt, &found(&dross, false, 200), &r), HANDED_ON);
        assert_eq!(w.level(hunt), START + 1);
        // One step too far, and back for good.
        assert_eq!(w.hunted(hunt, &found(&dross, true, 200), &r), 0);
        assert_eq!(w.level(hunt), START + 2);
        w.hunted(hunt, &found(&good[..4], true, 4), &r);
        assert_eq!(w.level(hunt), START + 1);
        assert!(w.hunted(hunt, &found(&dross, true, 200), &r) > 0);
        assert_eq!(w.level(hunt), START + 1);
        // Another kind has its own.
        assert_eq!(w.level(&HUNTS[1]), START);
    }

    #[test]
    fn a_stricter_hunt_asks_for_more() {
        let first = |level| HUNTS[0].search(500.0, level)["query"]["stats"][0].clone();
        assert_eq!(first(0)["filters"][0]["value"]["min"], 70.0);
        assert_eq!(first(2)["filters"][0]["value"]["min"], 86.8);
        assert_eq!(first(3)["value"]["min"], 4);
        let hunt = |category| HUNTS.iter().find(|h| h.category == category).unwrap();
        // A belt has only three to ask for, and no boots run faster.
        let belt = hunt("accessory.belt").search(500.0, STRICTEST);
        assert_eq!(belt["query"]["stats"][0]["value"]["min"], 3);
        let boots = hunt("armour.boots").search(500.0, STRICTEST);
        assert_eq!(
            boots["query"]["stats"][0]["filters"][0]["value"]["min"],
            TOP_SPEED
        );
        let bow = hunt("weapon.bow").search(500.0, 1);
        let gear = &bow["query"]["filters"]["equipment_filters"]["filters"];
        assert_eq!(gear["pdps"]["min"], 392.0);
    }

    fn candidate(rules: &Rules) -> Candidate {
        let mut w = Watch::default();
        assert_eq!(
            w.hunted(&HUNTS[0], &of(&[ring("c", 50.0, &GOOD)]), rules),
            1
        );
        w.candidates.remove(0)
    }

    #[test]
    fn a_rare_under_several_no_better_is_a_flip() {
        let rates = rates();
        let r = rules(&rates);
        let c = candidate(&r);
        let mut found = vec![
            c.listing.clone(),
            ring("a", 300.0, &GOOD),
            ring("b", 320.0, &GOOD),
        ];
        assert!(
            judge_rare(&c, &found, 3, &r, "").is_none(),
            "two aren't several"
        );
        found.push(ring("d", 340.0, &GOOD));
        let f = judge_rare(&c, &found, 4, &r, "").unwrap();
        assert_eq!(f.name, "Mock Loop, Ruby Ring");
        assert!((f.gain - 235.0).abs() < 1e-9);
        assert_eq!(f.others.len(), 3);
        // A cheap one beside it, however good: this one sells for no more.
        let better = [
            GOOD[0],
            GOOD[1],
            GOOD[2],
            ("20% increased Cast Speed", "S1"),
        ];
        found.push(ring("e", 60.0, &better));
        assert!(judge_rare(&c, &found, 5, &r, "").is_none());
    }

    #[test]
    fn dearer_rares_that_are_better_prove_nothing() {
        let rates = rates();
        let r = rules(&rates);
        let c = candidate(&r);
        let better = [
            GOOD[0],
            GOOD[1],
            GOOD[2],
            ("20% increased Cast Speed", "S1"),
        ];
        let found: Vec<_> = (0..6)
            .map(|i| ring(&format!("b{i}"), 400.0, &better))
            .collect();
        assert!(judge_rare(&c, &found, 6, &r, "").is_none());
    }

    #[test]
    fn a_hunt_hands_on_the_best_rated_and_rates_nothing_twice() {
        let rates = rates();
        let r = rules(&rates);
        let poor = ring("poor", 5.0, &[("+10 to Strength", "S8")]);
        let mut corrupted = ring("bad", 5.0, &GOOD);
        corrupted.item.corrupted = true;
        let mut listings = vec![poor, corrupted];
        listings.extend((0..5).map(|i| ring(&format!("g{i}"), 5.0, &GOOD)));
        let mut w = Watch::default();
        assert_eq!(w.hunted(&HUNTS[0], &of(&listings), &r), HANDED_ON);
        let ids: Vec<String> = listings.iter().map(|l| l.id.clone()).collect();
        assert!(w.unrated(&ids, 10).is_empty());
        assert_eq!(w.unrated(&["new".into()], 10), ["new"]);
        // Each is priced once, then the hunts go on.
        for _ in 0..HANDED_ON {
            let look = w.next(&[], 1000).unwrap();
            assert!(matches!(look, Look::Rare(_)));
            w.tried(&look, 1000);
        }
        assert!(matches!(w.next(&[], 1000), Some(Look::Hunt(_))));
    }

    /// Look 11 on the real site (2026-12-26), a chaos among divines.
    #[test]
    fn the_cheapest_for_what_it_is_gets_priced_first() {
        let rates = rates();
        let r = rules(&rates);
        let better = [
            GOOD[0],
            GOOD[1],
            GOOD[2],
            ("20% increased Cast Speed", "S1"),
        ];
        let listings = [
            ring("fair", 200.0, &GOOD),
            ring("better", 260.0, &better),
            ring("dear", 500.0, &better),
            ring("cheap", 5.0, &GOOD),
            ring("dear2", 490.0, &GOOD),
        ];
        let mut w = Watch::default();
        w.hunted(&HUNTS[0], &of(&listings), &r);
        let order: Vec<_> = w.candidates.iter().map(|c| &*c.listing.id).collect();
        assert_eq!(order[0], "cheap");
        assert!(!order.contains(&"dear2"), "{order:?}");
    }

    #[test]
    fn hunts_come_round_and_every_fifth_look_is_for_a_unique() {
        let mut w = Watch::default();
        let targets = [target(300.0)];
        let mut kinds = Vec::new();
        for i in 0..5 {
            let look = w.next(&targets, 1000 + i).unwrap();
            w.tried(&look, 1000 + i);
            kinds.push(match look {
                Look::Hunt(h) => h.category,
                Look::Named(_) => "named",
                Look::Rare(_) => "rare",
            });
        }
        let hunts: Vec<_> = HUNTS.iter().map(|h| h.category).collect();
        assert_eq!(kinds[..4], hunts[..4]);
        assert_eq!(kinds[4], "named");
        assert_eq!(w.due_in(1004), EVERY);
        assert_eq!(w.due_in(1004 + EVERY), 0);
        assert_eq!(w.due_in(5), 0, "the clock was set back");
    }

    #[test]
    fn a_find_is_told_once_and_one_put_away_stays_away() {
        let rates = rates();
        let r = rules(&rates);
        let t = target(1000.0);
        let found = asking(&[200.0, 400.0, 400.0, 400.0, 400.0, 400.0]);
        let find = || judge(&t, &found, 6, &r, "");
        let look = Look::Named(t.clone());
        let mut w = Watch::default();
        assert!(w.found(&look, find(), 1000));
        assert_eq!(w.unseen(), 1);
        w.see_all();
        assert!(!w.found(&look, find(), 1100), "still there");
        assert_eq!((w.finds.len(), w.unseen()), (1, 0));
        // Put away while the next look was out.
        let mut answer = w.clone();
        w.dismiss("s0");
        assert!(!answer.found(&look, find(), 1200));
        answer.follow(&w);
        assert!(answer.finds.is_empty());
        assert!(!answer.found(&look, find(), 1300));
        assert!(answer.finds.is_empty());
        // Sold: the next look doesn't see it.
        let mut w = Watch::default();
        w.found(&look, find(), 1000);
        w.found(&look, None, 1100);
        assert!(w.finds.is_empty());
    }

    #[test]
    fn a_find_made_during_a_look_survives_taking_it_in() {
        let rates = rates();
        let t = target(1000.0);
        let found = asking(&[200.0, 400.0, 400.0, 400.0, 400.0, 400.0]);
        let shown = Watch::default();
        let mut answer = shown.clone();
        let find = judge(&t, &found, 6, &rules(&rates), "");
        assert!(answer.found(&Look::Named(t), find, 1000));
        answer.follow(&shown);
        assert_eq!(answer.unseen(), 1);
    }

    #[test]
    fn other_limits_start_afresh_at_the_same_pace() {
        let mut w = Watch::default();
        w.settle("a", 1000);
        w.tried(&Look::Hunt(&HUNTS[0]), 1000);
        w.settle("a", 1001);
        assert_eq!(w.looks, 1);
        w.settle("b", 1002);
        assert_eq!((w.looks, w.last), (0, Some(1000)));
        let kept = serde_json::to_string(&w).unwrap();
        assert_eq!(Watch::from_json(&kept), w);
        assert_eq!(Watch::from_json("nonsense"), Watch::default());
    }

    #[test]
    fn uniques_and_gems_in_reach_are_looked_for() {
        let uniques: ItemOverview = serde_json::from_value(json!({
            "core": { "primary": "divine" },
            "lines": [
                { "name": "Fits", "baseType": "Ring", "primaryValue": 3.0, "listingCount": 30 },
                { "name": "Fits", "baseType": "Ring", "primaryValue": 2.5, "listingCount": 30 },
                { "name": "Fits", "baseType": "Ring", "primaryValue": 0.1, "listingCount": 30,
                  "corrupted": true },
                { "name": "Cheap", "baseType": "Ring", "primaryValue": 1.5, "listingCount": 900 },
                { "name": "Dear", "baseType": "Ring", "primaryValue": 9.0, "listingCount": 900 },
                { "name": "Scarce", "baseType": "Ring", "primaryValue": 3.0, "listingCount": 4 },
            ],
        }))
        .unwrap();
        let gems: ExchangeOverview = serde_json::from_value(json!({
            "core": { "primary": "divine" },
            "items": [{ "id": "g", "name": "Gem" }, { "id": "t", "name": "Thin" }],
            "lines": [
                { "id": "g", "primaryValue": 4.0, "volumePrimaryValue": 100.0 },
                { "id": "t", "primaryValue": 4.0, "volumePrimaryValue": 0.1 },
            ],
        }))
        .unwrap();
        let found = targets(&[uniques], Some(&gems), &rates(), LIMITS);
        let names: Vec<_> = found.iter().map(|t| (t.name.as_str(), t.worth)).collect();
        assert_eq!(names, [("Fits", 250.0), ("Gem", 400.0)]);
        assert_eq!(found[0].search()["query"]["type"], "Ring");
        assert_eq!(found[1].search()["query"]["type"], "Gem");
        assert_eq!(found[1].search()["query"]["name"], Value::Null);
    }

    #[test]
    fn limits_read_the_config_s_texts() {
        let l = Limits::new("5 divine", "20 chaos", &rates()).unwrap();
        assert_eq!((l.spend, l.profit), (500.0, 100.0));
        assert!(Limits::new("", "1 divine", &rates()).is_none());
    }

    /// The hunts name the trade site's own ids and categories: one it
    /// doesn't know would refuse the whole search.
    #[test]
    fn hunts_ask_for_what_the_trade_site_knows() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/http/lists/stats-recorded.json"
        );
        let list = crate::trade::TradeStatList::from_json(&std::fs::read_to_string(path).unwrap())
            .unwrap();
        for h in HUNTS {
            assert!(
                crate::category::class_for(h.category).is_some(),
                "{}",
                h.category
            );
            assert!(h.need as usize <= h.wants.len());
            assert!(!h.wants.is_empty() || h.pdps > 0.0);
            for (id, _) in h.wants {
                assert!(list.has(id), "{id} for {}", h.category);
            }
        }
        let ring = HUNTS[0].search(500.7, 0);
        assert_eq!(ring["query"]["stats"][0]["value"]["min"], 3);
        let trade = &ring["query"]["filters"]["trade_filters"]["filters"];
        assert_eq!(trade["price"], json!({ "max": 500.0 }));
        assert_eq!(ring["query"]["status"]["option"], "securable");
    }
}
