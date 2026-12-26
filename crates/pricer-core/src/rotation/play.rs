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
    /// Whole uses, but a fight's marks are averaged ([`Mark::average`]).
    pub(super) uses: Vec<f64>,
    pub(super) poisoned: Vec<f64>,
    pub(super) waited: f64,
    /// Enemies killed so far, with the share of its life each one still
    /// standing has lost (so a window's count isn't off by the enemy
    /// half dead at either end).
    pub(super) killed: f64,
}

impl Mark {
    /// The mean of `marks` (of one play-out, so all of the same steps).
    /// Every total here is a sum, so the mean of the marks over the mean
    /// of their times is the damage of all those fights over all their
    /// time, and the steps still add up to the whole.
    fn average(marks: &[Mark]) -> Option<Mark> {
        let n = marks.len() as f64;
        let first = marks.first()?;
        let each = |of: fn(&Mark) -> &Vec<f64>| -> Vec<f64> {
            (0..of(first).len())
                .map(|i| marks.iter().map(|m| of(m)[i]).sum::<f64>() / n)
                .collect()
        };
        let mut kinds: BTreeMap<String, f64> = BTreeMap::new();
        for (kind, d) in marks.iter().flat_map(|m| &m.kinds) {
            *kinds.entry(kind.clone()).or_insert(0.0) += d / n;
        }
        Some(Mark {
            hits: each(|m| &m.hits),
            pack_hits: each(|m| &m.pack_hits),
            pack_ailments: each(|m| &m.pack_ailments),
            ailments: each(|m| &m.ailments),
            kinds,
            uses: each(|m| &m.uses),
            poisoned: each(|m| &m.poisoned),
            waited: marks.iter().map(|m| m.waited).sum::<f64>() / n,
            killed: marks.iter().map(|m| m.killed).sum::<f64>() / n,
        })
    }
}

/// How long the rotation is played, and what of it is measured.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Length {
    /// For at least so many seconds, measured over the second half: the
    /// damage per second once the ailments have built up.
    Settled(f64),
    /// A fight of about so many seconds from its very start
    /// ([`Rotation::fight`]): the damage dealt by its end, over its time.
    Fight(f64),
}

/// How far from its length a fight's ends are spread, as a share of it.
/// Nobody's bosses all die on the same second, and at one exact length a
/// skill on a cooldown counts whole or not at all by whether it comes up
/// just before the end: a point of cooldown recovery would read as a whole
/// extra Ambush, or as nothing.
const FIGHT_SPREAD: f64 = 0.25;

/// How many ends, evenly apart. All are read off one play-out, so more of
/// them cost next to nothing.
const FIGHT_ENDS: usize = 21;

/// When a fight of about `seconds` ends: every time it's looked at, the
/// soonest first, `seconds` their mean.
fn fight_ends(seconds: f64) -> Vec<f64> {
    let last = (FIGHT_ENDS - 1) as f64;
    (0..FIGHT_ENDS)
        .map(|k| seconds * (1.0 - FIGHT_SPREAD + 2.0 * FIGHT_SPREAD * k as f64 / last))
        .collect()
}

/// A use under way in a fight: when it began, how long it takes and what
/// its hits came to by step, on the main target and on the pack.
pub(super) struct UnderWay {
    since: f64,
    takes: f64,
    hits: Vec<f64>,
    pack_hits: Vec<f64>,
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

/// Uses the skill stores against its cooldown, at least one.
pub(super) fn stored_uses(n: &StepNumbers) -> usize {
    n.stored_uses
        .filter(|u| u.is_finite() && *u >= 1.0)
        .map_or(1, |u| (u.round() as usize).min(20))
}

/// What can differ from one enemy of the pack to the next and changes
/// PoB's numbers for a hit on it: whether it is an Opening Blow, whether
/// the enemy is Parried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Standing {
    pub(super) opens: bool,
    pub(super) parried: bool,
}

/// PoB's numbers for the enemies a use reaches that stand differently from
/// the main target, by [`Standing`] ([`Others::of`]).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Others<'n> {
    numbers: [Option<&'n StepNumbers>; 4],
    /// Set by hand for the use: the same for every enemy.
    opens: Option<bool>,
    parried: Option<bool>,
}

impl<'n> Others<'n> {
    fn at(s: Standing) -> usize {
        usize::from(s.opens) * 2 + usize::from(s.parried)
    }
    pub(super) fn of(&self, s: Standing) -> Option<&'n StepNumbers> {
        self.numbers[Self::at(s)]
    }
    /// How enemy `k` stands for this use.
    fn standing(&self, play: &Play<'_>, k: usize) -> Standing {
        Standing {
            opens: self.opens.unwrap_or_else(|| play.enemies[k].opens()),
            parried: self.parried.unwrap_or_else(|| play.parried_now(k)),
        }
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

/// The rotation being played out: the core every mechanic shares (time,
/// cooldowns, the enemies and their ailments, the conditions steps
/// leave, deaths, the damage totals). The mechanics (Darkness, Glory,
/// Impale, traps, triggers...) are plug-ins in [`super::mechanics`],
/// called by [`Play::hook`] at fixed moments of each use.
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
    /// The enemies each step's uses reached, summed over the play-out.
    pub(super) reached: Vec<f64>,
    /// Those of them a use hit with an Opening Blow.
    pub(super) opened: Vec<f64>,
    /// How much of its life each new enemy must have for one.
    pub(super) opens_at: Thresholds,
    /// When each of a skill's stored uses is up (one for most skills):
    /// the skill is ready when the soonest is.
    pub(super) ready: BTreeMap<String, Vec<f64>>,
    pub(super) now: f64,
    pub(super) waited: f64,
    /// Conditions earlier steps left.
    pub(super) left: Vec<Left>,
    pub(super) uses_made: u64,
    /// Settings asked for that PoB hasn't worked out.
    pub(super) missing: Vec<(usize, Settings)>,
    /// Each step's uses by their settings.
    pub(super) used_under: Vec<BTreeMap<String, (u32, Settings)>>,
    /// The steps used by themselves (each by what, and how).
    pub(super) triggered: &'a [Triggered],
    /// Triggered uses to come, at their time (when, step): a gas cloud's
    /// vipers bite over the cloud's whole duration ([`Play::pass`]).
    pub(super) later: Vec<(f64, usize)>,
    /// The filler used instead while the main target isn't Poisoned.
    pub(super) filler_unpoisoned: Option<usize>,
    /// The enemies' life when they die ([`Rotation::kills`]); none: they
    /// never do.
    pub(super) life: Option<f64>,
    /// The tough one of each fresh pack ([`Rotation::tough`]): its spot
    /// (by number in [`Play::spots`]) and how many times `life` it has.
    pub(super) tough: Option<(usize, f64)>,
    /// When the pack standing now stood fresh: a tough enemy's time to
    /// kill is from then.
    pub(super) pack_began: f64,
    /// Each tough enemy killed: when it died, and how long it took from
    /// its pack standing fresh. Only the ones dying in the measured
    /// stretch count ([`simulate_enemies`]).
    pub(super) tough_deaths: Vec<(f64, f64)>,
    /// When each pack stood fresh (the first at the start): with a tough
    /// one, a pack's time is the gap between two of these.
    pub(super) pack_starts: Vec<f64>,
    /// Where a fresh pack's enemies stand ([`Rotation::layout`]), the
    /// player at [`pack_layout::PLAYER`].
    pub(super) spots: Vec<Point>,
    /// The enemies stand on a real layout: a step reaches those within its
    /// area. Not on a stacked pack (a rotation kept before the grid), which
    /// reaches enemies by count as before ([`Play::targets`]).
    pub(super) grid: bool,
    /// The next enemy's [`Target::id`].
    pub(super) next_id: u64,
    /// What the enemies that died had taken from their ailments (by step;
    /// the main targets' by step and by ailment), kept for the totals
    /// once they're off the pack.
    pub(super) dead_by_step: Vec<f64>,
    pub(super) dead_main_by_step: Vec<f64>,
    pub(super) dead_main_kinds: BTreeMap<String, f64>,
    pub(super) killed: u64,
    /// The mechanics this rotation needs, in the order their hooks run
    /// ([`super::mechanics::build`]). Taken out while a hook runs
    /// ([`Play::hook`]).
    pub(super) mechanics: Vec<Box<dyn Mechanic>>,
    /// A use that ends Stealth (an attack that doesn't keep it) is
    /// landing: Stealth is still among the conditions until the use is
    /// over ([`Play::after_use`]), but its kills are made out of Stealth
    /// (Shroud's reset, [`mechanics`]).
    pub(super) ending_stealth: bool,
    /// The fight's ends still to come ([`Length::Fight`]; empty without
    /// one), the soonest first, and the totals at those that have been.
    pub(super) ends: std::collections::VecDeque<f64>,
    pub(super) at_ends: Vec<Mark>,
    /// The use whose time is passing, while a fight's ends are to come.
    pub(super) under_way: Option<UnderWay>,
    /// Since when a wait for a cooldown has been passing (none: no wait
    /// is), for the fight's ends that come in the middle of one.
    pub(super) waiting_since: Option<f64>,
    /// What there is to say of the traps set before the fight
    /// ([`Play::open`]).
    pub(super) opener_notes: Vec<String>,
}

