//! The next five buys: an optimizer result put in the order to buy it.
//!
//! A search's result is a build to end up with, bought over days. In the
//! order the search found its changes, a player who can pay for one of them
//! today may be left with Fire resistance under its cap, or a gem switched
//! off, until the item that makes up for it is bought too. This module picks
//! the order: each buy the one that gives most for its price of those that
//! leave nothing broken, worked out on the build with the buys before it
//! (Ches approved the idea on 2026-12-26: "so requirements and resistances
//! hold after every step").
//!
//! How it is decided:
//! - **What the search weighed decides what "most" is**: its goal and EHP by
//!   the DPS to EHP slider, as one score ([`score`]).
//! - **What holds is judged by the upgrade watch's rules**
//!   ([`crate::upgrade_watch::breaks`]) against the build as it is, so
//!   the app says one thing everywhere. What the finished result gives up
//!   anyway (a search told it may) isn't held against a step on the way.
//! - **An item that breaks something is paired with the buy that mends it**,
//!   the cheapest that does, and the two are one step.
//! - **What costs nothing goes first**: the passives, the supports that
//!   aren't Lineage and jewels already owned. It isn't one of the five.
//!
//! Path of Building does the numbers, through [`Bench`]: this module only
//! says what to try. Each try may play a whole skill rotation out, seconds
//! of work, so they are saved where they can be (see [`order`]).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::checkup::Facts;
use crate::optimize::{Numbers, OptimizeInfo, OptimizeRequest, UniquePrices, gems_first};
use crate::pob::{Change, NewItem};
use crate::upgrade_watch::breaks;

/// How many buys are listed. Five is the feature's name and about as far
/// ahead as prices hold; what is left after them is only counted.
pub const BUYS: usize = 5;

/// The least gain (a share of the score) for a buy to be ranked by its
/// price. Under it, a 1 exalted rune worth 0.1% would beat every real
/// upgrade "for the money" and five of them would fill the list; they come
/// after everything worth more.
const WORTH_IT: f64 = 0.01;

/// Under this a change is the calculation's own rounding, not a gain.
const NOTHING: f64 = 0.0005;

/// One thing to buy (or, the free one, to do): the moves of the search it
/// stands for, together since they can't be had apart (a two-handed weapon
/// and the off-hand it takes off).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Buy {
    /// Indexes into the search's moves.
    pub moves: Vec<usize>,
    /// In the prices' currency; none: not known.
    pub price: Option<f64>,
    /// The passives and the rest that costs nothing.
    pub free: bool,
    /// Of no use without the free changes: a jewel for a socket that only
    /// the search's passives reach.
    pub needs_free: bool,
    /// Its edits, each with its place among all of the search's (they are
    /// made in that order whichever of the buys are in).
    changes: Vec<(usize, Change)>,
}

/// The build's numbers with some of the buys in it.
#[derive(Debug, Clone, Default)]
pub struct Worn {
    pub facts: Facts,
    /// Movement speed, as a multiplier.
    pub speed: Option<f64>,
}

/// Path of Building with the build the search began from.
pub trait Bench {
    /// Puts the build as it was with exactly these edits, and says what
    /// holds in it. An error is these edits': others may still go in.
    fn wear(&mut self, changes: &[Change]) -> Result<Worn, String>;
    /// The search's numbers for the build last worn. Asked apart from
    /// [`Bench::wear`] as they take far longer (a skill rotation).
    fn numbers(&mut self) -> Result<Numbers, String>;
    /// The answer isn't wanted any more.
    fn given_up(&self) -> bool {
        false
    }
}

/// A step of the order: what to buy, and the build's numbers after it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// Indexes into the search's moves.
    pub moves: Vec<usize>,
    /// How many separate buys it is: more than one when the first breaks
    /// something without the others.
    pub parts: usize,
    /// What it costs, all of it; none: not known (of a part, at least).
    pub price: Option<f64>,
    /// Costs nothing: the passives and gems.
    pub free: bool,
    pub after: Numbers,
    /// Why its parts go together: what the first breaks alone.
    pub mends: Vec<String>,
}

