//! The skill rotation: skills used in a set order (Shroud, an Ambushing
//! Viper Strike, Pestilent Volley, Viper's Bite...), its damage per second
//! as a whole and what each step adds.
//!
//! Path of Building (in the `pob-calc` helper, op `rotation`) works out
//! each step's skill under that step's own settings (Ambushing, the enemy
//! Poisoned) and answers with [`StepNumbers`]: the time a use takes, the
//! cooldown, one use's hit damage and the ailments one use leaves. The
//! rotation is then played out here over time, [`simulate`]: steps wait
//! for their cooldowns, ailments tick and expire, the poison limit picks
//! the strongest, Necrotic Poison has no limit, Viper's Bite turns the
//! target's poisons Necrotic and refreshes them, and the Assassin's
//! poisons are re-inflicted as Necrotic when they expire. The damage per
//! second is over whole cycles once the ailments have built up.
//!
//! Single target, as PoB's numbers are. Pure: no I/O.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::pob::{CalcBuild, SkillAt};

/// PoB's Configuration settings a step sets for its own calculation.
pub const AMBUSHING: &str = "conditionAmbushing";
pub const ENEMY_POISONED: &str = "conditionEnemyPoisoned";

/// Skills that turn the target's poisons Necrotic when they hit (their
/// gem text: "all regular Poison on the target is transformed into
/// Necrotic Poison and its duration is refreshed").
pub const TURNS_NECROTIC: &[&str] = &["Viper's Bite"];
/// Skills that put you in Stealth: the next attack after one Ambushes.
pub const STEALTH_SKILLS: &[&str] = &["Shroud"];

/// Whether the enemy counts as Poisoned for a step.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Poisoned {
    /// As the rotation has it when the step is used.
    #[default]
    Auto,
    Yes,
    No,
}

/// One step of a rotation, as the user sets it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    /// The skill, by its name in PoB's skill list.
    pub skill: String,
    /// PoB's skill part (from 1), for a skill that has parts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<u32>,
    /// Used this many times in a row.
    pub times: u32,
    /// The hit is Ambushing (used from Stealth).
    pub ambush: bool,
    pub poisoned: Poisoned,
    /// Turns the target's regular poisons Necrotic (Viper's Bite).
    pub necrotic: bool,
    /// Triggered by another skill (Virulent Burst): takes no time of its own.
    pub free: bool,
    /// Other PoB settings for this step, by PoB's name for them.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, serde_json::Value>,
}

impl Default for Step {
    fn default() -> Step {
        Step {
            skill: String::new(),
            part: None,
            times: 1,
            ambush: false,
            poisoned: Poisoned::Auto,
            necrotic: false,
            free: false,
            settings: BTreeMap::new(),
        }
    }
}

impl Step {
    /// A step for `skill`, set as the skill usually is: Viper's Bite turns
    /// poisons Necrotic; after a Stealth skill, the hit Ambushes.
    pub fn new(skill: &str, after: Option<&Step>) -> Step {
        Step {
            skill: skill.to_owned(),
            necrotic: TURNS_NECROTIC.contains(&skill),
            ambush: after.is_some_and(|s| STEALTH_SKILLS.contains(&s.skill.as_str()))
                && !STEALTH_SKILLS.contains(&skill),
            ..Step::default()
        }
    }

    /// The settings PoB works the step out under, one set per variant:
    /// with `Poisoned::Auto`, the enemy not Poisoned and then Poisoned.
    pub fn variants(&self) -> Vec<BTreeMap<String, serde_json::Value>> {
        let mut base = self.settings.clone();
        if self.ambush {
            base.insert(AMBUSHING.into(), true.into());
        }
        let with = |poisoned: bool| {
            let mut v = base.clone();
            v.insert(ENEMY_POISONED.into(), poisoned.into());
            v
        };
        match self.poisoned {
            Poisoned::Auto => vec![with(false), with(true)],
            Poisoned::Yes => vec![with(true)],
            Poisoned::No => vec![with(false)],
        }
    }

    /// The step in a line: "Viper Strike (Ambushing) x2".
    pub fn label(&self) -> String {
        let mut s = self.skill.clone();
        let mut notes = Vec::new();
        if let Some(p) = self.part {
            notes.push(format!("part {p}"));
        }
        if self.ambush {
            notes.push("Ambushing".into());
        }
        match self.poisoned {
            Poisoned::Yes => notes.push("enemy Poisoned".into()),
            Poisoned::No => notes.push("enemy not Poisoned".into()),
            Poisoned::Auto => {}
        }
        if self.necrotic {
            notes.push("turns poison Necrotic".into());
        }
        if self.free {
            notes.push("triggered".into());
        }
        if !notes.is_empty() {
            s = format!("{s} ({})", notes.join(", "));
        }
        if self.times > 1 {
            s = format!("{s} x{}", self.times);
        }
        s
    }
}

