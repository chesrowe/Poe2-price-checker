//! The passive tree window: Path of Building's tree as it lays it out for
//! the build in use (the character being played), as `pob-calc`'s `tree`
//! answers (every node, where, and the links between them), and what the
//! build allocates (`tree_alloc`, asked again after each change).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Deserializer, Serialize};

use crate::optimize::Move;
use crate::pob::{CalcBuild, Change, Edits, dps_number};

/// The tree's layout: the same for every build of a tree version, class
/// and ascendancy.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TreeLayout {
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub class: Option<String>,
    #[serde(default)]
    pub ascendancy: Option<String>,
    #[serde(default)]
    pub nodes: Vec<TreeNode>,
    #[serde(default)]
    pub links: Vec<TreeLink>,
    /// The tree's art: its folder in PoB's (`TreeData/<version>`), and the
    /// sprites the nodes use, by name: sheet file, x, y, width, height
    /// (pixels).
    #[serde(default)]
    pub art_dir: Option<String>,
    #[serde(default)]
    pub sprites: std::collections::BTreeMap<String, Sprite>,
    /// What the build allocated when the layout was asked for (PoB's
    /// answer has both). The tree window asks for it again after each
    /// change ([`TreeAlloc`]); this is for [`ways`].
    #[serde(default)]
    pub alloc: Vec<u32>,
}

/// The passives each of `moves` took on the way to the one it names, by
/// the move's place in the list; empty where it took none, or where they
/// can't be told.
///
/// A search says them itself since 2026-12-24 ([`Move::way`]). One started
/// before then only counted them, and a long search runs for days on the
/// version that started it, so its finds are worked out here: `tree` is
/// the find's whole tree and `alloc` the build's, and walking out from
/// what the build keeps, each named passive in turn is reached through
/// what's new, as the search tells its steps (`tree_search.lua`'s `rows`).
/// A way that doesn't come out as long as the move's words say isn't the
/// way it took: it is left out rather than guessed.
pub fn ways(links: &[TreeLink], alloc: &[u32], tree: &[u32], moves: &[Move]) -> Vec<Vec<u32>> {
    let mut found: Vec<Vec<u32>> = moves.iter().map(|m| m.way.clone()).collect();
    if tree.is_empty() || !moves.iter().any(|m| m.way.is_empty() && m.on_the_way() > 0) {
        return found;
    }
    // Refunded and in the tree all the same: bought back (for one weapon
    // set, say), so new to it too.
    let refunded: BTreeSet<u32> = moves
        .iter()
        .filter_map(|m| match m.change {
            Change::Dealloc { node } => Some(node),
            _ => None,
        })
        .collect();
    let mut have: BTreeSet<u32> = alloc
        .iter()
        .copied()
        .filter(|id| !refunded.contains(id) && tree.contains(id))
        .collect();
    let mut new: BTreeSet<u32> = tree
        .iter()
        .copied()
        .filter(|id| !have.contains(id))
        .collect();
    let mut next_to: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for l in links {
        next_to.entry(l.from).or_default().insert(l.to);
        next_to.entry(l.to).or_default().insert(l.from);
    }
    for (at, m) in moves.iter().enumerate() {
        let Change::Alloc { node: target, .. } = m.change else {
            continue;
        };
        // Told by the search: only taken out of what the rest may pass.
        let way = if m.way.is_empty() && m.on_the_way() > 0 {
            let way = walk(&next_to, &have, &new, target);
            if way.len() == m.on_the_way() {
                found[at] = way.clone();
            }
            way
        } else {
            m.way.clone()
        };
        for id in way.into_iter().chain([target]) {
            new.remove(&id);
            have.insert(id);
        }
    }
    found
}

/// A passive as a tooltip away from the tree tells it.
#[derive(Debug, Clone, PartialEq)]
pub struct Told {
    /// One of them, for its icon.
    pub id: u32,
    pub name: String,
    /// `Keystone`, `Notable passive`...
    pub kind: &'static str,
    /// What it gives.
    pub lines: Vec<String>,
    /// How many of those asked about are this very passive.
    pub count: usize,
}