impl<'a> Play<'a> {
    /// Runs `f` on every mechanic in turn, each lent the core. The
    /// mechanics are taken out of `self` meanwhile, so a mechanic's hook
    /// can change the core but can't reach the other mechanics (nor use a
    /// step: that would run hooks again with the mechanics away). A hook
    /// that wants steps used returns them, and the caller uses them once
    /// every mechanic has had its turn.
    fn hook<R>(&mut self, mut f: impl FnMut(&mut dyn Mechanic, &mut Self) -> R) -> Vec<R> {
        let mut mechanics = std::mem::take(&mut self.mechanics);
        let out = mechanics.iter_mut().map(|m| f(m.as_mut(), self)).collect();
        self.mechanics = mechanics;
        out
    }

    /// [`Play::hook`] for a hook that answers nothing: no list made (the
    /// play-out calls hooks several times a use, and the optimizer plays
    /// a rotation out for every build it tries).
    pub(super) fn each(&mut self, mut f: impl FnMut(&mut dyn Mechanic, &mut Self)) {
        let mut mechanics = std::mem::take(&mut self.mechanics);
        for m in mechanics.iter_mut() {
            f(m.as_mut(), self);
        }
        self.mechanics = mechanics;
    }

    /// Uses the steps the mechanics asked for, in the order of the
    /// rotation's list of triggered steps (a stable sort: two of one
    /// trigger stay in the order asked).
    fn fire(&mut self, fires: Vec<Vec<Fire>>) {
        if fires.iter().all(Vec::is_empty) {
            return;
        }
        let mut all: Vec<Fire> = fires.into_iter().flatten().collect();
        all.sort_by_key(|f| f.order);
        for f in all {
            for _ in 0..f.times {
                self.use_step(f.step);
            }
        }
    }

    /// The conditions on now.
    pub(super) fn active(&self) -> Vec<&str> {
        self.left
            .iter()
            .filter(|l| l.after_attack.is_none() && l.ends > self.now + 1e-12)
            .map(|l| l.setting.as_str())
            .collect()
    }

    /// Enemy `k` is Parried now: a step left it ([`Play::active`]) and it
    /// is one of those that step hit.
    pub(super) fn parried_now(&self, k: usize) -> bool {
        self.enemies[k].parried > self.now + 1e-12 && self.active().contains(&PARRIED)
    }