/// The order found.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NextBuys {
    /// The build as it is.
    pub before: Numbers,
    /// With everything the search changed.
    pub all: Numbers,
    pub steps: Vec<Step>,
    /// Buys left after these steps.
    pub left: usize,
    /// The changes that cost nothing are in none of these steps: they only
    /// pay off, or only hold, with more of the buys in.
    pub free_left: bool,
    /// Set when the rest was tried and gives nothing more by itself.
    pub rest_adds_nothing: bool,
    /// Still being worked out: these are the steps settled so far.
    pub working: bool,
}

impl NextBuys {
    /// What the steps up to `at` (counted from 0, that one included) cost
    /// together, and whether the price of any isn't known.
    pub fn spent(&self, at: usize) -> (f64, bool) {
        let upto = &self.steps[..=at.min(self.steps.len().saturating_sub(1))];
        (
            upto.iter().filter_map(|s| s.price).sum(),
            upto.iter().any(|s| s.price.is_none()),
        )
    }

    /// The build's numbers before step `at`.
    pub fn before_step(&self, at: usize) -> &Numbers {
        match at.checked_sub(1) {
            Some(i) => &self.steps[i].after,
            None => &self.before,
        }
    }
}

/// What there is to buy in a search's result, without the moves ticked off
/// in the window (`left_out`, and the whole tree unless `tree`). `priced`:
/// today's prices, for a unique or a Lineage gem the search kept none of.
pub fn buys(
    info: &OptimizeInfo,
    left_out: &BTreeSet<usize>,
    tree: bool,
    priced: Option<&UniquePrices>,
) -> Vec<Buy> {
    let mut out: Vec<Buy> = Vec::new();
    let mut free = Buy {
        price: Some(0.0),
        free: true,
        ..Buy::default()
    };
    // Which buy edits each of the build's own items: a rune and an anoint
    // put on one item are two moves, the later one's text holding both.
    let mut edits: BTreeMap<u32, usize> = BTreeMap::new();
    // An item that has to come off for the next one ("Take off ...").
    let mut comes_off: Vec<(usize, Change)> = Vec::new();
    let price_of = |name: &str| priced.and_then(|p| p.prices.get(name)).copied();
    for (at, m) in info.moves.iter().enumerate() {
        if m.is_passive() {
            if tree && !info.undone(at) {
                free.moves.push(at);
            }
            continue;
        }
        if left_out.contains(&at) || (!tree && info.needs_tree(&m.change)) {
            continue;
        }
        // (Place 0 is the tree's: everything else goes in after it.)
        let change = (at + 1, m.change.clone());
        match &m.change {
            Change::AddGem { name, .. } => {
                let price = m.price.or_else(|| price_of(name));
                if price.is_none() && !m.lineage {
                    free.moves.push(at);
                    free.changes.push(change);
                } else {
                    out.push(Buy {
                        moves: vec![at],
                        price,
                        changes: vec![change],
                        ..Buy::default()
                    });
                }
            }
            Change::Unequip { .. } if m.kind == "item" => comes_off.push(change),
            Change::EditItem { id, .. } => {
                if let Some(&of) = edits.get(id) {
                    let buy = &mut out[of];
                    buy.moves.push(at);
                    buy.price = buy.price.zip(m.price).map(|(a, b)| a + b);
                    buy.changes.pop();
                    buy.changes.push(change);
                } else {
                    edits.insert(*id, out.len());
                    out.push(Buy {
                        moves: vec![at],
                        price: m.price,
                        changes: vec![change],
                        ..Buy::default()
                    });
                }
            }
            Change::AddItem { item, .. } => {
                let known = match item {
                    // "Andvarius, Gold Ring", as PoB names it.
                    NewItem::Unique { name } => {
                        price_of(name.split_once(", ").map_or(name, |(n, _)| n))
                    }
                    _ => None,
                };
                let mut changes = std::mem::take(&mut comes_off);
                let mut moves: Vec<usize> = changes.iter().map(|(place, _)| place - 1).collect();
                moves.push(at);
                changes.push(change);
                out.push(Buy {
                    moves,
                    price: m.price.or(known),
                    needs_free: info.needs_tree(&m.change),
                    changes,
                    ..Buy::default()
                });
            }
            // The build's own jewels moved, a skill turned on for the other
            // weapon set: nothing to pay for.
            _ => {
                free.moves.push(at);
                free.changes.push(change);
            }
        }
    }
    // An item off with nothing after it to put on.
    for (place, change) in comes_off {
        free.moves.push(place - 1);
        free.changes.push((place, change));
    }
    if tree && !info.tree_alloc.is_empty() && info.moves.iter().any(|m| m.is_passive()) {
        // Whole, as the search ended it: passives one by one can't be
        // played back (see `OptimizeInfo::changes`).
        free.changes.push((
            0,
            Change::SetTree {
                nodes: info.tree_alloc.clone(),
                chosen: info.tree_chosen.clone(),
                weapon_sets: info.tree_weapon_sets.clone(),
            },
        ));
    } else if tree {
        free.changes.extend(
            info.moves
                .iter()
                .enumerate()
                .filter(|(_, m)| m.is_passive())
                .map(|(at, m)| (at + 1, m.change.clone())),
        );
    }
    if !free.changes.is_empty() {
        out.push(free);
    }
    out
}

