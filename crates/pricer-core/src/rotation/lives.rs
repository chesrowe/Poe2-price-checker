//! Enemies that die, played at a range of lives instead of one.
//!
//! A kill takes whole uses: an enemy with 1% of its life left costs one
//! more Viper Strike, as one with half of it left does. So at any single
//! life a pack's time is a staircase, and a few percent more damage does
//! either nothing or saves a whole use. Ches's "Mapping" rotation showed it
//! (2026-12-22): First Approach read +45% rotation DPS and Chakra of
//! Thought +56%, where they clear packs about 10% faster over a range of
//! lives. A map's monsters have no one life either (each kind has its own,
//! and the area's level moves them all), so he had the scores averaged over
//! a range of them.
//!
//! The range is around the rotation's own life ([`Rotation::enemy_life`],
//! or PoB's), so that life stays the average one. It is worked out inside
//! [`simulate_rotation`], not by the callers that rank by it: Next
//! passives, the tree's Power and tooltips, the Trader, the optimizer, the
//! support gems and the Skill rotation window all play a rotation out by
//! that one function, and a window showing another number than the ranking
//! was made with would look like a bug.

use std::collections::BTreeMap;

use super::*;

/// How far the lives go below and above the rotation's own, as a share of
/// it. Wide enough that even a pack dying to two or three uses passes over
/// a step of the staircase at some of the lives.
const SPREAD: f64 = 0.5;

/// How many lives, evenly apart: odd, so the rotation's own is the middle
/// one (the words of the outcome, conditions and notes, are that one's).
///
/// Measured on 2026-12-22 against 161 lives, over about 30 passives each
/// on three set-ups (a pack of 6, a loose pack of 8, a boss): 11 lives
/// were still up to 7% off a passive's gain, 21 up to 3.6%, 41 about 1%.
const LIVES: usize = 41;

/// How many when a pack takes longer than [`SLOW_PACK`] to kill: a use more
/// or less is then a small part of the time, so few lives do, and each
/// takes long to play (until two whole packs have died).
const LIVES_SLOW: usize = 11;

/// Seconds a pack, past which it counts as slow to kill.
const SLOW_PACK: f64 = 100.0;

/// The least seconds of play at each life: half what a rotation whose
/// enemies never die gets. A fresh pack has no ailments on it, so nothing
/// takes a minute to build up; half the play at twice the lives came
/// closer in the same measure than the other way round.
const SECONDS: f64 = 45.0;

/// The most threads to play lives on. PoB waits for the answer meanwhile
/// and ranking the passives asks for hundreds, so it's worth sharing out;
/// not on every core, as the game may be running beside it.
const THREADS: usize = 4;

/// `lives` lives around `life`, the least first.
fn lives_around(life: f64, lives: usize) -> Vec<f64> {
    let last = (lives - 1) as f64;
    (0..lives)
        .map(|k| life * (1.0 - SPREAD + 2.0 * SPREAD * k as f64 / last))
        .collect()
}

