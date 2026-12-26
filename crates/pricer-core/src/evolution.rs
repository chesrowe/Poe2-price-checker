//! Build evolution: the ideas a long search tried, as a family tree, and
//! the best one for the money there is to spend.
//!
//! A long search left running all season (Ches approved this on 2026-12-26:
//! "each morning it shows a short family tree of the ideas it tried and the
//! best new one you can afford") keeps its ten best builds whole and forgets
//! the rest. Ten bests say where it got to, not how, and are nearly always
//! the ten dearest. So it keeps two things more:
//!
//! - **Every idea, in short** ([`Idea`]): the items it puts on, what it
//!   gains and costs, and when it was found. Small enough for a hundred of
//!   them in a file that is written every few seconds.
//! - **The best build for each price, whole** ([`Priced`]): one that no
//!   other beats for the same money or less. Whatever amount is typed in,
//!   the best build it buys is among them.
//!
//! **Who an idea comes from is worked out, not recorded.** The search makes
//! each try from the optimizer's answer and picks its uniques by chance or
//! in order, so "made from" would read "the quick answer" on every line.
//! What a reader wants is which earlier idea this one is a step away from:
//! the one found before it that has the fewest items different.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::long_search::{Find, LongState};
use crate::optimize::{Move, Numbers, UniquePrices};
use crate::pob::Change;

/// How many ideas are kept. Past it the ones that gained least go: a tree
/// of hundreds is read by nobody, and all of them are in one file.
pub const IDEAS: usize = 120;

/// How many builds are kept whole for their price. They hold every item's
/// text, so a few are as large as all the ideas together.
pub const PRICED: usize = 8;

/// How many ideas the short tree shows.
pub const SHORT: usize = 8;

/// An item an idea puts on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Piece {
    /// PoB's name of its slot (empty: an old find's, which didn't say).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub slot: String,
    pub name: String,
    /// For its picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rarity: Option<String>,
}

/// One idea of a long search: a set of items, polished as well as the
/// search managed. The same items found again with better gems are the same
/// idea, better.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Idea {
    #[serde(default)]
    pub pieces: Vec<Piece>,
    /// Found by searching whole passive trees: an idea of its own, though
    /// its items are another's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tree: bool,
    #[serde(default)]
    pub stage: String,
    pub score: f64,
    /// The score of the build it was found on, nothing changed.
    #[serde(default)]
    pub start: Option<f64>,
    #[serde(default)]
    pub after: Option<Numbers>,
    /// What all of it costs, in `currency` (none: a part has no price).
    #[serde(default)]
    pub price: Option<f64>,
    #[serde(default)]
    pub currency: String,
    /// When it was first found, and the find it is now (Unix seconds).
    #[serde(default)]
    pub first: u64,
    #[serde(default)]
    pub found_at: u64,
    /// It beat everything before it when it was found.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub led: bool,
    /// Found on the build as it was before it changed. Its numbers are of
    /// that build, so it is no part of the tree until it's found again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub old: bool,
}

/// A build kept whole because nothing as cheap is as good.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Priced {
    pub price: f64,
    pub find: Find,
}

impl Idea {
    fn of(find: &Find, price: Option<f64>, currency: &str) -> Idea {
        Idea {
            pieces: pieces(&find.moves),
            tree: matches!(find.stage.as_str(), "trees" | "passives"),
            stage: find.stage.clone(),
            score: find.score,
            start: find.start,
            after: find.after.clone(),
            price,
            currency: currency.to_owned(),
            first: find.found_at,
            found_at: find.found_at,
            led: false,
            old: false,
        }
    }

    fn names(&self) -> BTreeSet<&str> {
        self.pieces.iter().map(|p| p.name.as_str()).collect()
    }

    /// Whether two are one idea. By name, not slot: a ring on the other
    /// hand is the same build.
    fn same(&self, other: &Idea) -> bool {
        self.tree == other.tree && self.names() == other.names()
    }

    /// The find it was made from, when it is `find`.
    pub fn is_of(&self, find: &Find) -> bool {
        self.found_at == find.found_at && self.score == find.score
    }
}

