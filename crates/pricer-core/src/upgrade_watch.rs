//! The upgrade watch: told a budget once, the app looks at the trade site
//! now and then for an item that makes the character better, and says when
//! one is for sale (Ches, 2026-12-26, idea 6 of the ideas doc). It lives in
//! the Trader's window, because the Trader already knows what to look for:
//! its stats and their weights, its must-have mods, PoB's search for a slot
//! and PoB's score for a listing. An optimizer result is a plan for one day's
//! gear and goes stale when any of it changes; this asks again each time.
//!
//! This module holds the pure parts: what to look at next and how often, what
//! was seen already, when a find is a real upgrade ([`refused`]), and what is
//! kept between runs ([`Watch`]). `pricer-app`'s `upgrade_watch.rs` does the
//! looking.
//!
//! **An alert is a promise.** PoB's score for a listing compares numbers with
//! one item swapped and nothing else: it can't see that the helmet it swaps
//! out held up the Strength the axe needs. So a good score only makes a
//! listing worth a closer look; it is then really worn in a copy of the build,
//! and [`refused`] says what that broke.
//!
//! **What it costs.** One look is at most one search and one fetch of ten
//! listings, and there are at most [`LOOKS_AN_HOUR`] looks an hour, only
//! into room the trade site's limits leave over
//! (`pricer_net::rate_limit::Limiter::spare_wait`), so a price check never
//! waits for it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::checkup::Facts;
use crate::pob::{Build, CalcLine};
use crate::price::{Money, Rates};
use crate::trade::{FetchResult, Price};
use crate::trader::{Found, Score, ScoreDetail, UniquePick};

/// The looks an hour: Ches was asked for "a few background trade searches
/// an hour", and price checks share the same limits.
pub const LOOKS_AN_HOUR: u64 = 6;
/// Seconds between two looks.
pub const EVERY: u64 = 3600 / LOOKS_AN_HOUR;
/// Nothing is looked for twice within this (seconds): with one slot
/// watched, the same search every ten minutes would find the same things.
pub const AGAIN: u64 = 3600;
/// The same for one unique (seconds). Uniques of a name are for sale all
/// the time at about poe.ninja's price, so a look an hour later finds what
/// the last one did; a rare worth buying is there once.
pub const UNIQUE_AGAIN: u64 = 24 * 3600;
/// How long PoB's search for a slot (and its picks of uniques) is used
/// before it is made again. Making one takes PoB seconds, or a minute with
/// the skill rotation's DPS weighed, and it moves little while the slot's
/// item stays; the *scores* are always worked out on the build as it is.
pub const PLAN_KEPT: u64 = 6 * 3600;
/// How long a find is shown: most good items at a good price are gone by
/// then, and one that isn't costs nothing to find again.
pub const FIND_KEPT: u64 = 6 * 3600;
/// How long a listing already judged is passed over. Not for ever: what was
/// no upgrade then may be one after other gear changed.
pub const JUDGED_KEPT: u64 = 24 * 3600;
/// How far down a search's results a look goes for listings not judged yet.
/// They come best first by the search's own weights, so what is further
/// down is never the one worth telling.
pub const DEEPEST: usize = 40;
/// The good scores of a look that are really worn, best first.
pub const TRIED_ON: usize = 3;
/// A weighted stat may fall by this many percent for the others' gain. More
/// than that isn't an upgrade but another build: +30% damage for -20%
/// effective hit pool can add up to a good score, and Ches (2026-12-24)
/// wants to survive maps, not only to kill faster.
pub const MOST_LOST: f64 = 5.0;
/// The least a find must score, in percent, unless the player set another.
pub const DEFAULT_LEAST: u32 = 5;
/// The currencies a budget can be in: those the Trader's "Most to pay"
/// offers as a worth.
pub const CURRENCIES: [&str; 3] = ["exalted", "chaos", "divine"];

/// The most to pay for one item: `3 divine`.
#[derive(Debug, Clone, PartialEq)]
pub struct Budget(pub Money);

impl Budget {
    /// The config's text; `None` for none set, or one that isn't a budget.
    pub fn parse(text: &str) -> Option<Budget> {
        let (amount, currency) = text.trim().split_once(' ')?;
        let amount: f64 = amount.parse().ok()?;
        let currency = currency.trim();
        (amount.is_finite() && amount > 0.0 && CURRENCIES.contains(&currency)).then(|| {
            Budget(Money {
                amount,
                currency: currency.to_owned(),
            })
        })
    }

    /// [`Budget::parse`]'s text.
    pub fn text(&self) -> String {
        format!("{} {}", self.0.amount, self.0.currency)
    }

    /// The budget in exalted, which the trade site's price filter counts in
    /// for listings of any currency; `None` when the rates can't say.
    pub fn exalted(&self, rates: Option<&Rates>) -> Option<f64> {
        convert(self.0.amount, &self.0.currency, "exalted", rates)
    }