impl Step {
    /// A step from the command line: the skill's name, then `+` and
    /// any of `ambush`, `no-ambush`, `poisoned`, `not-poisoned`,
    /// `necrotic`, `no-necrotic`, `triggered`, `x<N>` (times in a row),
    /// `part<N>`. "Viper Strike+x2".
    pub fn parse(spec: &str, after: Option<&Step>) -> Result<Step, String> {
        let mut words = spec.split('+').map(str::trim);
        let skill = words.next().unwrap_or("");
        if skill.is_empty() {
            return Err(format!("{spec:?} names no skill"));
        }
        let mut step = Step::new(skill, after);
        for w in words {
            let lower = w.to_ascii_lowercase();
            match lower.as_str() {
                "ambush" | "ambushing" => step.ambush = true,
                "no-ambush" => step.ambush = false,
                "poisoned" => step.poisoned = Poisoned::Yes,
                "not-poisoned" => step.poisoned = Poisoned::No,
                "necrotic" => step.necrotic = true,
                "no-necrotic" => step.necrotic = false,
                "triggered" | "free" => step.free = true,
                _ => {
                    if let Some(n) = lower.strip_prefix('x').and_then(|n| n.parse().ok()) {
                        step.times = n;
                    } else if let Some(n) = lower.strip_prefix("part").and_then(|n| n.parse().ok())
                    {
                        step.part = Some(n);
                    } else {
                        return Err(format!(
                            "{w:?} isn't one of ambush, no-ambush, poisoned, not-poisoned, necrotic, no-necrotic, triggered, x<N>, part<N>"
                        ));
                    }
                }
            }
        }
        if step.times == 0 {
            return Err(format!("{spec:?}: x0 uses it no times"));
        }
        Ok(step)
    }
}

/// Each build's rotation, by the build file's path (kept in the cache).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub builds: BTreeMap<String, Rotation>,
}

/// A rotation: its steps, in order, repeated.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rotation {
    pub steps: Vec<Step>,
    /// While a step waits for its cooldown: the skill of the step used
    /// meanwhile (none: the last step's).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filler: Option<String>,
    /// Wait out cooldowns, using nothing meanwhile.
    pub wait: bool,
}

/// What the helper is sent for one step: where the skill is and the
/// settings of each variant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StepAsk {
    pub group: u32,
    pub active: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<u32>,
    pub variants: Vec<BTreeMap<String, serde_json::Value>>,
}

impl Rotation {
    /// The step used while another waits for its cooldown, as its own
    /// step: the named step's skill (none: the last step's), used once at
    /// a time, never Ambushing. None if told to wait.
    pub fn filler_step(&self) -> Option<Step> {
        if self.wait {
            return None;
        }
        let at = match &self.filler {
            Some(name) => self.steps.iter().position(|s| s.skill == *name),
            None => self.steps.iter().rposition(|s| !s.free),
        }?;
        Some(Step {
            times: 1,
            ambush: false,
            free: false,
            ..self.steps[at].clone()
        })
    }

    /// The steps PoB works out: the rotation's, then the filler's (its
    /// place in the list, if any).
    pub fn played(&self) -> (Vec<Step>, Option<usize>) {
        let mut steps = self.steps.clone();
        let filler = self.filler_step().map(|f| {
            steps.push(f);
            steps.len() - 1
        });
        (steps, filler)
    }

    /// The helper's request for each step, the skills found by name in
    /// the build; an error names a skill the build doesn't have.
    pub fn asks(&self, build: &CalcBuild) -> Result<Vec<StepAsk>, String> {
        self.played()
            .0
            .iter()
            .map(|step| {
                let at: SkillAt = build
                    .skill_named(&step.skill)
                    .ok_or_else(|| format!("the build has no skill {:?}", step.skill))?;
                Ok(StepAsk {
                    group: at.group,
                    active: at.active,
                    part: step.part,
                    variants: step.variants(),
                })
            })
            .collect()
    }
}

/// An ailment one use of a skill leaves, as PoB has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AilmentNumbers {
    /// `Poison`, `Bleed` or `Ignite`.
    pub kind: String,
    /// How many one use inflicts, on average (hits, chance to hit and to
    /// inflict counted).
    pub per_use: f64,
    /// Each one's damage per second.
    pub each_dps: f64,
    /// Seconds each lasts.
    pub duration: f64,
    /// How many can affect the target at once (the strongest count);
    /// none: no limit (Necrotic Poison).
    #[serde(default)]
    pub limit: Option<f64>,
    #[serde(default)]
    pub necrotic: Option<bool>,
}

/// Non-Necrotic Poison re-inflicted as Necrotic when it expires (the
/// Assassin's).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Reinflict {
    /// From 0 to 1.
    pub chance: f64,
    pub seconds: f64,
}

/// PoB's numbers for one step's skill under one variant's settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StepNumbers {
    pub name: Option<String>,
    /// Seconds one use takes (attack or cast time, before any cooldown).
    pub use_time: Option<f64>,
    pub cooldown: Option<f64>,
    /// One use's hit damage (every hit of it, chance to hit counted).
    pub hit: Option<f64>,
    pub mana_cost: Option<f64>,
    pub ailments: Vec<AilmentNumbers>,
    pub reinflict: Option<Reinflict>,
    /// "Cannot inflict non-Necrotic Poison on targets already inflicted
    /// with non-Necrotic Poison".
    pub one_regular_poison: bool,
}

