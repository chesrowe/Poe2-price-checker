//! The rotation played out over time.

use std::collections::BTreeMap;

use super::*;

/// The running totals at a cycle's end.
pub(super) struct Mark {
    pub(super) hits: Vec<f64>,
    pub(super) pack_hits: Vec<f64>,
    pub(super) pack_ailments: Vec<f64>,
    pub(super) ailments: Vec<f64>,
    pub(super) kinds: BTreeMap<String, f64>,
    pub(super) uses: Vec<u32>,
    pub(super) poisoned: Vec<u32>,
    pub(super) waited: f64,
    /// Enemies killed so far, with the share of its life each one still
    /// standing has lost (so a window's count isn't off by the enemy
    /// half dead at either end), and Plague Bursts gone off.
    pub(super) killed: f64,
    pub(super) bursts: u64,
}

pub(super) fn use_time(n: &StepNumbers, step: &Step) -> f64 {
    if step.free {
        0.0
    } else {
        n.use_time
            .filter(|t| t.is_finite() && *t > 0.0)
            .unwrap_or(0.0)
    }
}

/// A condition a step left, while it lasts.
#[derive(Debug, Clone)]
pub(super) struct Left {
    pub(super) setting: String,
    /// Until this time (infinite: until the next attack).
    pub(super) ends: f64,
    /// Not yet on: this long from the next attack.
    pub(super) after_attack: Option<f64>,
    /// The use that left it (it doesn't count as its own next attack).
    pub(super) by_use: u64,
}

/// The rotation being played out.
pub(super) struct Play<'a> {
    pub(super) steps: &'a [Step],
    pub(super) numbers: &'a [StepAnswer],
    /// The pack: the main target first.
    pub(super) enemies: Vec<Target>,
    /// Hit damage on the main target, and on the whole pack.
    pub(super) hits: Vec<f64>,
    pub(super) pack_hits: Vec<f64>,
    pub(super) uses: Vec<u32>,
    pub(super) poisoned_uses: Vec<u32>,
    /// When each of a skill's stored uses is up (one for most skills):
    /// the skill is ready when the soonest is.
    pub(super) ready: BTreeMap<String, Vec<f64>>,
    /// The weapon set in hand (None until the first step that says).
    pub(super) weapon_set: Option<u32>,
    /// Seconds spent swapping weapons, and the swap time seen.
    pub(super) swapping: f64,
    pub(super) swap_time: Option<f64>,
    /// Traps thrown in Stealth, waiting for it to end to go off (step).
    pub(super) set_traps: Vec<usize>,
    pub(super) now: f64,
    pub(super) waited: f64,
    /// Conditions earlier steps left.
    pub(super) left: Vec<Left>,
    pub(super) uses_made: u64,
    /// Settings asked for that PoB hasn't worked out.
    pub(super) missing: Vec<(usize, Settings)>,
    /// Each step's uses by their settings.
    pub(super) used_under: Vec<BTreeMap<String, (u32, Settings)>>,
    /// The steps used by themselves, and for each, the Empowered attacks
    /// left ([`TriggerKind::AfterAmbush`]).
    pub(super) triggered: &'a [Triggered],
    pub(super) empowered: Vec<u32>,
    /// Each use that may have landed an ailment on the main target: when,
    /// and the chance it did. Kept as chances, not "landed or not", because
    /// a 40% poison chance used twice a second surely lands one every few
    /// seconds though no single use does (the build-math audit: such a skill never
    /// counted as having inflicted an ailment lately, so PoB never worked
    /// it out under the Shadow's Weak Points).
    pub(super) ailments_landed: Vec<(f64, f64)>,
    /// When a projectile attack last hit.
    pub(super) last_projectile_hit: f64,
    /// The main target's hits of the last 4 seconds that could crit: when,
    /// and each one's chance to have crit ([`Play::crit_lately`]).
    pub(super) crits_landed: Vec<(f64, f64)>,
    /// Each Glory skill (by its step key) the rotation plays out: what it
    /// needs and builds, and the Glory it has now.
    pub(super) glory_skills: BTreeMap<String, GloryFacts>,
    pub(super) glory: BTreeMap<String, f64>,
    /// When each Glory skill last gained Glory from each enemy (the half
    /// second rule).
    pub(super) glory_from_enemy: BTreeMap<(String, usize), f64>,
    /// Each step's uses left out for want of Glory.
    pub(super) skipped: Vec<u32>,
    /// Triggered uses to come, at their time (step, when): a gas cloud's
    /// vipers bite over the cloud's whole duration ([`Play::pass`]).
    pub(super) later: Vec<(f64, usize)>,
    /// The filler used instead while the main target isn't Poisoned.
    pub(super) filler_unpoisoned: Option<usize>,
    /// The build's Darkness (any step's facts: the pool and its
    /// regeneration are the build's, the same on every step), none with
    /// the darkness patch off; the Darkness you have now, and when it was
    /// last brought up to date by its regeneration.
    pub(super) darkness_build: Option<DarknessFacts>,
    pub(super) darkness: f64,
    pub(super) darkness_at: f64,
    /// The enemies' life when they die ([`Rotation::kills`]); none: they
    /// never do.
    pub(super) life: Option<f64>,
    /// Enemies in a fresh pack.
    pub(super) pack_size: usize,
    /// Each step's share of its poisons' damage that builds Plague, and
    /// the cap on Plague as a share of life ([`PlagueFacts`]).
    pub(super) plague_share: Vec<f64>,
    pub(super) plague_cap: f64,
    /// Plague Burst's step, if the build has Bursting Plague on a step's
    /// skill ([`TriggerKind::OnDeath`]).
    pub(super) burst: Option<usize>,
    /// What the enemies that died had taken from their ailments (by step;
    /// the main targets' by step and by ailment), kept for the totals
    /// once they're off the pack.
    pub(super) dead_by_step: Vec<f64>,
    pub(super) dead_main_by_step: Vec<f64>,
    pub(super) dead_main_kinds: BTreeMap<String, f64>,
    pub(super) killed: u64,
    pub(super) bursts: u64,
}