/// The edits that put these of the `buys` in the build.
fn edits(buys: &[Buy], of: &BTreeSet<usize>) -> Vec<Change> {
    let mut all: Vec<(usize, Change)> = of
        .iter()
        .flat_map(|b| buys[*b].changes.iter().cloned())
        .collect();
    all.sort_by_key(|(place, _)| *place);
    gems_first(all.into_iter().map(|(_, c)| c).collect())
}

/// The search's own score of a build (driver.lua's `score`): its goal and
/// EHP as the slider weighs them, each against the build as it was, so 1 is
/// that build. Kept in step with it by the test against Path of Building
/// (`the_next_buys_hold_at_every_step`).
pub fn score(ask: &OptimizeRequest, before: &Numbers, now: &Numbers) -> f64 {
    // A goal that starts at nothing is measured against 1.
    let ratio = |b: f64, n: f64| if b > 1e-3 { n / b } else { n };
    let ehp_of = |n: &Numbers| n.ehp_counted.or(n.ehp).unwrap_or(0.0);
    let ehp = |b: &Numbers, n: &Numbers| match ehp_of(b) {
        e if e > 0.0 => (ehp_of(n) / e).min(1e6),
        _ => 1.0,
    };
    let (mut goal, mut hits) = (ratio(before.score, now.score), ehp(before, now));
    // Both weapon sets searched: each against its own start, by its weight.
    if let (Some(sets), Some(b), Some(n)) = (&ask.weapon_sets, &before.set2, &now.set2) {
        let one = f64::from(sets.shares().0) / 100.0;
        goal = one * goal + (1.0 - one) * ratio(b.score, n.score);
        hits = one * hits + (1.0 - one) * ehp(b, n);
    }
    let share = match (ask.goal.as_str(), ask.balance) {
        ("defence" | "both", _) => 1.0,
        (_, Some(_)) => ask.dps_share().max(0.002),
        _ => ask.dps_share(),
    };
    if share >= 1.0 {
        return goal;
    }
    goal.max(1e-9).powf(share) * hits.max(1e-9).powf(1.0 - share)
}

