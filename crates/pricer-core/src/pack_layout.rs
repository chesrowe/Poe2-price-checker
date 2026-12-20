//! Where the player and the enemies stand, for the skill rotation: dots on
//! a flat grid, in metres.
//!
//! Until this module the rotation counted a step's reach as "the first N
//! enemies of the pack" (`Step::targets`, 0 for the whole pack), so a
//! skill's area never mattered and "increased Area of Effect" was worth
//! nothing to it. Ches asked (2026-12-20) for "literally just a simple 2D
//! grid with dots that can represent enemies and the player", and was
//! explicit that it must not become a physics engine: nothing here moves,
//! collides or paths. A skill's area is a circle of PoB's own radius
//! (`AreaOfEffectRadiusMetres`, the game's units / 10, after the build's
//! area mods) around some point, and an enemy counts when its dot is
//! inside.
//!
//! Metres, because that is what the game shows and what PoB works in
//! (Ches, same day: "the grid would need to be in meters since that's
//! what the game seems to use").
//!
//! A layout is one of a few presets ([`Preset`]) stretched by a spacing
//! factor, rather than dots placed by hand: presets cover the cases that
//! decide a build (one boss, a clump, a loose pack, a corridor, a boss
//! with adds), are easy to compare between builds, and keep the saved
//! rotation small. Hand-placed dots can come later if presets prove too
//! coarse.
//!
//! Pure: no I/O.

use serde::{Deserialize, Serialize};

/// A point on the grid, in metres. The player stands at the origin and
/// the pack ahead of them, towards +y.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    /// The straight-line distance to `other`, in metres.
    pub fn distance(self, other: Point) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }
}

/// Where the player stands.
pub const PLAYER: Point = Point::new(0.0, 0.0);

/// How far ahead of the player a preset pack's centre stands. Within a
/// melee skill's dash (Viper Strike's and Viper's Bite's
/// `base_melee_dash_range` 68 = 6.8 m), so the main target can always be
/// struck, and close enough that a nova around the player (Whispers of
/// the Damned, 6 m) reaches the near half of a loose pack but not all of
/// it: the distance is a choice, not a game fact.
pub const PACK_DISTANCE: f64 = 3.0;

/// The most enemies a layout can have (the rotation's `PACK_MAX`, kept
/// equal by a test there).
pub const ENEMIES_MAX: usize = 50;

/// The preset layouts. Each is placed around the pack's centre
/// ([`PACK_DISTANCE`] ahead of the player); [`Layout::spacing`] stretches
/// the distances from that centre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Preset {
    /// One enemy: a boss, or single target.
    BossAlone,
    /// `count` enemies all on one spot, so every area reaches all of them.
    /// This is how the rotation counted a pack before the grid ("the whole
    /// pack" for every area skill), kept so that a rotation saved before
    /// it loads with the same numbers until a layout is picked.
    Stacked { count: u32 },
    /// Six enemies within 0.8 m of each other: a pulled-together clump,
    /// where even a small area reaches all of them.
    TightClump,
    /// Eight enemies spread over a circle of 3 m radius, about 2 m apart:
    /// an ordinary map pack, where an area's size decides how many it
    /// reaches (a 1.5 m burst on the nearest reaches it alone; doubled
    /// area, 2.1 m, one more).
    LoosePack,
    /// Six enemies one behind the other, 1.5 m apart, running away from
    /// the player: a corridor.
    Line,
    /// A boss with four adds 2.5 m around it: the boss is the main target
    /// (it stands nearest), the adds are what areas and spreads reach.
    BossAndAdds,
}

impl Preset {
    /// Every preset the window offers, in its order. `Stacked` is left
    /// out: it only stands in for an old saved pack size.
    pub const OFFERED: [Preset; 5] = [
        Preset::BossAlone,
        Preset::TightClump,
        Preset::LoosePack,
        Preset::Line,
        Preset::BossAndAdds,
    ];

    pub fn label(self) -> String {
        match self {
            Preset::BossAlone => "Boss alone".into(),
            Preset::Stacked { count } => format!("{count} enemies on one spot"),
            Preset::TightClump => "Tight clump".into(),
            Preset::LoosePack => "Loose pack".into(),
            Preset::Line => "Line".into(),
            Preset::BossAndAdds => "Boss + adds".into(),
        }
    }