    /// Whether `price` is within the budget. The site's own filter goes by
    /// its own rates, so what it let through is checked again by the ones
    /// the app shows prices with. A price that can't be compared isn't.
    pub fn allows(&self, price: &Price, rates: Option<&Rates>) -> bool {
        convert(price.amount, &price.currency, &self.0.currency, rates)
            .is_some_and(|p| p <= self.0.amount)
    }
}

fn convert(amount: f64, from: &str, to: &str, rates: Option<&Rates>) -> Option<f64> {
    if from == to {
        return Some(amount);
    }
    // Conversion lives in Rates (CLAUDE.md: one source of truth).
    let rates = rates?;
    Some(
        rates
            .from_primary(rates.to_primary(amount, from)?, to)?
            .amount,
    )
}

/// What one look is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Rare and magic items for a slot, by PoB's weighted search.
    Rares { slot: String },
    /// One of the uniques PoB finds best in a slot, by name.
    Unique { slot: String, name: String },
}

impl Target {
    pub fn slot(&self) -> &str {
        match self {
            Target::Rares { slot } | Target::Unique { slot, .. } => slot,
        }
    }

    fn key(&self) -> String {
        match self {
            Target::Rares { slot } => slot.clone(),
            Target::Unique { slot, name } => format!("{slot}|{name}"),
        }
    }
}

/// A slot of the build that can be watched.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    pub slot: String,
    /// What to call it (`Jewel 1`; most slots' own name).
    pub label: String,
}

/// What PoB says to look for in a slot.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    /// PoB's weighted search; `None` when it made none for this slot.
    pub query: Option<Value>,
    /// PoB's uniques that help most there, best first.
    #[serde(default)]
    pub uniques: Vec<UniquePick>,
    /// When it was made (unix seconds).
    pub at: u64,
}

/// An upgrade for sale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Find {
    pub slot: String,
    pub label: String,
    /// What the slot wears now, by name.
    pub worn: Option<String>,
    pub listing: FetchResult,
    pub title: String,
    /// The weighted gain in percent, really worn.
    pub score: f64,
    /// Each weighted stat's change.
    pub details: Vec<ScoreDetail>,
    /// PoB's lines on everything that changes.
    #[serde(default)]
    pub lines: Vec<CalcLine>,
    /// What comes with it that isn't wrong but should be known.
    #[serde(default)]
    pub notes: Vec<String>,
    /// PoB's text for it as worn (your runes on it), for its tooltip.
    pub text: String,
    /// When it was found (unix seconds).
    pub at: u64,
    /// Seen by the player: it no longer counts on the menu.
    #[serde(default)]
    pub seen: bool,
}

impl Find {
    /// `+6.1% Skill rotation DPS, +4.0% Effective Hit Pool`: every weighted
    /// stat that changes, the falls too, as that is what's paid.
    pub fn changes(&self) -> String {
        self.details
            .iter()
            .filter(|d| d.change.abs() >= 0.05)
            .map(|d| format!("{} {}", crate::trader::score_text(d.change), d.label))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// As a listing in the Trader's own lists, for its tooltip.
    pub fn as_found(&self) -> Found {
        Found {
            result: self.listing.clone(),
            text: self.text.clone(),
            score: Some(Score {
                score: Some(self.score),
                details: self.details.clone(),
                lines: self.lines.clone(),
                ..Score::default()
            }),
        }
    }

    pub fn price(&self) -> Option<Money> {
        self.listing.listing.price.as_ref().map(|p| Money {
            amount: p.amount,
            currency: p.currency.clone(),
        })
    }
}

/// What the watch keeps for a build, between runs too: without it a restart
/// (the app updates itself) would search everything again at once, and tell
/// again of what it told.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Watch {
    /// What PoB's searches were made by ([`Watch::settle`]).
    #[serde(default)]
    weighed_by: String,
    /// What listings were judged by: the budget and the least gain.
    #[serde(default)]
    judged_by: String,
    /// Each slot's item, as text, when it was last looked at.
    #[serde(default)]
    gear: BTreeMap<String, String>,
    /// The build's slots, once PoB told them.
    #[serde(default)]
    pub slots: Vec<Slot>,
    #[serde(default)]
    pub plans: BTreeMap<String, Plan>,
    /// When each target was last looked for.
    #[serde(default)]
    looked: BTreeMap<String, u64>,
    /// `slot|listing id` -> when it was judged, good or not.
    #[serde(default)]
    judged: BTreeMap<String, u64>,
    /// `slot|item name` -> when the player put a find of that name away.
    #[serde(default)]
    away: BTreeMap<String, u64>,
    #[serde(default)]
    pub finds: Vec<Find>,
    /// When the last look was (unix seconds).
    #[serde(default)]
    pub last: Option<u64>,
    /// The rotation the player picked in the Trader's window. Kept here, as
    /// it belongs to the build: the watch goes on after a restart, when
    /// that window hasn't been opened, and must weigh the same fight.
    #[serde(default)]
    pub rotation: Option<String>,
}