/// PoB's answer for one step: its numbers for each variant asked.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StepAnswer {
    pub variants: Vec<StepNumbers>,
}

/// The helper's answer to the `rotation` op.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RotationAnswer {
    #[serde(flatten)]
    pub build: CalcBuild,
    #[serde(default)]
    pub steps: Vec<StepAnswer>,
    /// Settings a step named that this PoB doesn't have (a patch off).
    #[serde(default)]
    pub unknown_settings: Vec<String>,
    /// Every skill, with its parts if it has several.
    #[serde(default)]
    pub skill_parts: Vec<SkillParts>,
}

/// A skill of the build and its parts (Viper's Bite in a later PoB:
/// Strike, Serpent), if it has several.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkillParts {
    pub name: String,
    #[serde(default)]
    pub parts: Vec<String>,
}

/// A rotation worked out: the build's skills (for picking steps), and the
/// outcome, or why there is none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RotationWorked {
    pub build: CalcBuild,
    pub result: Option<RotationResult>,
    pub problem: Option<String>,
    /// Each step's skill used alone, by the same timeline.
    pub alone: Vec<(String, f64)>,
    pub unknown_settings: Vec<String>,
    pub skill_parts: Vec<SkillParts>,
}

impl RotationWorked {
    /// No outcome: only the build's skills, and why.
    pub fn without(build: CalcBuild, problem: Option<String>) -> RotationWorked {
        RotationWorked {
            build,
            result: None,
            problem,
            alone: Vec::new(),
            unknown_settings: Vec::new(),
            skill_parts: Vec::new(),
        }
    }

    /// PoB's answer for `rotation`'s steps ([`Rotation::asks`]), played out.
    pub fn from_answer(rotation: &Rotation, answer: RotationAnswer) -> RotationWorked {
        let (played, filler) = rotation.played();
        let mut worked = RotationWorked::without(answer.build, None);
        worked.unknown_settings = answer.unknown_settings;
        worked.skill_parts = answer.skill_parts;
        match simulate(&played, &answer.steps, rotation.steps.len(), filler) {
            Ok(r) => {
                worked.result = Some(r);
                worked.alone = alone(&played, &answer.steps);
            }
            Err(e) => worked.problem = Some(e),
        }
        worked
    }

    /// The parts of the skill `name`, if it has several.
    pub fn parts_of(&self, name: &str) -> &[String] {
        self.skill_parts
            .iter()
            .find(|s| s.name == name)
            .map(|s| s.parts.as_slice())
            .unwrap_or(&[])
    }
}

/// What one step came to over the measured cycles.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StepResult {
    pub label: String,
    /// The skill PoB worked out (its display name).
    pub name: String,
    /// Seconds per use (0 for a triggered step).
    pub use_time: f64,
    pub cooldown: Option<f64>,
    /// Hit damage per use, for the variant used most.
    pub hit: f64,
    /// Damage per second the step's hits deal, over the rotation.
    pub hit_dps: f64,
    /// Damage per second its ailments deal (re-inflicted ones counted to
    /// the step that first inflicted them).
    pub ailment_dps: f64,
    /// It was used with the enemy Poisoned (`Auto`), of its uses.
    pub poisoned_share: f64,
    /// Uses a cycle (fillers counted).
    pub uses_per_cycle: f64,
}

/// The rotation's outcome.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RotationResult {
    /// Damage per second once ailments have built up.
    pub dps: f64,
    /// Over the first cycle alone (the ramp up).
    pub first_cycle_dps: f64,
    pub cycle_seconds: f64,
    /// Seconds a cycle waits for cooldowns.
    pub waiting: f64,
    pub hit_dps: f64,
    /// By ailment: `Poison`, `Necrotic Poison`, `Bleed`, `Ignite`.
    pub ailment_dps: BTreeMap<String, f64>,
    pub steps: Vec<StepResult>,
    /// Poisons on the target at the end of a cycle: regular, Necrotic.
    pub poisons_at_end: (f64, f64),
    pub notes: Vec<String>,
}

/// An ailment on the target.
#[derive(Debug, Clone)]
struct Instance {
    kind: String,
    /// How many (averages make fractions).
    weight: f64,
    each_dps: f64,
    duration: f64,
    ends: f64,
    necrotic: bool,
    /// The step that inflicted it.
    source: usize,
    reinflict: Option<Reinflict>,
}

/// The target: its ailments, and the limit on each kind.
#[derive(Default)]
struct Target {
    on: Vec<Instance>,
    limits: BTreeMap<String, f64>,
    /// Damage dealt, by source step and by ailment name.
    by_step: Vec<f64>,
    by_kind: BTreeMap<String, f64>,
}

fn kind_name(i: &Instance) -> String {
    if i.necrotic {
        format!("Necrotic {}", i.kind)
    } else {
        i.kind.clone()
    }
}