/// What the passives `ids` give, those that say the same told once with a
/// count, in their first order: a build takes five of one cluster's
/// "Poison Damage" at a time, and passives that share a name needn't share
/// their numbers, so the name alone can't merge them. `chosen`: what the
/// attribute passives will give, by id (the tree itself only says "any
/// attribute" of one not yet taken).
pub fn told<'a>(
    ids: &[u32],
    node: impl Fn(u32) -> Option<&'a TreeNode>,
    chosen: &BTreeMap<String, String>,
) -> Vec<Told> {
    let mut list: Vec<Told> = Vec::new();
    for n in ids.iter().filter_map(|id| node(*id)) {
        let (name, lines) = match chosen.get(&n.id.to_string()) {
            // One the build already had says its own attribute and number.
            Some(c) if n.attribute == Some(true) && *c != n.name => {
                (c.clone(), vec![format!("Gives {c}")])
            }
            _ => (n.name.clone(), n.stats.clone()),
        };
        match list.iter_mut().find(|t| t.name == name && t.lines == lines) {
            Some(t) => t.count += 1,
            None => list.push(Told {
                id: n.id,
                name,
                kind: n.kind_label(),
                lines,
                count: 1,
            }),
        }
    }
    list
}

impl TreeNode {
    /// Its kind in words.
    pub fn kind_label(&self) -> &'static str {
        match self.kind.as_str() {
            "Keystone" => "Keystone",
            "Socket" => "Jewel socket",
            _ if self.attribute == Some(true) => "Attribute passive",
            "Notable" if self.asc == Some(true) => "Ascendancy notable",
            "Notable" => "Notable passive",
            _ if self.asc == Some(true) => "Ascendancy passive",
            _ => "Small passive",
        }
    }
}

/// The shortest way from any of `have` to `target` through `new` alone,
/// nearest the start first, without the target; empty when there's none.
fn walk(
    next_to: &BTreeMap<u32, BTreeSet<u32>>,
    have: &BTreeSet<u32>,
    new: &BTreeSet<u32>,
    target: u32,
) -> Vec<u32> {
    let mut from: BTreeMap<u32, u32> = BTreeMap::new();
    let mut queue: VecDeque<u32> = have.iter().copied().collect();
    while let Some(id) = queue.pop_front() {
        for &other in next_to.get(&id).into_iter().flatten() {
            if !new.contains(&other) || from.contains_key(&other) {
                continue;
            }
            from.insert(other, id);
            if other == target {
                let mut way = Vec::new();
                let mut at = id;
                while let Some(&before) = from.get(&at) {
                    way.push(at);
                    at = before;
                }
                way.reverse();
                return way;
            }
            queue.push_back(other);
        }
    }
    Vec::new()
}

/// A sprite in one of the tree's sheets: the file, then x, y, width,
/// height in pixels.
pub type Sprite = (String, u32, u32, u32, u32);

/// A node's art, as PoB's tree view draws it: its icon, its frame by state
/// (not allocated, on the path hovered, allocated), the glow behind it
/// when allocated; their half sizes in tree units.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NodeArt {
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub effect: Option<String>,
    #[serde(default)]
    pub frames: Frames,
    #[serde(default)]
    pub size: Option<f32>,
    #[serde(default)]
    pub frame_size: Option<f32>,
    #[serde(default)]
    pub effect_size: Option<f32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Frames {
    #[serde(default)]
    pub unalloc: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub alloc: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TreeNode {
    pub id: u32,
    pub x: f32,
    pub y: f32,
    /// PoB's kind: `Normal`, `Notable`, `Keystone`, `Socket`, `ClassStart`,
    /// `AscendClassStart`.
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub stats: Vec<String>,
    /// The build's ascendancy's.
    #[serde(default)]
    pub asc: Option<bool>,
    /// An attribute passive (the game asks which attribute).
    #[serde(default)]
    pub attribute: Option<bool>,
    /// A quest's reward (PoB 0.27 on): a passive the campaign grants, not
    /// one bought with a point, so never offered as a place to spend one.
    #[serde(default)]
    pub quest: Option<bool>,
    /// Where the build's class starts.
    #[serde(default)]
    pub start: Option<bool>,
    #[serde(default)]
    pub art: Option<NodeArt>,
}

/// A link between two nodes: a line, or (`arc`) part of a circle around
/// its centre, as PoB draws the links along a group's orbit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TreeLink {
    pub from: u32,
    pub to: u32,
    pub arc: Option<[f32; 3]>,
}

impl<'de> Deserialize<'de> for TreeLink {
    /// `[from, to]` or `[from, to, centre x, centre y, radius]`.
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v: Vec<f64> = Vec::deserialize(d)?;
        match v.as_slice() {
            [a, b] => Ok(TreeLink {
                from: *a as u32,
                to: *b as u32,
                arc: None,
            }),
            [a, b, x, y, r] => Ok(TreeLink {
                from: *a as u32,
                to: *b as u32,
                arc: Some([*x as f32, *y as f32, *r as f32]),
            }),
            _ => Err(serde::de::Error::custom(
                "a link is [from, to] or [from, to, x, y, r]",
            )),
        }
    }
}