    /// After a use of `step`: an attack ends what lasts until it and
    /// starts what lasts from it (unless it keeps Stealth: `keeps`); then
    /// the step's own conditions.
    fn after_use(&mut self, step: &Step, at: f64, keeps: bool) {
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

    pub(super) fn ready_at(&self, i: usize) -> f64 {
        self.ready
            .get(&step_key(&self.steps[i]))
            .and_then(|uses| uses.iter().copied().reduce(f64::min))
            .unwrap_or(0.0)
    }

    /// Whether some mechanic keeps step `i` from being used now (short of
    /// Glory).
    fn held_back(&self, i: usize) -> bool {
        self.mechanics.iter().any(|m| m.holds_back(self, i))
    }

    /// How near step `i` is to being usable, by the mechanics that can
    /// hold it back ([`Mechanic::readiness`]).
    fn readiness(&self, i: usize) -> f64 {
        self.mechanics.iter().map(|m| m.readiness(self, i)).sum()
    }

    /// Time passes from `from` to `until`: the enemies' ailments tick,
    /// and the uses scheduled meanwhile ([`Play::later`]: a gas cloud's
    /// vipers) happen in turn, each at its own time. `self.now` is the
    /// same after as before: the callers move it on.
    fn pass(&mut self, from: f64, until: f64) {
        let mut at = from;
        // The earliest use due before `until` (one due exactly then
        // happens in the pass after, from `until` on).
        while let Some(k) = (0..self.later.len())
            .filter(|&k| self.later[k].0 < until)
            .min_by(|&a, &b| self.later[a].0.total_cmp(&self.later[b].0))
        {
            let (when, step) = self.later.remove(k);
            let when = when.max(at);
            self.tick(at, when);
            at = when;
            let was = self.now;
            self.now = when;
            // A triggered step: it takes no time.
            self.resolve_deaths(when);
            self.use_step(step);
            self.now = was;
        }
        self.tick(at, until);
        self.each(|m, play| m.passed(play, until));
        self.resolve_deaths(until);
    }

    /// The enemies' ailments tick from `from` to `until`, the totals taken
    /// down at each of the fight's ends on the way.
    fn tick(&mut self, from: f64, until: f64) {
        let mut at = from;
        while let Some(end) = self.ends.front().copied().filter(|&e| e <= until) {
            self.ends.pop_front();
            for e in &mut self.enemies {
                e.pass(at, end);
            }
            at = at.max(end);
            let mark = self.mark_at(end);
            self.at_ends.push(mark);
        }
        for e in &mut self.enemies {
            e.pass(at, until);
        }
    }

    /// The totals at `end`, part way through a use perhaps. The play-out
    /// lands a use's hits as it begins, which makes no difference to a
    /// rate over whole cycles, but over a short fight counts one hit too
    /// many: a 3 s slam would land 4 times in 10 s. So of the use under
    /// way only the share of its time that has passed counts.
    ///
    /// The other way round for a wait: its time is added once it is over,
    /// so of one under way the part that has passed is counted here.
    /// Without it a fight that ended waiting for a long cooldown said it
    /// had waited for nothing (audit, 2026-12-26).
    fn mark_at(&self, end: f64) -> Mark {
        let mut mark = self.mark();
        if let Some(since) = self.waiting_since {
            mark.waited += (end - since).max(0.0);
        }
        if let Some(u) = &self.under_way {
            let to_come = 1.0 - ((end - u.since) / u.takes).clamp(0.0, 1.0);
            for (total, hit) in mark.hits.iter_mut().zip(&u.hits) {
                *total -= hit * to_come;
            }
            for (total, hit) in mark.pack_hits.iter_mut().zip(&u.pack_hits) {
                *total -= hit * to_come;
            }
        }
        mark
    }

    /// A fresh enemy, at full life with nothing on it (and what the
    /// mechanics put on a new one: the share of poison that builds
    /// Plague).
    /// It stands on spot `spot` of the layout, which may be the tough
    /// one's ([`Rotation::tough`]).
    fn new_target(&mut self, at: Point, spot: usize) -> Target {
        let tough = self
            .tough
            .filter(|(t, _)| *t == spot)
            .map(|(_, times)| times);
        let mut t = Target {
            by_step: vec![0.0; self.steps.len()],
            main_base: vec![0.0; self.steps.len()],
            life: self.life.map(|l| l * tough.unwrap_or(1.0)),
            tough: tough.is_some(),
            opens_at: match tough {
                Some(_) => self.opens_at.tough,
                None => self.opens_at.each,
            },
            at,
            born: self.now,
            id: self.next_id,
            ..Target::default()
        };
        self.next_id += 1;
        for m in &self.mechanics {
            m.fresh(&mut t);
        }
        t
    }

    /// A fresh pack, standing on the layout's spots.
    pub(super) fn fresh_pack(&mut self) -> Vec<Target> {
        self.pack_began = self.now;
        self.pack_starts.push(self.now);
        let spots = self.spots.clone();
        spots
            .into_iter()
            .enumerate()
            .map(|(k, at)| self.new_target(at, k))
            .collect()
    }

    /// The enemies within `radius` metres of `centre`, by their place in
    /// the pack, nearest first; the dead left out.
    pub(super) fn within(&self, centre: Point, radius: f64) -> Vec<usize> {
        let at: Vec<Point> = self.enemies.iter().map(|e| e.at).collect();
        pack_layout::within(&at, centre, radius)
            .into_iter()
            .filter(|&k| self.enemies[k].died.is_none())
            .collect()
    }

    /// The enemies a use of step `i` (numbers `n`) reaches, by their place
    /// in the pack, the main target first.
    ///
    /// On a layout ([`Play::grid`]): those within the skill's radius (PoB's,
    /// [`StepNumbers::radius`]) of the main target, which every step is
    /// aimed at (a strike, the burst it sets off, a trap thrown at it,
    /// Pestilent Volley's knives lodged in it). A skill without an area
    /// reaches its count ([`Step::targets`]: 1 the main target, 0 the
    /// whole pack, N the main target and those nearest it).
    ///
    /// On a stacked pack, by count as before the grid: the first
    /// [`Step::targets`] (a trap the whole pack unless the step says).
    pub(super) fn targets(&self, i: usize, n: &StepNumbers) -> Vec<usize> {
        let step = &self.steps[i];
        if !self.grid {
            let reach = if n.trap && step.targets == 1 {
                self.enemies.len()
            } else {
                self.reach(step.targets)
            };
            return (0..reach).collect();
        }
        let Some(main) = self.enemies.first() else {
            return Vec::new();
        };
        if let Some(r) = n.radius.filter(|r| r.is_finite() && *r > 0.0) {
            // What the mechanics add to its area now (Viper's Bite's
            // serpent, by the enemies it has killed): PoB's radius is the
            // skill's before anything the play-out knows of.
            let more: f64 = self.mechanics.iter().map(|m| m.more_area(i)).sum();
            let r = pack_layout::radius_with_area(r, more);
            let mut got = self.within(main.at, r);
            // The main target first, even with another enemy on its very
            // spot (both at distance 0).
            if let Some(p) = got.iter().position(|&k| k == 0) {
                got.remove(p);
                got.insert(0, 0);
            }
            return got;
        }
        let count = self.reach(step.targets);
        let mut got = self.within(main.at, f64::INFINITY);
        got.retain(|&k| k != 0);
        got.insert(0, 0);
        got.truncate(count);
        got
    }

    /// The enemies that have died go off the pack, each one's death told
    /// to the mechanics (Plague Burst, which can kill more); the next
    /// enemy becomes the main target; a pack all dead is followed by a
    /// fresh one. Deaths are looked for after each use lands and at the
    /// end of each stretch of time ([`Play::pass`]): an enemy its ailments
    /// kill part way through a use bursts at the end of that use (a
    /// fraction of a second late, the same for every rotation).
    fn resolve_deaths(&mut self, now: f64) {
        if self.life.is_none() {
            return;
        }
        while let Some(k) = self.enemies.iter().position(|e| e.died.is_some()) {
            let dead = self.enemies.remove(k);
            self.killed += 1;
            if dead.tough {
                let when = dead.died.unwrap_or(now);
                self.tough_deaths.push((when, when - self.pack_began));
            }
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
                // The next main target is the enemy nearest the player
                // (on a stacked pack all are as near, and the first stays
                // first, as before the grid).
                let at: Vec<Point> = self.enemies.iter().map(|e| e.at).collect();
                if let Some(j) = pack_layout::main_target(&at, |j| self.enemies[j].died.is_none()) {
                    self.enemies.swap(0, j);
                }
                // The next enemy is the main target from now: what it
                // took before counts only for the pack.
                if let Some(next) = self.enemies.first_mut() {
                    next.main_base = next.by_step.clone();
                    next.main_kinds_base = next.by_kind.clone();
                }
            }
            self.each(|m, play| m.died(play, &dead, now));
        }
        if self.enemies.is_empty() {
            self.enemies = self.fresh_pack();
        }
    }