impl Target {
    /// Each instance's share of its weight that deals damage now: all of a
    /// Necrotic one; the strongest of the rest, up to the limit.
    fn counted(&self) -> Vec<f64> {
        let mut share = vec![0.0; self.on.len()];
        let mut order: Vec<usize> = (0..self.on.len()).collect();
        order.sort_by(|&a, &b| self.on[b].each_dps.total_cmp(&self.on[a].each_dps));
        let mut used: BTreeMap<&str, f64> = BTreeMap::new();
        for i in order {
            let inst = &self.on[i];
            if inst.necrotic {
                share[i] = inst.weight;
                continue;
            }
            let limit = self
                .limits
                .get(&inst.kind)
                .copied()
                .unwrap_or(f64::INFINITY);
            let u = used.entry(inst.kind.as_str()).or_insert(0.0);
            let take = inst.weight.min((limit - *u).max(0.0));
            *u += take;
            share[i] = take;
        }
        share
    }

    fn regular_poison(&self) -> f64 {
        self.on
            .iter()
            .filter(|i| i.kind == "Poison" && !i.necrotic)
            .map(|i| i.weight)
            .sum()
    }

    fn poisoned(&mut self, now: f64) -> bool {
        self.expire(now);
        self.on
            .iter()
            .any(|i| i.kind == "Poison" && i.weight > 1e-9)
    }

    /// Ailments that have run out by `now` go, some coming back as
    /// Necrotic (from when each ran out).
    fn expire(&mut self, now: f64) {
        let mut back = Vec::new();
        self.on.retain(|i| {
            if i.ends > now + 1e-12 {
                return true;
            }
            if let (false, "Poison", Some(r)) = (i.necrotic, i.kind.as_str(), i.reinflict) {
                back.push(Instance {
                    weight: i.weight * r.chance,
                    duration: r.seconds,
                    ends: i.ends + r.seconds,
                    necrotic: true,
                    reinflict: None,
                    ..i.clone()
                });
            }
            false
        });
        let any = !back.is_empty();
        self.on.extend(back.into_iter().filter(|i| i.weight > 1e-9));
        if any {
            // One re-inflicted can itself have run out already.
            self.expire(now);
        }
    }

    /// Time passes from `now` to `until`: ailments deal damage, expire,
    /// and are re-inflicted.
    fn pass(&mut self, mut now: f64, until: f64) {
        self.expire(now);
        while now < until {
            let next = self
                .on
                .iter()
                .map(|i| i.ends)
                .filter(|&e| e > now && e < until)
                .fold(until, f64::min);
            let share = self.counted();
            let dt = next - now;
            for (inst, s) in self.on.iter().zip(share) {
                let dealt = inst.each_dps * s * dt;
                if dealt > 0.0 {
                    self.by_step[inst.source] += dealt;
                    *self.by_kind.entry(kind_name(inst)).or_insert(0.0) += dealt;
                }
            }
            now = next;
            self.expire(now);
        }
    }

    /// A use's ailments land on the target at `now`.
    fn inflict(&mut self, numbers: &StepNumbers, source: usize, now: f64) {
        self.expire(now);
        for a in &numbers.ailments {
            if a.per_use <= 0.0 || a.each_dps <= 0.0 || a.duration <= 0.0 {
                continue;
            }
            let necrotic = a.kind == "Poison" && a.necrotic == Some(true);
            let mut weight = a.per_use;
            if !necrotic {
                if let Some(limit) = a.limit {
                    self.limits.insert(a.kind.clone(), limit);
                }
                // Only while none is on the target: one use's first hit
                // lands it, the rest can't.
                if a.kind == "Poison" && numbers.one_regular_poison {
                    weight = weight.min(1.0) * (1.0 - self.regular_poison().min(1.0));
                }
            }
            if weight > 1e-9 {
                self.on.push(Instance {
                    kind: a.kind.clone(),
                    weight,
                    each_dps: a.each_dps,
                    duration: a.duration,
                    ends: now + a.duration,
                    necrotic,
                    source,
                    reinflict: numbers.reinflict,
                });
            }
        }
    }

    /// The target's regular poisons become Necrotic, refreshed.
    fn turn_necrotic(&mut self, now: f64) {
        for i in &mut self.on {
            if i.kind == "Poison" && !i.necrotic {
                i.necrotic = true;
                i.ends = now + i.duration;
            }
        }
    }
}

/// The running totals at a cycle's end.
struct Mark {
    hits: Vec<f64>,
    ailments: Vec<f64>,
    kinds: BTreeMap<String, f64>,
    uses: Vec<u32>,
    poisoned: Vec<u32>,
    waited: f64,
}

fn use_time(n: &StepNumbers, step: &Step) -> f64 {
    if step.free {
        0.0
    } else {
        n.use_time
            .filter(|t| t.is_finite() && *t > 0.0)
            .unwrap_or(0.0)
    }
}

/// The rotation being played out.
struct Play<'a> {
    steps: &'a [Step],
    numbers: &'a [StepAnswer],
    target: Target,
    hits: Vec<f64>,
    uses: Vec<u32>,
    poisoned_uses: Vec<u32>,
    /// When each skill's cooldown is up.
    ready: BTreeMap<String, f64>,
    now: f64,
    waited: f64,
}

