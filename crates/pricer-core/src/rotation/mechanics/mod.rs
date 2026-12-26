//! The game mechanics the rotation plays out, each one a plug-in to the
//! play-out ([`Play`]).
//!
//! Until 2026-12-20 every mechanic (Darkness, Glory, Impale, traps,
//! weapon swaps, Empowered attacks, crits lately, Plague...) was a few
//! fields on `Play` and a branch in its two long functions, so adding
//! one meant editing the core in several places, and each new one made
//! the core harder to follow. Ches asked (same day, while the 2D pack
//! layout was being planned) for each mechanic to be "this modular
//! plug-in": its own module, its own state, joined to the play-out only
//! through the hooks of [`Mechanic`].
//!
//! The core ([`Play`]) still owns what every mechanic shares: time, the
//! steps' cooldowns, the enemies and the ailments on them (poison, its
//! limit, Necrotic), the conditions steps leave, deaths, and the damage
//! totals. A mechanic keeps its own state (a Darkness pool, Glory pools,
//! traps waiting for Stealth to end) and is called at fixed moments of a
//! use; it may read and change the core, but never uses a step itself:
//! a hook that wants steps used returns them ([`Fire`]) and the core
//! uses them once every mechanic has had its turn. That keeps the order
//! of things the same whatever mechanics are present, and lets the core
//! lend itself to one mechanic at a time (the mechanics are taken out of
//! `Play` while their hooks run, so a hook can't reach the others: what
//! one needs of another goes through the core, as Darkness's regeneration
//! "while you've crit recently" reads the Crit Recently condition the
//! [`recently`] mechanic put on the use's settings).
//!
//! The order of [`build`]'s list is the order the hooks run in, and it
//! matters where two mechanics act at the same moment: Pestilent Volley's
//! gas spreads the main target's poison before an Empowered Bite's burst
//! lands a new one ([`gas_cloud`] before [`empowered`]), as it did before
//! the split.
//!
//! Adding a mechanic: a module here with a struct implementing
//! [`Mechanic`] (only the hooks it needs: every hook does nothing by
//! default), and a line in [`build`] that adds it when the rotation's
//! steps have something for it to do (a rotation without Glory skills
//! runs no Glory hooks at all, which keeps the optimizer's many
//! play-outs cheap).

use std::collections::BTreeMap;

use super::play::Others;
use super::play::{Play, use_time};
use super::target::Target;
use super::*;

mod cloud_vipers;
mod combo;
mod darkness;
mod empowered;
mod gas_cloud;
mod glory;
mod herald;
mod impale;
mod on_hit;
mod plague;
mod rage;
mod recently;
mod serpent;
mod shroud_reset;
mod stances;
mod storm;
mod traps;
mod warcry;
mod weapon_swap;
mod whispers;
mod withered;

/// A step a mechanic wants used now, by itself (a triggered skill): its
/// number among the played steps, and how many times. `order` is where
/// the trigger stands in the rotation's list of triggered steps: the
/// core uses what every mechanic asked for in that order, as the
/// triggers were used before they were split into mechanics (all of a
/// use's triggers in the list's order, whichever kind each is).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Fire {
    pub(super) order: usize,
    pub(super) step: usize,
    pub(super) times: u32,
}

/// One use of a step, as the hooks after its landing see it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Use<'n> {
    /// The step's number among the played steps.
    pub(super) step: usize,
    /// PoB's numbers for it under the settings it was used with.
    pub(super) numbers: &'n StepNumbers,
    /// PoB's numbers for the enemies it reaches that differ from the main
    /// target in what counts per enemy ([`super::play::Standing`]: an
    /// Opening Blow, Parried), by that; none for those that don't. Only
    /// the core's landing uses them: what a mechanic takes from a use (its
    /// Impales, its Glory) goes by the main target's.
    pub(super) others: Others<'n>,
    pub(super) now: f64,
    /// It was used Ambushing.
    pub(super) ambushing: bool,
    /// The main target was Poisoned as it was used.
    pub(super) poisoned: bool,
    /// The Necrotic Poison damage it turned on the main target (Viper's
    /// Bite): what lures the serpent.
    pub(super) turned: f64,
    /// The poison damage still to come on the main target once the use
    /// landed (its turn included: [`Target::poison_to_come`]): how heavily
    /// Poisoned it is, which lures Viper's Bite's serpent.
    pub(super) heavy: f64,
    /// It turns poison Necrotic and takes time (not triggered): its
    /// Empowered burst was used with its hit, before the turn
    /// ([`empowered`]), and not again after it.
    pub(super) early: bool,
}