    /// How many enemies `n` (0: the whole pack) comes to.
    pub(super) fn reach(&self, n: u32) -> usize {
        match n as usize {
            0 => self.enemies.len(),
            n => n.min(self.enemies.len()),
        }
    }

    fn wait_until(&mut self, at: f64) {
        if at > self.now {
            self.waiting_since = Some(self.now);
            self.pass(self.now, at);
            self.waiting_since = None;
            self.waited += at - self.now;
            self.now = at;
        }
    }

    /// Step `i` is used now.
    pub(super) fn use_step(&mut self, i: usize) {
        let step = &self.steps[i];
        // Before a use that takes time, what a mechanic costs first (a
        // weapon swap, when the step's skill is in the other set: a
        // triggered step is used with whatever is in hand). That time
        // passes like a use's, the enemies' ailments ticking on.
        if !step.free {
            let mut t = 0.0;
            self.each(|m, play| t += m.before_use(play, i));
            if t > 0.0 {
                let now = self.now;
                self.pass(now, now + t);
                self.now += t;
            }
        }
        let answer = &self.numbers[i];
        let now = self.now;
        // The totals before it, to know what its own hits came to: only a
        // fight asks ([`Play::mark_at`]), so nothing is copied otherwise.
        let before = (!self.ends.is_empty()).then(|| (self.hits.clone(), self.pack_hits.clone()));
        self.uses_made += 1;
        let (settings, poisoned) = self.settings_for(i, now, None);
        let ambushing = settings.get(AMBUSHING) == Some(&serde_json::Value::Bool(true));
        let n = answer.closest(&settings);
        self.uses[i] += 1;
        // A mechanic may hold the use back to land later (a trap thrown
        // in Stealth goes off when Stealth ends).
        let mut held = false;
        self.each(|m, play| held |= m.holds(play, i, n));
        // What a use held back is worked out under is what it lands under
        // ([`Play::set_off`]): a trap thrown in Stealth isn't Stealth's.
        if !held {
            self.used_as(i, &settings, poisoned);
        }
        let others = self.others_numbers(i, n, &settings);
        let mut u = Use {
            step: i,
            numbers: n,
            others,
            now,
            ambushing,
            poisoned,
            turned: 0.0,
            heavy: 0.0,
            early: step.necrotic && !step.free,
        };
        if !held {
            // Its hit lands with Stealth already ended when it is an
            // attack that ends it: what it kills, it kills out of Stealth.
            self.ending_stealth = !step.free && !n.keeps_stealth;
            (u.turned, u.heavy) = self.land(&u);
            self.resolve_deaths(now);
            self.ending_stealth = false;
        }
        if let Some(cd) = n.cooldown.filter(|c| *c > 0.0) {
            self.spend_use(step, n, cd, now);
        }
        self.each(|m, play| m.used(play, &u));
        let t = use_time(n, step);
        self.after_use(step, now, n.keeps_stealth);
        if !held {
            self.trigger(&u);
            self.resolve_deaths(now);
        }
        // Uses held back that land now (this use ended Stealth: the traps
        // thrown in it go off, after its own hit).
        let mut released = Vec::new();
        self.each(|m, play| released.extend(m.released(play)));
        for (j, order) in released {
            self.set_off(j, order);
        }
        // Not for a triggered use (it takes no time): one that happens
        // while another use's time passes leaves that one under way.
        if let Some((hits, pack_hits)) = before.filter(|_| t > 0.0) {
            let since = |now: &[f64], was: Vec<f64>| -> Vec<f64> {
                now.iter().zip(was).map(|(n, w)| n - w).collect()
            };
            self.under_way = Some(UnderWay {
                since: now,
                takes: t,
                hits: since(&self.hits, hits),
                pack_hits: since(&self.pack_hits, pack_hits),
            });
            self.pass(now, now + t);
            self.under_way = None;
        } else {
            self.pass(now, now + t);
        }
        self.now += t;
    }

    /// The settings step `i` is used under now (what earlier steps left,
    /// what the mechanics add: an ailment lately, a projectile hit lately,
    /// a crit lately, the Darkness; the main target Poisoned), noted as
    /// missing if PoB hasn't worked them out; and whether the main target
    /// is Poisoned.
    /// `order`: its place among the traps breaking Stealth sets off
    /// ([`TRAP_ORDER`]); none: it isn't one.
    fn settings_for(&mut self, i: usize, now: f64, order: Option<usize>) -> (Settings, bool) {
        let step = &self.steps[i];
        let poisoned = self.enemies[0].poisoned(now);
        let mut lately: Vec<&'static str> = Vec::new();
        for m in &self.mechanics {
            m.conditions(now, &mut lately);
        }
        let mut on = self.active();
        // Parried is the enemy's own: gone with the one that was hit.
        if on.contains(&PARRIED) && !self.parried_now(0) {
            on.retain(|s| *s != PARRIED);
        }
        on.extend(lately.iter().copied());
        let mut settings = step.settings_with(&on, poisoned);
        // The Poisons on the main target before this use lands its own (a
        // hit can't count the poison it is about to inflict), unless the
        // step was given a number by hand. By the settings' own "enemy
        // Poisoned", which the step may have fixed whatever was played out.
        // Another enemy of the pack may have fewer: every enemy a use
        // reaches takes the main target's, as it does "enemy Poisoned".
        if !step.settings.contains_key(POISONS_ON_ENEMY) {
            let told = settings.get(ENEMY_POISONED) == Some(&serde_json::Value::Bool(true));
            settings.insert(
                POISONS_ON_ENEMY.into(),
                poisons_told(self.enemies[0].poisons(), told).into(),
            );
        }
        self.each(|m, play| m.settings(play, i, now, &lately, &mut settings));
        // An Opening Blow by the main target's life, unless the step or
        // an earlier one says it is one ("then Opening Blow": set by hand
        // before the rotation could tell, 2026-12-22).
        if self.enemies[0].opens() {
            settings.insert(OPENING_BLOW.into(), true.into());
        }
        if let Some(k) = order.filter(|k| (1..=TRAP_ORDER_MAX).contains(k)) {
            settings.insert(TRAP_ORDER.into(), k.into());
        }
        self.want(i, &settings);
        (settings, poisoned)
    }

    /// Notes `settings` for step `i` as missing if PoB hasn't worked them
    /// out.
    fn want(&mut self, i: usize, settings: &Settings) {
        if self.numbers[i].under(settings).is_none()
            && !self.missing.iter().any(|(at, s)| *at == i && s == settings)
        {
            self.missing.push((i, settings.clone()));
        }
    }