/// The items a find's moves put on, each once: a rune put in an item found
/// earlier is that item again.
fn pieces(moves: &[Move]) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    for m in moves {
        if !matches!(m.kind.as_str(), "item" | "rare" | "jewel" | "flask") {
            continue;
        }
        let slot = match &m.change {
            Change::AddItem { slot, .. } => slot.clone().unwrap_or_default(),
            Change::Equip { slot, .. } => slot.clone(),
            // An item only taken off is no idea of its own.
            Change::Unequip { .. } => continue,
            _ => String::new(),
        };
        let piece = match crate::inventory::move_item(m) {
            Some(item) => Piece {
                slot,
                name: item.name,
                base: item.base,
                rarity: item.rarity,
            },
            // The build's own jewel moved: said in the move's words.
            None => Piece {
                slot,
                name: m.text.clone(),
                ..Piece::default()
            },
        };
        if out.iter().all(|p| p.name != piece.name) {
            out.push(piece);
        }
    }
    out
}

/// What a find costs in all, in its search's currency. None: a part of it
/// has no price, and a total without it would be a promise that can't be
/// kept.
pub fn price_of(find: &Find, priced: Option<&UniquePrices>) -> Option<f64> {
    crate::next_buys::buys(&find.info(), &BTreeSet::new(), true, priced)
        .iter()
        .map(|b| b.price)
        .sum()
}

/// A difference too small to call better (as the search's own).
fn beats(a: f64, b: f64) -> bool {
    a > b + 1e-9 * b.abs().max(1.0)
}