/// What the build allocates now, and its numbers.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TreeAlloc {
    #[serde(flatten)]
    pub build: CalcBuild,
    #[serde(default)]
    pub alloc: Vec<u32>,
    /// What each allocated attribute passive gives (`Strength`...).
    #[serde(default)]
    pub chosen: std::collections::BTreeMap<u32, String>,
    /// The passives allocated to one weapon set (1 or 2), by node id; the
    /// rest are shared.
    #[serde(default)]
    pub weapon_sets: std::collections::BTreeMap<String, u8>,
    #[serde(default)]
    pub used: u32,
    #[serde(default)]
    pub asc_used: u32,
    /// PoB's points line: passives used of those had, each weapon set's,
    /// the ascendancy's ("^7 16 / 123 ^x.. 0 / 24 ..."; its colour codes).
    #[serde(default)]
    pub points: Option<String>,
    /// PoB's hover text for it: the level needed, the act...
    #[serde(default)]
    pub required: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub class: Option<String>,
    #[serde(default)]
    pub ascendancy: Option<String>,
    /// The allocated jewel sockets, by node.
    #[serde(default)]
    pub sockets: std::collections::BTreeMap<u32, Socket>,
    /// The build's jewels that fit an allocated socket.
    #[serde(default)]
    pub jewels: Vec<crate::pob_items::BuildItem>,
    #[serde(default)]
    pub edits: Edits,
    /// The build's kept skill rotations' names, the Skill rotation
    /// window's picked one first: to pick one for the tree's numbers. Put
    /// in by the app, not PoB; empty when it has none with steps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rotations: Vec<String>,
}

/// An allocated jewel socket: its item slot (`Jewel <node>`), the jewel in
/// it, the build's jewels that fit it, and its jewel's radius ring (inner,
/// outer; tree units), if it has one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Socket {
    pub slot: String,
    #[serde(default)]
    pub jewel: Option<u32>,
    #[serde(default)]
    pub fits: Vec<u32>,
    #[serde(default)]
    pub ring: Option<[f32; 2]>,
}

/// PoB's tooltip for a passive (its colour codes kept), and the passives
/// allocating it takes, or taking it back drops.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NodeTip {
    #[serde(default)]
    pub lines: Vec<String>,
    #[serde(default)]
    pub path: Vec<u32>,
    /// What the passive does for the skill rotation the tree is ranked by,
    /// when it is ranked by one (put in by the app, not PoB).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<RotationChange>,
}

/// What taking a passive (or taking it back) does to the skill rotation's
/// DPS, for its tooltip. Ches (2026-12-22) had the tree ranked by his
/// rotation while the tooltips told one skill's DPS: the two disagreed on
/// which passive was better, with nothing on screen to say why.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RotationChange {
    /// The rotation's name.
    pub name: String,
    /// Its enemies die: said beside the name, since that decides which
    /// passives look good (a longer poison is wasted on a dead enemy).
    pub kills: bool,
    /// Its DPS is over a boss fight of about so many seconds, said for the
    /// same reason.
    pub fight: Option<f64>,
    /// The rotation's DPS as the build is.
    pub base: f64,
    /// Its DPS with this passive alone changed.
    pub after: Option<f64>,
    /// And with every passive on the way (or that hangs on it) too; none
    /// when there are no others.
    pub with_way: Option<f64>,
    /// The points `with_way` takes.
    pub points: u32,
    /// The passive is allocated: the numbers are for taking it back.
    pub taking_back: bool,
    /// Why there are no numbers.
    pub problem: Option<String>,
}

/// The least change in percent worth telling, as the Next passives list's.
const WORTH: f64 = 0.05;

impl RotationChange {
    /// `Skill rotation "Mapping" (enemies die):`
    pub fn heading(&self) -> String {
        let over = match self.fight {
            _ if self.kills => " (enemies die)".to_owned(),
            Some(s) => format!(" (a {s:.0} s fight)"),
            None => String::new(),
        };
        format!("Skill rotation \"{}\"{over}:", self.name)
    }