impl Play<'_> {
    /// Whether an ailment was inflicted on the main target in the past
    /// 8 seconds: more likely than not, over every use in that time. The
    /// condition is on or off for a use (PoB is asked for one or the
    /// other), so "more likely than not" is where it flips, as it was when
    /// one use had to land half an ailment on average.
    pub(super) fn ailment_lately(&self, now: f64) -> bool {
        let missed: f64 = self
            .ailments_landed
            .iter()
            .filter(|(at, _)| now - at <= AILMENT_RECENTLY_SECONDS)
            .map(|(_, chance)| 1.0 - chance)
            .product();
        1.0 - missed >= 0.5
    }

    /// Whether you've dealt a Critical Hit in the last 4 seconds ([`CRIT_RECENTLY`]):
    /// more likely than not, over every use that hit the main target in
    /// that time, as [`Play::ailment_lately`]. A blend of the two answers
    /// by the chance would be closer for a build near the middle, but PoB
    /// is asked for the condition on or off, and every other condition the
    /// rotation plays out flips the same way; what matters most is that a
    /// build that crits often isn't credited "haven't crit recently" all
    /// the time, nor one that never crits "have".
    pub(super) fn crit_lately(&self, now: f64) -> bool {
        let missed: f64 = self
            .crits_landed
            .iter()
            .filter(|(at, _)| now - at <= RECENTLY)
            .map(|(_, chance)| 1.0 - chance)
            .product();
        1.0 - missed >= 0.5
    }

    /// The conditions on now.
    pub(super) fn active(&self) -> Vec<&str> {
        self.left
            .iter()
            .filter(|l| l.after_attack.is_none() && l.ends > self.now + 1e-12)
            .map(|l| l.setting.as_str())
            .collect()
    }

    /// After a use of `step`: an attack ends what lasts until it and
    /// starts what lasts from it (unless it keeps Stealth: `keeps`); then
    /// the step's own conditions.
    pub(super) fn after_use(&mut self, step: &Step, at: f64, keeps: bool) {
        let this = self.uses_made;
        if !step.free && !keeps {
            self.left.retain_mut(|l| {
                if l.by_use == this {
                    return true;
                }
                if let Some(d) = l.after_attack.take() {
                    l.ends = at + d;
                    return true;
                }
                l.ends.is_finite()
            });
        }
        self.left
            .retain(|l| l.after_attack.is_some() || l.ends > at + 1e-12);
        for e in &step.effects {
            self.left.retain(|l| l.setting != e.setting);
            let (ends, after_attack) = match e.lasts {
                Lasts::NextAttack => (f64::INFINITY, None),
                Lasts::Seconds(d) => (at + d, None),
                Lasts::AfterNextAttack(d) => (f64::INFINITY, Some(d)),
            };
            self.left.push(Left {
                setting: e.setting.clone(),
                ends,
                after_attack,
                by_use: this,
            });
        }
    }

    /// Darkness regenerates up to `now` (Dark Fortune's always; Grim
    /// Bargain's while you've crit recently, taken as it is at `now` for
    /// the whole time since the last use: uses are a second or less apart).
    pub(super) fn regen_darkness(&mut self, now: f64) {
        let Some(b) = &self.darkness_build else {
            return;
        };
        let dt = (now - self.darkness_at).max(0.0);
        self.darkness_at = now;
        let mut rate = b.regen.max(0.0);
        if b.regen_crit > 0.0 && self.crit_lately(now) {
            rate += b.regen_crit;
        }
        self.darkness = (self.darkness + rate * dt).min(b.max.max(0.0));
    }

    /// A use of step `i` under `settings` and the Darkness: a Dark Torture
    /// attack not already Ambushing spends its cost, when you have it, to
    /// count as Attacking from Stealth (Ambushing); an Ambushing use
    /// expends all the Darkness you have, which PoB is told
    /// ([`DARKNESS_EXPENDED`]). Nothing with the darkness patch off.
    ///
    /// Taken as the game's text reads, not yet checked in the game
    /// (2026-12-20): Dark Torture's 30 are part of the Darkness the ambush
    /// expends (its "30% less effect of Darkness" would mean nothing at the
    /// default 30 maximum otherwise), and its Ambush counts as any other
    /// (Viper Strike's Empowered attacks too). A triggered use (Virulent
    /// Burst) spends nothing: it is told what is there.
    pub(super) fn spend_darkness(&mut self, i: usize, settings: &mut Settings) {
        let Some(b) = &self.darkness_build else {
            return;
        };
        let max = b.max.max(0.0);
        let step = &self.steps[i];
        let ambushing = |s: &Settings| s.get(AMBUSHING) == Some(&serde_json::Value::Bool(true));
        // The step's own facts: Dark Torture is a support on its skill, the
        // same whatever the settings, so the first variant says.
        let cost = self.numbers[i]
            .variants
            .first()
            .and_then(|v| v.darkness.as_ref())
            .and_then(|d| d.cost)
            .filter(|c| *c > 0.0);
        if !ambushing(settings)
            && !step.free
            && let Some(c) = cost
            && self.darkness + 1e-9 >= c
        {
            settings.insert(AMBUSHING.into(), true.into());
        }
        if !ambushing(settings) {
            return;
        }
        let expended = self.darkness.clamp(0.0, max);
        if !step.free {
            self.darkness = 0.0;
        }
        settings.insert(
            DARKNESS_EXPENDED.into(),
            darkness_setting(expended, max).into(),
        );
    }

    /// Whether step `i`'s skill lacks the Glory to be used now.
    pub(super) fn glory_short(&self, i: usize) -> bool {
        let key = step_key(&self.steps[i]);
        match self.glory_skills.get(&key).and_then(|g| g.needs()) {
            Some(need) => self.glory.get(&key).copied().unwrap_or(0.0) + 1e-9 < need,
            None => false,
        }
    }

    /// A use of step `i` (numbers `n`, reaching `reach` enemies, now): its
    /// own skill spends its Glory, then what the use does feeds every
    /// Glory skill (its own too: Meginord's Pride builds from the
    /// supported skill's own hits). A pool never goes past what its skill
    /// needs (the game's maximum Glory; "maximum Glory is double" lines
    /// aren't counted).
    pub(super) fn spend_and_build_glory(
        &mut self,
        i: usize,
        n: &StepNumbers,
        reach: usize,
        now: f64,
    ) {
        if self.glory_skills.is_empty() {
            return;
        }
        let own = step_key(&self.steps[i]);
        if let Some(g) = self.glory_skills.get(&own) {
            let spent = g.spent.or(g.required).unwrap_or(0.0);
            let pool = self.glory.entry(own).or_insert(0.0);
            *pool = (*pool - spent).max(0.0);
        }
        let Some(by) = n.glory.as_ref() else { return };
        let keys: Vec<String> = self.glory_skills.keys().cloned().collect();
        for key in keys {
            let g = &self.glory_skills[&key];
            let need = g.needs().unwrap_or(0.0);
            let mut gain = g.gain_from_life(by);
            for k in 0..reach {
                let power = if k == 0 {
                    by.enemy_power.max(0.0)
                } else {
                    PACK_ENEMY_POWER
                };
                let from = g.gain_from_enemy(by, power);
                if from <= 0.0 {
                    continue;
                }
                let last = self.glory_from_enemy.get(&(key.clone(), k)).copied();
                if last.is_none_or(|at| now - at >= GLORY_PER_ENEMY_SECONDS - 1e-9) {
                    gain += from;
                    self.glory_from_enemy.insert((key.clone(), k), now);
                }
            }
            let pool = self.glory.entry(key).or_insert(0.0);
            *pool = (*pool + gain).min(need);
        }
    }

    /// A use of step `i` (numbers `n`) on the first `reach` enemies: it
    /// leaves its Impales on each, or, an attack hit that can't Impale,
    /// Extracts one from each (or [`StepNumbers::extracts`], when lines
    /// add more: "Hits that can inflict Impale cannot Extract it"). One hit a use: a dual wielding strike's second hand
    /// isn't counted. An Extracted Impale's stored damage is dealt to its
    /// enemy, and is counted to the step that Impaled (what the Impale is
    /// worth is that skill's), as hit damage: it is added to the
    /// Extracting hit. A Spectral one explodes for 60% of it on that enemy
    /// and every other one in reach of 1.5 m; on a Poisoned enemy every
    /// Extraction erupts for 20% the same way. The pack is taken as
    /// standing within those 1.5 m, as for the serpent. The stored damage
    /// is "unscalable" and counted as it is: the enemy's armour and
    /// resistances aren't taken off.
    pub(super) fn impale_or_extract(&mut self, i: usize, n: &StepNumbers, reach: usize, now: f64) {
        if let Some(imp) = &n.impales {
            for e in &mut self.enemies[..reach] {
                e.impale(imp, i);
            }
            return;
        }
        if !n.attack_hit {
            return;
        }
        let pack = self.enemies.len();
        for k in 0..reach {
            let poisoned = self.enemies[k].poisoned(now);
            for got in self.enemies[k].extract(n.extracts.unwrap_or(1.0)) {
                let own = got.magnitude * got.weight;
                let mut splash = 0.0;
                if got.spectral {
                    splash += SPECTRAL_EXPLOSION * own;
                }
                if poisoned {
                    splash += POISON_ERUPTION * own;
                }
                // The main target takes its own Impale's damage when it is
                // the one Extracted from, and every splash.
                let main = if k == 0 { own } else { 0.0 } + splash;
                self.hits[got.source] += main;
                self.pack_hits[got.source] += own + splash * pack as f64;
                // When the enemies die: the one Extracted from takes its
                // own, every one the splash.
                self.enemies[k].take_hit(own, now);
                if splash > 0.0 {
                    for e in &mut self.enemies {
                        e.take_hit(splash, now);
                    }
                }
            }
        }
    }

    pub(super) fn ready_at(&self, i: usize) -> f64 {
        self.ready
            .get(&step_key(&self.steps[i]))
            .and_then(|uses| uses.iter().copied().reduce(f64::min))
            .unwrap_or(0.0)
    }

    /// Time passes from `from` to `until`: the enemies' ailments tick,
    /// and the uses scheduled meanwhile ([`Play::later`]: a gas cloud's
    /// vipers) happen in turn, each at its own time. `self.now` is the
    /// same after as before: the callers move it on.
    pub(super) fn pass(&mut self, from: f64, until: f64) {
        let mut at = from;
        // The earliest use due before `until` (one due exactly then
        // happens in the pass after, from `until` on).
        while let Some(k) = (0..self.later.len())
            .filter(|&k| self.later[k].0 < until)
            .min_by(|&a, &b| self.later[a].0.total_cmp(&self.later[b].0))
        {
            let (when, step) = self.later.remove(k);
            let when = when.max(at);
            for e in &mut self.enemies {
                e.pass(at, when);
            }
            at = when;
            let was = self.now;
            self.now = when;
            // A triggered step: it takes no time.
            self.resolve_deaths(when);
            self.use_step(step);
            self.now = was;
        }
        for e in &mut self.enemies {
            e.pass(at, until);
        }
        self.resolve_deaths(until);
    }

    /// A fresh enemy, at full life with nothing on it.
    pub(super) fn new_target(&self) -> Target {
        Target {
            by_step: vec![0.0; self.steps.len()],
            main_base: vec![0.0; self.steps.len()],
            life: self.life,
            plague_share: self.plague_share.clone(),
            plague_cap: self.plague_cap,
            ..Target::default()
        }
    }

    /// The enemies that have died go off the pack, each bursting with its
    /// Plague (Plague Burst, when its cooldown is up), which can kill
    /// more; the next enemy becomes the main target; a pack all dead is
    /// followed by a fresh one. Deaths are looked for after each use lands
    /// and at the end of each stretch of time ([`Play::pass`]): an enemy
    /// its ailments kill part way through a use bursts at the end of that
    /// use (a fraction of a second late, the same for every rotation).
    pub(super) fn resolve_deaths(&mut self, now: f64) {
        if self.life.is_none() {
            return;
        }
        while let Some(k) = self.enemies.iter().position(|e| e.died.is_some()) {
            let dead = self.enemies.remove(k);
            self.killed += 1;
            for (t, d) in self.dead_by_step.iter_mut().zip(&dead.by_step) {
                *t += d;
            }
            if k == 0 {
                for (j, (t, d)) in self
                    .dead_main_by_step
                    .iter_mut()
                    .zip(&dead.by_step)
                    .enumerate()
                {
                    *t += d - dead.main_base.get(j).copied().unwrap_or(0.0);
                }
                for (kind, d) in &dead.by_kind {
                    let b = dead.main_kinds_base.get(kind).copied().unwrap_or(0.0);
                    *self.dead_main_kinds.entry(kind.clone()).or_insert(0.0) += d - b;
                }
                // The next enemy is the main target from now: what it
                // took before counts only for the pack.
                if let Some(next) = self.enemies.first_mut() {
                    next.main_base = next.by_step.clone();
                    next.main_kinds_base = next.by_kind.clone();
                }
            }
            self.burst_from(&dead, now);
        }
        if self.enemies.is_empty() {
            self.enemies = (0..self.pack_size).map(|_| self.new_target()).collect();
        }
    }

    /// Plague Burst from an enemy that died with Plague: physical damage
    /// equal to its Plague (PoB's hit for one Plague, times it) on every
    /// enemy around it, the rest of the pack. It has a 0.1 s cooldown and
    /// one stored use (PoB's numbers for it), so enemies that die at the
    /// same moment don't all burst.
    pub(super) fn burst_from(&mut self, dead: &Target, now: f64) {
        let Some(b) = self.burst else {
            return;
        };
        if dead.plague <= 0.0 || self.ready_at(b) > now + 1e-9 {
            return;
        }
        let n = &self.numbers[b].variants[0];
        let per = n.plague_burst.unwrap_or(0.0).max(0.0);
        let damage = dead.plague * per;
        self.uses[b] += 1;
        self.bursts += 1;
        if let Some(cd) = n.cooldown.filter(|c| *c > 0.0) {
            self.spend_use(&self.steps[b], n, cd, now);
        }
        if damage <= 0.0 {
            return;
        }
        let reach = self.reach(self.steps[b].targets);
        let mut hit = 0;
        for e in self.enemies[..reach].iter_mut() {
            if e.died.is_none() {
                e.take_hit(damage, now);
                hit += 1;
            }
        }
        if hit > 0 {
            // The main target is the first of the rest: the dead one is
            // off the pack already.
            self.hits[b] += damage;
            self.pack_hits[b] += damage * hit as f64;
        }
    }

    /// How many enemies `n` (0: the whole pack) comes to.
    pub(super) fn reach(&self, n: u32) -> usize {
        match n as usize {
            0 => self.enemies.len(),
            n => n.min(self.enemies.len()),
        }
    }

    pub(super) fn wait_until(&mut self, at: f64) {
        if at > self.now {
            self.pass(self.now, at);
            self.waited += at - self.now;
            self.now = at;
        }
    }

    /// Step `i` is used now.
    pub(super) fn use_step(&mut self, i: usize) {
        let step = &self.steps[i];
        // A step in the other weapon set: the weapons are swapped first
        // (a triggered step is used with whatever is in hand). The swap's
        // time passes like a use's, the enemies' ailments ticking on.
        if !step.free {
            self.swap_for(i);
        }
        let answer = &self.numbers[i];
        let now = self.now;
        self.uses_made += 1;
        self.regen_darkness(now);
        let (settings, poisoned) = self.settings_for(i, now);
        let ambushing = settings.get(AMBUSHING) == Some(&serde_json::Value::Bool(true));
        let n = answer.closest(&settings);
        let key = serde_json::to_string(&settings).unwrap_or_default();
        self.used_under[i].entry(key).or_insert((0, settings)).0 += 1;
        if poisoned {
            self.poisoned_uses[i] += 1;
        }
        self.uses[i] += 1;
        // A trap thrown in Stealth waits: "Traps cannot be triggered
        // while you are in Stealth". It goes off when Stealth ends (see
        // after_use), under the settings then (no longer Ambushing).
        let in_stealth = self.active().contains(&IN_STEALTH);
        let held = n.trap && !step.free && in_stealth;
        let mut turned = 0.0;
        let mut early = false;
        if held {
            self.set_traps.push(i);
        } else {
            (turned, early) = self.land(i, n, now);
            self.resolve_deaths(now);
        }
        if let Some(cd) = n.cooldown.filter(|c| *c > 0.0) {
            self.spend_use(step, n, cd, now);
        }
        // A skill that puts you in Stealth (it leaves "in Stealth" for the
        // next attack: Shroud, Bloodstalker) gains its Darkness as it does
        // (Conceal), for the ambush after it to expend.
        if step.effects.iter().any(|e| e.setting == IN_STEALTH)
            && let (Some(b), Some(d)) = (&self.darkness_build, &n.darkness)
        {
            self.darkness = (self.darkness + d.on_stealth.max(0.0)).min(b.max.max(0.0));
        }
        let t = use_time(n, step);
        self.after_use(step, now, n.keeps_stealth);
        if !held {
            self.trigger(i, n, ambushing, poisoned, turned, early);
            self.resolve_deaths(now);
        }
        // This use ended Stealth: the traps thrown in it go off, after
        // its own hit (an ambushing Viper Strike lands first).
        if !self.set_traps.is_empty() && !self.active().contains(&IN_STEALTH) {
            self.set_off_traps();
        }
        self.pass(now, now + t);
        self.now += t;
    }

    /// The settings step `i` is used under now (what earlier steps left,
    /// an ailment lately, a projectile hit lately, the main target
    /// Poisoned), noted as missing if PoB hasn't worked them out; and
    /// whether the main target is Poisoned.
    pub(super) fn settings_for(&mut self, i: usize, now: f64) -> (Settings, bool) {
        let step = &self.steps[i];
        let poisoned = self.enemies[0].poisoned(now);
        let mut active = self.active();
        if self.ailment_lately(now) {
            active.push(AILMENT_RECENTLY);
        }
        if now - self.last_projectile_hit <= HIT_PROJECTILE_SECONDS {
            active.push(HIT_PROJECTILE_RECENTLY);
        }
        if self.crit_lately(now) {
            active.push(CRIT_RECENTLY);
        }
        let mut settings = step.settings_with(&active, poisoned);
        self.spend_darkness(i, &mut settings);
        if self.numbers[i].under(&settings).is_none()
            && !self
                .missing
                .iter()
                .any(|(at, s)| *at == i && *s == settings)
        {
            self.missing.push((i, settings.clone()));
        }
        (settings, poisoned)
    }

    /// What a use of step `i` does to the enemies at `now`: its hit, the
    /// poison spread, its ailments, poison turned Necrotic, Impales, Glory.
    /// Returns the Necrotic Poison damage turned on the main target and
    /// whether its Empowered burst was already used ([`Play::trigger`]).
    pub(super) fn land(&mut self, i: usize, n: &StepNumbers, now: f64) -> (f64, bool) {
        let step = &self.steps[i];
        // A trap goes off in an area (Shrapnel Trap's shards 1.8 m, Poison
        // Trap's cloud 1.6 m and growing): the whole pack, unless the step
        // says how many it reaches (targets=N above one).
        let reach = if n.trap && step.targets == 1 {
            self.enemies.len()
        } else {
            self.reach(step.targets)
        };
        let hit = n.hit.unwrap_or(0.0).max(0.0);
        if n.projectile && hit > 0.0 {
            self.last_projectile_hit = now;
        }
        // A use that hits can crit: its chance counts for "crit recently"
        // on the uses after it (triggered ones too: a Virulent Burst or a
        // serpent's crit is yours as much as the attack's). Only the last
        // 4 seconds' are kept.
        if let Some(c) = n.crit_chance.filter(|c| hit > 0.0 && *c > 0.0) {
            self.crits_landed.push((now, c.min(1.0)));
        }
        self.crits_landed.retain(|(at, _)| now - at <= RECENTLY);
        self.hits[i] += hit;
        self.pack_hits[i] += hit * reach as f64;
        // The gas spreads what the main target has before this use's own.
        if let Some(to) = step.spread {
            self.spread(i, to, now);
        }
        // A use that turns poison Necrotic and is Empowered: its Virulent
        // Burst lands with its hit, before the turn, so the Bite turns
        // the burst's regular poison with the rest. Played after the
        // turn (until 2026-12-19), the burst's weak poison stayed on the
        // target, Lethal Venom's one-regular-poison rule refused the next
        // Viper Strike's, and the Bite after it turned too little to lure
        // the serpent: 2 of 4 Bites in a Shroud cycle, where Ches sees
        // every Bite after a Viper Strike bring it in game. Only for a
        // turning use: a Viper Strike's own poison lands first, and its
        // burst's (weaker) is the one refused, as before.
        let early = step.necrotic && !step.free;
        if early {
            self.fire_empowered(n);
        }
        // The burst may have killed some of the pack (when enemies die):
        // what's left is what this use reaches.
        let reach = reach.min(self.enemies.len());
        // The Necrotic Poison damage this use turned on the main target
        // (the one it stabs): what lures Viper's Bite's serpent.
        let mut turned = 0.0;
        for (k, e) in self.enemies[..reach].iter_mut().enumerate() {
            // An enemy that died earlier in this use (its own hit, a
            // burst) takes nothing more.
            if e.died.is_some() {
                continue;
            }
            e.take_hit(hit, now);
            let chance = e.inflict(n, i, now);
            if k == 0 && chance > 1e-9 {
                self.ailments_landed.push((now, chance));
            }
            if step.necrotic {
                let t = e.turn_necrotic(now);
                if k == 0 {
                    turned = t;
                }
            }
        }
        self.impale_or_extract(i, n, reach, now);
        self.spend_and_build_glory(i, n, reach, now);
        // Only the last 8 seconds' uses count (a long play-out would keep
        // thousands otherwise).
        self.ailments_landed
            .retain(|(at, _)| now - at <= AILMENT_RECENTLY_SECONDS);
        (turned, early)
    }

    /// The traps thrown in Stealth go off now that it has ended: each
    /// lands under the settings now, and what it triggers comes with it.
    pub(super) fn set_off_traps(&mut self) {
        let now = self.now;
        for i in std::mem::take(&mut self.set_traps) {
            let (settings, poisoned) = self.settings_for(i, now);
            let n = self.numbers[i].closest(&settings);
            let (turned, early) = self.land(i, n, now);
            self.resolve_deaths(now);
            self.trigger(i, n, false, poisoned, turned, early);
            self.resolve_deaths(now);
        }
    }

    /// One of the stored uses of `step`'s skill is spent at `now`: the
    /// soonest up goes, and its cooldown starts once the uses already
    /// coming back are back (they come back one at a time, as PoE2's
    /// cooldowns with stored uses do: four Shrapnel Traps thrown at once
    /// are all back 4 cooldowns later, not one).
    pub(super) fn spend_use(&mut self, step: &Step, n: &StepNumbers, cd: f64, now: f64) {
        let stored = n
            .stored_uses
            .filter(|u| u.is_finite() && *u >= 1.0)
            .map_or(1, |u| (u.round() as usize).min(20));
        let uses = self
            .ready
            .entry(step_key(step))
            .or_insert_with(|| vec![0.0; stored]);
        uses.resize(stored, 0.0);
        if let Some(k) = uses
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(b.1))
            .map(|(k, _)| k)
        {
            uses.remove(k);
        }
        let from = uses.iter().copied().fold(now, f64::max);
        uses.push(from + cd);
    }

    /// Before step `i` (not triggered): if its skill is worked out with
    /// the other weapon set than the one in hand, the weapons are swapped,
    /// which takes PoB's weapon swap time.
    pub(super) fn swap_for(&mut self, i: usize) {
        let Some(n) = self.numbers[i].variants.first() else {
            return;
        };
        let Some(set) = n
            .weapon_set
            .filter(|s| s.is_finite() && *s >= 1.0)
            .map(|s| s.round() as u32)
        else {
            return;
        };
        if self.weapon_set.is_some_and(|w| w != set) {
            let t = n
                .swap_time
                .filter(|t| t.is_finite() && *t >= 0.0)
                .unwrap_or(WEAPON_SWAP_SECONDS);
            self.swap_time = Some(t);
            let now = self.now;
            self.pass(now, now + t);
            self.now += t;
            self.swapping += t;
        }
        self.weapon_set = Some(set);
    }

    /// A melee use spends one Empowered attack of each Ambush trigger
    /// that has some left, and its burst is used now. Called by a use that
    /// turns poison Necrotic before the turn (see [`Play::use_step`]); the
    /// rest spend theirs in [`Play::trigger`]. The ambushing use itself
    /// isn't Empowered: it sets the count, in [`Play::trigger`].
    pub(super) fn fire_empowered(&mut self, n: &StepNumbers) {
        if !n.melee {
            return;
        }
        let mut fire = Vec::new();
        for (k, t) in self.triggered.iter().enumerate() {
            if matches!(t.kind, TriggerKind::AfterAmbush { .. }) && self.empowered[k] > 0 {
                self.empowered[k] -= 1;
                fire.push(t.step);
            }
        }
        for step in fire {
            self.use_step(step);
        }
    }

    /// What a use of step `i` triggers, used at once: Empowered attacks
    /// after an Ambush, hits when a cooldown is up, a gas cloud's uses, a
    /// serpent lured by the `turned` Necrotic Poison damage. `empowered`:
    /// this use's Empowered burst has already been used
    /// ([`Play::fire_empowered`]).
    pub(super) fn trigger(
        &mut self,
        i: usize,
        n: &StepNumbers,
        ambushing: bool,
        poisoned: bool,
        turned: f64,
        empowered: bool,
    ) {
        let triggered = self.triggered;
        if triggered.iter().any(|t| t.step == i) {
            return;
        }
        let skill = &self.steps[i].skill;
        let hits = n.hit.unwrap_or(0.0) > 0.0;
        let mut fire = Vec::new();
        for (k, t) in triggered.iter().enumerate() {
            let by = t.by.contains(skill);
            match &t.kind {
                TriggerKind::AfterAmbush { attacks } => {
                    if !empowered && n.melee && !self.steps[i].free && self.empowered[k] > 0 {
                        self.empowered[k] -= 1;
                        fire.push((t.step, 1));
                    }
                    if by && ambushing {
                        // The ambushing skill's own count, from its gem's
                        // level (PoB, through the `vipers` patch): 3, 4
                        // from gem level 10, 5 from 20. Until 2026-12-19
                        // always 3, where Ches saw 4 in game.
                        self.empowered[k] = n
                            .empowers
                            .filter(|e| e.is_finite() && *e >= 0.0)
                            .map(|e| e.round() as u32)
                            .unwrap_or(*attacks);
                    }
                }
                TriggerKind::OnHit => {
                    if by && hits && self.ready_at(t.step) <= self.now + 1e-12 {
                        fire.push((t.step, 1));
                    }
                }
                TriggerKind::InCloud { seconds } => {
                    let every = self.numbers[t.step]
                        .variants
                        .first()
                        .and_then(|v| v.use_time)
                        .filter(|u| u.is_finite() && *u > 0.0);
                    if let (true, true, Some(every)) = (by, poisoned, every) {
                        // One bite every use time while the cloud lasts, the
                        // first as it forms. Scheduled, not all used now:
                        // until the skill rotation audit (2026-12-18) the
                        // cloud's 16 bites all landed the moment the Volley
                        // did, so their poisons overlapped and ran out
                        // together, and the poison limit counted one of
                        // them for its duration instead of one after
                        // another for the cloud's 8 s.
                        let times = (seconds / every).round() as u32;
                        for b in 0..times {
                            self.later.push((self.now + b as f64 * every, t.step));
                        }
                    }
                }
                TriggerKind::Serpent { hits } => {
                    // Only a use that turns poison: the gem's "Inflicting
                    // Necrotic Poison with total predicted damage of at
                    // least 10% of target's Ailment Threshold lures a
                    // serpent". Turning nothing (no regular poison on the
                    // target) lures none, whatever the threshold. The
                    // weights are averages, so a poison that is there
                    // half the time counts half: the serpent comes when
                    // what is expected to be turned reaches the threshold.
                    let threshold = n.serpent_threshold.unwrap_or(0.0).max(0.0);
                    if by && self.steps[i].necrotic && turned > 1e-9 && turned >= threshold {
                        fire.push((t.step, *hits));
                    }
                }
                // Not by a use: by a death (Play::resolve_deaths).
                TriggerKind::OnDeath => {}
            }
        }
        for (step, times) in fire {
            for _ in 0..times {
                self.use_step(step);
            }
        }
    }

    /// Step `i` comes next: while its cooldown runs, the filler step is
    /// used (if it takes time and is itself ready), else the time waits.
    pub(super) fn next(&mut self, i: usize, filler: Option<usize>) {
        self.until_ready(i, filler);
        // Still short of Glory (nothing filled it): the step is left out
        // this time, as a player can't use it, and the rotation goes on.
        if self.glory_short(i) {
            self.skipped[i] += 1;
            return;
        }
        self.use_step(i);
    }

    /// The filler to use now while step `i` waits: the one for an enemy
    /// that isn't Poisoned if there is one and the enemy isn't, else the
    /// filler; one that is step `i`'s own skill, or takes no time, isn't.
    pub(super) fn filler_now(&mut self, i: usize, filler: Option<usize>) -> Option<usize> {
        let unpoisoned = match self.filler_unpoisoned {
            Some(u) if !self.enemies[0].poisoned(self.now) => Some(u),
            _ => None,
        };
        [unpoisoned, filler].into_iter().flatten().find(|&f| {
            f != i
                && step_key(&self.steps[f]) != step_key(&self.steps[i])
                && use_time(&self.numbers[f].variants[0], &self.steps[f]) > 0.0
        })
    }

    /// The time until step `i` is ready passes: filled, or waited.
    pub(super) fn until_ready(&mut self, i: usize, filler: Option<usize>) {
        // The filler also builds Glory for a step short of it, but only
        // while it does (it may build none) and at most so many uses: a
        // step whose Glory never comes is then left out (see next).
        let mut fills = 0;
        // "Ready" within a nanosecond: times are sums of floats, so a
        // cooldown an exact multiple of the filler's use time (6 s, ten
        // 0.6 s uses) came out a hair short and an eleventh use went in
        // (audit 2026-12-18). A real gap is never that small.
        const TICK: f64 = 1e-9;
        while (self.ready_at(i) > self.now + TICK || self.glory_short(i)) && fills < 1000 {
            // Picked again before every use: the poison on the enemy
            // decides between the two fillers, and it comes and goes.
            let Some(f) = self.filler_now(i, filler) else {
                break;
            };
            if self.glory_short(f) {
                break;
            }
            // The filler's own cooldown runs: wait for it if it is up
            // before step i is, then fill again (until the skill rotation
            // audit, 2026-12-18, the rest of step i's cooldown was waited
            // out whole). Up no sooner: step i comes first.
            let filler_ready = self.ready_at(f);
            if filler_ready > self.now + TICK {
                if filler_ready + TICK < self.ready_at(i) {
                    self.wait_until(filler_ready);
                    continue;
                }
                break;
            }
            let before = self.now;
            let key = step_key(&self.steps[i]);
            let had = self.glory.get(&key).copied().unwrap_or(0.0);
            let waiting = self.ready_at(i) > self.now;
            self.use_step(f);
            fills += 1;
            // Under the settings it was used with, it took no time (PoB
            // had none for them): it fills nothing, the rest is waited out.
            if self.now <= before {
                break;
            }
            // Used only for Glory, and it built none: stop.
            if !waiting && self.glory.get(&key).copied().unwrap_or(0.0) <= had + 1e-12 {
                break;
            }
        }
        let at = self.ready_at(i);
        // A hair's wait (float rounding, as above) isn't a wait.
        if at > self.now + 1e-9 {
            self.wait_until(at);
        }
    }

    /// The main target's strongest regular poison spreads to `to` other
    /// enemies (0: the rest of the pack) as a Necrotic Poison of its own,
    /// at full duration; counted to step `source`. As the game's text has
    /// it: a Necrotic Poison doesn't spread, and a target has one Necrotic
    /// Poison from gas clouds at a time (a new one replaces it).
    pub(super) fn spread(&mut self, source: usize, to: u32, now: f64) {
        self.enemies[0].expire(now);
        let Some(strongest) = self.enemies[0]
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
        let overlap: f64 = self.enemies[0]
            .on
            .iter()
            .filter(|i| i.kind == "Poison" && !i.necrotic && i.source == strongest.source)
            .map(|i| i.weight)
            .sum();
        let limit = self.enemies[0]
            .limits
            .get("Poison")
            .copied()
            .unwrap_or(f64::INFINITY);
        let dps = strongest_of(&strongest, overlap, 1.0, limit);
        let others = self.enemies.len() - 1;
        let to = match to as usize {
            0 => others,
            n => n.min(others),
        };
        for e in &mut self.enemies[1..=to] {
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

    pub(super) fn mark(&self) -> Mark {
        let mut pack_ailments = self.dead_by_step.clone();
        for e in &self.enemies {
            for (t, d) in pack_ailments.iter_mut().zip(&e.by_step) {
                *t += d;
            }
        }
        // The main target's: the main targets' that died, and what the
        // one now has taken since it became the main target (all of it,
        // when the enemies never die).
        let mut ailments = self.dead_main_by_step.clone();
        let mut kinds = self.dead_main_kinds.clone();
        if let Some(main) = self.enemies.first() {
            for (k, (t, d)) in ailments.iter_mut().zip(&main.by_step).enumerate() {
                *t += d - main.main_base.get(k).copied().unwrap_or(0.0);
            }
            for (kind, d) in &main.by_kind {
                let b = main.main_kinds_base.get(kind).copied().unwrap_or(0.0);
                *kinds.entry(kind.clone()).or_insert(0.0) += d - b;
            }
        }
        Mark {
            hits: self.hits.clone(),
            pack_hits: self.pack_hits.clone(),
            pack_ailments,
            ailments,
            kinds,
            uses: self.uses.clone(),
            poisoned: self.poisoned_uses.clone(),
            waited: self.waited,
            killed: self.killed as f64
                + self
                    .enemies
                    .iter()
                    .filter_map(|e| e.life.map(|l| (e.taken / l).clamp(0.0, 1.0)))
                    .sum::<f64>(),
            bursts: self.bursts,
        }
    }
}

/// Plays the rotation out: `numbers[i]` is PoB's answer for step `i`
/// (one variant, or with `Poisoned::Auto` the enemy not Poisoned then
/// Poisoned). The cycle is the first `cycle` steps; while one waits for
/// its cooldown, step `filler` (one of the cycle, or one after it) is
/// used over and over (none: the time waits). `pack` enemies stand in
/// reach (at least 1).
pub fn simulate(
    steps: &[Step],
    numbers: &[StepAnswer],
    cycle: usize,
    filler: Option<usize>,
    pack: u32,
) -> Result<RotationResult, String> {
    simulate_with(steps, numbers, cycle, filler, pack, &[])
}

/// [`simulate`], with the steps `triggered` used by themselves (each one
/// of `steps`, after the cycle and the filler).
pub fn simulate_with(
    steps: &[Step],
    numbers: &[StepAnswer],
    cycle: usize,
    filler: Option<usize>,
    pack: u32,
    triggered: &[Triggered],
) -> Result<RotationResult, String> {
    simulate_fillers(steps, numbers, cycle, filler, None, pack, triggered)
}

/// [`simulate_with`], with step `filler_unpoisoned` used instead of the
/// filler while the main target isn't Poisoned ([`Played`] has both).
pub fn simulate_fillers(
    steps: &[Step],
    numbers: &[StepAnswer],
    cycle: usize,
    filler: Option<usize>,
    filler_unpoisoned: Option<usize>,
    pack: u32,
    triggered: &[Triggered],
) -> Result<RotationResult, String> {
    simulate_all(
        steps,
        numbers,
        cycle,
        filler,
        filler_unpoisoned,
        pack,
        triggered,
        None,
    )
}

/// `rotation` played out ([`Rotation::played_with`] gives `played`) with
/// PoB's numbers `known`: its pack, and its enemies dying when it says
/// so ([`Rotation::kills`]), at its own life or PoB's.
pub fn simulate_rotation(
    rotation: &Rotation,
    played: &Played,
    known: &[StepAnswer],
) -> Result<RotationResult, String> {
    let life = if rotation.kills {
        let life = rotation.life_given().or_else(|| {
            known
                .iter()
                .flat_map(|a| &a.variants)
                .find_map(|v| v.enemy_life)
                .filter(|l| l.is_finite() && *l > 0.0)
        });
        Some(life.ok_or(
            "the enemies die, but no life is given for them and Path of Building has none",
        )?)
    } else {
        None
    };
    simulate_all(
        &played.steps,
        known,
        rotation.steps.len(),
        played.filler,
        played.filler_unpoisoned,
        rotation.pack(),
        &played.triggered,
        life,
    )
}

/// [`simulate_fillers`], the enemies dying at `life` each (none: never).
#[allow(clippy::too_many_arguments)]
pub(super) fn simulate_all(
    steps: &[Step],
    numbers: &[StepAnswer],
    cycle: usize,
    filler: Option<usize>,
    filler_unpoisoned: Option<usize>,
    pack: u32,
    triggered: &[Triggered],
    life: Option<f64>,
) -> Result<RotationResult, String> {
    let triggered: Vec<Triggered> = triggered
        .iter()
        .filter(|t| t.step >= cycle && t.step < steps.len())
        .cloned()
        .collect();
    let triggered = triggered.as_slice();
    let pack = pack.clamp(1, PACK_MAX) as usize;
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
    let filler_unpoisoned = filler_unpoisoned.filter(|&f| f < steps.len());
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

    // Bursting Plague: Plague Burst's step, and the steps whose poisons
    // build Plague. The driver's facts say which skills the support is on
    // (the plague patch); without them (the patch off), the skills of the
    // burst's own socket group (its `by`) at the gem's 100%.
    let burst = triggered
        .iter()
        .find(|t| t.kind == TriggerKind::OnDeath)
        .map(|t| t.step);
    let plague_share: Vec<f64> = steps
        .iter()
        .zip(numbers)
        .map(|(step, answer)| {
            if burst.is_none() {
                return 0.0;
            }
            match answer.variants.iter().find_map(|v| v.plague.as_ref()) {
                Some(p) => p.share.max(0.0),
                None if triggered
                    .iter()
                    .any(|t| t.kind == TriggerKind::OnDeath && t.by.contains(&step.skill)) =>
                {
                    PLAGUE_SHARE
                }
                None => 0.0,
            }
        })
        .collect();
    let plague_cap = numbers
        .iter()
        .flat_map(|a| &a.variants)
        .find_map(|v| v.plague.as_ref().map(|p| p.cap))
        .filter(|c| c.is_finite() && *c >= 0.0)
        .unwrap_or(PLAGUE_CAP);
    let life = life.filter(|l| l.is_finite() && *l > 0.0);
    let mut play = Play {
        steps,
        numbers,
        enemies: Vec::new(),
        hits: vec![0.0; steps.len()],
        pack_hits: vec![0.0; steps.len()],
        uses: vec![0; steps.len()],
        poisoned_uses: vec![0; steps.len()],
        ready: BTreeMap::new(),
        weapon_set: None,
        swapping: 0.0,
        swap_time: None,
        set_traps: Vec::new(),
        now: 0.0,
        waited: 0.0,
        left: Vec::new(),
        uses_made: 0,
        missing: Vec::new(),
        used_under: vec![BTreeMap::new(); steps.len()],
        triggered,
        empowered: vec![0; triggered.len()],
        ailments_landed: Vec::new(),
        last_projectile_hit: f64::NEG_INFINITY,
        crits_landed: Vec::new(),
        glory_skills: glory_skills(steps, numbers),
        glory: BTreeMap::new(),
        glory_from_enemy: BTreeMap::new(),
        skipped: vec![0; steps.len()],
        later: Vec::new(),
        filler_unpoisoned,
        darkness_build: numbers
            .iter()
            .find_map(|a| a.variants.iter().find_map(|v| v.darkness.clone())),
        // You start with none: Darkness is only ever gained. (It decays
        // after 30 seconds without a gain; a rotation that gains any
        // gains it more often than that, and one that gains none has
        // none to lose, so the decay isn't played out.)
        darkness: 0.0,
        darkness_at: 0.0,
        life,
        pack_size: pack,
        plague_share,
        plague_cap,
        burst,
        dead_by_step: vec![0.0; steps.len()],
        dead_main_by_step: vec![0.0; steps.len()],
        dead_main_kinds: BTreeMap::new(),
        killed: 0,
        bursts: 0,
    };
    play.enemies = (0..pack).map(|_| play.new_target()).collect();
    // Cycles: until the ailments have long settled (a minute and a half,
    // and at least 6), measured over the second half.
    let mut cycle_starts = vec![0.0];
    let mut marks: Vec<Mark> = vec![play.mark()];
    let mut first_cycle_damage = 0.0;
    let mut end_poisons = (0.0, 0.0);
    let mut cycles = 0;
    // A cycle starts when its first step is used: the wait for that
    // step's cooldown (or the filler) belongs to the cycle before.
    while (cycles < 6 || play.now < 90.0) && cycles < 1000 {
        let cycle_began = play.now;
        for (i, step) in steps[..cycle].iter().enumerate() {
            for _ in 0..step.times.max(1) {
                play.next(i, filler);
            }
        }
        play.until_ready(0, filler);
        // Every step that takes time was left out for want of Glory:
        // nothing more can happen (the span check below says so).
        if play.now <= cycle_began {
            cycles += 1;
            cycle_starts.push(play.now);
            marks.push(play.mark());
            break;
        }
        cycles += 1;
        cycle_starts.push(play.now);
        marks.push(play.mark());
        if cycles == 1 {
            first_cycle_damage =
                play.hits.iter().sum::<f64>() + play.mark().ailments.iter().sum::<f64>();
        }
        end_poisons = play.enemies[0]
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
        pack_hits: ph1,
        pack_ailments: pa1,
        ailments: a1,
        kinds: k1,
        uses: u1,
        poisoned: p1,
        waited: w1,
        killed: kill1,
        bursts: b1,
    } = &marks[cycles];
    let Mark {
        hits: h0,
        pack_hits: ph0,
        pack_ailments: pa0,
        ailments: a0,
        kinds: k0,
        uses: u0,
        poisoned: p0,
        waited: w0,
        killed: kill0,
        bursts: b0,
    } = &marks[from];
    let measured = (cycles - from) as f64;
    let mut result = RotationResult {
        pack: pack as u32,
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
        let (most, mut conditions) = match play.used_under[i].values().max_by_key(|(n, _)| *n) {
            Some((_, settings)) => (
                answer.closest(settings),
                settings
                    .iter()
                    .filter(|(_, v)| **v == serde_json::Value::Bool(true))
                    .map(|(k, _)| setting_label(k))
                    .collect::<Vec<_>>(),
            ),
            None => (&answer.variants[0], Vec::new()),
        };
        conditions.extend(darkness_notes(&play.used_under[i]));
        if i >= cycle && u1[i] == u0[i] {
            continue;
        }
        let by_itself = triggered.iter().find(|t| t.step == i);
        let r = StepResult {
            label: match by_itself {
                Some(t) => format!("{} ({})", step.skill, t.kind.label(&t.by)),
                None if Some(i) == filler_unpoisoned => format!(
                    "{}, while a cooldown runs and the enemy isn't Poisoned",
                    step.label()
                ),
                None if i >= cycle => format!("{}, while a cooldown runs", step.label()),
                None => step.label(),
            },
            name: most.name.clone().unwrap_or_else(|| step.skill.clone()),
            use_time: use_time(most, step),
            cooldown: most.cooldown,
            // Plague Burst's own numbers have no hit (its damage is of the
            // Plague on each enemy that died): its average burst instead.
            hit: if Some(i) == burst && u1[i] > u0[i] {
                (h1[i] - h0[i]) / (u1[i] - u0[i]) as f64
            } else {
                most.hit.unwrap_or(0.0)
            },
            hit_dps: (h1[i] - h0[i]) / span,
            ailment_dps: (a1[i] - a0[i]) / span,
            poisoned_share: share,
            uses_per_cycle: (u1[i] - u0[i]) as f64 / measured,
            pack_dps: (ph1[i] - ph0[i] + pa1[i] - pa0[i]) / span,
            conditions,
        };
        result.hit_dps += r.hit_dps;
        result.pack_dps += r.pack_dps;
        result.steps.push(r);
    }
    result.dps = result.hit_dps + result.ailment_dps.values().sum::<f64>();
    if let Some(life) = play.life {
        let killed = kill1 - kill0;
        let packs = killed / pack as f64;
        result.kills = Some(Kills {
            life,
            killed_per_second: killed / span,
            pack_seconds: (packs > 0.0).then(|| span / packs),
            bursts_per_pack: (packs > 0.0).then(|| (b1 - b0) as f64 / packs),
        });
        if killed <= 0.0 {
            result.notes.push(format!(
                "No enemy died in {span:.0} s: each has {} life.",
                crate::pob::dps_number(life)
            ));
        }
    } else if burst.is_some_and(|b| play.plague_share.iter().any(|s| *s > 0.0) && b < steps.len()) {
        result.notes.push(
            "Plague Burst goes off only when an enemy dies: tick \"Enemies die\" to count it."
                .into(),
        );
    }
    result.missing = std::mem::take(&mut play.missing);
    if result.waiting > 0.05 {
        result.notes.push(format!(
            "Each cycle waits {:.1} s for a cooldown: a step to use meanwhile would add damage.",
            result.waiting
        ));
    }
    // Swapping weapons is counted in each cycle's time: said, as nothing
    // else on the result shows it.
    if let Some(t) = play.swap_time.filter(|_| play.swapping > 1e-9) {
        result.notes.push(format!(
            "Swapping weapons ({t:.2} s each time, Path of Building's weapon swap speed) takes {:.2} s of each cycle.",
            play.swapping / cycles as f64
        ));
    }
    if steps
        .iter()
        .zip(numbers)
        .any(|(s, a)| !s.free && a.variants.iter().any(|v| v.trap))
    {
        result.notes.push(
            "Traps are thrown without breaking Stealth and go off once it ends (the game's \"Traps cannot be triggered while you are in Stealth\"); out of Stealth they go off as they land, the enemy standing on them.".into(),
        );
    }
    for (i, step) in steps.iter().enumerate() {
        let skipped = play.skipped[i];
        if skipped > 0 {
            let need = play
                .glory_skills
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
            result.notes.push(format!(
                "{} was left out {skipped} of {tried} times: it needs {need:.0} Glory and {why}.",
                step.skill
            ));
        }
    }
    for (step, answer) in steps.iter().zip(numbers) {
        let g = answer.variants[0].glory.as_ref();
        if let Some(g) =
            g.filter(|g| g.required.is_some_and(|r| r > 0.0) && !g.not_modelled.is_empty())
        {
            let what = g.not_modelled.join(", ").replace('_', " ");
            result.notes.push(format!(
                "{} builds its Glory from {what}, which the rotation doesn't count: it's used as if its Glory were always there.",
                step.skill
            ));
        }
    }
    if pack == 1 {
        result.pack_dps = result.dps;
    }
    for (step, answer) in steps.iter().zip(numbers) {
        let n = &answer.variants[0];
        if !step.free
            && n.hit.unwrap_or(0.0) <= 0.0
            && n.ailments.is_empty()
            && n.impales.is_none()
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

/// The rotation's Glory skills (each step's skill that needs Glory, by
/// its step key: steps of one skill share one pool, as they share a
/// cooldown). Read from each step's first variant: a skill's Glory stats
/// don't change with the step's settings.
/// What a step's uses did with Darkness, for its conditions: how often it
/// Ambushed when that wasn't most of the time (a Dark Torture strike
/// Ambushing once in a while doesn't show among the conditions it was
/// used under most), and the Darkness its ambushes expended on average.
/// Over the whole play-out, the first cycles too. Nothing when no use
/// was told the Darkness (the darkness patch off).
pub(super) fn darkness_notes(used: &BTreeMap<String, (u32, Settings)>) -> Vec<String> {
    let (mut uses, mut ambushes, mut told, mut expended) = (0u32, 0u32, 0u32, 0.0);
    for (n, s) in used.values() {
        uses += n;
        if s.get(AMBUSHING) == Some(&serde_json::Value::Bool(true)) {
            ambushes += n;
            if let Some(d) = s.get(DARKNESS_EXPENDED).and_then(|v| v.as_f64()) {
                told += n;
                expended += d * *n as f64;
            }
        }
    }
    let mut notes = Vec::new();
    if told == 0 {
        return notes;
    }
    if ambushes * 2 <= uses {
        notes.push(format!(
            "Ambushing on {:.0}% of uses",
            100.0 * ambushes as f64 / uses as f64
        ));
    }
    notes.push(format!(
        "{:.0} Darkness expended an ambush",
        expended / told as f64
    ));
    notes
}

/// The Darkness expended, as PoB is asked for it: a whole pool when it
/// is full (the maximum, whatever it is: 30, 37 with a Phantom Kris),
/// else to the nearest 5. Rounded so a few settings cover a rotation: each
/// one is a separate PoB calculation, the rounds of asks are capped (four),
/// and regeneration fills the pool to a different fraction every use. Off
/// by at most 2.5 Darkness: 5% more damage on that one Ambushing hit.
pub(super) fn darkness_setting(expended: f64, max: f64) -> i64 {
    if expended >= max - 1e-6 {
        return max.round() as i64;
    }
    ((expended / 5.0).round() * 5.0).min(max) as i64
}

pub(super) fn glory_skills(steps: &[Step], numbers: &[StepAnswer]) -> BTreeMap<String, GloryFacts> {
    let mut out = BTreeMap::new();
    for (step, answer) in steps.iter().zip(numbers) {
        if let Some(g) = answer.variants.first().and_then(|v| v.glory.as_ref())
            && g.needs().is_some()
        {
            out.entry(step_key(step)).or_insert_with(|| g.clone());
        }
    }
    out
}

/// Steps of one skill share its cooldown.
pub(super) fn step_key(step: &Step) -> String {
    step.skill.clone()
}

/// Each step's skill used alone, over and over: its damage per second as
/// the same timeline has it, to set beside the rotation's.
pub fn alone(steps: &[Step], numbers: &[StepAnswer], pack: u32) -> Vec<(String, f64, f64)> {
    let mut out: Vec<(String, f64, f64)> = Vec::new();
    for (step, answer) in steps.iter().zip(numbers) {
        if step.free || out.iter().any(|(s, _, _)| *s == step.skill) {
            continue;
        }
        // Not every use can Ambush: alone, it's used out of Stealth, and
        // leaves nothing for itself.
        if step.ambush {
            continue;
        }
        let one = Step {
            times: 1,
            effects: Vec::new(),
            ..step.clone()
        };
        if let Ok(r) = simulate(
            std::slice::from_ref(&one),
            std::slice::from_ref(answer),
            1,
            None,
            pack,
        ) {
            out.push((step.skill.clone(), r.dps, r.pack_dps));
        }
    }
    out
}