impl LongState {
    /// Keeps a find for the family tree and, when nothing as cheap is as
    /// good, whole. Every find comes here, also those that don't make the
    /// best ten: they are what the tree has to add to that list.
    pub(crate) fn keep_idea(&mut self, find: &Find) {
        // The quick answer that changes nothing, or a find that is no
        // better than the build: not somewhere the build could go.
        if find.moves.is_empty() || find.start.is_some_and(|s| !beats(find.score, s)) {
            return;
        }
        let prices = UniquePrices {
            currency: self.ask.currency.clone(),
            prices: std::mem::take(&mut self.ask.prices),
            ..UniquePrices::default()
        };
        let price = price_of(find, Some(&prices));
        self.ask.prices = prices.prices;
        let mut idea = Idea::of(find, price, &self.ask.currency);
        let best = self
            .ideas
            .iter()
            .filter(|i| !i.old)
            .map(|i| i.score)
            .fold(f64::NEG_INFINITY, f64::max);
        idea.led = best == f64::NEG_INFINITY || beats(idea.score, best);
        if let Some(at) = self.ideas.iter().position(|i| i.same(&idea)) {
            let had = &self.ideas[at];
            // One of an older build is said anew whatever it scored then.
            if !had.old && !beats(idea.score, had.score) {
                return;
            }
            idea.first = had.first;
            idea.led |= had.led && !had.old;
            self.ideas.remove(at);
        }
        self.ideas.push(idea);
        while self.ideas.len() > IDEAS {
            // An older build's first, then what gained least; never what
            // led once, which is the trunk of the tree.
            let least = self
                .ideas
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    let rank = |i: &Idea| (!i.old, i.led);
                    rank(a).cmp(&rank(b)).then(a.score.total_cmp(&b.score))
                })
                .map(|(at, _)| at);
            self.ideas.remove(least.unwrap_or(0));
        }
        if let Some(price) = price {
            self.keep_priced(price, find);
        }
    }

    fn keep_priced(&mut self, price: f64, find: &Find) {
        if self
            .priced
            .iter()
            .any(|p| p.price <= price && p.find.score >= find.score)
        {
            return;
        }
        self.priced
            .retain(|p| p.price < price || p.find.score > find.score);
        self.priced.push(Priced {
            price,
            find: find.clone(),
        });
        // Dearer is better from here on: each beats all the cheaper ones.
        self.priced.sort_by(|a, b| a.price.total_cmp(&b.price));
        if self.priced.len() > PRICED {
            // The one missed least: what it adds to the next cheaper one,
            // by how many budgets it is the answer to (up to the next
            // dearer one, as a ratio: 1 to 2 divines is as wide as 50 to
            // 100). Not the cheapest, all that a small budget has, nor the
            // best.
            let least = (1..self.priced.len() - 1).min_by(|a, b| {
                let missed = |i: usize| {
                    let [less, this, more] = [i - 1, i, i + 1].map(|i| &self.priced[i]);
                    let budgets = (more.price / this.price.max(0.01)).ln();
                    (this.find.score - less.find.score) * budgets
                };
                missed(*a).total_cmp(&missed(*b))
            });
            self.priced.remove(least.unwrap_or(1));
        }
    }

    /// What was found is of a build that is gone.
    pub(crate) fn ideas_are_old(&mut self) {
        for i in &mut self.ideas {
            i.old = true;
        }
        self.priced.clear();
    }

    /// Its ideas of the build as it is, oldest first. A search kept from
    /// before ideas were (or one still run by an older version, for days)
    /// has its best ten and the quick answer: those are ideas too.
    pub fn ideas_now(&self) -> Vec<Idea> {
        let mut out: Vec<Idea> = self.ideas.iter().filter(|i| !i.old).cloned().collect();
        for f in self.seed.iter().chain(&self.top) {
            if f.moves.is_empty() {
                continue;
            }
            let idea = Idea::of(f, price_of(f, None), &self.ask.currency);
            if out.iter().all(|i| !i.same(&idea)) {
                out.push(idea);
            }
        }
        // The quick answer before all that is made from it, whenever it was
        // first found: after a change to the build it comes in later than
        // ideas known from before. Only the whole trees tried ahead of it,
        // on the build as it stands, aren't made from it.
        let seed = out.iter().find(|i| i.stage == "seed").map(|i| i.first);
        let step = |i: &Idea| match seed {
            Some(at) if i.tree && i.pieces.is_empty() && i.first < at => 0,
            _ if i.stage == "seed" => 1,
            _ => 2,
        };
        out.sort_by(|a, b| {
            (step(a), a.first)
                .cmp(&(step(b), b.first))
                .then(a.score.total_cmp(&b.score))
        });
        out
    }

    /// Whether there is any (without going over them: asked every frame).
    pub fn ideas_now_empty(&self) -> bool {
        let of_finds = self.seed.iter().chain(&self.top);
        self.ideas.iter().all(|i| i.old) && of_finds.into_iter().all(|f| f.moves.is_empty())
    }

    /// What an idea does to DPS and to EHP, as a find's
    /// ([`crate::build_compare::find_sides`]).
    pub fn idea_sides(&self, idea: &Idea) -> Vec<crate::build_compare::Side> {
        let find = Find {
            score: idea.score,
            start: idea.start,
            after: idea.after.clone(),
            ..Find::default()
        };
        crate::build_compare::find_sides(self, &find)
    }

    /// The best build that costs `most` or less, whole, and its price: both
    /// in the search's currency. None: none does.
    pub fn best_for(&self, most: f64, priced: Option<&UniquePrices>) -> Option<Priced> {
        let start = self.start();
        let kept = self
            .priced
            .iter()
            .cloned()
            // (The best ten too, for a search from before prices were kept.)
            .chain(self.seed.iter().chain(&self.top).filter_map(|f| {
                Some(Priced {
                    price: price_of(f, priced)?,
                    find: f.clone(),
                })
            }));
        kept.filter(|p| p.price <= most && !p.find.moves.is_empty())
            .filter(|p| start.is_none_or(|s| beats(p.find.score, s)))
            // The cheaper of two as good.
            .max_by(|a, b| {
                (a.find.score.total_cmp(&b.find.score)).then(b.price.total_cmp(&a.price))
            })
    }

    /// A find by when it was found and its score, wherever it's kept.
    pub fn kept_find(&self, found_at: u64, score: f64) -> Option<&Find> {
        self.top
            .iter()
            .chain(&self.seed)
            .chain(self.priced.iter().map(|p| &p.find))
            .find(|f| f.found_at == found_at && f.score.to_bits() == score.to_bits())
    }
}