impl Play<'_> {
    fn ready_at(&self, i: usize) -> f64 {
        self.ready
            .get(&step_key(&self.steps[i]))
            .copied()
            .unwrap_or(0.0)
    }

    fn wait_until(&mut self, at: f64) {
        if at > self.now {
            self.target.pass(self.now, at);
            self.waited += at - self.now;
            self.now = at;
        }
    }

    /// Step `i` is used now.
    fn use_step(&mut self, i: usize) {
        let (step, answer) = (&self.steps[i], &self.numbers[i]);
        let now = self.now;
        let poisoned = self.target.poisoned(now);
        let n = match (step.poisoned, answer.variants.len()) {
            (Poisoned::Auto, len) if len > 1 && poisoned => &answer.variants[1],
            _ => &answer.variants[0],
        };
        if poisoned {
            self.poisoned_uses[i] += 1;
        }
        self.uses[i] += 1;
        self.hits[i] += n.hit.unwrap_or(0.0).max(0.0);
        self.target.inflict(n, i, now);
        if step.necrotic {
            self.target.turn_necrotic(now);
        }
        if let Some(cd) = n.cooldown.filter(|c| *c > 0.0) {
            self.ready.insert(step_key(step), now + cd);
        }
        let t = use_time(n, step);
        self.target.pass(now, now + t);
        self.now += t;
    }

    /// Step `i` comes next: while its cooldown runs, the filler step is
    /// used (if it takes time and is itself ready), else the time waits.
    fn next(&mut self, i: usize, filler: Option<usize>) {
        if let Some(f) =
            filler.filter(|&f| f != i && step_key(&self.steps[f]) != step_key(&self.steps[i]))
        {
            let takes = use_time(&self.numbers[f].variants[0], &self.steps[f]) > 0.0;
            while takes && self.ready_at(i) > self.now && self.ready_at(f) <= self.now {
                self.use_step(f);
            }
        }
        let at = self.ready_at(i);
        self.wait_until(at);
        self.use_step(i);
    }

    fn mark(&self) -> Mark {
        Mark {
            hits: self.hits.clone(),
            ailments: self.target.by_step.clone(),
            kinds: self.target.by_kind.clone(),
            uses: self.uses.clone(),
            poisoned: self.poisoned_uses.clone(),
            waited: self.waited,
        }
    }
}