    /// The enemies' offsets from the pack's centre at spacing 1, the
    /// first one standing nearest the player where it matters (the main
    /// target is picked by distance anyway: [`Layout::main_target`]).
    fn offsets(self) -> Vec<Point> {
        match self {
            Preset::BossAlone => vec![Point::new(0.0, 0.0)],
            Preset::Stacked { count } => {
                vec![Point::new(0.0, 0.0); (count as usize).clamp(1, ENEMIES_MAX)]
            }
            // The centre and five round it at 0.8 m: every one is within
            // 1.6 m of every other, inside even Virulent Burst's 1.5 m
            // from the centre one.
            Preset::TightClump => {
                let mut v = vec![Point::new(0.0, 0.0)];
                v.extend(ring(5, 0.8, 0.0));
                v
            }
            // A sunflower spiral (each dot a golden angle round from the
            // last, its radius growing with the square root of its
            // number): spreads `n` dots evenly over a disc without random
            // numbers, so the layout is the same on every run and every
            // machine, which the tests and comparisons between builds
            // need.
            Preset::LoosePack => sunflower(8, 3.0),
            // Starting 1 m before the centre and going away: the first is
            // 2 m from the player, the last 9.5 m.
            Preset::Line => (0..6)
                .map(|k| Point::new(0.0, -1.0 + 1.5 * k as f64))
                .collect(),
            Preset::BossAndAdds => {
                let mut v = vec![Point::new(0.0, 0.0)];
                // Two at the boss's flanks a little forward and two
                // behind it, 2.5 m off, at 45 and 105 degrees either side
                // of straight away from the player. An add further round
                // than about 115 degrees would stand nearer the player
                // than the boss (3 m off) and become the main target, so
                // the adds aren't spread evenly round it.
                let deg = std::f64::consts::PI / 180.0;
                for a in [-105.0, -45.0, 45.0, 105.0] {
                    let a: f64 = a * deg;
                    v.push(Point::new(2.5 * a.sin(), 2.5 * a.cos()));
                }
                v
            }
        }
    }
}

/// `n` points evenly round a circle of `radius`, the first at `turn`
/// radians from straight ahead.
fn ring(n: usize, radius: f64, turn: f64) -> Vec<Point> {
    (0..n)
        .map(|k| {
            let a = turn + std::f64::consts::TAU * k as f64 / n as f64;
            Point::new(radius * a.sin(), radius * a.cos())
        })
        .collect()
}

/// `n` points spread evenly over a disc of `radius` (Vogel's sunflower).
fn sunflower(n: usize, radius: f64) -> Vec<Point> {
    // The golden angle, about 137.5 degrees.
    let golden = std::f64::consts::PI * (3.0 - 5f64.sqrt());
    (0..n)
        .map(|k| {
            let r = radius * ((k as f64 + 0.5) / n as f64).sqrt();
            let a = golden * k as f64;
            Point::new(r * a.sin(), r * a.cos())
        })
        .collect()
}

/// The enemies' layout a rotation is played on.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub preset: Preset,
    /// Stretches the distances from the pack's centre: 2 doubles every
    /// gap. 1 is the preset as described.
    #[serde(default = "one")]
    pub spacing: f64,
}

fn one() -> f64 {
    1.0
}

/// The narrowest and widest the spacing can be set: below 0.25 the clump
/// is a single spot anyway; above 4 a loose pack is 24 m across, beyond
/// any area in the game.
pub const SPACING_RANGE: (f64, f64) = (0.25, 4.0);

impl Default for Layout {
    fn default() -> Layout {
        Layout::of(Preset::BossAlone)
    }
}

impl Layout {
    pub fn of(preset: Preset) -> Layout {
        Layout {
            preset,
            spacing: 1.0,
        }
    }

    /// The layout a rotation saved before the grid stands for: its pack
    /// size, all on one spot, so its numbers don't change on loading
    /// (0 or 1 enemies: one target).
    pub fn from_pack(pack: u32) -> Layout {
        if pack <= 1 {
            Layout::of(Preset::BossAlone)
        } else {
            Layout::of(Preset::Stacked { count: pack })
        }
    }

    /// The enemies' positions, in metres, the player at [`PLAYER`].
    pub fn enemies(&self) -> Vec<Point> {
        let s = self.spacing.clamp(SPACING_RANGE.0, SPACING_RANGE.1);
        self.preset
            .offsets()
            .into_iter()
            .map(|o| Point::new(o.x * s, PACK_DISTANCE + o.y * s))
            .collect()
    }