/// An idea's place in the tree as it's shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// Its index in the ideas given.
    pub idea: usize,
    /// How many ideas stand between it and the build.
    pub depth: usize,
    /// It hangs from the build itself: `added` is all of it.
    pub root: bool,
    /// What it has that the idea it hangs from doesn't, each with what it
    /// takes the place of there.
    pub added: Vec<(Piece, Option<Piece>)>,
    /// What it leaves out, with nothing in its place.
    pub without: Vec<Piece>,
}

/// The idea each of `ideas` (oldest first) comes from: the earlier one with
/// the fewest items different, and something in common. None: the build.
fn parents(ideas: &[Idea]) -> Vec<Option<usize>> {
    let names: Vec<BTreeSet<&str>> = ideas.iter().map(Idea::names).collect();
    (0..ideas.len())
        .map(|at| {
            (0..at)
                .filter(|&p| {
                    // The quick answer's gems and passives are under every
                    // later try, whatever its items.
                    ideas[p].stage == "seed"
                        || names[p] == names[at]
                        || names[p].intersection(&names[at]).next().is_some()
                })
                .min_by(|&a, &b| {
                    let far = |p: usize| {
                        let less = names[p].difference(&names[at]).count();
                        let more = names[at].difference(&names[p]).count();
                        // Of two as near, the one this only adds to; then
                        // not a whole-tree one, which nothing but another
                        // of them was made with.
                        (less + more, less, ideas[p].tree != ideas[at].tree)
                    };
                    far(a)
                        .cmp(&far(b))
                        .then(ideas[b].score.total_cmp(&ideas[a].score))
                })
        })
        .collect()
}

/// The tree in the order it's drawn: each idea followed by those that come
/// from it, the branch that leads highest first. `most`: only so many, those
/// a reader looks for (the best, `always`, what's new since `since`, then by
/// score); the rest are left out and what hung from them hangs from the one
/// before.
pub fn tree(ideas: &[Idea], most: Option<usize>, always: Option<usize>, since: u64) -> Vec<Node> {
    let parents = parents(ideas);
    let mut by_score: Vec<usize> = (0..ideas.len()).collect();
    by_score.sort_by(|a, b| ideas[*b].score.total_cmp(&ideas[*a].score));
    let mut shown: BTreeSet<usize> = BTreeSet::new();
    let seed = ideas.iter().position(|i| i.stage == "seed");
    // A few new ones, not all: after a first night everything is new.
    let new = by_score.iter().filter(|i| ideas[**i].first > since).take(3);
    let wanted = by_score
        .first()
        .into_iter()
        .chain(&always)
        .chain(&seed)
        .chain(new)
        .chain(&by_score);
    for i in wanted {
        if most.is_some_and(|m| shown.len() >= m) {
            break;
        }
        shown.insert(*i);
    }
    let mut under: BTreeMap<Option<usize>, Vec<usize>> = BTreeMap::new();
    for &i in &shown {
        let mut from = parents[i];
        while let Some(p) = from.filter(|p| !shown.contains(p)) {
            from = parents[p];
        }
        under.entry(from).or_default().push(i);
    }
    let mut out = Vec::new();
    hang(ideas, &under, None, 0, &mut out);
    out
}

/// The highest score in a branch.
fn peak(ideas: &[Idea], under: &BTreeMap<Option<usize>, Vec<usize>>, at: usize) -> f64 {
    under
        .get(&Some(at))
        .into_iter()
        .flatten()
        .map(|c| peak(ideas, under, *c))
        .fold(ideas[at].score, f64::max)
}

fn hang(
    ideas: &[Idea],
    under: &BTreeMap<Option<usize>, Vec<usize>>,
    from: Option<usize>,
    depth: usize,
    out: &mut Vec<Node>,
) {
    let mut children = under.get(&from).cloned().unwrap_or_default();
    children.sort_by(|a, b| peak(ideas, under, *b).total_cmp(&peak(ideas, under, *a)));
    for i in children {
        let (added, without) = changed(from.map(|p| &ideas[p]), &ideas[i]);
        out.push(Node {
            idea: i,
            depth,
            root: from.is_none(),
            added,
            without,
        });
        hang(ideas, under, Some(i), depth + 1, out);
    }
}