impl Watch {
    /// Brings what is kept in line with the build and the options as they
    /// are at `now`, forgetting only what no longer holds: `weighed_by` is
    /// everything PoB's searches depend on (weights, rotation, must-haves),
    /// `judged_by` what listings are held to (budget, least gain), `gear`
    /// each slot's item ([`worn_items`]).
    pub fn settle(
        &mut self,
        weighed_by: &str,
        judged_by: &str,
        gear: BTreeMap<String, String>,
        now: u64,
    ) {
        if self.weighed_by != weighed_by {
            // The pace stays: changing a weight mustn't earn a look at once.
            // So does what the player chose.
            let (last, rotation) = (self.last, self.rotation.take());
            let away = std::mem::take(&mut self.away);
            *self = Watch {
                weighed_by: weighed_by.to_owned(),
                judged_by: judged_by.to_owned(),
                gear,
                last,
                rotation,
                away,
                ..Watch::default()
            };
            return;
        }
        if self.judged_by != judged_by {
            self.judged_by = judged_by.to_owned();
            self.judged.clear();
            self.looked.clear();
            // Finds above a lowered budget, or under a raised least, are
            // no longer what was asked for; the others are found again.
            self.finds.clear();
        }
        let changed: Vec<String> = gear
            .iter()
            .filter(|(slot, item)| self.gear.get(*slot) != Some(item))
            .map(|(slot, _)| slot)
            .chain(self.gear.keys().filter(|slot| !gear.contains_key(*slot)))
            .cloned()
            .collect();
        self.gear = gear;
        for slot in changed {
            // Something else is worn there (bought, most likely): what beat
            // the old item says nothing about the new one.
            let of_slot = |key: &String| key.split('|').next() == Some(slot.as_str());
            self.plans.remove(&slot);
            self.finds.retain(|f| f.slot != slot);
            self.looked.retain(|k, _| !of_slot(k));
            self.judged.retain(|k, _| !of_slot(k));
        }
        // `saturating_sub`: a clock set back mustn't age anything.
        self.finds.retain(|f| now.saturating_sub(f.at) < FIND_KEPT);
        for kept in [&mut self.judged, &mut self.away] {
            kept.retain(|_, at| now.saturating_sub(*at) < JUDGED_KEPT);
        }
    }

    /// How many seconds until the next look may be.
    pub fn due_in(&self, now: u64) -> u64 {
        match self.last {
            // A last look in the future (the clock was set back) would
            // hold the watch up until then.
            Some(last) if last <= now => (last + EVERY).saturating_sub(now),
            _ => 0,
        }
    }

    /// What to look for next, of the slots not in `skip`: what was looked
    /// for longest ago. Uniques only when `affordable`: poe.ninja knows
    /// their prices, so one out of reach costs no search. `None`: everything
    /// had its turn lately.
    ///
    /// Every slot's rares have a first look before any unique does, and
    /// then the two kinds take turns. In one line by age, a build's forty or
    /// so uniques would keep its rings from being looked at for seven hours.
    pub fn next(
        &self,
        skip: &[String],
        affordable: impl Fn(&str) -> bool,
        now: u64,
    ) -> Option<Target> {
        let (mut rares, mut uniques) = (Vec::new(), Vec::new());
        for s in self.slots.iter().filter(|s| !skip.contains(&s.slot)) {
            let plan = self.plans.get(&s.slot);
            // A slot PoB makes no search for has nothing to look for.
            if plan.is_none_or(|p| p.query.is_some()) {
                rares.push(Target::Rares {
                    slot: s.slot.clone(),
                });
            }
            for u in plan.iter().flat_map(|p| &p.uniques) {
                if affordable(&u.name) {
                    uniques.push(Target::Unique {
                        slot: s.slot.clone(),
                        name: u.name.clone(),
                    });
                }
            }
        }
        let at = |t: &Target| self.looked.get(&t.key()).copied();
        let oldest = |all: &[Target], again: u64| {
            all.iter()
                .filter(|t| at(t).is_none_or(|at| now.saturating_sub(at) >= again))
                // The first of equals: the slots' own order, at first.
                .min_by_key(|t| at(t).unwrap_or(0))
                .cloned()
        };
        // Only a unique's key has a `|` ([`Target::key`]).
        let unique_last = self
            .looked
            .iter()
            .max_by_key(|(_, at)| **at)
            .is_some_and(|(key, _)| key.contains('|'));
        let rare = oldest(&rares, AGAIN);
        let unique = oldest(&uniques, UNIQUE_AGAIN);
        if unique_last || rares.iter().any(|t| at(t).is_none()) {
            rare.or(unique)
        } else {
            unique.or(rare)
        }
    }