/// The outcome over a range of lives around `life`; `play` plays the
/// rotation out at one life, for at least so many seconds.
pub(super) fn over_lives(
    life: f64,
    play: impl Fn(f64, f64) -> Result<RotationResult, String> + Sync,
) -> Result<RotationResult, String> {
    let own = play(life, SECONDS)?;
    let lives = match own.kills.as_ref().and_then(|k| k.pack_seconds) {
        // No pack died in the longest play there is (a boss far too
        // tough): there is no kill time to smooth, and playing that long
        // dozens of times over would take seconds for every passive.
        None => return Ok(own),
        Some(s) if s > SLOW_PACK => LIVES_SLOW,
        Some(_) => LIVES,
    };
    let mut around = lives_around(life, lives);
    // The middle one is played already.
    around.remove(lives / 2);
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(THREADS);
    // Dealt out like cards, not cut in blocks: the high lives take the
    // longest to play, and would all fall to one thread.
    let mut played: Vec<(usize, Result<RotationResult, String>)> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|t| {
                let (around, play) = (&around, &play);
                s.spawn(move || {
                    (t..around.len())
                        .step_by(threads)
                        .map(|k| (k, play(around[k], SECONDS)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    // Back in the lives' order, so the same rotation always adds up to the
    // same number to the last digit (a sum of floats depends on its order,
    // and a passive that changes nothing must read exactly 0).
    played.sort_by_key(|(k, _)| *k);
    let mut all = played
        .into_iter()
        .map(|(_, r)| r)
        .collect::<Result<Vec<_>, _>>()?;
    all.insert(lives / 2, own);
    blend(all).ok_or_else(|| "no life to play the enemies at".into())
}

/// The outcomes at each life as one: a pack of each life fought, one after
/// the other. `played` is what each came to, in the order of
/// [`lives_around`], the rotation's own in the middle; none: nothing.
///
/// Every rate is weighted by the time its life's pack takes, not evenly:
/// damage over the whole fight is all the damage over all the time. An
/// even average of the rates would count a life that happens to die on the
/// very last hit (a high rate over a short time) for more than its share,
/// the flattery this is here to take out. The same weights everywhere keep
/// the parts adding up to the whole: the steps' DPS to the pack's.
fn blend(played: Vec<RotationResult>) -> Option<RotationResult> {
    let mut out = played.get(played.len() / 2)?.clone();
    let time = times(&played);
    let total: f64 = time.iter().sum();
    // Of each life's fight, how many of its cycles: what's counted by the
    // cycle (its uses, its waits) is weighted by these.
    let cycles: Vec<f64> = played
        .iter()
        .zip(&time)
        .map(|(r, t)| t / r.cycle_seconds.max(1e-9))
        .collect();
    let all_cycles: f64 = cycles.iter().sum();
    let rate = |of: &dyn Fn(&RotationResult) -> f64| {
        played
            .iter()
            .zip(&time)
            .map(|(r, t)| of(r) * t)
            .sum::<f64>()
            / total
    };
    let a_cycle = |of: &dyn Fn(&RotationResult) -> f64| {
        played
            .iter()
            .zip(&cycles)
            .map(|(r, n)| of(r) * n)
            .sum::<f64>()
            / all_cycles
    };
    out.dps = rate(&|r| r.dps);
    out.pack_dps = rate(&|r| r.pack_dps);
    out.hit_dps = rate(&|r| r.hit_dps);
    out.first_cycle_dps =
        played.iter().map(|r| r.first_cycle_dps).sum::<f64>() / played.len() as f64;
    out.cycle_seconds = total / all_cycles;
    out.waiting = a_cycle(&|r| r.waiting);
    let mut ailments: BTreeMap<String, f64> = BTreeMap::new();
    for (r, t) in played.iter().zip(&time) {
        for (kind, dps) in &r.ailment_dps {
            *ailments.entry(kind.clone()).or_insert(0.0) += dps * t / total;
        }
    }
    out.ailment_dps = ailments;
    out.steps = steps(&played, &time, &cycles);
    // Settings met only at some of the lives (an Opening Blow on an enemy
    // the first hit no longer leaves half dead) are asked of PoB too.
    for r in &played {
        for m in &r.missing {
            if !out.missing.contains(m) {
                out.missing.push(m.clone());
            }
        }
    }
    if let Some(k) = &mut out.kills {
        let kills: Vec<&Kills> = played.iter().filter_map(|r| r.kills.as_ref()).collect();
        // A time is averaged only when every life has one. A boss that
        // dies at the lower lives and outlasts the play-out at the higher
        // ones would read as quicker than it is by the ones that died:
        // the rotation's own life's time stands then.
        let mean = |of: &dyn Fn(&Kills) -> Option<f64>, own: Option<f64>| {
            let all: Option<Vec<f64>> = kills.iter().map(|k| of(k)).collect();
            all.filter(|a| !a.is_empty())
                .map(|a| a.iter().sum::<f64>() / a.len() as f64)
                .or(own)
        };
        k.pack_seconds = mean(&|k| k.pack_seconds, k.pack_seconds);
        k.tough_seconds = mean(&|k| k.tough_seconds, k.tough_seconds);
        k.bursts_per_pack = mean(&|k| k.bursts_per_pack, k.bursts_per_pack);
        k.killed_per_second = rate(&|r| r.kills.as_ref().map_or(0.0, |k| k.killed_per_second));
        k.lives = kills
            .first()
            .zip(kills.last())
            .map(|(a, b)| (a.life, b.life));
    }
    Some(out)
}

/// How long each life's pack is fought. Where some life has no pack's
/// time (a boss outlasting the play-out, enemies nothing hurts), all are
/// taken as fought equally long: a mix of the two would weigh minutes
/// against a stand-in.
fn times(played: &[RotationResult]) -> Vec<f64> {
    played
        .iter()
        .map(|r| {
            r.kills
                .as_ref()
                .and_then(|k| k.pack_seconds)
                .filter(|s| s.is_finite() && *s > 0.0)
        })
        .collect::<Option<Vec<f64>>>()
        .unwrap_or_else(|| vec![1.0; played.len()])
}

/// The steps' shares, each step matched by its place in the rotation
/// ([`StepResult::place`]: two steps can have one name). A step used at
/// only some of the lives (Plague Burst, when the lowest die unplagued)
/// is there, for the share of the time it was.
fn steps(played: &[RotationResult], time: &[f64], cycles: &[f64]) -> Vec<StepResult> {
    let total: f64 = time.iter().sum();
    let all_cycles: f64 = cycles.iter().sum();
    let own = played.len() / 2;
    let mut by_place: BTreeMap<usize, Vec<(usize, &StepResult)>> = BTreeMap::new();
    for (life, r) in played.iter().enumerate() {
        for s in &r.steps {
            by_place.entry(s.place).or_default().push((life, s));
        }
    }
    by_place
        .into_values()
        .map(|seen| {
            // Its words and one use's numbers: the rotation's own life's,
            // else the nearest to it that used the step.
            let (_, said) = seen
                .iter()
                .min_by_key(|(life, _)| life.abs_diff(own))
                .expect("a place is only kept with a step");
            let mut out = StepResult::clone(said);
            let rate = |of: &dyn Fn(&StepResult) -> f64| {
                seen.iter().map(|(l, s)| of(s) * time[*l]).sum::<f64>() / total
            };
            out.hit_dps = rate(&|s| s.hit_dps);
            out.ailment_dps = rate(&|s| s.ailment_dps);
            out.pack_dps = rate(&|s| s.pack_dps);
            let uses: f64 = seen
                .iter()
                .map(|(l, s)| s.uses_per_cycle * cycles[*l])
                .sum();
            out.uses_per_cycle = uses / all_cycles;
            // What's told of a use on average is over all of them.
            if uses > 0.0 {
                let a_use = |of: &dyn Fn(&StepResult) -> f64| {
                    seen.iter()
                        .map(|(l, s)| of(s) * s.uses_per_cycle * cycles[*l])
                        .sum::<f64>()
                        / uses
                };
                out.poisoned_share = a_use(&|s| s.poisoned_share);
                out.reached = a_use(&|s| s.reached);
            }
            out
        })
        .collect()
}
