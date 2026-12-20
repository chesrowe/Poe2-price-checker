//! Pestilent Volley's gas cloud ([`Step::spread`]): the main target's
//! strongest regular poison spreads to other enemies as a Necrotic Poison
//! of its own.

use super::*;

/// Stateless: the spread poisons are on the enemies.
#[derive(Debug)]
pub(super) struct GasCloud;

impl Mechanic for GasCloud {
    /// The gas spreads what the main target has before this use's own
    /// ailments land.
    fn hit(&mut self, play: &mut Play<'_>, u: &Use<'_>) -> Vec<Fire> {
        let Some(to) = play.steps[u.step].spread else {
            return Vec::new();
        };
        let others: Vec<usize> = if play.grid {
            // On a layout: the enemies inside the cloud, which forms
            // where the knives lodged, in the main target, as wide as the
            // knives' explosion (both are the gem's 0.6 m, and 1 m more on
            // a Poisoned target, with the same area modifiers: PoB's
            // radius for the step). The cloud grows by 20% of its radius
            // a second to 80% more (pack_layout::growing_radius), but
            // whether it spreads again to those it reaches as it grows
            // isn't known (the gem says the knives "create a Gas Cloud ...
            // Spreading the strongest Poison"): taken as spreading once,
            // as it forms. Without a radius from PoB, nobody else.
            let r = u.numbers.radius.unwrap_or(0.0);
            let main = play.enemies[0].at;
            play.within(main, r)
                .into_iter()
                .filter(|&k| k != 0)
                .collect()
        } else {
            let others = play.enemies.len() - 1;
            let to = match to as usize {
                0 => others,
                n => n.min(others),
            };
            (1..=to).collect()
        };
        spread(play, u.step, &others, u.now);
        Vec::new()
    }
}

/// The main target's strongest regular poison spreads to the enemies
/// `others` (by their place in the pack) as a Necrotic Poison of its own,
/// at full duration; counted to step `source`. As the game's text has
/// it: a Necrotic Poison doesn't spread, and a target has one Necrotic
/// Poison from gas clouds at a time (a new one replaces it).
fn spread(play: &mut Play<'_>, source: usize, others: &[usize], now: f64) {
    play.enemies[0].expire(now);
    let Some(strongest) = play.enemies[0]
        .on
        .iter()
        .filter(|i| i.kind == "Poison" && !i.necrotic && i.weight > 1e-9)
        .max_by(|a, b| a.each_dps.total_cmp(&b.each_dps))
        .cloned()
    else {
        return;
    };
    // The strongest of the main target's overlapping poisons, as one:
    // PoB's top-shifted number at the overlap there, one counted
    // (Target::rates). It counts whole on the others (Necrotic). Only
    // its own step's poisons overlap it: another skill's weaker poison
    // doesn't roll it up (see Target::rates).
    let overlap: f64 = play.enemies[0]
        .on
        .iter()
        .filter(|i| i.kind == "Poison" && !i.necrotic && i.source == strongest.source)
        .map(|i| i.weight)
        .sum();
    let limit = play.enemies[0]
        .limits
        .get("Poison")
        .copied()
        .unwrap_or(f64::INFINITY);
    let dps = strongest_of(&strongest, overlap, 1.0, limit);
    for &k in others {
        let e = &mut play.enemies[k];
        e.expire(now);
        e.on.retain(|i| !i.gas);
        e.on.push(Instance {
            weight: strongest.weight.min(1.0),
            ends: now + strongest.duration,
            each_dps: dps,
            single_dps: dps,
            pob_stacks: 0.0,
            necrotic: true,
            source,
            reinflict: None,
            gas: true,
            ..strongest.clone()
        });
    }
}