/// Plays the rotation out: `numbers[i]` is PoB's answer for step `i`
/// (one variant, or with `Poisoned::Auto` the enemy not Poisoned then
/// Poisoned). The cycle is the first `cycle` steps; while one waits for
/// its cooldown, step `filler` (one of the cycle, or one after it) is
/// used over and over (none: the time waits).
pub fn simulate(
    steps: &[Step],
    numbers: &[StepAnswer],
    cycle: usize,
    filler: Option<usize>,
) -> Result<RotationResult, String> {
    let cycle = cycle.min(steps.len());
    if cycle == 0 {
        return Err("the rotation has no steps".into());
    }
    if steps.len() != numbers.len() {
        return Err("Path of Building answered for other steps".into());
    }
    for (step, answer) in steps.iter().zip(numbers) {
        if answer.variants.is_empty() {
            return Err(format!(
                "Path of Building has no numbers for {}",
                step.skill
            ));
        }
    }
    let filler = filler.filter(|&f| f < steps.len());
    let cycle_busy: f64 = steps[..cycle]
        .iter()
        .zip(numbers)
        .map(|(s, a)| use_time(&a.variants[0], s) * s.times.max(1) as f64)
        .sum();
    let cooldown_max = numbers
        .iter()
        .filter_map(|a| a.variants[0].cooldown)
        .fold(0.0, f64::max);
    if cycle_busy <= 0.0 && cooldown_max <= 0.0 {
        return Err("every step is triggered: the rotation takes no time".into());
    }

    let mut play = Play {
        steps,
        numbers,
        target: Target {
            by_step: vec![0.0; steps.len()],
            ..Target::default()
        },
        hits: vec![0.0; steps.len()],
        uses: vec![0; steps.len()],
        poisoned_uses: vec![0; steps.len()],
        ready: BTreeMap::new(),
        now: 0.0,
        waited: 0.0,
    };
    // Cycles: until the ailments have long settled (a minute and a half,
    // and at least 6), measured over the second half.
    let mut cycle_starts = vec![0.0];
    let mut marks: Vec<Mark> = vec![play.mark()];
    let mut first_cycle_damage = 0.0;
    let mut end_poisons = (0.0, 0.0);
    let mut cycles = 0;
    while (cycles < 6 || play.now < 90.0) && cycles < 1000 {
        for (i, step) in steps[..cycle].iter().enumerate() {
            for _ in 0..step.times.max(1) {
                play.next(i, filler);
            }
        }
        cycles += 1;
        cycle_starts.push(play.now);
        marks.push(play.mark());
        if cycles == 1 {
            first_cycle_damage =
                play.hits.iter().sum::<f64>() + play.target.by_step.iter().sum::<f64>();
        }
        end_poisons =
            play.target
                .on
                .iter()
                .filter(|i| i.kind == "Poison")
                .fold((0.0, 0.0), |(r, n), i| {
                    if i.necrotic {
                        (r, n + i.weight)
                    } else {
                        (r + i.weight, n)
                    }
                });
    }
    let from = cycles / 2;
    let span = cycle_starts[cycles] - cycle_starts[from];
    if span <= 0.0 {
        return Err("the rotation takes no time".into());
    }
    let Mark {
        hits: h1,
        ailments: a1,
        kinds: k1,
        uses: u1,
        poisoned: p1,
        waited: w1,
    } = &marks[cycles];
    let Mark {
        hits: h0,
        ailments: a0,
        kinds: k0,
        uses: u0,
        poisoned: p0,
        waited: w0,
    } = &marks[from];
    let measured = (cycles - from) as f64;
    let mut result = RotationResult {
        cycle_seconds: span / measured,
        waiting: (w1 - w0) / measured,
        first_cycle_dps: first_cycle_damage / cycle_starts[1].max(1e-9),
        poisons_at_end: end_poisons,
        ..RotationResult::default()
    };
    for (kind, total) in k1 {
        let d = (total - k0.get(kind).copied().unwrap_or(0.0)) / span;
        if d > 1e-9 {
            result.ailment_dps.insert(kind.clone(), d);
        }
    }
    for (i, (step, answer)) in steps.iter().zip(numbers).enumerate() {
        let used = (u1[i] - u0[i]).max(1);
        let share = (p1[i] - p0[i]) as f64 / used as f64;
        let most = if step.poisoned == Poisoned::Auto && answer.variants.len() > 1 && share >= 0.5 {
            &answer.variants[1]
        } else {
            &answer.variants[0]
        };
        if i >= cycle && u1[i] == u0[i] {
            continue;
        }
        let r = StepResult {
            label: if i >= cycle {
                format!("{}, while a cooldown runs", step.label())
            } else {
                step.label()
            },
            name: most.name.clone().unwrap_or_else(|| step.skill.clone()),
            use_time: use_time(most, step),
            cooldown: most.cooldown,
            hit: most.hit.unwrap_or(0.0),
            hit_dps: (h1[i] - h0[i]) / span,
            ailment_dps: (a1[i] - a0[i]) / span,
            poisoned_share: share,
            uses_per_cycle: (u1[i] - u0[i]) as f64 / measured,
        };
        result.hit_dps += r.hit_dps;
        result.steps.push(r);
    }
    result.dps = result.hit_dps + result.ailment_dps.values().sum::<f64>();
    if result.waiting > 0.05 {
        result.notes.push(format!(
            "Each cycle waits {:.1} s for a cooldown: a step to use meanwhile would add damage.",
            result.waiting
        ));
    }
    for (step, answer) in steps.iter().zip(numbers) {
        let n = &answer.variants[0];
        if !step.free
            && n.hit.unwrap_or(0.0) <= 0.0
            && n.ailments.is_empty()
            && n.cooldown.is_none()
        {
            result.notes.push(format!(
                "Path of Building has no damage for {}: it only takes time here.",
                step.skill
            ));
        }
    }
    Ok(result)
}

/// Steps of one skill share its cooldown.
fn step_key(step: &Step) -> String {
    step.skill.clone()
}