/// What `now` changes of `from`.
fn changed(from: Option<&Idea>, now: &Idea) -> (Vec<(Piece, Option<Piece>)>, Vec<Piece>) {
    let none = Vec::new();
    let had = from.map_or(&none, |f| &f.pieces);
    let has = |list: &[Piece], p: &Piece| list.iter().any(|x| x.name == p.name);
    let mut gone: Vec<Piece> = had
        .iter()
        .filter(|p| !has(&now.pieces, p))
        .cloned()
        .collect();
    let mut added: Vec<(Piece, Option<Piece>)> = now
        .pieces
        .iter()
        .filter(|p| !has(had, p))
        .map(|p| {
            let same_slot = gone
                .iter()
                .position(|g| g.slot == p.slot && !g.slot.is_empty());
            (p.clone(), same_slot.map(|g| gone.remove(g)))
        })
        .collect();
    // What takes nothing's place first: after "X instead of Y, Z", Z reads
    // as gone too.
    added.sort_by_key(|(_, instead)| instead.is_some());
    (added, gone)
}

/// A node in words, its items' names in it ("Headhunter instead of Ryslatha's
/// Coil, without Andvarius").
pub fn words(node: &Node, idea: &Idea) -> String {
    let mut parts: Vec<String> = node
        .added
        .iter()
        .map(|(p, instead)| match instead {
            Some(i) => format!("{} instead of {}", p.name, i.name),
            None => p.name.clone(),
        })
        .collect();
    if !node.without.is_empty() {
        let names: Vec<&str> = node.without.iter().map(|p| p.name.as_str()).collect();
        parts.push(format!("without {}", names.join(", ")));
    }
    if parts.is_empty() {
        return other_words(node, idea).to_owned();
    }
    if idea.tree {
        parts.push("another passive tree".to_owned());
    }
    parts.join(", ")
}

/// A node whose items are the ones it comes from.
pub fn other_words(node: &Node, idea: &Idea) -> &'static str {
    match (idea.tree, node.root) {
        (true, true) => "Your items, another passive tree",
        (true, false) => "The same items, another passive tree",
        (false, true) => "Your items, other gems, runes and passives",
        (false, false) => "The same items, other gems, runes and passives",
    }
}

/// When the family tree was last looked at. What's new is told against the
/// visit before, and one visit lasts while the window is looked at now and
/// then: "new" marks that went at the second glance would be no use.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Looked {
    /// New is what was found after this (0: never looked before).
    pub since: u64,
    pub last: u64,
}

impl Looked {
    /// This long unseen and the next look is a new visit: longer than a
    /// session's break, shorter than a night.
    const AWAY: u64 = 4 * 3600;