    /// The changes to show under the heading, each with whether it is a
    /// gain (`None`: no change).
    pub fn lines(&self) -> Vec<(String, Option<bool>)> {
        // `+1,846 DPS (+3.2%)`, or nothing for what rounds to no change.
        let change = |after: f64| {
            let gain = after - self.base;
            let pct = if self.base > 0.0 {
                gain / self.base * 100.0
            } else {
                0.0
            };
            (pct.abs() >= WORTH).then(|| {
                let sign = if gain >= 0.0 { "+" } else { "-" };
                let text = format!("{sign}{} DPS ({pct:+.1}%)", dps_number(gain.abs()));
                (text, gain, pct)
            })
        };
        let mut out = Vec::new();
        if let Some(after) = self.after {
            out.push(match change(after) {
                Some((text, gain, _)) => (text, Some(gain > 0.0)),
                None => ("No change by itself".to_owned(), None),
            });
        }
        if let Some(after) = self.with_way {
            let way = if self.taking_back {
                "with the passives that depend on it"
            } else {
                "with the passives on the way"
            };
            out.push(match change(after) {
                Some((text, gain, pct)) => {
                    let each = pct / f64::from(self.points.max(1));
                    (
                        format!("{text} {way} [{each:+.1}% per point]"),
                        Some(gain > 0.0),
                    )
                }
                None => (format!("No change {way}"), None),
            });
        }
        out
    }
}

/// Whether a line of PoB's comparison (its colour codes gone) tells one
/// skill's damage: `+2,014.5 Poison DPS (+5.0%)`. Left out where the skill
/// rotation's DPS is shown instead. Rates, costs and defences stay: they
/// are true whatever is ranked by.
pub fn is_skill_damage(line: &str) -> bool {
    let line = line.trim();
    if !line.starts_with(['+', '-']) {
        return false;
    }
    let words = line.trim_start_matches(|c: char| !c.is_alphabetic());
    let label = words.split(['(', '[']).next().unwrap_or(words);
    [
        "DPS",
        "Average Hit",
        "Average Damage",
        "Average Burst",
        "Total Damage",
        "Total DoT",
    ]
    .iter()
    .any(|w| label.contains(w))
}

impl NodeTip {
    /// PoB's lines around the skill rotation's change: the passive's own
    /// (name, what it gives), then PoB's comparison with one skill's
    /// damage left out. A heading left with nothing under it goes too, and
    /// so does "No changes from...": the rotation's part has said so.
    pub fn around_rotation(&self) -> (Vec<String>, Vec<String>) {
        let plain = |l: &String| crate::sheet::plain(l).trim().to_owned();
        // PoB's headings: "Allocating this node will give you:", and for
        // a minion build "Player:" and "Minion:" under it.
        let heading = |p: &str| p.ends_with("give you:");
        let part = |p: &str| p == "Player:" || p == "Minion:";
        let nothing = |p: &str| p.starts_with("No changes from");
        let at = self
            .lines
            .iter()
            .position(|l| heading(&plain(l)) || nothing(&plain(l)))
            .unwrap_or(self.lines.len());
        let (head, rest) = self.lines.split_at(at);
        // Backwards, so each heading knows what is left under it.
        let mut kept: Vec<String> = Vec::new();
        let mut under: Option<String> = None;
        for line in rest.iter().rev() {
            let p = plain(line);
            let empty = |under: &Option<String>| under.as_deref().is_none_or(str::is_empty);
            let drop = nothing(&p)
                || is_skill_damage(&p)
                || p.is_empty() && empty(&under)
                || heading(&p) && (empty(&under) || under.as_deref().is_some_and(heading))
                || part(&p)
                    && (empty(&under) || under.as_deref().is_some_and(|u| heading(u) || part(u)));
            if !drop {
                kept.push(line.clone());
                under = Some(p);
            }
        }
        kept.reverse();
        let start = kept.iter().take_while(|l| plain(l).is_empty()).count();
        kept.drain(..start);
        let mut head = head.to_vec();
        while head.last().is_some_and(|l| plain(l).is_empty()) {
            head.pop();
        }
        (head, kept)
    }
}

impl TreeLayout {
    /// Whether this layout is the one for the build `alloc` describes.
    pub fn fits(&self, alloc: &TreeAlloc) -> bool {
        self.version == alloc.version
            && self.class == alloc.class
            && self.ascendancy == alloc.ascendancy
    }

    /// The nodes whose name or a line holds `find` (any case).
    pub fn find(&self, find: &str) -> Vec<u32> {
        let find = find.trim().to_lowercase();
        if find.is_empty() {
            return Vec::new();
        }
        self.nodes
            .iter()
            .filter(|n| n.kind != "ClassStart" && n.kind != "AscendClassStart")
            .filter(|n| {
                n.name.to_lowercase().contains(&find)
                    || n.stats.iter().any(|s| s.to_lowercase().contains(&find))
            })
            .map(|n| n.id)
            .collect()
    }

