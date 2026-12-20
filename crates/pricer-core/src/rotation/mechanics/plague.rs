//! Bursting Plague: poisons from supported skills build Plague on the
//! enemy (up to a share of its life; the build-up is the enemy's own,
//! [`Target::pass`]), and an enemy that dies with Plague bursts for it
//! on the rest of the pack (Plague Burst, [`TriggerKind::OnDeath`]).

use super::*;

#[derive(Debug)]
pub(super) struct Plague {
    /// Plague Burst's step.
    burst: usize,
    /// Each step's share of its poisons' damage that builds Plague, and
    /// the cap on Plague as a share of life ([`PlagueFacts`]).
    share: Vec<f64>,
    cap: f64,
}

impl Plague {
    /// Plague Burst's step, and the steps whose poisons build Plague. The
    /// driver's facts say which skills the support is on (the plague
    /// patch); without them (the patch off), the skills of the burst's
    /// own socket group (its `by`) at the gem's 100%. None without
    /// Bursting Plague.
    pub(super) fn new(
        steps: &[Step],
        numbers: &[StepAnswer],
        triggered: &[Triggered],
    ) -> Option<Plague> {
        let burst = triggered
            .iter()
            .find(|t| t.kind == TriggerKind::OnDeath)
            .map(|t| t.step)?;
        let share = steps
            .iter()
            .zip(numbers)
            .map(
                |(step, answer)| match answer.variants.iter().find_map(|v| v.plague.as_ref()) {
                    Some(p) => p.share.max(0.0),
                    None if triggered
                        .iter()
                        .any(|t| t.kind == TriggerKind::OnDeath && t.by.contains(&step.skill)) =>
                    {
                        PLAGUE_SHARE
                    }
                    None => 0.0,
                },
            )
            .collect();
        let cap = numbers
            .iter()
            .flat_map(|a| &a.variants)
            .find_map(|v| v.plague.as_ref().map(|p| p.cap))
            .filter(|c| c.is_finite() && *c >= 0.0)
            .unwrap_or(PLAGUE_CAP);
        Some(Plague { burst, share, cap })
    }
}

impl Mechanic for Plague {
    fn fresh(&self, target: &mut Target) {
        target.plague_share = self.share.clone();
        target.plague_cap = self.cap;
    }

    /// Plague Burst from an enemy that died with Plague: physical damage
    /// equal to its Plague (PoB's hit for one Plague, times it) on every
    /// enemy around it, the rest of the pack. It has a 0.1 s cooldown and
    /// one stored use (PoB's numbers for it), so enemies that die at the
    /// same moment don't all burst.
    fn died(&mut self, play: &mut Play<'_>, dead: &Target, now: f64) {
        let b = self.burst;
        if dead.plague <= 0.0 || play.ready_at(b) > now + 1e-9 {
            return;
        }
        let n = &play.numbers[b].variants[0];
        let per = n.plague_burst.unwrap_or(0.0).max(0.0);
        let damage = dead.plague * per;
        play.uses[b] += 1;
        if let Some(cd) = n.cooldown.filter(|c| *c > 0.0) {
            play.spend_use(&play.steps[b], n, cd, now);
        }
        if damage <= 0.0 {
            return;
        }
        let reach = play.reach(play.steps[b].targets);
        let mut hit = 0;
        for e in play.enemies[..reach].iter_mut() {
            if e.died.is_none() {
                e.take_hit(damage, now);
                hit += 1;
            }
        }
        if hit > 0 {
            // The main target is the first of the rest: the dead one is
            // off the pack already.
            play.hits[b] += damage;
            play.pack_hits[b] += damage * hit as f64;
        }
    }

    /// Plague Burst goes off only when an enemy dies.
    fn notes(&self, play: &Play<'_>, _cycles: usize, notes: &mut Vec<String>) {
        if play.life.is_none() && self.share.iter().any(|s| *s > 0.0) {
            notes.push(
                "Plague Burst goes off only when an enemy dies: tick \"Enemies die\" to count it."
                    .into(),
            );
        }
    }
}