    /// PoB's numbers for the enemies step `i`'s use reaches that differ
    /// from the main target in what counts per enemy ([`Standing`]: one
    /// still whole beside a main target half dead, one an Engage didn't
    /// touch): the use's `settings` with those conditions turned. Empty
    /// when every enemy reached is as the main target is, so a rotation on
    /// one target never asks PoB for a second set.
    fn others_numbers(&mut self, i: usize, n: &StepNumbers, settings: &Settings) -> Others<'a> {
        let mut others = Others::default();
        if self.enemies.len() < 2 {
            return others;
        }
        // What the settings say otherwise than the main target is was set
        // by hand.
        let on = |name: &str| settings.get(name) == Some(&serde_json::Value::Bool(true));
        let opens = on(OPENING_BLOW);
        if self.life.is_none() || opens != self.enemies[0].opens() {
            others.opens = Some(opens);
        }
        if self.steps[i].settings.contains_key(PARRIED) {
            others.parried = Some(on(PARRIED));
        }
        let main = others.standing(self, 0);
        let targets = self.targets(i, n);
        for k in targets {
            let s = others.standing(self, k);
            if s == main || others.of(s).is_some() {
                continue;
            }
            let mut turned = settings.clone();
            if s.opens != main.opens {
                turned.insert(OPENING_BLOW.into(), s.opens.into());
            }
            if s.parried {
                turned.insert(PARRIED.into(), true.into());
            } else if main.parried {
                turned.remove(PARRIED);
            }
            self.want(i, &turned);
            let answers: &'a [StepAnswer] = self.numbers;
            others.numbers[Others::at(s)] = Some(answers[i].closest(&turned));
        }
        others
    }

    /// What use `u` does to the enemies: its hit, what the mechanics do
    /// first (the poison spread, an Empowered Bite's burst), its
    /// ailments, poison turned Necrotic, then what the mechanics do with
    /// it (Impales, Glory). Returns the Necrotic Poison damage turned on
    /// the main target, and the poison damage still to come on it after
    /// ([`Use::heavy`]).
    fn land(&mut self, u: &Use<'_>) -> (f64, f64) {
        let (i, n, now) = (u.step, u.numbers, u.now);
        let step = &self.steps[i];
        // A trap goes off in an area (Shrapnel Trap's shards 1.8 m, Poison
        // Trap's cloud 1.6 m and growing), as every skill with an area
        // does: see Play::targets.
        let first = self.targets(i, n);
        let ids: Vec<u64> = first.iter().map(|&k| self.enemies[k].id).collect();
        // Each enemy takes the numbers for its own standing (an Opening
        // Blow, Parried), judged before anything of this use lands on it
        // (its hit, or a burst that comes with it).
        let own: Vec<(u64, &StepNumbers)> = first
            .iter()
            .filter_map(|&k| {
                let s = u.others.standing(self, k);
                Some((self.enemies[k].id, u.others.of(s)?))
            })
            .collect();
        let numbers_for = |id: u64| {
            own.iter()
                .find(|(e, _)| *e == id)
                .map_or(n, |(_, theirs)| *theirs)
        };
        let hit_of = |n: &StepNumbers| n.hit.unwrap_or(0.0).max(0.0);
        self.hits[i] += hit_of(n);
        self.pack_hits[i] += ids.iter().map(|&id| hit_of(numbers_for(id))).sum::<f64>();
        self.reached[i] += first.len() as f64;
        self.opened[i] += first.iter().filter(|&&k| self.enemies[k].opens()).count() as f64;
        let fires = self.hook(|m, play| m.hit(play, u));
        self.fire(fires);
        // A burst may have killed some of the pack (when enemies die):
        // what's left is what this use reaches. On a layout, the same
        // enemies as before, where they now are in the pack; on a stacked
        // pack, the first as many as are left, as before the grid.
        let targets: Vec<usize> = if self.grid {
            ids.iter()
                .filter_map(|id| self.enemies.iter().position(|e| e.id == *id))
                .collect()
        } else {
            (0..first.len().min(self.enemies.len())).collect()
        };
        // The Necrotic Poison damage this use turned on the main target
        // (the one it stabs): what lures Viper's Bite's serpent.
        let mut turned = 0.0;
        // How heavily Poisoned the main target is once this use's poisons
        // and its turn have landed (Use::heavy). Taken here, before the
        // deaths are looked at: a Bite whose own hit kills the target it
        // stabs still lures the serpent (the stab is what lures it), which
        // then bites the enemies around. Read after the deaths (as first
        // written, 2026-12-21), a loose pack whose enemies die fast lost
        // nearly every serpent: Ches's pack took 10.2 s, not 6.3 s.
        let mut heavy = 0.0;
        let mut main_chance = 0.0;
        let mut poisons = 0.0;
        // Damage the mechanics add to the hit on each enemy, before its
        // ailments, which it raises (the Impales it Extracts).
        let mut added = vec![0.0; targets.len()];
        self.each(|m, play| {
            for (sum, more) in added.iter_mut().zip(m.adds(play, u, &targets)) {
                *sum += more;
            }
        });
        for (&k, &added) in targets.iter().zip(&added) {
            let e = &mut self.enemies[k];
            // An enemy that died earlier in this use (its own hit, a
            // burst) takes nothing more.
            if e.died.is_some() {
                continue;
            }
            let n = numbers_for(e.id);
            e.take_hit_by(hit_of(n), now, Some(i));
            let inflicted = e.inflict(n, added, i, now);
            poisons += inflicted.poisons;
            if k == 0 {
                main_chance = inflicted.chance;
            }
            if step.necrotic {
                let t = e.turn_necrotic(now);
                if k == 0 {
                    turned = t;
                }
            }
            if k == 0 {
                heavy = e.poison_to_come(now);
            }
        }
        // Parried by this use: only the enemies it hit ([`PARRIED`]); how
        // long is told by the condition it leaves, unless in seconds.
        if let Some(e) = step.effects.iter().find(|e| e.setting == PARRIED) {
            let until = match e.lasts {
                Lasts::Seconds(s) => now + s,
                _ => f64::INFINITY,
            };
            for &k in &targets {
                self.enemies[k].parried = until;
            }
        }
        let landing = Landing {
            targets,
            main_chance,
            poisons,
        };
        self.each(|m, play| m.landed(play, u, &landing));
        (turned, heavy)
    }

    /// A use held back (a trap thrown in Stealth) lands now, under the
    /// settings now (no longer Ambushing), and what it triggers comes
    /// with it.
    fn set_off(&mut self, i: usize, order: Option<usize>) {
        let now = self.now;
        let (settings, poisoned) = self.settings_for(i, now, order);
        self.used_as(i, &settings, poisoned);
        let n = self.numbers[i].closest(&settings);
        let step = &self.steps[i];
        let others = self.others_numbers(i, n, &settings);
        let mut u = Use {
            step: i,
            numbers: n,
            others,
            now,
            ambushing: false,
            poisoned,
            turned: 0.0,
            heavy: 0.0,
            early: step.necrotic && !step.free,
        };
        (u.turned, u.heavy) = self.land(&u);
        self.resolve_deaths(now);
        self.trigger(&u);
        self.resolve_deaths(now);
    }

    /// Notes that a use of step `i` landed under `settings`, for what the
    /// outcome says of the step.
    fn used_as(&mut self, i: usize, settings: &Settings, poisoned: bool) {
        let key = serde_json::to_string(settings).unwrap_or_default();
        self.used_under[i]
            .entry(key)
            .or_insert_with(|| (0, settings.clone()))
            .0 += 1;
        if poisoned {
            self.poisoned_uses[i] += 1;
        }
    }

    /// One of the stored uses of `step`'s skill is spent at `now`: the
    /// soonest up goes, and its cooldown starts once the uses already
    /// coming back are back (they come back one at a time, as PoE2's
    /// cooldowns with stored uses do: four Shrapnel Traps thrown at once
    /// are all back 4 cooldowns later, not one).
    pub(super) fn spend_use(&mut self, step: &Step, n: &StepNumbers, cd: f64, now: f64) {
        let stored = stored_uses(n);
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

    /// What use `u` triggers, used at once (Empowered attacks after an
    /// Ambush, hits when a cooldown is up, a serpent lured), or scheduled
    /// (a gas cloud's uses). A use that was itself triggered triggers
    /// nothing.
    fn trigger(&mut self, u: &Use<'_>) {
        if self.triggered.iter().any(|t| t.step == u.step) {
            return;
        }
        let fires = self.hook(|m, play| m.triggers(play, u));
        self.fire(fires);
    }

    /// Step `i` comes next: while its cooldown runs, the filler step is
    /// used (if it takes time and is itself ready), else the time waits.
    fn next(&mut self, i: usize, filler: Option<usize>) {
        self.until_ready(i, filler);
        // Still held back (short of Glory, and nothing filled it): the
        // step is left out this time, as a player can't use it, and the
        // rotation goes on.
        if self.held_back(i) {
            self.each(|m, play| {
                if m.holds_back(play, i) {
                    m.left_out(i);
                }
            });
            return;
        }
        self.use_step(i);
    }

    /// The filler to use now while step `i` waits: the one for an enemy
    /// that isn't Poisoned if there is one and the enemy isn't, else the
    /// filler; one that is step `i`'s own skill, or takes no time, isn't.
    fn filler_now(&mut self, i: usize, filler: Option<usize>) -> Option<usize> {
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
    fn until_ready(&mut self, i: usize, filler: Option<usize>) {
        // The filler also builds Glory for a step short of it, but only
        // while it does (it may build none) and at most so many uses: a
        // step whose Glory never comes is then left out (see next).
        let mut fills = 0;
        // "Ready" within a nanosecond: times are sums of floats, so a
        // cooldown an exact multiple of the filler's use time (6 s, ten
        // 0.6 s uses) came out a hair short and an eleventh use went in
        // (audit 2026-12-18). A real gap is never that small.
        const TICK: f64 = 1e-9;
        while (self.ready_at(i) > self.now + TICK || self.held_back(i)) && fills < 1000 {
            // Picked again before every use: the poison on the enemy
            // decides between the two fillers, and it comes and goes.
            let Some(f) = self.filler_now(i, filler) else {
                break;
            };
            if self.held_back(f) {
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
            let had = self.readiness(i);
            let waiting = self.ready_at(i) > self.now;
            self.use_step(f);
            fills += 1;
            // Under the settings it was used with, it took no time (PoB
            // had none for them): it fills nothing, the rest is waited out.
            if self.now <= before {
                break;
            }
            // Used only to make step i usable (its Glory), and it brought
            // it no nearer: stop.
            if !waiting && self.readiness(i) <= had + 1e-12 {
                break;
            }
        }
        let at = self.ready_at(i);
        // A hair's wait (float rounding, as above) isn't a wait.
        if at > self.now + 1e-9 {
            self.wait_until(at);
        }
    }

    fn mark(&self) -> Mark {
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
            uses: self.uses.iter().map(|&n| f64::from(n)).collect(),
            poisoned: self.poisoned_uses.iter().map(|&n| f64::from(n)).collect(),
            waited: self.waited,
            killed: self.killed as f64
                + self
                    .enemies
                    .iter()
                    .filter_map(|e| e.life.map(|l| (e.taken / l).clamp(0.0, 1.0)))
                    .sum::<f64>(),
        }
    }
}

/// Seconds of play by which the ailments have long settled on an enemy
/// that never dies.
const SETTLED: f64 = 90.0;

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
        Layout::from_pack(pack),
        triggered,
        None,
    )
}