    /// The passives inside each socketed jewel's radius ring (between its
    /// inner and outer circles, the socket itself and class starts left
    /// out), by socket, as PoB counts a radius jewel's reach.
    pub fn in_radius(&self, alloc: &TreeAlloc) -> std::collections::BTreeMap<u32, Vec<u32>> {
        let mut out = std::collections::BTreeMap::new();
        for (&socket, s) in &alloc.sockets {
            let (Some([inner, outer]), Some(_)) = (s.ring, s.jewel) else {
                continue;
            };
            let Some(at) = self.nodes.iter().find(|n| n.id == socket) else {
                continue;
            };
            let inside: Vec<u32> = self
                .nodes
                .iter()
                .filter(|n| {
                    n.id != socket && n.kind != "ClassStart" && n.kind != "AscendClassStart"
                })
                .filter(|n| {
                    let d = (n.x - at.x).hypot(n.y - at.y);
                    d >= inner && d <= outer
                })
                .map(|n| n.id)
                .collect();
            out.insert(socket, inside);
        }
        out
    }

    /// The box all nodes sit in: min x, min y, max x, max y.
    pub fn bounds(&self) -> Option<[f32; 4]> {
        let mut nodes = self.nodes.iter();
        let first = nodes.next()?;
        Some(nodes.fold([first.x, first.y, first.x, first.y], |b, n| {
            [b[0].min(n.x), b[1].min(n.y), b[2].max(n.x), b[3].max(n.y)]
        }))
    }
}

/// The points along a link's arc, from one end to the other the short way
/// round, `steps` segments.
pub fn arc_points(from: [f32; 2], to: [f32; 2], arc: [f32; 3], steps: usize) -> Vec<[f32; 2]> {
    let [cx, cy, r] = arc;
    let a1 = (from[1] - cy).atan2(from[0] - cx);
    let a2 = (to[1] - cy).atan2(to[0] - cx);
    let mut d = a2 - a1;
    while d > std::f32::consts::PI {
        d -= std::f32::consts::TAU;
    }
    while d < -std::f32::consts::PI {
        d += std::f32::consts::TAU;
    }
    let steps = steps.max(1);
    (0..=steps)
        .map(|i| {
            let a = a1 + d * i as f32 / steps as f32;
            [cx + r * a.cos(), cy + r * a.sin()]
        })
        .collect()
}

impl TreeAlloc {
    /// Why the jewel `id` can't go in the socket at `node`, or `None`
    /// when it can: a jewel "Limited to: N" (or "1 Historic") whose limit
    /// the other allocated sockets' jewels have reached. PoB switches off
    /// a jewel past its limit (it does nothing in the build), so the tree
    /// window greys it out instead of letting it be picked (Ches,
    /// 2026-12-19). The jewel in `node` itself doesn't count: it would be
    /// taken out.
    pub fn jewel_refused(&self, node: u32, id: u32) -> Option<String> {
        let jewel = |id: u32| self.jewels.iter().find(|j| j.id == id);
        let candidate = jewel(id)?;
        let (Some(limit), Some(key)) = (candidate.limit, candidate.limit_key.as_deref()) else {
            return None;
        };
        let elsewhere = self
            .sockets
            .iter()
            .filter(|(n, _)| **n != node)
            .filter_map(|(_, s)| s.jewel.and_then(jewel))
            .filter(|j| j.limit_key.as_deref() == Some(key))
            .count() as u32;
        if elsewhere < limit {
            return None;
        }
        let what = if key == "Historic" {
            format!("Limited to {limit} Historic jewel")
        } else {
            format!("Limited to {limit}")
        };
        Some(format!(
            "{what}, and your other sockets have {} already: Path of Building would switch it off",
            if limit == 1 { "one" } else { "that many" }
        ))
    }
}