/// What a try came to.
#[derive(Debug, Clone)]
struct Tried {
    /// The buys put in together.
    group: BTreeSet<usize>,
    /// The score with them against the score before them, less 1.
    gain: f64,
    after: Numbers,
    /// What the first breaks alone, when others are in to mend it.
    mends: Vec<String>,
    /// The step it was tried at.
    step: usize,
}

/// How good a try is: whether it is worth ranking by price at all, whether
/// its price is known, then its gain for the money.
fn rank(t: &Tried, buys: &[Buy]) -> (bool, bool, f64) {
    let gain = (1.0 + t.gain).max(1e-9).ln();
    match cost(&t.group, buys) {
        Some(p) if p <= 0.0 => (true, true, f64::INFINITY),
        Some(p) => (t.gain >= WORTH_IT, true, gain / p),
        None => (t.gain >= WORTH_IT, false, gain),
    }
}

fn cost(group: &BTreeSet<usize>, buys: &[Buy]) -> Option<f64> {
    group.iter().map(|b| buys[*b].price).sum()
}

/// Puts `buys` in order, giving `told` the steps settled so far each time
/// there is another. `None`: given up on the way.
///
/// The whole of it is a greedy choice: of what's left, the best for its
/// price that breaks nothing. Trying everything that's left at every step
/// would be some fifty builds, a rotation played out on each. But a buy
/// rarely gains more once another is in, so the order of the last step's
/// tries is a good guess at this one's: only the one that looks best is
/// tried again, and taken if it still is.
pub fn order(
    ask: &OptimizeRequest,
    buys: &[Buy],
    bench: &mut dyn Bench,
    told: &mut dyn FnMut(&NextBuys),
) -> Result<Option<NextBuys>, String> {
    let nothing = BTreeSet::new();
    let start = bench.wear(&edits(buys, &nothing))?;
    let before = bench.numbers()?;
    let mut out = NextBuys {
        before: before.clone(),
        left: buys.iter().filter(|b| !b.free).count(),
        free_left: buys.iter().any(|b| b.free),
        working: true,
        ..NextBuys::default()
    };
    told(&out);
    // The finished build: what it gives up, no step is blamed for.
    let everything: BTreeSet<usize> = (0..buys.len()).collect();
    let end = bench.wear(&edits(buys, &everything))?;
    out.all = bench.numbers()?;
    let given_up_anyway: BTreeSet<String> =
        breaks(&start.facts, &end.facts, start.speed, end.speed)
            .into_iter()
            .map(|b| b.what)
            .collect();

    let mut run = Run {
        ask,
        buys,
        bench,
        start,
        given_up_anyway,
        before,
        have: nothing,
        score: 1.0,
        step: 0,
    };
    let mut tried: Vec<Option<Tried>> = vec![None; buys.len()];
    // What gained nothing or didn't hold, and the step it was tried at. Only
    // looked at again, further on, once nothing better is left: most never
    // come to anything by themselves, and each look takes seconds.
    let mut hopeless: BTreeMap<usize, usize> = BTreeMap::new();
    let mut counted = 0;
    while counted < BUYS && run.have.len() < buys.len() {
        let best = loop {
            if run.bench.given_up() {
                return Ok(None);
            }
            // Anything not tried yet, first: it has no guess to go by.
            let left = |b: &usize| !run.have.contains(b) && !hopeless.contains_key(b);
            if let Some(b) = (0..buys.len()).filter(left).find(|b| tried[*b].is_none()) {
                match run.attempt(b) {
                    Some(t) => tried[b] = Some(t),
                    None => {
                        hopeless.insert(b, run.step);
                    }
                }
                continue;
            }
            let best = (0..buys.len())
                .filter(left)
                .filter_map(|b| tried[b].as_ref().map(|t| (b, t)))
                .max_by(|(_, x), (_, y)| {
                    let (x, y) = (rank(x, buys), rank(y, buys));
                    (x.0, x.1).cmp(&(y.0, y.1)).then(x.2.total_cmp(&y.2))
                });
            match best {
                Some((_, t)) if t.step == run.step => break Some(t.clone()),
                Some((b, _)) => tried[b] = None,
                // Those that came to nothing before the last steps.
                None => {
                    let earlier = hopeless.len();
                    hopeless.retain(|_, at| *at == run.step);
                    if hopeless.len() == earlier {
                        break None;
                    }
                }
            }
        };
        let best = match best {
            Some(t) => t,
            // Nothing left helps by itself, though it did help the search:
            // the parts of something that only works whole. In one go, then.
            None => match run.the_rest() {
                Some(t) => t,
                None => {
                    out.rest_adds_nothing = true;
                    break;
                }
            },
        };
        run.score *= 1.0 + best.gain;
        run.have.extend(&best.group);
        run.step += 1;
        // The free changes are a step of their own, but not one of the five.
        let paid: Vec<usize> = best
            .group
            .iter()
            .copied()
            .filter(|b| !buys[*b].free)
            .collect();
        counted += usize::from(!paid.is_empty());
        out.left -= paid.len();
        out.free_left &= paid.len() == best.group.len();
        out.steps.push(Step {
            moves: best
                .group
                .iter()
                .flat_map(|b| buys[*b].moves.iter().copied())
                .collect(),
            parts: paid.len().max(1),
            price: cost(&best.group, buys),
            free: paid.is_empty(),
            after: best.after,
            mends: best.mends,
        });
        told(&out);
    }
    out.working = false;
    Ok(Some(out))
}