/// What a use's hit and ailments reached.
#[derive(Debug, Clone)]
pub(super) struct Landing {
    /// The enemies, by their place in the pack, the main target (0) first
    /// when it was reached.
    pub(super) targets: Vec<usize>,
    /// The chance it landed an ailment on the main target.
    pub(super) main_chance: f64,
    /// The Poisons it inflicted, on average, over every enemy it reached
    /// ([`Inflicted::poisons`]).
    pub(super) poisons: f64,
}

/// A game mechanic, joined to the play-out by these hooks. Each does
/// nothing unless the mechanic says otherwise. See the module's text for
/// the rules every hook keeps.
pub(super) trait Mechanic {
    /// Before a use that takes time (not a triggered one): seconds it
    /// costs first, which pass before the use (a weapon swap).
    fn before_use(&mut self, _play: &Play<'_>, _step: usize) -> f64 {
        0.0
    }

    /// Conditions on for a use at `now` from what the rotation did lately
    /// (an ailment inflicted, a crit, a projectile hit), added to those
    /// earlier steps left.
    fn conditions(&self, _now: f64, _on: &mut Vec<&'static str>) {}

    /// The use's settings, once every condition is on them: a mechanic
    /// may change them (Darkness: Dark Torture's ambush, the Darkness
    /// expended).
    /// `lately` is what [`Mechanic::conditions`] put on for it (a crit
    /// recently...), whatever the step's own settings say of them. (Only
    /// those, not what earlier steps left: they are in `settings`, and
    /// copying them for every use cost the play-out a tenth of its time.)
    fn settings(
        &mut self,
        _play: &Play<'_>,
        _step: usize,
        _now: f64,
        _on: &[&str],
        _settings: &mut Settings,
    ) {
    }

    /// Whether the use is held back instead of landing now (a trap
    /// thrown in Stealth). A mechanic that holds one gives it back
    /// through [`Mechanic::released`].
    fn holds(&mut self, _play: &Play<'_>, _step: usize, _numbers: &StepNumbers) -> bool {
        false
    }

    /// The use's hit has been counted, its ailments not yet landed: what
    /// happens first (records of the hit; Pestilent Volley's spread; an
    /// Empowered Bite's burst, returned to be used now).
    fn hit(&mut self, _play: &mut Play<'_>, _u: &Use<'_>) -> Vec<Fire> {
        Vec::new()
    }

    /// The use's hit is landing on `targets` (their places in the pack),
    /// its ailments not yet: damage added to the hit on each of them, in
    /// their order, before its ailments are worked out from it (an
    /// Extracted Impale's). Empty: none. The mechanic counts the damage
    /// itself; the core only passes it to the ailments.
    fn adds(&mut self, _play: &mut Play<'_>, _u: &Use<'_>, _targets: &[usize]) -> Vec<f64> {
        Vec::new()
    }

    /// The use's hit and ailments have landed on `landing.reach` enemies.
    fn landed(&mut self, _play: &mut Play<'_>, _u: &Use<'_>, _landing: &Landing) {}

    /// The use is over and its cooldown started; the conditions it ends
    /// and leaves aren't yet changed.
    fn used(&mut self, _play: &mut Play<'_>, _u: &Use<'_>) {}

    /// What the use triggers. Not called for a use that was itself
    /// triggered.
    fn triggers(&mut self, _play: &mut Play<'_>, _u: &Use<'_>) -> Vec<Fire> {
        Vec::new()
    }

    /// After a use: the steps held back ([`Mechanic::holds`]) that land
    /// now, in turn, each with its place among the traps that breaking
    /// Stealth sets off ([`TRAP_ORDER`]), if that is what sets it off.
    fn released(&mut self, _play: &Play<'_>) -> Vec<(usize, Option<usize>)> {
        Vec::new()
    }

    /// Traps lying there as the fight begins ([`Play::open`]), the first
    /// thrown first.
    fn lying(&mut self, _traps: &[usize]) {}

    /// Time has passed up to `until` and the enemies' ailments have
    /// ticked (the deaths they caused not yet resolved).
    fn passed(&mut self, _play: &mut Play<'_>, _until: f64) {}

    /// An enemy has died (it is already off the pack).
    fn died(&mut self, _play: &mut Play<'_>, _dead: &Target, _now: f64) {}

    /// A fresh enemy joins the pack.
    fn fresh(&self, _target: &mut Target) {}

    /// More Area of Effect for a use of step `step` now (a fraction: 0.5
    /// = 50% more), on top of PoB's radius ([`Play::targets`]): what the
    /// play-out has done grows it (the serpent's kills).
    fn more_area(&self, _step: usize) -> f64 {
        0.0
    }

    /// Whether step `step` can't be used now (short of Glory).
    fn holds_back(&self, _play: &Play<'_>, _step: usize) -> bool {
        false
    }

    /// A number that grows as step `step` comes nearer being usable (its
    /// Glory): a filler used only to make it usable stops once it
    /// doesn't.
    fn readiness(&self, _play: &Play<'_>, _step: usize) -> f64 {
        0.0
    }

    /// Step `step` was left out, for something [`Mechanic::holds_back`]
    /// said.
    fn left_out(&mut self, _step: usize) {}

    /// What the step's uses did with this mechanic, for its conditions
    /// on the result (`used`: its uses by their settings).
    fn step_notes(&self, _used: &BTreeMap<String, (u32, Settings)>) -> Vec<String> {
        Vec::new()
    }

    /// Notes on the whole result, over `cycles` cycles.
    fn notes(&self, _play: &Play<'_>, _cycles: usize, _notes: &mut Vec<String>) {}
}

/// The mechanics a rotation's play-out needs, in the order their hooks
/// run: only those its steps have something for.
pub(super) fn build(
    steps: &[Step],
    numbers: &[StepAnswer],
    triggered: &[Triggered],
) -> Vec<Box<dyn Mechanic>> {
    let mut list: Vec<Box<dyn Mechanic>> = Vec::new();
    list.push(Box::new(weapon_swap::WeaponSwap::default()));
    list.push(Box::new(recently::Recently::default()));
    if let Some(c) = combo::Combo::new(steps, numbers) {
        list.push(Box::new(c));
    }
    if let Some(d) = darkness::Darkness::new(numbers) {
        list.push(Box::new(d));
    }
    if let Some(r) = rage::Rage::new(numbers) {
        list.push(Box::new(r));
    }
    if let Some(t) = traps::Traps::new(steps, numbers) {
        list.push(Box::new(t));
    }
    list.push(Box::new(gas_cloud::GasCloud));
    if let Some(e) = empowered::Empowered::new(triggered) {
        list.push(Box::new(e));
    }
    if let Some(s) = storm::Storm::new(numbers) {
        list.push(Box::new(s));
    }
    list.push(Box::new(impale::Impale::new(numbers)));
    if let Some(w) = withered::Withered::new(numbers) {
        list.push(Box::new(w));
    }
    if let Some(g) = glory::Glory::new(steps, numbers) {
        list.push(Box::new(g));
    }
    if on_hit::OnHit::wanted(triggered) {
        list.push(Box::new(on_hit::OnHit));
    }
    if let Some(s) = stances::Stances::new(triggered) {
        list.push(Box::new(s));
    }
    if let Some(w) = warcry::Warcry::new(triggered) {
        list.push(Box::new(w));
    }
    if cloud_vipers::CloudVipers::wanted(triggered) {
        list.push(Box::new(cloud_vipers::CloudVipers));
    }
    if let Some(s) = serpent::Serpent::new(triggered) {
        list.push(Box::new(s));
    }
    if let Some(p) = plague::Plague::new(steps, numbers, triggered) {
        list.push(Box::new(p));
    }
    // After Plague Burst: the burst lands on the others first, then the
    // dead enemy's poisons spread to them (the order of two things the
    // game does at one death isn't known; the burst can't poison, so it
    // changes nothing but which kills which first).
    if let Some(h) = herald::Herald::new(numbers) {
        list.push(Box::new(h));
    }
    if let Some(w) = whispers::Whispers::new(steps) {
        list.push(Box::new(w));
    }
    if let Some(s) = shroud_reset::ShroudReset::new(steps) {
        list.push(Box::new(s));
    }
    list
}