    /// The slot's plan, unless it is missing or too old.
    pub fn plan(&self, slot: &str, now: u64) -> Option<&Plan> {
        self.plans
            .get(slot)
            .filter(|p| now.saturating_sub(p.at) < PLAN_KEPT)
    }

    pub fn looked(&mut self, target: &Target, now: u64) {
        self.looked.insert(target.key(), now);
    }

    /// Of a search's listings (their ids, best first), the next `want` not
    /// judged for the slot yet: a look at the same search an hour later goes
    /// on to what is new, not over the same ten.
    pub fn unjudged(&self, slot: &str, ids: &[String], want: usize) -> Vec<String> {
        ids.iter()
            .take(DEEPEST)
            .filter(|id| !self.judged.contains_key(&format!("{slot}|{id}")))
            .take(want)
            .cloned()
            .collect()
    }

    pub fn judge(&mut self, slot: &str, id: &str, now: u64) {
        self.judged.insert(format!("{slot}|{id}"), now);
    }

    /// Whether the listing is told of already: a ring found for one finger
    /// isn't news for the other.
    pub fn told(&self, id: &str) -> bool {
        self.finds.iter().any(|f| f.listing.id == id)
    }

    /// Whether an item of this name was told of for the slot, and is still
    /// shown or was put away lately: another copy of the same unique isn't
    /// news. (A rare's name is hardly ever another's.)
    pub fn told_of(&self, slot: &str, title: &str) -> bool {
        self.away.contains_key(&format!("{slot}|{title}"))
            || self
                .finds
                .iter()
                .any(|f| f.slot == slot && f.title == title)
    }

    /// A find, newest first.
    pub fn add(&mut self, find: Find) {
        self.finds.insert(0, find);
    }

    /// The player put the find away: neither it nor another copy of it is
    /// told of again for a day ([`Watch::told_of`]).
    pub fn dismiss(&mut self, id: &str, now: u64) {
        for f in self.finds.iter().filter(|f| f.listing.id == id) {
            self.away.insert(format!("{}|{}", f.slot, f.title), now);
        }
        self.finds.retain(|f| f.listing.id != id);
    }

    /// Takes over what the player did in `shown`, the copy of this watch the
    /// window had while a look went on with its own: finds put away or seen
    /// meanwhile stay so, and so does the rotation picked. `started` is when the look began: a find from
    /// before it that `shown` no longer has was put away.
    pub fn follow(&mut self, shown: &Watch, started: u64) {
        self.rotation.clone_from(&shown.rotation);
        for (key, at) in &shown.away {
            self.away.entry(key.clone()).or_insert(*at);
        }
        self.finds.retain_mut(|f| {
            match shown.finds.iter().find(|s| s.listing.id == f.listing.id) {
                Some(s) => {
                    f.seen |= s.seen;
                    true
                }
                None => f.at >= started,
            }
        });
    }

    /// The finds not seen yet: the menu's count.
    pub fn unseen(&self) -> usize {
        self.finds.iter().filter(|f| !f.seen).count()
    }

    pub fn see_all(&mut self) {
        for f in &mut self.finds {
            f.seen = true;
        }
    }
}

/// Each slot's item in the build file, as text: what tells that something
/// else is worn there, without starting PoB.
pub fn worn_items(build: &Build) -> BTreeMap<String, String> {
    build
        .worn_in_every_set()
        .into_iter()
        .map(|(slot, item)| {
            let lines: Vec<&str> = item.lines().collect();
            (
                slot.to_owned(),
                format!("{}\n{}", item.title(), lines.join("\n")),
            )
        })
        .collect()
}

/// PoB's numbers for the build with the item really worn, against without.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Worn {
    /// The weighted gain in percent.
    #[serde(default)]
    pub score: Option<f64>,
    #[serde(default)]
    pub details: Vec<ScoreDetail>,
    #[serde(default)]
    pub lines: Vec<CalcLine>,
    /// Movement speed before and after, as multipliers.
    #[serde(default)]
    pub speed_before: Option<f64>,
    #[serde(default)]
    pub speed: Option<f64>,
}

/// Something a change to the build breaks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Break {
    /// What of the build it is ("Fire resistance", "Strength"), the same
    /// however far it falls: the next buys ask whether a build further on
    /// breaks it too.
    pub what: String,
    /// In plain words, of "it" ("it leaves you 12 Strength short").
    pub why: String,
}