/// The state of [`order`]'s search.
struct Run<'a> {
    ask: &'a OptimizeRequest,
    buys: &'a [Buy],
    bench: &'a mut dyn Bench,
    start: Worn,
    given_up_anyway: BTreeSet<String>,
    before: Numbers,
    /// The buys of the steps settled.
    have: BTreeSet<usize>,
    /// The score with them (1: the build as it was).
    score: f64,
    step: usize,
}

impl Run<'_> {
    /// `group` put in on top of what's bought: what it breaks, in words.
    fn wear(&mut self, group: &BTreeSet<usize>) -> Result<Vec<String>, String> {
        let all: BTreeSet<usize> = self.have.union(group).copied().collect();
        let worn = self.bench.wear(&edits(self.buys, &all))?;
        Ok(
            breaks(&self.start.facts, &worn.facts, self.start.speed, worn.speed)
                .into_iter()
                .filter(|b| !self.given_up_anyway.contains(&b.what))
                .map(|b| b.why)
                .collect(),
        )
    }

    /// What `group`, just worn, gains; none: nothing.
    fn gains(&mut self, group: BTreeSet<usize>, mends: Vec<String>) -> Option<Tried> {
        let after = self.bench.numbers().ok()?;
        let gain = score(self.ask, &self.before, &after) / self.score - 1.0;
        (gain.is_finite() && gain > NOTHING).then_some(Tried {
            group,
            gain,
            after,
            mends,
            step: self.step,
        })
    }

    /// `buy`, with the cheapest other one that mends what it breaks if it
    /// can't stand alone; none: it gains nothing now, or nothing mends it.
    fn attempt(&mut self, buy: usize) -> Option<Tried> {
        let mut group = BTreeSet::from([buy]);
        // A jewel whose socket only the passives reach brings them along.
        if self.buys[buy].needs_free {
            group.extend(
                (0..self.buys.len()).filter(|b| self.buys[*b].free && !self.have.contains(b)),
            );
        }
        // An edit PoB refuses on this build may go in once another is in:
        // looked at again at the next step.
        let broken = self.wear(&group).ok()?;
        if broken.is_empty() {
            return self.gains(group, Vec::new());
        }
        let mut others: Vec<usize> = (0..self.buys.len())
            .filter(|b| !self.have.contains(b) && !group.contains(b))
            .collect();
        let price = |b: &usize| self.buys[*b].price.unwrap_or(f64::INFINITY);
        others.sort_by(|a, b| price(a).total_cmp(&price(b)));
        for other in others {
            if self.bench.given_up() {
                return None;
            }
            let mut both = group.clone();
            both.insert(other);
            if self.wear(&both).is_ok_and(|b| b.is_empty()) {
                return self.gains(both, broken);
            }
        }
        None
    }

    /// Everything not bought yet, at once.
    fn the_rest(&mut self) -> Option<Tried> {
        let rest: BTreeSet<usize> = (0..self.buys.len())
            .filter(|b| !self.have.contains(b))
            .collect();
        let broken = self.wear(&rest).ok()?;
        if !broken.is_empty() {
            return None;
        }
        self.gains(rest, Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checkup::{Attribute, Resist};
    use crate::optimize::Move;

    /// A stand-in for PoB: each item worth a share more damage, giving or
    /// taking Fire resistance and Strength; a build needs 0 of each.
    struct Fake {
        /// By the item's text: damage times this, fire, strength.
        items: BTreeMap<&'static str, (f64, f64, f64)>,
        fire: f64,
        worn: f64,
        numbers: usize,
        stop_after: usize,
    }

    impl Fake {
        fn new(items: &[(&'static str, f64, f64, f64)]) -> Fake {
            Fake {
                items: items
                    .iter()
                    .map(|(n, d, f, s)| (*n, (*d, *f, *s)))
                    .collect(),
                fire: 0.0,
                worn: 1.0,
                numbers: 0,
                stop_after: usize::MAX,
            }
        }
    }

    impl Bench for Fake {
        fn wear(&mut self, changes: &[Change]) -> Result<Worn, String> {
            let (mut dps, mut fire, mut strength) = (1.0, self.fire, 0.0);
            for c in changes {
                let name = match c {
                    Change::AddItem {
                        item: NewItem::Text { item },
                        ..
                    }
                    | Change::EditItem { item, .. } => item.as_str(),
                    Change::AddGem { name, .. } => name.as_str(),
                    Change::SetTree { .. } => "tree",
                    _ => continue,
                };
                let (d, f, s) = self.items[name];
                dps *= d;
                fire += f;
                strength += s;
            }
            self.worn = dps;
            let mut facts = Facts::default();
            facts.resists.push(Resist {
                name: "Fire".into(),
                have: 75.0,
                short: (-fire).max(0.0),
                ..Default::default()
            });
            facts.attributes.push(Attribute {
                name: "Strength".into(),
                have: strength,
                ..Default::default()
            });
            Ok(Worn { facts, speed: None })
        }

        fn numbers(&mut self) -> Result<Numbers, String> {
            self.numbers += 1;
            Ok(dps(self.worn * 1000.0))
        }

        fn given_up(&self) -> bool {
            self.numbers >= self.stop_after
        }
    }

    fn dps(v: f64) -> Numbers {
        Numbers {
            score: v,
            ehp: Some(10_000.0),
            ..Numbers::default()
        }
    }

    fn bought(name: &str, slot: &str, price: Option<f64>) -> Move {
        let mut m: Move = serde_json::from_value(serde_json::json!({
            "kind": "item", "text": name, "gain": "", "price": price,
            "change": { "kind": "add_item", "source": "text", "item": name,
                "wear": true, "slot": slot },
        }))
        .unwrap();
        m.price = price;
        m
    }

    fn result(moves: Vec<Move>) -> OptimizeInfo {
        OptimizeInfo {
            moves,
            ..OptimizeInfo::default()
        }
    }

    fn ask() -> OptimizeRequest {
        OptimizeRequest {
            balance: Some(1.0),
            ..OptimizeRequest::default()
        }
    }

    fn found(info: &OptimizeInfo, fake: &mut Fake) -> NextBuys {
        let buys = buys(info, &BTreeSet::new(), true, None);
        order(&ask(), &buys, fake, &mut |_| {}).unwrap().unwrap()
    }

    /// The names of each step's moves.
    fn names<'a>(info: &'a OptimizeInfo, n: &NextBuys) -> Vec<Vec<&'a str>> {
        n.steps
            .iter()
            .map(|s| {
                s.moves
                    .iter()
                    .map(|m| info.moves[*m].text.as_str())
                    .collect()
            })
            .collect()
    }

    #[test]
    fn the_best_for_its_price_goes_first_and_small_change_last() {
        let info = result(vec![
            bought("dear", "Amulet", Some(100.0)),
            bought("cheap", "Belt", Some(5.0)),
            // The most for its price by far, and not worth a trip.
            bought("tiny", "Ring 1", Some(0.01)),
            bought("unpriced", "Ring 2", None),
        ]);
        let mut fake = Fake::new(&[
            ("dear", 1.5, 0.0, 0.0),
            ("cheap", 1.1, 0.0, 0.0),
            ("tiny", 1.002, 0.0, 0.0),
            ("unpriced", 1.3, 0.0, 0.0),
        ]);
        let n = found(&info, &mut fake);
        assert_eq!(
            names(&info, &n),
            [["cheap"], ["dear"], ["unpriced"], ["tiny"]]
        );
        assert_eq!(n.spent(1), (105.0, false));
        assert_eq!(n.spent(3), (105.01, true), "one has no price");
        assert_eq!((n.left, n.working), (0, false));
        // The build, the finished one, each buy once, and each step's best
        // again: not all that's left at every step.
        assert!(fake.numbers <= 2 + 4 + 4, "{}", fake.numbers);
    }

    #[test]
    fn a_buy_that_breaks_something_comes_with_what_mends_it() {
        let info = result(vec![
            bought("sword", "Weapon 1", Some(10.0)),
            bought("dear ring", "Ring 1", Some(8.0)),
            bought("ring", "Ring 2", Some(1.0)),
        ]);
        let mut fake = Fake::new(&[
            ("sword", 2.0, -20.0, 0.0),
            ("dear ring", 1.0, 30.0, 0.0),
            ("ring", 1.0, 25.0, 0.0),
        ]);
        let n = found(&info, &mut fake);
        assert_eq!(names(&info, &n), [["sword", "ring"]]);
        assert_eq!((n.steps[0].parts, n.steps[0].price), (2, Some(11.0)));
        assert_eq!(
            n.steps[0].mends,
            ["it leaves Fire resistance 20% under its cap"]
        );
        // The other ring does nothing for the build: said, not listed.
        assert_eq!((n.left, n.rest_adds_nothing), (1, true));
    }

    #[test]
    fn what_the_whole_result_gives_up_holds_no_step_back() {
        let info = result(vec![bought("sword", "Weapon 1", Some(10.0))]);
        let mut fake = Fake::new(&[("sword", 2.0, -20.0, 0.0)]);
        assert_eq!(names(&info, &found(&info, &mut fake)), [["sword"]]);
    }

    /// Three that only hold together: no pair does, so they go as one step.
    #[test]
    fn what_only_works_whole_is_one_step() {
        let info = result(vec![
            bought("sword", "Weapon 1", Some(10.0)),
            bought("a", "Ring 1", Some(1.0)),
            bought("b", "Ring 2", Some(1.0)),
        ]);
        let mut fake = Fake::new(&[
            ("sword", 2.0, -20.0, 0.0),
            ("a", 1.0, 10.0, 0.0),
            ("b", 1.0, 10.0, 0.0),
        ]);
        let n = found(&info, &mut fake);
        assert_eq!(names(&info, &n), [["sword", "a", "b"]]);
        assert_eq!(n.steps[0].parts, 3);
    }

    #[test]
    fn what_costs_nothing_is_first_and_not_one_of_the_five() {
        let mut moves = vec![
            serde_json::from_value(serde_json::json!({
                "kind": "passive", "text": "Allocate X", "gain": "",
                "change": { "kind": "alloc", "node": 7 } }))
            .unwrap(),
            serde_json::from_value(serde_json::json!({
                "kind": "gem", "text": "gem", "gain": "",
                "change": { "kind": "add_gem", "group": 1, "name": "gem" } }))
            .unwrap(),
            serde_json::from_value(serde_json::json!({
                "kind": "gem", "text": "lineage", "gain": "", "lineage": true,
                "change": { "kind": "add_gem", "group": 1, "name": "lineage" } }))
            .unwrap(),
        ];
        let slots = ["Ring 1", "Ring 2", "Amulet", "Belt", "Helmet", "Boots"];
        let items = ["1", "2", "3", "4", "5", "6"];
        moves.extend(
            items
                .iter()
                .zip(slots)
                .map(|(n, s)| bought(n, s, Some(n.parse().unwrap()))),
        );
        let info = OptimizeInfo {
            tree_alloc: vec![7],
            ..result(moves)
        };
        let mut of: Vec<_> = items.iter().map(|n| (*n, 1.1, 0.0, 0.0)).collect();
        of.extend([
            ("tree", 1.05, 0.0, 0.0),
            ("gem", 1.05, 0.0, 0.0),
            ("lineage", 1.9, 0.0, 0.0),
        ]);
        let n = found(&info, &mut Fake::new(&of));
        assert!(n.steps[0].free && !n.free_left);
        assert_eq!(n.steps[0].moves, [0, 1]);
        assert_eq!(n.steps.len(), 1 + BUYS);
        // A Lineage gem is never called free for want of its price.
        assert_eq!(n.left, 2);
        let mut prices = UniquePrices::default();
        prices.prices.insert("lineage".into(), 0.5);
        let priced = buys(&info, &BTreeSet::new(), true, Some(&prices));
        assert_eq!(priced[0].price, Some(0.5));
    }

    #[test]
    fn ticked_off_moves_are_left_out_and_one_items_edits_are_one_buy() {
        let edit = |text: &str, price: f64| -> Move {
            serde_json::from_value(serde_json::json!({
                "kind": "socket", "text": text, "gain": "", "price": price,
                "change": { "kind": "edit_item", "id": 4, "item": text } }))
            .unwrap()
        };
        let info = result(vec![
            edit("rune", 1.0),
            bought("ring", "Ring 1", Some(3.0)),
            edit("rune and anoint", 2.0),
        ]);
        let all = buys(&info, &BTreeSet::new(), true, None);
        assert_eq!(all.len(), 2);
        assert_eq!((&all[0].moves[..], all[0].price), (&[0, 2][..], Some(3.0)));
        assert_eq!(
            edits(&all, &BTreeSet::from([0])),
            [info.moves[2].change.clone()]
        );
        let less = buys(&info, &BTreeSet::from([1]), true, None);
        assert_eq!(less.len(), 1);
    }

    #[test]
    fn it_can_be_given_up() {
        let info = result(vec![
            bought("a", "Ring 1", Some(1.0)),
            bought("b", "Belt", Some(1.0)),
        ]);
        let mut fake = Fake::new(&[("a", 1.2, 0.0, 0.0), ("b", 1.1, 0.0, 0.0)]);
        fake.stop_after = 3;
        let all = buys(&info, &BTreeSet::new(), true, None);
        assert_eq!(order(&ask(), &all, &mut fake, &mut |_| {}), Ok(None));
    }

    #[test]
    fn the_score_weighs_ehp_as_the_slider_does() {
        let mut ask = ask();
        ask.balance = Some(0.75);
        let before = dps(1000.0);
        let after = Numbers {
            ehp: Some(20_000.0),
            ..dps(1000.0)
        };
        assert!((score(&ask, &before, &after) - 2f64.powf(0.25)).abs() < 1e-9);
        ask.balance = Some(1.0);
        assert_eq!(score(&ask, &before, &after), 1.0);
    }
}