/// [`simulate`] with the enemies standing on `layout` instead of a pack
/// on one spot.
pub fn simulate_on(
    steps: &[Step],
    numbers: &[StepAnswer],
    cycle: usize,
    filler: Option<usize>,
    layout: Layout,
) -> Result<RotationResult, String> {
    simulate_all(steps, numbers, cycle, filler, None, layout, &[], None)
}

/// `rotation` played out ([`Rotation::played_with`] gives `played`) with
/// PoB's numbers `known`: its pack, and its enemies dying when it says
/// so ([`Rotation::kills`]), at a range of lives around its own or PoB's,
/// the outcomes made one ([`super::lives`] says why).
pub fn simulate_rotation(
    rotation: &Rotation,
    played: &Played,
    known: &[StepAnswer],
) -> Result<RotationResult, String> {
    let at = |life: Option<f64>, length: Length| {
        simulate_enemies(
            &played.steps,
            known,
            rotation.steps.len(),
            played.filler,
            played.filler_unpoisoned,
            rotation.layout(),
            &played.triggered,
            life,
            rotation.tough_given(),
            rotation.enemy,
            length,
            // By the rotation asked about, not by `played`: the same
            // answers serve for it without its opener and in the long run
            // (RotationWorked::from_known).
            rotation.opener_given().map_or(&[], |_| &played.opener),
        )
    };
    if !rotation.kills {
        // Life changes nothing on an enemy that never dies.
        return at(None, rotation.length());
    }
    let life = rotation
        .life_given()
        .or_else(|| {
            known
                .iter()
                .flat_map(|a| &a.variants)
                .find_map(|v| v.enemy_life)
                .filter(|l| l.is_finite() && *l > 0.0)
        })
        .ok_or("the enemies die, but no life is given for them and Path of Building has none")?;
    over_lives(life, |life, seconds| {
        at(Some(life), Length::Settled(seconds))
    })
}

/// [`simulate_fillers`], the enemies dying at `life` each (none: never).
#[allow(clippy::too_many_arguments)]
pub(super) fn simulate_all(
    steps: &[Step],
    numbers: &[StepAnswer],
    cycle: usize,
    filler: Option<usize>,
    filler_unpoisoned: Option<usize>,
    layout: Layout,
    triggered: &[Triggered],
    life: Option<f64>,
) -> Result<RotationResult, String> {
    simulate_enemies(
        steps,
        numbers,
        cycle,
        filler,
        filler_unpoisoned,
        layout,
        triggered,
        life,
        None,
        None,
        Length::Settled(SETTLED),
        &[],
    )
}