/// What `after` breaks that `before` had: attributes for the gems and gear,
/// Spirit, the elemental resistances' caps, movement speed (as multipliers,
/// where known) and skills that can't be used any more.
///
/// Apart from [`refused`] since the optimizer's next buys (`next_buys`) hold
/// each buy to the same rules: one place says what a player mustn't lose.
pub fn breaks(
    before: &Facts,
    after: &Facts,
    speed_before: Option<f64>,
    speed: Option<f64>,
) -> Vec<Break> {
    let mut out = Vec::new();
    let mut add = |what: String, why: String| out.push(Break { what, why });
    for a in &after.attributes {
        let old = before.attributes.iter().find(|b| b.name == a.name);
        // The other weapon set's needs count as much: its weapon would be
        // red the moment the player swaps.
        for (set, need, had) in [
            ("", a.need, old.map(|o| o.need - o.have)),
            (
                " for your other weapon set",
                a.other_set,
                old.map(|o| o.other_set - o.have),
            ),
        ] {
            let short = need - a.have;
            if short > 0.5 && short > had.unwrap_or(0.0).max(0.0) + 0.5 {
                add(
                    format!("{}{set}", a.name),
                    format!("it leaves you {:.0} {} short{set}", short.ceil(), a.name),
                );
            }
        }
    }
    if let Some(free) = after.spirit_free
        && free < -0.5
        && free < before.spirit_free.unwrap_or(0.0) - 0.5
    {
        add(
            "Spirit".into(),
            format!("it leaves you {:.0} Spirit short", -free),
        );
    }
    for r in &after.resists {
        let old = before.resists.iter().find(|b| b.name == r.name);
        // Chaos resistance aside from the others: hardly any build has it at
        // its cap, so "further under the cap" would refuse most items. Its
        // worth is in the effective hit pool, which is weighed.
        if r.name == "Chaos" {
            continue;
        }
        if r.short > old.map_or(0.0, |o| o.short) + 0.5 {
            add(
                format!("{} resistance", r.name),
                format!(
                    "it leaves {} resistance {:.0}% under its cap",
                    r.name, r.short
                ),
            );
        }
    }
    if let (Some(was), Some(is)) = (speed_before, speed)
        && is < was - 0.005
    {
        add(
            "movement speed".into(),
            format!(
                "it slows you down by {:.0}% movement speed",
                (was - is) * 100.0
            ),
        );
    }
    for g in before.gems.iter().filter(|g| g.usable) {
        if after.gems.iter().any(|a| a.name == g.name && !a.usable) {
            add(g.name.clone(), format!("{} can't be used with it", g.name));
        }
    }
    out
}

/// Why an item that scored well isn't an upgrade: what wearing it breaks,
/// in plain words; empty for one that holds. Only what gets *worse* counts:
/// a build already short of Strength isn't helped by hearing nothing.
///
/// The rules are the optimizer's own guards, so that the watch never tells
/// of something the optimizer would refuse.
pub fn refused(before: &Facts, after: &Facts, worn: &Worn, least: f64) -> Vec<String> {
    let mut why = Vec::new();
    match worn.score {
        Some(s) if s >= least => {}
        Some(s) => why.push(format!(
            "really worn it is only {}",
            crate::trader::score_text(s)
        )),
        None => why.push("Path of Building couldn't score it worn".into()),
    }
    for d in worn.details.iter().filter(|d| d.change < -MOST_LOST) {
        why.push(format!(
            "it costs {} {}",
            crate::trader::score_text(d.change),
            d.label
        ));
    }
    why.extend(
        breaks(before, after, worn.speed_before, worn.speed)
            .into_iter()
            .map(|b| b.why),
    );
    why
}

