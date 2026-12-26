//! Glory: skills that need it to be used (Meginord's Pride, Zerphi's
//! Infamy...) and what builds it (life spent, attack hits on enemies by
//! their Power). A step short of Glory waits for the filler to build it,
//! or is left out. See [`GloryFacts`].

use super::*;

/// A Glory skill gains Glory from the same monster at most once every
/// half second (poe2db's Monster Power page, 2026-12-18).
const GLORY_PER_ENEMY_SECONDS: f64 = 0.5;
/// The Power of the pack's other enemies: normal monsters. Only the main
/// target's Power is the build's (its Configuration: a boss 20, a rare 5).
const PACK_ENEMY_POWER: f64 = 1.0;

#[derive(Debug)]
pub(super) struct Glory {
    /// Each Glory skill (by its step key) the rotation plays out: what it
    /// needs and builds.
    skills: BTreeMap<String, GloryFacts>,
    /// The Glory each has now.
    pools: BTreeMap<String, f64>,
    /// When each Glory skill last gained Glory from each enemy (the half
    /// second rule), by the enemy itself ([`Target::id`]). Not by its place
    /// in the pack, as until 2026-12-26: when an enemy dies the next one
    /// takes its place, and was refused the Glory of its first hit because
    /// the dead one had just given some.
    from_enemy: BTreeMap<(String, u64), f64>,
    /// Each step's uses left out for want of Glory.
    skipped: BTreeMap<usize, u32>,
}

impl Glory {
    /// The rotation's Glory skills (each step's skill that needs Glory, by
    /// its step key: steps of one skill share one pool, as they share a
    /// cooldown). Read from each step's first variant: a skill's Glory
    /// stats don't change with the step's settings. None without any.
    ///
    /// Present also when no skill needs Glory but one has Glory it can't
    /// count ([`GloryFacts::not_modelled`]), for the note on it.
    pub(super) fn new(steps: &[Step], numbers: &[StepAnswer]) -> Option<Glory> {
        let mut skills = BTreeMap::new();
        for (step, answer) in steps.iter().zip(numbers) {
            if let Some(g) = answer.variants.first().and_then(|v| v.glory.as_ref())
                && g.needs().is_some()
            {
                skills.entry(step_key(step)).or_insert_with(|| g.clone());
            }
        }
        let unmodelled = numbers.iter().any(|a| {
            a.variants[0]
                .glory
                .as_ref()
                .is_some_and(|g| g.required.is_some_and(|r| r > 0.0) && !g.not_modelled.is_empty())
        });
        (!skills.is_empty() || unmodelled).then(|| Glory {
            skills,
            pools: BTreeMap::new(),
            from_enemy: BTreeMap::new(),
            skipped: BTreeMap::new(),
        })
    }
}

impl Mechanic for Glory {
    /// A use (reaching `landing.targets`): its own skill spends its
    /// Glory, then what the use does feeds every Glory skill (its own
    /// too: Meginord's Pride builds from the supported skill's own hits).
    /// A pool never goes past what its skill needs (the game's maximum
    /// Glory; "maximum Glory is double" lines aren't counted).
    fn landed(&mut self, play: &mut Play<'_>, u: &Use<'_>, landing: &Landing) {
        if self.skills.is_empty() {
            return;
        }
        let own = step_key(&play.steps[u.step]);
        if let Some(g) = self.skills.get(&own) {
            let spent = g.spent.or(g.required).unwrap_or(0.0);
            let pool = self.pools.entry(own).or_insert(0.0);
            *pool = (*pool - spent).max(0.0);
        }
        let Some(by) = u.numbers.glory.as_ref() else {
            return;
        };
        let now = u.now;
        // Those of enemies long dead would only pile up.
        self.from_enemy
            .retain(|_, at| now - *at < GLORY_PER_ENEMY_SECONDS);
        let keys: Vec<String> = self.skills.keys().cloned().collect();
        for key in keys {
            let g = &self.skills[&key];
            let need = g.needs().unwrap_or(0.0);
            let mut gain = g.gain_from_life(by);
            for &k in &landing.targets {
                let power = if k == 0 {
                    by.enemy_power.max(0.0)
                } else {
                    PACK_ENEMY_POWER
                };
                let from = g.gain_from_enemy(by, power);
                if from <= 0.0 {
                    continue;
                }
                let from_whom = (key.clone(), play.enemies[k].id);
                let last = self.from_enemy.get(&from_whom).copied();
                if last.is_none_or(|at| now - at >= GLORY_PER_ENEMY_SECONDS - 1e-9) {
                    gain += from;
                    self.from_enemy.insert(from_whom, now);
                }
            }
            let pool = self.pools.entry(key).or_insert(0.0);
            *pool = (*pool + gain).min(need);
        }
    }

    /// Whether step `step`'s skill lacks the Glory to be used now.
    fn holds_back(&self, play: &Play<'_>, step: usize) -> bool {
        let key = step_key(&play.steps[step]);
        match self.skills.get(&key).and_then(|g| g.needs()) {
            Some(need) => self.pools.get(&key).copied().unwrap_or(0.0) + 1e-9 < need,
            None => false,
        }
    }

    fn readiness(&self, play: &Play<'_>, step: usize) -> f64 {
        self.pools
            .get(&step_key(&play.steps[step]))
            .copied()
            .unwrap_or(0.0)
    }

    fn left_out(&mut self, step: usize) {
        *self.skipped.entry(step).or_insert(0) += 1;
    }

    fn notes(&self, play: &Play<'_>, _cycles: usize, notes: &mut Vec<String>) {
        for (&i, &skipped) in &self.skipped {
            let step = &play.steps[i];
            let need = self
                .skills
                .get(&step_key(step))
                .and_then(|g| g.needs())
                .unwrap_or(0.0);
            let tried = skipped + play.uses[i];
            // Never used: nothing builds its Glory (Zerphi's Infamy on a
            // Mana skill); else not as fast as the rotation would use it.
            let why = if play.uses[i] == 0 {
                "nothing in the rotation builds it"
            } else {
                "the rotation doesn't build it that fast"
            };
            notes.push(format!(
                "{} was left out {skipped} of {tried} times: it needs {need:.0} Glory and {why}.",
                step.skill
            ));
        }
        for (step, answer) in play.steps.iter().zip(play.numbers) {
            let g = answer.variants[0].glory.as_ref();
            if let Some(g) =
                g.filter(|g| g.required.is_some_and(|r| r > 0.0) && !g.not_modelled.is_empty())
            {
                let what = g.not_modelled.join(", ").replace('_', " ");
                notes.push(format!(
                    "{} builds its Glory from {what}, which the rotation doesn't count: it's used as if its Glory were always there.",
                    step.skill
                ));
            }
        }
    }
}