#[cfg(test)]
mod tests {
    /// Ches's Infused Edge tooltip (2026-12-22), ranked by a rotation: one
    /// skill's damage goes, the rotation's takes its place, and headings
    /// with nothing left under them go too.
    #[test]
    fn a_rotations_tooltip_leaves_one_skills_damage_out() {
        let tip = |lines: &[&str]| NodeTip {
            lines: lines.iter().map(|l| (*l).to_owned()).collect(),
            ..NodeTip::default()
        };
        let (head, rest) = tip(&[
            "Infused Edge",
            "",
            "^x8888FF15% increased Poison Duration",
            "",
            "^7Allocating this node will give you:",
            "^x33FF77+2,014.5 Poison DPS (+5.0%)",
            "^x33FF77+27,018.0 Total Damage per Poison (+15.3%)",
            "^x33FF77+27,018.0 Combined Total Damage (+15.2%)",
            "^7Allocating this node and all nodes leading to it will give you:",
            "^x33FF77+3,282.1 Poison DPS (+8.2%) ^7[+1641.1 (+4.1%) per point]",
            "",
            "2 points to node",
        ])
        .around_rotation();
        assert_eq!(head.len(), 3);
        assert_eq!(rest, ["2 points to node"]);
        // What isn't damage stays, under its own heading only.
        let (_, rest) = tip(&[
            "Chakra of Thought",
            "",
            "Allocating this node will give you:",
            "Player:",
            "+2,484.9 Poison DPS (+6.2%)",
            "Minion:",
            "+0.23 Attack Rate (+12.2%)",
            "Allocating this node and all nodes leading to it will give you:",
            "+3,112.3 Poison DPS (+7.8%)",
            "+280 Effective Hit Pool (+7.0%) [+56 (+1.4%) per point]",
        ])
        .around_rotation();
        assert_eq!(
            rest,
            [
                "Allocating this node will give you:",
                "Minion:",
                "+0.23 Attack Rate (+12.2%)",
                "Allocating this node and all nodes leading to it will give you:",
                "+280 Effective Hit Pool (+7.0%) [+56 (+1.4%) per point]",
            ]
        );
        let (head, rest) =
            tip(&["Resolve", "", "No changes from allocating this node."]).around_rotation();
        assert_eq!((head.len(), rest.len()), (1, 0));
        // A passive's own line isn't PoB's comparison.
        assert!(!is_skill_damage("20% increased Damage"));
        assert!(!is_skill_damage("+8.49 Mana Cost per second (+12.2%)"));
    }

    #[test]
    fn a_rotations_change_in_words() {
        let mut change = RotationChange {
            name: "Mapping".into(),
            kills: true,
            base: 50_000.0,
            after: Some(51_846.4),
            with_way: Some(52_500.0),
            points: 5,
            ..RotationChange::default()
        };
        assert_eq!(
            change.heading(),
            "Skill rotation \"Mapping\" (enemies die):"
        );
        let boss = RotationChange {
            name: "Bossing".into(),
            fight: Some(10.0),
            ..RotationChange::default()
        };
        assert_eq!(boss.heading(), "Skill rotation \"Bossing\" (a 10 s fight):");
        assert_eq!(
            change.lines(),
            [
                ("+1,846 DPS (+3.7%)".to_owned(), Some(true)),
                (
                    "+2,500 DPS (+5.0%) with the passives on the way [+1.0% per point]".to_owned(),
                    Some(true)
                ),
            ]
        );
        change.taking_back = true;
        change.after = Some(49_000.0);
        change.with_way = Some(50_001.0);
        assert_eq!(
            change.lines(),
            [
                ("-1,000 DPS (-2.0%)".to_owned(), Some(false)),
                (
                    "No change with the passives that depend on it".to_owned(),
                    None
                ),
            ]
        );
    }

    /// Ches (2026-12-19): a jewel past its "Limited to" is greyed out in
    /// the tree's socket picker. Timeless jewels share "1 Historic";
    /// Grand Spectrum counts by name, up to 3.
    #[test]
    fn a_jewel_past_its_limit_is_refused() {
        use crate::pob_items::BuildItem;
        let jewel = |id: u32, name: &str, limit: Option<u32>, key: Option<&str>| BuildItem {
            id,
            name: name.into(),
            limit,
            limit_key: key.map(Into::into),
            ..BuildItem::default()
        };
        let socket = |jewel: Option<u32>| Socket {
            jewel,
            ..Socket::default()
        };
        let alloc = TreeAlloc {
            jewels: vec![
                jewel(1, "Heroic Tragedy", Some(1), Some("Historic")),
                jewel(2, "Undying Hate", Some(1), Some("Historic")),
                jewel(3, "Grand Spectrum", Some(3), Some("Grand Spectrum")),
                jewel(4, "Grand Spectrum", Some(3), Some("Grand Spectrum")),
                jewel(5, "Grand Spectrum", Some(3), Some("Grand Spectrum")),
                jewel(6, "Grand Spectrum", Some(3), Some("Grand Spectrum")),
                jewel(7, "Rare jewel", None, None),
            ],
            sockets: [
                (10, socket(Some(1))),
                (11, socket(Some(3))),
                (12, socket(Some(4))),
                (13, socket(Some(5))),
                (14, socket(None)),
            ]
            .into(),
            ..TreeAlloc::default()
        };
        // A second Timeless jewel: refused; in place of the first: fine.
        let why = alloc.jewel_refused(14, 2).expect("a second Historic");
        assert!(why.starts_with("Limited to 1 Historic jewel"), "{why}");
        assert_eq!(alloc.jewel_refused(10, 2), None);
        // A fourth Grand Spectrum: refused; swapping one of the three: fine.
        assert!(alloc.jewel_refused(14, 6).is_some());
        assert_eq!(alloc.jewel_refused(11, 6), None);
        // No limit: always fine.
        assert_eq!(alloc.jewel_refused(14, 7), None);
    }

