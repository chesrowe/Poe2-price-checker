//! The Duelist's stances and what a skill's other parts do with its hit:
//! Gladiator's Prowess ([`TriggerKind::OnUse`]) goes off in explosions and
//! Sand Disks and leaves you in Blood and Sand Stance; Cyclone used from
//! them sends out blood waves and sand disks for its first seconds of
//! channelling ([`TriggerKind::InStance`]); Engage explodes on a Parried
//! enemy ([`TriggerKind::OnParried`]).
//!
//! PoB has each of these as a part of its skill (a stat set), and works
//! one part out at a time: nothing in PoB adds them up. A rotation without
//! them had Gladiator's Prowess as a weak strike that only cost time, and
//! Cyclone alone beat every rotation, though the stances are what a
//! Cyclone Duelist uses the skill for (the build of Ches's friend,
//! 2026-12-24).

use super::*;

/// How long Cyclone's enhancements last from the start of the channel
/// (the gem's `cyclone_empower_duration_ms`, the same at every level).
const ENHANCED_SECONDS: f64 = 6.0;

#[derive(Debug)]
pub(super) struct Stances {
    /// In Blood and Sand Stance, not yet used by a channel. (No length is
    /// given for a stance in the gems' text, so it is kept until used.)
    ready: bool,
    /// The skill now channelled with its enhancements on, and until when.
    channel: Option<(String, f64)>,
    /// For each triggered step (by its place in the list), when it next
    /// goes out ([`TriggerKind::InStance`]'s only).
    next: Vec<f64>,
}

impl Stances {
    /// None when no step has such a part.
    pub(super) fn new(triggered: &[Triggered]) -> Option<Stances> {
        triggered
            .iter()
            .any(|t| {
                matches!(
                    t.kind,
                    TriggerKind::OnUse { .. }
                        | TriggerKind::OnParried
                        | TriggerKind::InStance { .. }
                )
            })
            .then(|| Stances {
                ready: false,
                channel: None,
                next: vec![0.0; triggered.len()],
            })
    }
}

impl Mechanic for Stances {
    fn triggers(&mut self, play: &mut Play<'_>, u: &Use<'_>) -> Vec<Fire> {
        let step = &play.steps[u.step];
        if step.free {
            return Vec::new();
        }
        // Any other use of your own ends the channel, and the rest of its
        // enhancements with it.
        if self.channel.as_ref().is_some_and(|(s, _)| *s != step.skill) {
            self.channel = None;
        }
        let uses_stance = play
            .triggered
            .iter()
            .any(|t| matches!(t.kind, TriggerKind::InStance { .. }) && t.by.contains(&step.skill));
        if uses_stance && self.ready {
            self.ready = false;
            self.channel = Some((step.skill.clone(), play.now + ENHANCED_SECONDS));
            self.next.fill(play.now);
        }
        // The stretch of this use that is still enhanced.
        let until = match &self.channel {
            Some((_, ends)) if uses_stance => ends.min(play.now + use_time(u.numbers, step)),
            _ => f64::NEG_INFINITY,
        };
        let mut fire = Vec::new();
        for (k, t) in play.triggered.iter().enumerate() {
            if !t.by.contains(&step.skill) {
                continue;
            }
            let times = match t.kind {
                TriggerKind::OnUse { times, .. } => times,
                // Judged once this use has landed: Greentusk's Engage
                // applies Parried itself, with its off-hand hit.
                TriggerKind::OnParried => u32::from(play.parried_now(0)),
                TriggerKind::InStance { every, hits, .. } => {
                    // A wave's own time in PoB is the time between two
                    // waves (attack speed counted).
                    let every = every
                        .or_else(|| play.numbers[t.step].variants.first()?.use_time)
                        .filter(|e| e.is_finite() && *e > 0.0);
                    let mut n = 0;
                    if let Some(every) = every {
                        while self.next[k] < until - 1e-9 {
                            self.next[k] += every;
                            n += 1;
                        }
                    }
                    n * hits
                }
                _ => 0,
            };
            if times > 0 {
                fire.push(Fire {
                    order: k,
                    step: t.step,
                    times,
                });
            }
        }
        if STANCE_SKILLS.contains(&step.skill.as_str()) {
            self.ready = true;
        }
        fire
    }

    /// What the numbers take for granted: nothing on the result shows it.
    fn notes(&self, play: &Play<'_>, _cycles: usize, notes: &mut Vec<String>) {
        let has = |f: fn(&TriggerKind) -> bool| play.triggered.iter().any(|t| f(&t.kind));
        if has(|k| matches!(k, TriggerKind::OnUse { .. })) {
            notes.push(
                "Gladiator's Prowess is taken as having a Frenzy Charge to consume every time \
                 (its explosions, Sand Disks and both stances)."
                    .into(),
            );
        }
        if has(|k| matches!(k, TriggerKind::InStance { every: Some(_), .. })) {
            notes.push(format!(
                "Each of Cyclone's sand disks is taken to hit an enemy {SAND_DISK_HITS} times as it \
                 flies past (a guess: Path of Building counts 8, as though it never left)."
            ));
        }
    }
}