/// What wearing the item changes that isn't wrong, but that a player would
/// be cross not to have heard: a skill the old item gave, and what must come
/// off for it (an off-hand, for a two-handed weapon).
pub fn notes(before: &Facts, after: &Facts, slot: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut lost: Vec<&str> = before
        .build
        .skills
        .iter()
        .map(|s| s.name.as_str())
        .filter(|n| !after.build.skills.iter().any(|a| a.name == *n))
        .collect();
    lost.dedup();
    for name in lost {
        out.push(format!("You lose {name}, which your old item gives"));
    }
    for s in &before.slots {
        let Some(item) = s.name.as_ref().filter(|_| s.slot != slot) else {
            continue;
        };
        // Sockets inside the old item go with it: their jewel can go in
        // another, so "comes off" is only for a slot still there.
        if after
            .slots
            .iter()
            .any(|a| a.slot == s.slot && a.name.is_none())
        {
            out.push(format!("Your {item} has to come off"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn watch(slots: &[&str]) -> Watch {
        Watch {
            slots: slots
                .iter()
                .map(|s| Slot {
                    slot: (*s).into(),
                    label: (*s).into(),
                })
                .collect(),
            ..Watch::default()
        }
    }

    fn rares(slot: &str) -> Target {
        Target::Rares { slot: slot.into() }
    }

    fn plan(uniques: &[&str], at: u64) -> Plan {
        Plan {
            query: Some(json!({})),
            uniques: uniques
                .iter()
                .map(|n| UniquePick {
                    name: (*n).into(),
                    base: String::new(),
                    score: 9.0,
                })
                .collect(),
            at,
        }
    }

    fn find(slot: &str, id: &str, at: u64) -> Find {
        Find {
            slot: slot.into(),
            label: slot.into(),
            worn: None,
            listing: serde_json::from_value(json!({
                "id": id,
                "listing": { "price": { "amount": 3, "currency": "divine" } },
            }))
            .unwrap(),
            title: "Sol Knot, Ruby Ring".into(),
            score: 6.0,
            details: vec![
                detail("Skill rotation DPS", 6.1),
                detail("Mana", 0.0),
                detail("Effective Hit Pool", -1.0),
            ],
            lines: Vec::new(),
            notes: Vec::new(),
            text: String::new(),
            at,
            seen: false,
        }
    }

    fn detail(label: &str, change: f64) -> ScoreDetail {
        ScoreDetail {
            label: label.into(),
            stat: String::new(),
            change,
            weight: 1.0,
        }
    }

    fn rates() -> Rates {
        Rates::from_overview(
            &serde_json::from_value(json!({
                "core": { "items": [], "rates": { "exalted": 200.0, "chaos": 20.0 },
                          "primary": "divine", "secondary": "chaos" },
                "lines": [], "items": [],
            }))
            .unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn a_budget_is_a_worth_in_any_currency() {
        assert_eq!(Budget::parse(""), None);
        assert_eq!(Budget::parse("0 divine"), None);
        assert_eq!(Budget::parse("NaN divine"), None);
        assert_eq!(Budget::parse("3 mirrors"), None);
        let b = Budget::parse(" 2.5 divine ").unwrap();
        assert_eq!(b.text(), "2.5 divine");
        let r = rates();
        assert_eq!(b.exalted(Some(&r)), Some(500.0));
        // Without rates only its own currency can be told.
        assert_eq!(b.exalted(None), None);
        let price = |amount, currency: &str| Price {
            amount,
            currency: currency.into(),
            kind: None,
        };
        assert!(b.allows(&price(2.5, "divine"), None));
        assert!(b.allows(&price(499.0, "exalted"), Some(&r)));
        assert!(!b.allows(&price(501.0, "exalted"), Some(&r)));
        assert!(!b.allows(&price(1.0, "exalted"), None));
        assert!(!b.allows(&price(1.0, "mirror"), Some(&r)));
    }

    #[test]
    fn each_slot_has_its_turn_and_none_twice_an_hour() {
        let mut w = watch(&["Helmet", "Ring 1", "Belt"]);
        let now = 100_000;
        let any = |_: &str| true;
        assert_eq!(w.next(&[], any, now), Some(rares("Helmet")));
        w.looked(&rares("Helmet"), now);
        // The slots the player took out are passed over.
        let skip = ["Ring 1".to_owned()];
        assert_eq!(w.next(&skip, any, now), Some(rares("Belt")));
        w.looked(&rares("Belt"), now + 600);
        assert_eq!(w.next(&skip, any, now + 700), None);
        // The one looked at longest ago first.
        assert_eq!(w.next(&skip, any, now + 2 * AGAIN), Some(rares("Helmet")));
    }

    #[test]
    fn uniques_in_reach_have_a_turn_of_their_own() {
        let mut w = watch(&["Ring 1"]);
        let now = 100_000;
        w.plans
            .insert("Ring 1".into(), plan(&["Dream", "Mirage"], now));
        w.looked(&rares("Ring 1"), now);
        let next = w.next(&[], |n| n == "Mirage", now);
        assert_eq!(
            next,
            Some(Target::Unique {
                slot: "Ring 1".into(),
                name: "Mirage".into()
            })
        );
        assert_eq!(w.next(&[], |_| false, now), None);
        // A slot PoB makes no search for: no turn wasted on it.
        w.plans.insert(
            "Ring 1".into(),
            Plan {
                query: None,
                ..plan(&[], now)
            },
        );
        assert_eq!(w.next(&[], |_| true, now + 2 * AGAIN), None);
    }

    #[test]
    fn looks_keep_their_pace_through_a_restart_and_a_changed_clock() {
        let mut w = watch(&["Belt"]);
        assert_eq!(w.due_in(5), 0);
        w.last = Some(100_000);
        assert_eq!(w.due_in(100_000), EVERY);
        assert_eq!(w.due_in(100_000 + EVERY), 0);
        assert_eq!(w.due_in(50_000), 0);
        // Another weight: everything is planned anew, at the same pace.
        let mut again: Watch = serde_json::from_str(&serde_json::to_string(&w).unwrap()).unwrap();
        assert_eq!(again, w);
        again.settle("other", "", BTreeMap::new(), 100_001);
        assert!(again.slots.is_empty());
        assert_eq!(again.last, w.last);
    }

    #[test]
    fn a_look_goes_on_to_listings_not_judged_yet() {
        let mut w = watch(&["Ring 1"]);
        let ids: Vec<String> = (0..60).map(|i| format!("id{i}")).collect();
        for id in &ids[..10] {
            w.judge("Ring 1", id, 1000);
        }
        assert_eq!(w.unjudged("Ring 1", &ids, 10), ids[10..20]);
        // For the other finger they are news.
        assert_eq!(w.unjudged("Ring 2", &ids, 10), ids[..10]);
        for id in &ids[..DEEPEST] {
            w.judge("Ring 1", id, 1000);
        }
        assert!(w.unjudged("Ring 1", &ids, 10).is_empty());
        // A day later they are looked at again.
        w.settle("", "", BTreeMap::new(), 1000 + JUDGED_KEPT);
        assert_eq!(w.unjudged("Ring 1", &ids, 10), ids[..10]);
    }

    #[test]
    fn only_what_no_longer_holds_is_forgotten() {
        let gear = |ring: &str| BTreeMap::from([("Ring 1".to_owned(), ring.to_owned())]);
        let mut w = watch(&["Ring 1", "Belt"]);
        w.settle("w", "j", gear("old"), 1000);
        w.slots = watch(&["Ring 1", "Belt"]).slots;
        let full = |w: &mut Watch| {
            for slot in ["Ring 1", "Belt"] {
                w.plans.insert(slot.into(), plan(&[], 1000));
                w.looked(&rares(slot), 1000);
                w.judge(slot, "x", 1000);
            }
            w.finds = vec![find("Ring 1", "a", 1000), find("Belt", "b", 1000)];
        };
        full(&mut w);
        let was = w.clone();
        w.settle("w", "j", gear("old"), 1001);
        assert_eq!(w, was, "nothing changed");
        // A new ring: only the ring's go.
        w.settle("w", "j", gear("new"), 1002);
        assert_eq!(w.plans.keys().collect::<Vec<_>>(), ["Belt"]);
        assert_eq!(w.finds.len(), 1);
        assert_eq!(w.finds[0].slot, "Belt");
        assert_eq!(w.unjudged("Ring 1", &["x".into()], 10).len(), 1);
        assert!(w.unjudged("Belt", &["x".into()], 10).is_empty());
        // Taken off: a change too.
        full(&mut w);
        w.settle("w", "j", BTreeMap::new(), 1003);
        assert!(!w.plans.contains_key("Ring 1"));
        // Another budget: judged anew, PoB's searches kept.
        full(&mut w);
        w.settle("w", "j2", BTreeMap::new(), 1004);
        assert_eq!(w.plans.len(), 2);
        assert!(w.finds.is_empty());
        assert_eq!(w.next(&[], |_| true, 1004 + AGAIN), Some(rares("Ring 1")));
        // Old finds go by themselves.
        full(&mut w);
        w.settle("w", "j2", BTreeMap::new(), 1000 + FIND_KEPT);
        assert!(w.finds.is_empty());
        assert!(w.plan("Belt", 1000 + PLAN_KEPT).is_none());
    }

    #[test]
    fn a_find_says_its_changes_and_counts_until_seen() {
        let mut w = watch(&["Ring 1"]);
        w.add(find("Ring 1", "a", 1));
        assert_eq!(
            w.finds[0].changes(),
            "+6.1% Skill rotation DPS, -1.0% Effective Hit Pool"
        );
        assert_eq!(w.finds[0].price().unwrap().to_string(), "3 div");
        assert!(w.told("a"));
        assert_eq!(w.unseen(), 1);
        w.see_all();
        assert_eq!(w.unseen(), 0);
        w.dismiss("a", 5);
        assert!(!w.told("a"));
        // Another copy of what was put away isn't news, for a day.
        assert!(w.told_of("Ring 1", "Sol Knot, Ruby Ring"));
        assert!(!w.told_of("Ring 2", "Sol Knot, Ruby Ring"));
        w.settle("", "", BTreeMap::new(), 5 + JUDGED_KEPT);
        assert!(!w.told_of("Ring 1", "Sol Knot, Ruby Ring"));
    }

    /// The first round is every slot's rares; then uniques take turns with
    /// them, each once a day.
    #[test]
    fn uniques_wait_for_every_slots_first_look_then_take_turns() {
        let mut w = watch(&["Helmet", "Ring 1"]);
        let any = |_: &str| true;
        let unique = |name: &str| Target::Unique {
            slot: "Helmet".into(),
            name: name.into(),
        };
        let mut now = 100_000;
        w.plans
            .insert("Helmet".into(), plan(&["Goldrim", "Hood"], now));
        let mut order = Vec::new();
        for _ in 0..8 {
            let Some(t) = w.next(&[], any, now) else {
                break;
            };
            w.looked(&t, now);
            order.push(t);
            now += AGAIN / 2;
        }
        assert_eq!(
            order,
            [
                rares("Helmet"),
                rares("Ring 1"),
                unique("Goldrim"),
                rares("Helmet"),
                unique("Hood"),
                rares("Ring 1"),
                rares("Helmet"),
                rares("Ring 1"),
            ]
        );
    }

    /// A look works on a copy: what the player did meanwhile stands.
    #[test]
    fn what_the_player_did_during_a_look_stands() {
        let mut shown = watch(&["Ring 1"]);
        for id in ["a", "b"] {
            shown.add(Find {
                title: id.into(),
                ..find("Ring 1", id, 1000)
            });
        }
        let mut looked = shown.clone();
        shown.dismiss("a", 2001);
        shown.see_all();
        shown.rotation = Some("Bossing".into());
        looked.add(find("Ring 1", "c", 2005));
        looked.follow(&shown, 2000);
        let left: Vec<(&str, bool)> = looked
            .finds
            .iter()
            .map(|f| (f.listing.id.as_str(), f.seen))
            .collect();
        assert_eq!(left, [("c", false), ("b", true)]);
        assert!(looked.told_of("Ring 1", "a"));
        assert_eq!(looked.rotation.as_deref(), Some("Bossing"));
    }

    fn facts(v: Value) -> Facts {
        serde_json::from_value(v).unwrap()
    }

    fn worn(score: f64) -> Worn {
        Worn {
            score: Some(score),
            speed_before: Some(1.3),
            speed: Some(1.3),
            ..Worn::default()
        }
    }

    /// The facts a build in order has.
    fn sound() -> Value {
        json!({
            "attributes": [{ "name": "Strength", "have": 100, "need": 100, "other_set": 90 }],
            "spirit_free": 5,
            "resists": [{ "name": "Fire", "have": 75, "short": 0 },
                        { "name": "Chaos", "have": 10, "short": 65 }],
            "gems": [{ "name": "Viper Strike", "usable": true }],
        })
    }

    #[test]
    fn an_upgrade_that_breaks_nothing_holds() {
        let f = facts(sound());
        assert!(refused(&f, &f, &worn(6.0), 5.0).is_empty());
        // Chaos resistance falls: its worth is in the effective hit pool.
        let mut v = sound();
        v["resists"][1]["short"] = json!(80);
        assert!(refused(&f, &facts(v), &worn(6.0), 5.0).is_empty());
    }

    #[test]
    fn an_item_that_breaks_something_is_refused_and_says_what() {
        let before = facts(sound());
        let why = |change: &dyn Fn(&mut Value)| {
            let mut v = sound();
            change(&mut v);
            refused(&before, &facts(v), &worn(6.0), 5.0)
        };
        assert_eq!(
            why(&|v| v["attributes"][0]["have"] = json!(88)),
            [
                "it leaves you 12 Strength short",
                "it leaves you 2 Strength short for your other weapon set"
            ]
        );
        assert_eq!(
            why(&|v| v["spirit_free"] = json!(-20)),
            ["it leaves you 20 Spirit short"]
        );
        assert_eq!(
            why(&|v| v["resists"][0]["short"] = json!(14)),
            ["it leaves Fire resistance 14% under its cap"]
        );
        assert_eq!(
            why(&|v| v["gems"][0]["usable"] = json!(false)),
            ["Viper Strike can't be used with it"]
        );
        let mut slow = worn(6.0);
        slow.speed = Some(1.2);
        assert_eq!(
            refused(&before, &before, &slow, 5.0),
            ["it slows you down by 10% movement speed"]
        );
        // Good on paper only, or paid for with a lot of something weighed.
        assert_eq!(
            refused(&before, &before, &worn(2.0), 5.0),
            ["really worn it is only +2.0%"]
        );
        let mut traded = worn(12.0);
        traded.details = vec![detail("Effective Hit Pool", -20.0)];
        assert_eq!(
            refused(&before, &before, &traded, 5.0),
            ["it costs -20.0% Effective Hit Pool"]
        );
    }

    /// A gap that was there before isn't the item's doing.
    #[test]
    fn an_old_gap_isnt_held_against_the_item() {
        let mut v = sound();
        v["attributes"][0]["have"] = json!(80);
        v["spirit_free"] = json!(-20);
        v["resists"][0]["short"] = json!(14);
        v["gems"][0]["usable"] = json!(false);
        let f = facts(v);
        assert!(refused(&f, &f, &worn(6.0), 5.0).is_empty());
    }

    #[test]
    fn what_goes_with_the_old_item_is_said() {
        let before = facts(json!({
            "skills": [{ "name": "Viper Strike", "group": 1, "active": 1 },
                       { "name": "Malice", "group": 2, "active": 1 }],
            "slots": [{ "slot": "Weapon 1", "name": "Old Club" },
                      { "slot": "Weapon 2", "name": "Doom Ward" },
                      { "slot": "Weapon 1 Jewel Socket 1", "name": "Ruby" }],
        }));
        let after = facts(json!({
            "skills": [{ "name": "Viper Strike", "group": 1, "active": 1 }],
            "slots": [{ "slot": "Weapon 1", "name": "New Staff" },
                      { "slot": "Weapon 2" }],
        }));
        assert_eq!(
            notes(&before, &after, "Weapon 1"),
            [
                "You lose Malice, which your old item gives",
                "Your Doom Ward has to come off"
            ]
        );
    }
}
