//! Whispers of the Damned (the Shadow's warcry): "Chaos damage dealt to
//! one linked target causes every other linked target to Lose Life equal
//! to a portion of the Chaos damage dealt". Its use links the enemies
//! within its area around you (6 m at base) for its duration.
//!
//! The portion, from the gem (PoB's data, 2026-12-20): 25%
//! (`dark_whispers_cry_share_%_damage`), 10% less for each target linked
//! (`..._damage_shared_per_affected_target_+%_final` -10), at most 50%
//! less (`..._min` -50).
//!
//! Counted: the poison on each linked enemy (poison is Chaos damage), its
//! share lost by every other linked enemy still standing, counted to the
//! Whispers step. Not counted: the Chaos part of hits (PoB's numbers for
//! a step don't split a hit by type), and the warcry's Empowered attacks
//! ("gain X% of damage as Chaos"), which aren't played out. Life lost
//! isn't damage dealt, so it is shared no further.

use super::*;

/// The share of the Chaos damage passed on, before the count's cut.
const SHARE: f64 = 0.25;
/// Less for each target linked, and the most less there can be.
const LESS_PER_TARGET: f64 = 0.10;
const LESS_MAX: f64 = 0.50;
/// The link's duration when PoB gives none: the gem's 6.1 s at level 1.
const LINK_SECONDS: f64 = 6.1;
/// Its area when PoB gives none: `active_skill_base_area_of_effect_radius`
/// 60.
const RADIUS: f64 = 6.0;
pub(super) const SKILL: &str = "Whispers of the Damned";

#[derive(Debug, Default)]
pub(super) struct Whispers {
    /// The enemies linked (by [`Target::id`]) and when the link ends.
    linked: Vec<u64>,
    until: f64,
    /// The step that linked them (the lost life is counted to it).
    step: usize,
    /// Each linked enemy's poison damage taken when last looked at.
    seen: BTreeMap<u64, f64>,
}

impl Whispers {
    /// None without a Whispers step.
    pub(super) fn new(steps: &[Step]) -> Option<Whispers> {
        steps
            .iter()
            .any(|s| s.skill == SKILL)
            .then(Whispers::default)
    }
}

/// The poison damage an enemy has taken so far (Necrotic too).
fn poison_taken(t: &Target) -> f64 {
    t.by_kind
        .iter()
        .filter(|(k, _)| k.ends_with("Poison"))
        .map(|(_, d)| d)
        .sum()
}

impl Mechanic for Whispers {
    fn used(&mut self, play: &mut Play<'_>, u: &Use<'_>) {
        if play.steps[u.step].skill != SKILL {
            return;
        }
        // On a stacked pack every enemy is in reach (as every area is).
        let r = if play.grid {
            u.numbers.radius.unwrap_or(RADIUS)
        } else {
            f64::INFINITY
        };
        let reached = play.within(pack_layout::PLAYER, r);
        self.linked = reached.iter().map(|&k| play.enemies[k].id).collect();
        self.seen = reached
            .iter()
            .map(|&k| (play.enemies[k].id, poison_taken(&play.enemies[k])))
            .collect();
        self.until = u.now + u.numbers.duration.unwrap_or(LINK_SECONDS);
        self.step = u.step;
    }

    fn passed(&mut self, play: &mut Play<'_>, until: f64) {
        if self.linked.len() < 2 {
            return;
        }
        let n = self.linked.len() as f64;
        let share = SHARE * (1.0 - (LESS_PER_TARGET * n).min(LESS_MAX));
        // Each linked enemy's poison since last looked at, while linked
        // (a slice that runs past the link's end counts in full: slices
        // are a use long, a second or less).
        let mut dealt = Vec::new();
        for &id in &self.linked {
            if let Some(e) = play.enemies.iter().find(|e| e.id == id) {
                let now = poison_taken(e);
                let was = self.seen.insert(id, now).unwrap_or(now);
                dealt.push((id, now - was));
            }
        }
        for (from, d) in dealt {
            if d <= 0.0 {
                continue;
            }
            for &to in &self.linked {
                if to == from {
                    continue;
                }
                let Some(k) = play.enemies.iter().position(|e| e.id == to) else {
                    continue;
                };
                if play.enemies[k].died.is_some() {
                    continue;
                }
                let lost = d * share;
                play.enemies[k].take_hit(lost, until);
                play.pack_hits[self.step] += lost;
                if k == 0 {
                    play.hits[self.step] += lost;
                }
            }
        }
        if until >= self.until {
            self.linked.clear();
            self.seen.clear();
        }
    }
}