    /// A layout from the command line: a preset's name (`boss`, `clump`,
    /// `loose`, `line`, `adds`), optionally `@` and a spacing (`loose@1.5`).
    pub fn parse(text: &str) -> Result<Layout, String> {
        let text = text.trim().to_ascii_lowercase();
        let (name, spacing) = match text.split_once('@') {
            Some((n, s)) => {
                let s: f64 = s
                    .trim()
                    .parse()
                    .map_err(|_| format!("{text:?}: the spacing after @ is a number"))?;
                if !(SPACING_RANGE.0..=SPACING_RANGE.1).contains(&s) {
                    return Err(format!(
                        "{text:?}: spacing {} to {}",
                        SPACING_RANGE.0, SPACING_RANGE.1
                    ));
                }
                (n.trim().to_owned(), s)
            }
            None => (text.clone(), 1.0),
        };
        let preset = match name.as_str() {
            "boss" | "alone" | "single" => Preset::BossAlone,
            "clump" | "tight" => Preset::TightClump,
            "loose" | "pack" => Preset::LoosePack,
            "line" | "corridor" => Preset::Line,
            "adds" | "boss+adds" => Preset::BossAndAdds,
            _ => {
                return Err(format!(
                    "{text:?} isn't a layout: boss, clump, loose, line or adds (and @spacing)"
                ));
            }
        };
        Ok(Layout { preset, spacing })
    }

    /// How many enemies it has.
    pub fn count(&self) -> usize {
        self.preset.offsets().len()
    }

    pub fn label(&self) -> String {
        if (self.spacing - 1.0).abs() < 1e-9 {
            self.preset.label()
        } else {
            format!("{}, spacing x{:.2}", self.preset.label(), self.spacing)
        }
    }
}

/// The main target among the enemies still standing: the one nearest
/// the player (the one you'd attack first). Ties go to the lower number,
/// so a stacked pack keeps its first enemy as the main target, as the
/// rotation did before the grid. None if none stands.
pub fn main_target(enemies: &[Point], alive: impl Fn(usize) -> bool) -> Option<usize> {
    (0..enemies.len()).filter(|&k| alive(k)).min_by(|&a, &b| {
        PLAYER
            .distance(enemies[a])
            .total_cmp(&PLAYER.distance(enemies[b]))
            .then(a.cmp(&b))
    })
}

/// The enemies (by number) whose dots are within `radius` metres of
/// `centre`, nearest first. An enemy exactly on the edge counts: the
/// game's area checks are on the edge of the monster's own size, which
/// a dot doesn't have, so the generous side is taken.
pub fn within(enemies: &[Point], centre: Point, radius: f64) -> Vec<usize> {
    let mut found: Vec<(usize, f64)> = enemies
        .iter()
        .enumerate()
        .map(|(k, p)| (k, p.distance(centre)))
        .filter(|&(_, d)| d <= radius + 1e-9)
        .collect();
    found.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    found.into_iter().map(|(k, _)| k).collect()
}

/// A radius after `more_area` (a fraction: 1.0 = 100% more Area of
/// Effect). In both games area is the circle's area, so the radius grows
/// with its square root (PoB's `calcRadius`: floor(base * sqrt(mod)),
/// here without the floor since the base is already in metres).
pub fn radius_with_area(radius: f64, more_area: f64) -> f64 {
    radius * (1.0 + more_area).max(0.0).sqrt()
}

