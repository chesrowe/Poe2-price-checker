//! The passive tree window: Path of Building's tree as it lays it out for
//! the build in use (the character being played), as `pob-calc`'s `tree`
//! answers (every node, where, and the links between them), and what the
//! build allocates (`tree_alloc`, asked again after each change).

use serde::{Deserialize, Deserializer, Serialize};

use crate::pob::{CalcBuild, Edits};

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