    /// Looked at `now`. True when it's worth writing down (not every frame).
    pub fn at(&mut self, now: u64) -> bool {
        let away = now.saturating_sub(self.last);
        if away >= Self::AWAY {
            self.since = self.last;
        }
        let write = away >= 60;
        if write {
            self.last = now;
        }
        write
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::optimize::OptimizeRequest;

    /// A find of uniques: (slot, name, price).
    fn find(stage: &str, score: f64, at: u64, items: &[(&str, &str, Option<f64>)]) -> Find {
        let mut moves: Vec<serde_json::Value> = items
            .iter()
            .map(|(slot, name, price)| {
                serde_json::json!({
                    "kind": "item", "text": format!("{name} in {slot}"), "gain": "",
                    "price": price,
                    "change": {"kind": "add_item", "source": "unique", "name": name,
                               "wear": true, "slot": slot},
                })
            })
            .collect();
        moves.push(serde_json::json!({
            "kind": "gem", "text": "a support", "gain": "",
            "change": {"kind": "add_gem", "group": 1, "name": "Brutality"},
        }));
        serde_json::from_value(serde_json::json!({
            "stage": stage, "score": score, "found_at": at, "moves": moves, "start": 100.0,
        }))
        .unwrap()
    }

    fn state() -> LongState {
        LongState::new("b.xml".into(), "h".into(), OptimizeRequest::default(), 1)
    }

    fn told(s: &LongState, most: Option<usize>, since: u64) -> Vec<String> {
        let ideas = s.ideas_now();
        tree(&ideas, most, None, since)
            .iter()
            .map(|n| format!("{}{}", "  ".repeat(n.depth), words(n, &ideas[n.idea])))
            .collect()
    }

    const BELT: (&str, &str, Option<f64>) = ("Belt", "Headhunter, Heavy Belt", Some(50.0));
    const COIL: (&str, &str, Option<f64>) = ("Belt", "Ryslatha's Coil, Ornate Belt", Some(2.0));
    const RING: (&str, &str, Option<f64>) = ("Ring 1", "Andvarius, Gold Ring", Some(1.0));
    const BOOTS: (&str, &str, Option<f64>) = ("Boots", "Wanderlust, Wool Shoes", Some(3.0));

    #[test]
    fn each_idea_hangs_from_the_nearest_before_it() {
        let mut s = state();
        s.add_find(find("seed", 120.0, 0, &[COIL]), 10);
        s.add_find(find("singles", 130.0, 0, &[COIL, RING]), 20);
        s.add_find(find("pairs", 150.0, 0, &[BELT, RING]), 30);
        s.add_find(find("triples", 140.0, 0, &[COIL, RING, BOOTS]), 40);
        s.add_find(find("trees", 125.0, 0, &[COIL]), 50);
        assert_eq!(
            told(&s, None, 0),
            [
                "Ryslatha's Coil",
                "  Andvarius",
                "    Headhunter instead of Ryslatha's Coil",
                "    Wanderlust",
                "  The same items, another passive tree",
            ]
        );
    }

    /// Short, it keeps the best, the quick answer and what's new, and an
    /// idea whose own is left out says all that's between.
    #[test]
    fn a_short_tree_joins_over_what_it_leaves_out() {
        let mut s = state();
        s.add_find(find("seed", 120.0, 0, &[COIL]), 10);
        s.add_find(find("singles", 130.0, 0, &[COIL, RING]), 20);
        s.add_find(find("triples", 150.0, 0, &[COIL, RING, BOOTS]), 40);
        assert_eq!(
            told(&s, Some(2), 100),
            ["Ryslatha's Coil", "  Andvarius, Wanderlust"]
        );
        // Something new worse than all: still shown.
        s.add_find(find("singles", 121.0, 0, &[BELT]), 200);
        assert_eq!(
            told(&s, Some(3), 100),
            [
                "Ryslatha's Coil",
                "  Andvarius, Wanderlust",
                "  Headhunter instead of Ryslatha's Coil"
            ]
        );
    }

    #[test]
    fn the_same_items_again_are_one_idea_at_its_best() {
        let mut s = state();
        s.add_find(find("singles", 130.0, 0, &[RING]), 20);
        s.add_find(find("explore", 125.0, 0, &[RING]), 30);
        s.add_find(find("explore", 135.0, 0, &[RING]), 40);
        // No better than the build: no idea.
        s.add_find(find("explore", 99.0, 0, &[BOOTS]), 50);
        assert_eq!(s.ideas.len(), 1);
        let i = &s.ideas[0];
        assert_eq!((i.score, i.first, i.found_at), (135.0, 20, 40));
        assert!(s.kept_find(40, 135.0).is_some());
    }

    /// The best ten are the ten dearest: a cheap build that no other as
    /// cheap beats is still there to be bought.
    #[test]
    fn the_best_for_the_money_outlives_the_best_ten() {
        let mut s = state();
        s.add_find(find("singles", 110.0, 0, &[RING]), 5);
        s.add_find(find("singles", 112.0, 0, &[COIL, BOOTS]), 6);
        for n in 0..40u32 {
            let name = format!("Dear {n}, Heavy Belt");
            let one = [("Belt", name.as_str(), Some(100.0 + f64::from(n)))];
            s.add_find(
                find("pairs", 200.0 + f64::from(n), 0, &one),
                10 + u64::from(n),
            );
        }
        assert!(s.top.iter().all(|f| f.score >= 200.0));
        assert_eq!(s.priced.len(), PRICED);
        let best = |most| s.best_for(most, None).map(|p| (p.price, p.find.score));
        assert_eq!(best(0.5), None);
        assert_eq!(best(4.0), Some((1.0, 110.0)));
        assert_eq!(best(5.0), Some((5.0, 112.0)));
        assert_eq!(best(1e9), Some((139.0, 239.0)));
        assert_eq!(s.ideas.len(), 42);
    }

    /// A build with a part nobody has a price for isn't one that fits.
    #[test]
    fn an_unknown_price_is_not_a_low_one() {
        let mut s = state();
        s.add_find(
            find("pairs", 150.0, 0, &[RING, ("Belt", "Odd, Belt", None)]),
            5,
        );
        assert_eq!(s.ideas[0].price, None);
        assert_eq!(s.best_for(1e9, None), None);
        // Known today, by poe.ninja.
        let today = UniquePrices {
            prices: [("Odd".to_owned(), 4.0)].into(),
            ..UniquePrices::default()
        };
        assert_eq!(s.best_for(5.0, Some(&today)).unwrap().price, 5.0);
    }

    #[test]
    fn a_changed_build_starts_a_new_tree() {
        let mut s = state();
        s.add_find(find("singles", 130.0, 0, &[RING]), 20);
        s.add_find(find("singles", 120.0, 0, &[BOOTS]), 21);
        s.build_changed("h2".into(), 30);
        assert!(s.ideas_now().is_empty() && s.best_for(1e9, None).is_none());
        // Found again on the new build, worse: that is what it's worth now,
        // and it's no new idea.
        s.add_find(find("rescore", 110.0, 0, &[RING]), 40);
        let now = s.ideas_now();
        assert_eq!(now.len(), 1);
        assert_eq!((now[0].score, now[0].first, now[0].led), (110.0, 20, true));
        assert_eq!(s.ideas.len(), 2, "the other waits");
    }

    /// A search kept, or still run, by a version that kept no ideas.
    #[test]
    fn an_older_search_has_its_best_ten_for_a_tree() {
        let mut s = state();
        s.add_find(find("seed", 120.0, 0, &[COIL]), 10);
        s.add_find(find("singles", 130.0, 0, &[COIL, RING]), 20);
        let mut kept = serde_json::to_value(&s).unwrap();
        for key in ["ideas", "priced"] {
            assert!(kept.as_object_mut().unwrap().remove(key).is_some());
        }
        let old: LongState = serde_json::from_value(kept).unwrap();
        assert_eq!(told(&old, None, 0), told(&s, None, 0));
        assert_eq!(old.best_for(2.5, None).unwrap().find.score, 120.0);
    }

    #[test]
    fn ideas_past_the_most_lose_the_least_first() {
        let mut s = state();
        for n in 0..200u32 {
            let name = format!("Belt {n}, Heavy Belt");
            // Falling: only the first ever led.
            let one = [("Belt", name.as_str(), None)];
            s.add_find(find("pairs", 400.0 - f64::from(n), 0, &one), u64::from(n));
        }
        assert_eq!(s.ideas.len(), IDEAS);
        assert!(s.ideas.iter().all(|i| i.score > 400.0 - IDEAS as f64));
    }

    #[test]
    fn a_visit_ends_after_hours_away() {
        let mut l = Looked::default();
        assert!(l.at(100_000));
        assert_eq!(l.since, 0, "all is new the first time");
        assert!(!l.at(100_030), "not written every frame");
        assert!(l.at(101_000));
        assert_eq!(l.since, 0, "still the same visit");
        assert!(l.at(130_000));
        assert_eq!((l.since, l.last), (101_000, 130_000));
    }
}