    use super::*;

    fn layout() -> TreeLayout {
        serde_json::from_str(
            r#"{"version":"1_0","class":"Ranger","ascendancy":"None",
                "art_dir":"TreeData/1_0",
                "sprites":{"PSSkillFrame":["frame.webp",1,2,54,54]},
                "nodes":[{"id":4,"kind":"Normal","name":"Shock Chance",
                  "stats":["15% increased chance to Shock"],"x":3249.4,"y":4552.8,
                  "art":{"frames":{"unalloc":"PSSkillFrame"},"size":37,"frame_size":54}},
                  {"id":55,"kind":"Notable","name":"Fast Acting Toxins",
                  "stats":["Damaging Ailments deal damage 12% faster"],"x":4219.7,"y":5087.7},
                  {"id":50459,"kind":"ClassStart","name":"RANGER","start":true,"x":1274.7,"y":735.9}],
                "links":[[4,55],[10508,21684,-9246.3,1481.2,662]]}"#,
        )
        .unwrap()
    }

    fn alloc(node: u32, words: &str) -> Move {
        serde_json::from_value(serde_json::json!({
            "kind": "passive", "text": words, "gain": "", "score_after": 1.0,
            "change": {"kind": "alloc", "node": node},
        }))
        .unwrap()
    }

    /// A find from before the search said which passives it took on the
    /// way (Ches's long search runs on for days): 1 is the build's, 2-3-4
    /// and 5-6 the find's branches, 9 a passive refunded.
    #[test]
    fn an_older_finds_ways_are_worked_out() {
        let link = |from, to| TreeLink {
            from,
            to,
            arc: None,
        };
        let links = [link(1, 2), link(2, 3), link(4, 3), link(3, 5), link(5, 6)];
        let tree = [1, 2, 3, 4, 5, 6];
        let moves = [
            serde_json::from_value(serde_json::json!({
                "kind": "respec", "text": "Refund Old", "gain": "", "score_after": 1.0,
                "change": {"kind": "dealloc", "node": 9},
            }))
            .unwrap(),
            alloc(4, "Allocate Far (+2 on the way)"),
            alloc(6, "Allocate End (+1 on the way) (weapon set 1)"),
        ];
        let empty = Vec::<u32>::new();
        assert_eq!(
            ways(&links, &[1, 9], &tree, &moves),
            [empty.clone(), vec![2, 3], vec![5]]
        );
        // The build has moved on (2 is its own now): not as long as the
        // words say, so not told.
        assert_eq!(
            ways(&links, &[1, 2], &tree, &moves),
            [empty.clone(), empty.clone(), vec![5]]
        );
        // Told by the search: as it said.
        let mut said = moves.clone();
        said[1].way = vec![3, 2];
        assert_eq!(
            ways(&links, &[1], &tree, &said),
            [empty, vec![3, 2], vec![5]]
        );
    }

    #[test]
    fn passives_that_say_the_same_are_told_once() {
        let node = |id: u32, name: &str, stat: &str, attribute: bool| TreeNode {
            id,
            kind: "Normal".into(),
            name: name.into(),
            stats: vec![stat.into()],
            attribute: attribute.then_some(true),
            ..TreeNode::default()
        };
        let nodes = [
            node(1, "Poison Damage", "10% more", false),
            node(2, "Poison Damage", "8% more", false),
            node(3, "Poison Damage", "10% more", false),
            node(4, "Attribute", "+5 to any Attribute", true),
        ];
        let find = |id: u32| nodes.iter().find(|n| n.id == id);
        let chosen = [("4".to_owned(), "Dexterity".to_owned())].into();
        let said: Vec<_> = told(&[1, 2, 3, 4, 77], find, &chosen)
            .into_iter()
            .map(|t| (t.name, t.count, t.lines.join("/")))
            .collect();
        assert_eq!(
            said,
            [
                ("Poison Damage".to_owned(), 2, "10% more".to_owned()),
                ("Poison Damage".to_owned(), 1, "8% more".to_owned()),
                ("Dexterity".to_owned(), 1, "Gives Dexterity".to_owned()),
            ]
        );
    }

    #[test]
    fn the_layout_reads_as_pob_gives_it() {
        let l = layout();
        assert_eq!(l.links[0].arc, None);
        assert_eq!(l.links[1].arc, Some([-9246.3, 1481.2, 662.0]));
        assert_eq!(l.nodes[2].start, Some(true));
        let art = l.nodes[0].art.as_ref().unwrap();
        assert_eq!(art.frames.unalloc.as_deref(), Some("PSSkillFrame"));
        assert_eq!(art.frame_size, Some(54.0));
        assert_eq!(
            l.sprites["PSSkillFrame"],
            ("frame.webp".into(), 1, 2, 54, 54)
        );
        assert_eq!(l.art_dir.as_deref(), Some("TreeData/1_0"));
        assert_eq!(l.bounds(), Some([1274.7, 735.9, 4219.7, 5087.7]));
        assert!(serde_json::from_str::<TreeLink>("[1,2,3]").is_err());
        let alloc = TreeAlloc {
            version: Some("1_0".into()),
            class: Some("Ranger".into()),
            ascendancy: Some("None".into()),
            ..TreeAlloc::default()
        };
        assert!(l.fits(&alloc));
        let a: TreeAlloc =
            serde_json::from_str(r#"{"alloc":[4,7],"chosen":{"7":"Dexterity"},"used":2}"#).unwrap();
        assert_eq!(a.chosen.get(&7).map(String::as_str), Some("Dexterity"));
        let a: TreeAlloc = serde_json::from_str(
            r#"{"sockets":{"61":{"slot":"Jewel 61","jewel":2,"fits":[2,3],"ring":[0,840]}},
                "jewels":[{"id":2,"name":"Gloom Spark","rarity":"RARE"}]}"#,
        )
        .unwrap();
        assert_eq!(a.sockets[&61].ring, Some([0.0, 840.0]));
        assert_eq!(a.sockets[&61].jewel, Some(2));
        assert_eq!(a.jewels[0].name, "Gloom Spark");
        assert!(!l.fits(&TreeAlloc::default()));
    }

    #[test]
    fn passives_are_found_by_name_or_line() {
        let l = layout();
        assert_eq!(l.find("toxins"), [55]);
        assert_eq!(l.find("SHOCK"), [4]);
        assert_eq!(l.find("ranger"), Vec::<u32>::new());
        assert!(l.find("  ").is_empty());
    }

    #[test]
    fn an_arc_goes_the_short_way_round() {
        // A quarter circle from (1, 0) to (0, 1) about the origin.
        let p = arc_points([1.0, 0.0], [0.0, 1.0], [0.0, 0.0, 1.0], 2);
        assert_eq!(p.len(), 3);
        let mid = p[1];
        let h = std::f32::consts::FRAC_1_SQRT_2;
        assert!(
            (mid[0] - h).abs() < 1e-5 && (mid[1] - h).abs() < 1e-5,
            "{mid:?}"
        );
        // Across the -pi/pi seam, still the short way.
        let p = arc_points([-1.0, 0.01], [-1.0, -0.01], [0.0, 0.0, 1.0], 4);
        assert!(p.iter().all(|q| q[0] < -0.99), "{p:?}");
    }

    #[test]
    fn a_radius_jewels_reach_is_the_passives_inside_its_ring() {
        let l = layout();
        // A socket at Shock Chance's place: Fast Acting Toxins is ~1110 away.
        let mut l = l;
        l.nodes.push(
            serde_json::from_str(r#"{"id":61,"kind":"Socket","x":3249.4,"y":4552.8}"#).unwrap(),
        );
        let ring = |inner: f32, outer: f32, jewel: Option<u32>| TreeAlloc {
            sockets: [(
                61,
                Socket {
                    slot: "Jewel 61".into(),
                    jewel,
                    fits: Vec::new(),
                    ring: Some([inner, outer]),
                },
            )]
            .into(),
            ..TreeAlloc::default()
        };
        assert_eq!(l.in_radius(&ring(0.0, 1200.0, Some(2)))[&61], [4, 55]);
        assert_eq!(l.in_radius(&ring(500.0, 1200.0, Some(2)))[&61], [55]);
        assert!(l.in_radius(&ring(0.0, 1000.0, Some(2)))[&61] == [4]);
        // An empty socket reaches nothing.
        assert!(l.in_radius(&ring(0.0, 1200.0, None)).is_empty());
    }
}