/// [`simulate_all`], one enemy of each pack `tough` times as hard to kill
/// ([`Rotation::tough`]; only counts with a `life`). Kept apart so the
/// many callers that never have a tough enemy (the tests, the skills used
/// alone) keep their arguments. Played for `length`, the steps `opener`
/// used before it begins ([`Play::open`]).
#[allow(clippy::too_many_arguments)]
pub(super) fn simulate_enemies(
    steps: &[Step],
    numbers: &[StepAnswer],
    cycle: usize,
    filler: Option<usize>,
    filler_unpoisoned: Option<usize>,
    layout: Layout,
    triggered: &[Triggered],
    life: Option<f64>,
    tough: Option<f64>,
    enemy: Option<Enemy>,
    length: Length,
    opener: &[usize],
) -> Result<RotationResult, String> {
    let triggered: Vec<Triggered> = triggered
        .iter()
        .filter(|t| t.step >= cycle && t.step < steps.len())
        .cloned()
        .collect();
    let triggered = triggered.as_slice();
    let pack = layout.count().clamp(1, PACK_MAX as usize);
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

    // Plague Burst's step, if the build has Bursting Plague: its uses
    // are the bursts, and its hit on the result is its average burst.
    let burst = triggered
        .iter()
        .find(|t| t.kind == TriggerKind::OnDeath)
        .map(|t| t.step);
    let life = life.filter(|l| l.is_finite() && *l > 0.0);
    // A real layout: steps reach by their areas. Not a pack on one spot
    // (reached by count, as before the grid), nor one enemy.
    let grid = !matches!(layout.preset, Preset::Stacked { .. }) && layout.count() > 1;
    let mut play = Play {
        steps,
        numbers,
        enemies: Vec::new(),
        hits: vec![0.0; steps.len()],
        pack_hits: vec![0.0; steps.len()],
        uses: vec![0; steps.len()],
        poisoned_uses: vec![0; steps.len()],
        reached: vec![0.0; steps.len()],
        opened: vec![0.0; steps.len()],
        opens_at: Thresholds::new(enemy, layout.preset),
        ready: BTreeMap::new(),
        now: 0.0,
        waited: 0.0,
        left: Vec::new(),
        uses_made: 0,
        missing: Vec::new(),
        used_under: vec![BTreeMap::new(); steps.len()],
        triggered,
        later: Vec::new(),
        filler_unpoisoned,
        life,
        // The tough one stands where the main target of a fresh pack
        // does (nearest the player): the enemy struck first, and on
        // "Boss + adds" the boss.
        tough: pack_layout::main_target(&layout.enemies(), |_| true)
            .zip(tough.filter(|t| life.is_some() && t.is_finite() && *t > 1.0)),
        pack_began: 0.0,
        tough_deaths: Vec::new(),
        pack_starts: Vec::new(),
        spots: layout.enemies(),
        grid,
        next_id: 0,
        dead_by_step: vec![0.0; steps.len()],
        dead_main_by_step: vec![0.0; steps.len()],
        dead_main_kinds: BTreeMap::new(),
        killed: 0,
        mechanics: mechanics::build(steps, numbers, triggered),
        ending_stealth: false,
        ends: match length {
            Length::Fight(seconds) => fight_ends(seconds).into(),
            Length::Settled(_) => Default::default(),
        },
        at_ends: Vec::new(),
        under_way: None,
        waiting_since: None,
        opener_notes: Vec::new(),
    };
    play.enemies = play.fresh_pack();
    // Cycles: until the ailments have long settled (`seconds`, and at
    // least 6), measured over the second half.
    let mut cycle_starts = vec![0.0];
    let mut marks: Vec<Mark> = vec![play.mark()];
    // After the first mark, so its traps count in the fight.
    if !opener.is_empty() {
        play.open(opener);
    }
    let mut first_cycle_damage = 0.0;
    let mut end_poisons = (0.0, 0.0);
    let mut cycles = 0;
    // A cycle starts when its first step is used: the wait for that
    // step's cooldown (or the filler) belongs to the cycle before.
    // A tough enemy (Rotation::tough) can outlast that: played on until
    // two whole packs have died (three fresh packs stood; at most half an
    // hour of play), so its death is timed and a pack's time measured
    // whole. Without this a boss needing minutes was reported as never
    // dying, and its adds' deaths alone made "a pack every 749 s" (found
    // on Ches's PC, 2026-12-21, at 5x a stand-in build's life).
    let tough_pending =
        |play: &Play| play.tough.is_some() && play.pack_starts.len() < 3 && play.now < 1800.0;
    // A fight is played until its last end, however many cycles of a quick
    // skill that takes: its numbers are read at those ends, not by cycles.
    let goes_on = |play: &Play, cycles: usize| match length {
        Length::Fight(_) => !play.ends.is_empty() && cycles < 100_000,
        Length::Settled(seconds) => {
            (cycles < 6 || play.now < seconds || tough_pending(play)) && cycles < 1000
        }
    };
    while goes_on(&play, cycles) {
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
    // What's measured: from one mark to another, `span` seconds apart,
    // `measured` cycles long.
    let settled = cycles / 2;
    let at_ends = Mark::average(&play.at_ends).filter(|_| play.ends.is_empty());
    let (began, ended, from, span) = match length {
        Length::Settled(_) => (
            &marks[settled],
            &marks[cycles],
            cycle_starts[settled],
            cycle_starts[cycles] - cycle_starts[settled],
        ),
        // The whole fight, the ramp-up with it. Its ends never came:
        // nothing takes any time.
        Length::Fight(seconds) => match &at_ends {
            Some(ended) => (&marks[0], ended, 0.0, seconds),
            None => return Err("the rotation takes no time".into()),
        },
    };
    if span <= 0.0 {
        return Err("the rotation takes no time".into());
    }
    let measured = match length {
        Length::Settled(_) => (cycles - settled) as f64,
        Length::Fight(_) => span * cycles as f64 / cycle_starts[cycles],
    };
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
    } = ended;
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
    } = began;
    let mut result = RotationResult {
        pack: pack as u32,
        layout: grid.then_some(layout),
        cycle_seconds: span / measured,
        waiting: (w1 - w0) / measured,
        first_cycle_dps: first_cycle_damage / cycle_starts[1].max(1e-9),
        poisons_at_end: end_poisons,
        fight: match length {
            Length::Fight(seconds) => Some(FightResult {
                seconds,
                long_dps: None,
                no_opener_dps: None,
            }),
            Length::Settled(_) => None,
        },
        ..RotationResult::default()
    };
    for (kind, total) in k1 {
        let d = (total - k0.get(kind).copied().unwrap_or(0.0)) / span;
        if d > 1e-9 {
            result.ailment_dps.insert(kind.clone(), d);
        }
    }
    for (i, (step, answer)) in steps.iter().zip(numbers).enumerate() {
        let used = u1[i] - u0[i];
        let share = if used > 0.0 {
            (p1[i] - p0[i]) / used
        } else {
            0.0
        };
        let (most, mut conditions) = match play.used_under[i].values().max_by_key(|(n, _)| *n) {
            Some((_, settings)) => (
                answer.closest(settings),
                settings
                    .iter()
                    .filter(|(_, v)| **v == serde_json::Value::Bool(true))
                    // The kind of enemy is the rotation's, the same on
                    // every step: said once with the fight, not per step.
                    .filter(|(k, _)| k.as_str() != ENEMY_IS_RARE)
                    // Told below, by how many of the enemies hit.
                    .filter(|(k, _)| k.as_str() != OPENING_BLOW || play.opened[i] <= 0.0)
                    .map(|(k, _)| setting_label(k))
                    .collect::<Vec<_>>(),
            ),
            None => (&answer.variants[0], Vec::new()),
        };
        // An Opening Blow depends on each enemy's life, so "yes" or "no"
        // would be wrong for most steps: the share of the hits that were.
        match (100.0 * play.opened[i] / play.reached[i].max(1.0)).round() {
            p if p >= 100.0 => conditions.push(setting_label(OPENING_BLOW)),
            p if p >= 1.0 => conditions.push(format!("Opening Blow on {p:.0}% of enemies hit")),
            _ => {}
        }
        for m in &play.mechanics {
            conditions.extend(m.step_notes(&play.used_under[i]));
        }
        if i >= cycle && u1[i] == u0[i] {
            continue;
        }
        let by_itself = triggered.iter().find(|t| t.step == i);
        // A name's count is all of them thrown, though a fight's "uses" are
        // by the cycle.
        let before = opener.iter().filter(|&&j| j == i).count();
        let r = StepResult {
            place: i,
            before_fight: before as u32,
            label: match by_itself {
                Some(t) => format!("{} ({})", step.skill, t.kind.label(&t.by)),
                None if before > 0 => format!("{} x{before}, before the fight", step.skill),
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
                (h1[i] - h0[i]) / used
            } else {
                most.hit.unwrap_or(0.0)
            },
            hit_dps: (h1[i] - h0[i]) / span,
            ailment_dps: (a1[i] - a0[i]) / span,
            poisoned_share: share,
            uses_per_cycle: used / measured,
            pack_dps: (ph1[i] - ph0[i] + pa1[i] - pa0[i]) / span,
            conditions,
            reached: play.reached[i] / play.uses[i].max(1) as f64,
            radius: most.radius,
        };
        result.hit_dps += r.hit_dps;
        result.pack_dps += r.pack_dps;
        result.steps.push(r);
    }
    result.dps = result.hit_dps + result.ailment_dps.values().sum::<f64>();
    if let Some(life) = play.life {
        let killed = kill1 - kill0;
        let packs = killed / pack as f64;
        // The tough ones that died in the measured stretch: their
        // average time from their pack standing fresh. One that died
        // before it began belongs to the ramp-up, as the DPS's does.
        let mut tough_times: Vec<f64> = play
            .tough_deaths
            .iter()
            .filter(|(when, _)| *when >= from)
            .map(|(_, took)| *took)
            .collect();
        // A boss needing minutes may die only before the measured half:
        // every death then (its time is its own, not a rate over the
        // window, so the ramp-up hardly matters to it).
        if tough_times.is_empty() {
            tough_times = play.tough_deaths.iter().map(|(_, took)| *took).collect();
        }
        // With a tough one, a pack's time is from one fresh pack to the
        // next, whole: the smoothed count below weighs every enemy alike,
        // so a boss five times as tough counted as one add, and a window
        // holding the boss's death and a few adds' read as a fraction of
        // a pack.
        // The first pack left out when there are others: it started with
        // the play-out, a use's landing out of step with the ones after.
        let mut whole_packs: Vec<f64> = play.pack_starts.windows(2).map(|w| w[1] - w[0]).collect();
        if whole_packs.len() > 1 {
            whole_packs.remove(0);
        }
        result.kills = Some(Kills {
            life,
            lives: None,
            killed_per_second: killed / span,
            // With a tough one that never died, no pack was cleared: the
            // adds' deaths alone would read as a (slow) pack.
            pack_seconds: if play.tough.is_some() {
                (!whole_packs.is_empty())
                    .then(|| whole_packs.iter().sum::<f64>() / whole_packs.len() as f64)
            } else {
                (packs > 0.0).then_some(span / packs)
            },
            bursts_per_pack: (packs > 0.0).then(|| match burst {
                Some(b) => (u1[b] - u0[b]) / packs,
                None => 0.0,
            }),
            tough_life: play.tough.map(|(_, t)| life * t),
            tough_seconds: (!tough_times.is_empty())
                .then(|| tough_times.iter().sum::<f64>() / tough_times.len() as f64),
        });
        if killed <= 0.0 {
            result.notes.push(format!(
                "No enemy died in {span:.0} s: each has {} life.",
                crate::pob::dps_number(life)
            ));
        }
    }
    result.missing = std::mem::take(&mut play.missing);
    if result.waiting > 0.05 {
        result.notes.push(format!(
            "Each cycle waits {:.1} s for a cooldown: a step to use meanwhile would add damage.",
            result.waiting
        ));
    }
    // What the mechanics have to say (weapon swaps' time, traps held in
    // Stealth, Glory a step lacked, Plague Burst without deaths).
    for m in &play.mechanics {
        m.notes(&play, cycles, &mut result.notes);
    }
    result.notes.append(&mut play.opener_notes);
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

impl Rotation {
    /// How long it's played out when its enemies never die.
    fn length(&self) -> Length {
        self.fight_given()
            .map_or(Length::Settled(SETTLED), Length::Fight)
    }
}

/// Steps of one skill share its cooldown.
pub(super) fn step_key(step: &Step) -> String {
    step.skill.clone()
}

/// Each step's skill used alone, over and over: its damage per second as
/// the same timeline has it, to set beside the rotation's: over the same
/// `fight` when the rotation has one ([`Rotation::fight_given`]).
pub fn alone(
    steps: &[Step],
    numbers: &[StepAnswer],
    layout: Layout,
    fight: Option<f64>,
) -> Vec<(String, f64, f64)> {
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
        if let Ok(r) = simulate_enemies(
            std::slice::from_ref(&one),
            std::slice::from_ref(answer),
            1,
            None,
            None,
            layout,
            &[],
            None,
            None,
            None,
            fight.map_or(Length::Settled(SETTLED), Length::Fight),
            &[],
        ) {
            out.push((step.skill.clone(), r.dps, r.pack_dps));
        }
    }
    out
}