/// Each step's skill used alone, over and over: its damage per second as
/// the same timeline has it, to set beside the rotation's.
pub fn alone(steps: &[Step], numbers: &[StepAnswer]) -> Vec<(String, f64)> {
    let mut out: Vec<(String, f64)> = Vec::new();
    for (step, answer) in steps.iter().zip(numbers) {
        if step.free || out.iter().any(|(s, _)| *s == step.skill) {
            continue;
        }
        // Not every use can Ambush: alone, it's used out of Stealth.
        if step.ambush {
            continue;
        }
        let one = Step {
            times: 1,
            ..step.clone()
        };
        if let Ok(r) = simulate(
            std::slice::from_ref(&one),
            std::slice::from_ref(answer),
            1,
            None,
        ) {
            out.push((step.skill.clone(), r.dps));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(use_time: f64, hit: f64, ailments: Vec<AilmentNumbers>) -> StepNumbers {
        StepNumbers {
            name: None,
            use_time: Some(use_time),
            cooldown: None,
            hit: Some(hit),
            mana_cost: None,
            ailments,
            reinflict: None,
            one_regular_poison: false,
        }
    }

    fn poison(per_use: f64, each_dps: f64, duration: f64, limit: Option<f64>) -> AilmentNumbers {
        AilmentNumbers {
            kind: "Poison".into(),
            per_use,
            each_dps,
            duration,
            limit,
            necrotic: None,
        }
    }

    fn sim(
        steps: &[Step],
        numbers: &[StepAnswer],
        filler: Option<usize>,
    ) -> Result<RotationResult, String> {
        simulate(steps, numbers, steps.len(), filler)
    }

    fn one(n: StepNumbers) -> StepAnswer {
        StepAnswer { variants: vec![n] }
    }

    fn step(skill: &str) -> Step {
        Step {
            skill: skill.into(),
            poisoned: Poisoned::No,
            ..Step::default()
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-6 * b.abs().max(1.0)
    }

    #[test]
    fn one_hit_skill_alone_is_hit_over_time() {
        let r = sim(&[step("A")], &[one(numbers(0.5, 100.0, vec![]))], None).unwrap();
        assert!(close(r.dps, 200.0), "{}", r.dps);
        assert!(close(r.cycle_seconds, 0.5));
        assert!(close(r.first_cycle_dps, 200.0));
    }

    #[test]
    fn cooldown_makes_the_cycle_wait() {
        let mut a = numbers(0.5, 100.0, vec![]);
        a.cooldown = Some(2.0);
        let r = sim(
            &[step("A"), step("B")],
            &[one(a.clone()), one(numbers(0.5, 10.0, vec![]))],
            None,
        )
        .unwrap();
        assert!(close(r.cycle_seconds, 2.0), "{}", r.cycle_seconds);
        assert!(close(r.waiting, 1.0), "{}", r.waiting);
        assert!(close(r.dps, 55.0), "{}", r.dps);
        assert!(r.notes.iter().any(|n| n.contains("waits")));
    }

    #[test]
    fn a_filler_fills_the_cooldown() {
        // A (2 s cooldown) then B; B is used again while A cools down.
        let mut a = numbers(0.5, 100.0, vec![]);
        a.cooldown = Some(2.0);
        let b = numbers(0.5, 10.0, vec![]);
        let r = sim(&[step("A"), step("B")], &[one(a), one(b)], Some(1)).unwrap();
        assert!(close(r.cycle_seconds, 2.0), "{}", r.cycle_seconds);
        assert!(close(r.waiting, 0.0), "{}", r.waiting);
        assert!(
            close(r.steps[1].uses_per_cycle, 3.0),
            "{}",
            r.steps[1].uses_per_cycle
        );
        assert!(close(r.dps, (100.0 + 30.0) / 2.0), "{}", r.dps);
        // The rotation's own filler: the last step, unless told to wait.
        let mut rot = Rotation {
            steps: vec![step("A"), step("B")],
            ..Rotation::default()
        };
        assert_eq!(rot.filler_step().unwrap().skill, "B");
        rot.steps[0].ambush = true;
        rot.filler = Some("A".into());
        let f = rot.filler_step().unwrap();
        assert!(f.skill == "A" && !f.ambush);
        let (played, at) = rot.played();
        assert_eq!((played.len(), at), (3, Some(2)));
        rot.wait = true;
        assert_eq!(rot.filler_step(), None);
        assert_eq!(rot.played().1, None);
    }

    #[test]
    fn a_filler_after_the_cycle_has_its_own_row() {
        let mut a = numbers(0.5, 100.0, vec![]);
        a.cooldown = Some(2.0);
        let steps = [step("A"), step("B"), step("B")];
        let answers = [
            one(a),
            one(numbers(0.5, 10.0, vec![])),
            one(numbers(0.5, 4.0, vec![])),
        ];
        let r = simulate(&steps, &answers, 2, Some(2)).unwrap();
        assert_eq!(r.steps.len(), 3);
        assert!(r.steps[2].label.ends_with("while a cooldown runs"));
        assert!(
            close(r.steps[2].uses_per_cycle, 2.0),
            "{}",
            r.steps[2].uses_per_cycle
        );
        assert!(close(r.dps, (100.0 + 10.0 + 8.0) / 2.0), "{}", r.dps);
    }

    #[test]
    fn poison_limit_keeps_the_strongest() {
        // A strong poison (100/s, 4 s), then a weak one (10/s) used for
        // the rest of the 4 s cycle: with a limit of 1 only the strong one
        // counts while it lasts.
        let strong = numbers(1.0, 0.0, vec![poison(1.0, 100.0, 4.0, Some(1.0))]);
        let weak = numbers(1.0, 0.0, vec![poison(1.0, 10.0, 4.0, Some(1.0))]);
        let mut w = step("W");
        w.times = 3;
        let r = sim(&[step("S"), w], &[one(strong), one(weak)], None).unwrap();
        assert!(close(r.cycle_seconds, 4.0));
        // The strong poison covers the whole cycle.
        assert!(close(r.dps, 100.0), "{}", r.dps);
        assert!(close(r.steps[0].ailment_dps, 100.0));
        assert!(
            close(r.steps[1].ailment_dps, 0.0),
            "{}",
            r.steps[1].ailment_dps
        );
    }

    #[test]
    fn necrotic_poisons_have_no_limit() {
        let mut p = poison(1.0, 10.0, 4.0, None);
        p.necrotic = Some(true);
        let r = sim(&[step("A")], &[one(numbers(1.0, 0.0, vec![p]))], None).unwrap();
        // 4 stacks of 10/s once built up.
        assert!(close(r.dps, 40.0), "{}", r.dps);
        assert!(close(r.ailment_dps["Necrotic Poison"], 40.0));
        assert!(r.first_cycle_dps < r.dps);
    }

    #[test]
    fn turning_necrotic_lifts_the_limit_and_refreshes() {
        // A poisons (limit 1, 2 s); B, 1 s later, turns it Necrotic and
        // refreshes it: each cycle of 2 s adds a poison that lasts 1 + 2 s.
        let a = numbers(1.0, 0.0, vec![poison(1.0, 10.0, 2.0, Some(1.0))]);
        let b = numbers(1.0, 0.0, vec![]);
        let mut bite = step("Viper's Bite");
        bite.necrotic = true;
        let r = sim(&[step("A"), bite], &[one(a.clone()), one(b.clone())], None).unwrap();
        // 3 s of 10/s per 2 s cycle.
        assert!(close(r.dps, 15.0), "{}", r.dps);
        assert!(r.ailment_dps.contains_key("Necrotic Poison"));
        // Without the turn: 2 s of 10/s per 2 s.
        let r = sim(&[step("A"), step("B")], &[one(a), one(b)], None).unwrap();
        assert!(close(r.dps, 10.0), "{}", r.dps);
    }

    #[test]
    fn expired_poison_comes_back_as_necrotic() {
        let mut a = numbers(10.0, 0.0, vec![poison(1.0, 10.0, 2.0, Some(1.0))]);
        a.reinflict = Some(Reinflict {
            chance: 0.5,
            seconds: 4.0,
        });
        let r = sim(&[step("A")], &[one(a)], None).unwrap();
        // Per 10 s: 2 s at 10/s, then half a poison for 4 s at 10/s.
        assert!(close(r.dps, (20.0 + 20.0) / 10.0), "{}", r.dps);
    }

    #[test]
    fn one_regular_poison_blocks_a_second() {
        let mut a = numbers(1.0, 0.0, vec![poison(1.0, 10.0, 3.0, Some(1.0))]);
        a.one_regular_poison = true;
        // Used every second, but a new poison lands only once the last is
        // gone: still 10/s, and the uses that land are every third.
        let r = sim(&[step("A")], &[one(a)], None).unwrap();
        assert!(close(r.dps, 10.0), "{}", r.dps);
    }

    #[test]
    fn auto_poisoned_picks_the_poisoned_numbers() {
        let a = numbers(1.0, 0.0, vec![poison(1.0, 10.0, 5.0, Some(1.0))]);
        let b = StepAnswer {
            variants: vec![numbers(1.0, 10.0, vec![]), numbers(1.0, 50.0, vec![])],
        };
        let mut s = step("B");
        s.poisoned = Poisoned::Auto;
        let r = sim(&[step("A"), s], &[one(a), b], None).unwrap();
        assert!(close(r.steps[1].hit, 50.0));
        assert!(close(r.steps[1].poisoned_share, 1.0));
        assert!(close(r.hit_dps, 25.0), "{}", r.hit_dps);
    }

    #[test]
    fn triggered_steps_take_no_time() {
        let mut t = step("T");
        t.free = true;
        let r = sim(
            &[step("A"), t],
            &[
                one(numbers(1.0, 10.0, vec![])),
                one(numbers(1.0, 5.0, vec![])),
            ],
            None,
        )
        .unwrap();
        assert!(close(r.cycle_seconds, 1.0));
        assert!(close(r.dps, 15.0));
    }

    #[test]
    fn new_steps_follow_the_skill() {
        let shroud = Step::new("Shroud", None);
        assert!(!shroud.ambush);
        let strike = Step::new("Viper Strike", Some(&shroud));
        assert!(strike.ambush);
        let bite = Step::new("Viper's Bite", Some(&strike));
        assert!(bite.necrotic && !bite.ambush);
        assert_eq!(strike.label(), "Viper Strike (Ambushing)");
        let v = strike.variants();
        assert_eq!(v.len(), 2);
        assert_eq!(v[1][ENEMY_POISONED], serde_json::Value::Bool(true));
        assert_eq!(v[0][AMBUSHING], serde_json::Value::Bool(true));
    }

    #[test]
    fn steps_read_from_the_command_line() {
        let shroud = Step::parse("Shroud", None).unwrap();
        let strike = Step::parse("Viper Strike + x2 + not-poisoned", Some(&shroud)).unwrap();
        assert!(strike.ambush);
        assert_eq!(strike.times, 2);
        assert_eq!(strike.poisoned, Poisoned::No);
        let bite = Step::parse("Viper's Bite+no-necrotic+part2+triggered", None).unwrap();
        assert!(!bite.necrotic && bite.free);
        assert_eq!(bite.part, Some(2));
        assert!(Step::parse("Viper Strike+fast", None).is_err());
        assert!(Step::parse("+x2", None).is_err());
        assert!(Step::parse("A+x0", None).is_err());
    }

    #[test]
    fn alone_sets_each_skill_beside() {
        let steps = [step("A"), step("B")];
        let answers = [
            one(numbers(0.5, 10.0, vec![])),
            one(numbers(1.0, 30.0, vec![])),
        ];
        let a = alone(&steps, &answers);
        assert_eq!(a.len(), 2);
        assert!(close(a[0].1, 20.0) && close(a[1].1, 30.0));
    }
}