/// A ground effect's radius `age` seconds after it appeared, for one
/// whose radius grows by `per_second` (a fraction) up to `max` (Pestilent
/// Volley's gas cloud: `active_skill_ground_effect_radius_+%_final_per_
/// second` 20, `…_max` 80, so it is 1.8 times as wide 4 s in). The
/// growth is on the radius itself, as the stat's name says, and not
/// compounded: 20% of the starting radius a second.
pub fn growing_radius(radius: f64, per_second: f64, max: f64, age: f64) -> f64 {
    radius * (1.0 + (per_second * age.max(0.0)).min(max))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn each_preset_has_the_enemies_it_says() {
        assert_eq!(Layout::of(Preset::BossAlone).count(), 1);
        assert_eq!(Layout::of(Preset::TightClump).count(), 6);
        assert_eq!(Layout::of(Preset::LoosePack).count(), 8);
        assert_eq!(Layout::of(Preset::Line).count(), 6);
        assert_eq!(Layout::of(Preset::BossAndAdds).count(), 5);
        assert_eq!(Layout::of(Preset::Stacked { count: 7 }).count(), 7);
        for p in Preset::OFFERED {
            assert_eq!(Layout::of(p).enemies().len(), Layout::of(p).count());
        }
    }

    #[test]
    fn a_tight_clump_is_within_virulent_bursts_reach_of_its_centre() {
        let e = Layout::of(Preset::TightClump).enemies();
        // Virulent Burst: active_skill_base_area_of_effect_radius 15.
        assert_eq!(within(&e, e[0], 1.5).len(), 6);
    }

    #[test]
    fn a_loose_pack_spreads_over_its_three_metres() {
        let l = Layout::of(Preset::LoosePack);
        let e = l.enemies();
        let centre = Point::new(0.0, PACK_DISTANCE);
        assert!(e.iter().all(|p| p.distance(centre) <= 3.0));
        // Not all in one spot: a 1.5 m burst at the main target reaches
        // some but not all.
        let main = main_target(&e, |_| true).unwrap();
        assert_eq!(within(&e, e[main], 1.5).len(), 1);
        assert_eq!(within(&e, e[main], radius_with_area(1.5, 1.0)).len(), 2);
    }

    #[test]
    fn the_boss_is_the_main_target_among_its_adds() {
        let e = Layout::of(Preset::BossAndAdds).enemies();
        assert_eq!(main_target(&e, |_| true), Some(0));
        // With the boss dead, an add takes over.
        assert!(matches!(main_target(&e, |k| k != 0), Some(1..=4)));
        assert_eq!(main_target(&e, |_| false), None);
    }

    #[test]
    fn a_stacked_pack_keeps_its_first_enemy_as_the_main_target() {
        // What the rotation did before the grid (enemy 0 is the main
        // target), so old saved rotations keep their numbers.
        let e = Layout::from_pack(5).enemies();
        assert_eq!(main_target(&e, |_| true), Some(0));
        assert_eq!(within(&e, e[0], 0.0).len(), 5);
        assert_eq!(Layout::from_pack(1), Layout::of(Preset::BossAlone));
        assert_eq!(Layout::from_pack(0), Layout::of(Preset::BossAlone));
    }

    #[test]
    fn the_line_runs_away_from_the_player_one_and_a_half_metres_apart() {
        let e = Layout::of(Preset::Line).enemies();
        assert!(close(PLAYER.distance(e[0]), 2.0));
        for w in e.windows(2) {
            assert!(close(w[0].distance(w[1]), 1.5));
        }
        assert_eq!(main_target(&e, |_| true), Some(0));
    }

    #[test]
    fn spacing_stretches_the_gaps_but_not_the_distance_to_the_pack() {
        let mut l = Layout::of(Preset::Line);
        l.spacing = 2.0;
        let e = l.enemies();
        assert!(close(e[0].distance(e[1]), 3.0));
        // The centre stays PACK_DISTANCE ahead; the first enemy moved
        // from 1 m before it to 2 m before it.
        assert!(close(PLAYER.distance(e[0]), 1.0));
        // Spacing is held within its range.
        l.spacing = 100.0;
        assert!(close(l.enemies()[0].distance(l.enemies()[1]), 1.5 * 4.0));
    }

    #[test]
    fn layouts_read_from_the_command_line() {
        assert_eq!(Layout::parse("loose"), Ok(Layout::of(Preset::LoosePack)));
        assert_eq!(
            Layout::parse(" Line@1.5 "),
            Ok(Layout {
                preset: Preset::Line,
                spacing: 1.5
            })
        );
        assert!(Layout::parse("loose@9").is_err());
        assert!(Layout::parse("crowd").is_err());
    }

    #[test]
    fn layouts_are_the_same_on_every_run() {
        assert_eq!(
            Layout::of(Preset::LoosePack).enemies(),
            Layout::of(Preset::LoosePack).enemies()
        );
    }

    #[test]
    fn within_lists_nearest_first_and_counts_the_edge() {
        let e = [
            Point::new(0.0, 3.0),
            Point::new(0.0, 1.0),
            Point::new(0.0, 2.0),
        ];
        assert_eq!(within(&e, Point::new(0.0, 0.0), 2.0), vec![1, 2]);
        assert_eq!(within(&e, Point::new(0.0, 0.0), 0.5), Vec::<usize>::new());
    }

    #[test]
    fn more_area_grows_the_radius_by_its_square_root() {
        // Plague Burst at full Plague: up to 100% more area on 1.8 m.
        assert!(close(radius_with_area(1.8, 1.0), 1.8 * 2f64.sqrt()));
        assert!(close(radius_with_area(1.8, 0.0), 1.8));
    }

    #[test]
    fn pestilent_volleys_cloud_grows_for_four_seconds() {
        // 0.6 m base + 1.0 m on a Poisoned target = 1.6 m, +20%/s to +80%.
        assert!(close(growing_radius(1.6, 0.2, 0.8, 0.0), 1.6));
        assert!(close(growing_radius(1.6, 0.2, 0.8, 2.0), 1.6 * 1.4));
        assert!(close(growing_radius(1.6, 0.2, 0.8, 4.0), 1.6 * 1.8));
        assert!(close(growing_radius(1.6, 0.2, 0.8, 8.0), 1.6 * 1.8));
    }

    #[test]
    fn a_layout_is_kept_as_json_and_spacing_defaults_to_one() {
        let l: Layout = serde_json::from_str(r#"{"preset":{"kind":"line"}}"#).unwrap();
        assert_eq!(l, Layout::of(Preset::Line));
        let s = Layout::of(Preset::Stacked { count: 4 });
        let back: Layout = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }
}
