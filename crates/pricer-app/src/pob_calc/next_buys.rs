//! Path of Building's side of the next buys (`pricer_core::next_buys` says
//! what they are and picks the order): a search's result put in the build
//! a few buys at a time, on a helper of its own.

use super::*;
use pricer_core::next_buys::{Bench, Buy, NextBuys, Worn, order};
use pricer_core::optimize::{Numbers, OptimizeRequest};

/// PoB's movement speed, as a multiplier.
const SPEED: &str = "EffectiveMovementSpeedMod";

/// A search's result to put in the order to buy it.
#[derive(Debug, Clone)]
pub struct NextBuysAsk {
    /// The build the search began from, as PoB wrote it.
    pub xml: String,
    pub buys: Vec<Buy>,
    /// What the search weighed: its goal, slider, rotation, weapon sets.
    pub ask: OptimizeRequest,
    /// The skill it went by (none: the one picked in the app).
    pub skill: Option<String>,
    /// Set when the window has no more use for the answer: it can take
    /// minutes, and holds a PoB in memory beside the game's.
    pub given_up: Arc<std::sync::atomic::AtomicBool>,
}

/// Whether it's the same question (given up or not).
impl PartialEq for NextBuysAsk {
    fn eq(&self, other: &NextBuysAsk) -> bool {
        self.xml == other.xml
            && self.buys == other.buys
            && self.ask == other.ask
            && self.skill == other.skill
    }
}

impl NextBuysAsk {
    pub fn new(
        xml: String,
        buys: Vec<Buy>,
        searched: &OptimizeRequest,
        skill: Option<String>,
    ) -> NextBuysAsk {
        NextBuysAsk {
            xml,
            buys,
            ask: only_weighs(searched),
            skill,
            given_up: Arc::default(),
        }
    }

    /// Works it out with the helpers `start` starts, giving `told` the
    /// steps as they are settled. None: given up.
    pub fn work_out(
        &self,
        skill: Option<&str>,
        start: &dyn Fn() -> Result<Calc>,
        told: &mut dyn FnMut(&NextBuys),
    ) -> Result<Option<NextBuys>> {
        let dir = tempfile::Builder::new()
            .prefix("poe2-pricer-buys-")
            .tempdir()
            .context("making a scratch folder")?;
        let path = dir.path().join("build.xml");
        std::fs::write(&path, &self.xml).with_context(|| format!("writing {}", path.display()))?;
        let mut bench = PobBench {
            of: self,
            skill: skill.map(str::to_owned),
            path,
            start,
            calc: None,
            worn: None,
        };
        order(&self.ask, &self.buys, &mut bench, told).map_err(|e| anyhow!(e))
    }
}

/// The search's own question with nothing left to try, so the optimizer
/// only says what the build is worth by it. Its numbers are asked that way
/// rather than worked out apart: one place knows what a goal, a rotation or
/// two weapon sets come to.
fn only_weighs(searched: &OptimizeRequest) -> OptimizeRequest {
    OptimizeRequest {
        gems: false,
        items: false,
        rares: false,
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        passives: false,
        points: 0,
        respec: 0,
        always: Vec::new(),
        prices: Default::default(),
        slot_budgets: Default::default(),
        budget: 0.0,
        ..searched.clone()
    }
}

struct PobBench<'a> {
    of: &'a NextBuysAsk,
    skill: Option<String>,
    path: PathBuf,
    start: &'a dyn Fn() -> Result<Calc>,
    calc: Option<Calc>,
    /// The build last worn, for its numbers.
    worn: Option<CalcBuild>,
}

impl PobBench<'_> {
    fn main(&self, build: &CalcBuild) -> Option<SkillAt> {
        build.skill_named(self.skill.as_deref()?)
    }

    fn try_wear(&mut self, changes: &[Change]) -> Result<Worn> {
        self.worn = None;
        // One that ended (PoB crashed on the last try) is started again: a
        // single bad buy mustn't sink the rest.
        if !self.calc.as_mut().is_some_and(Calc::alive) {
            let mut calc = (self.start)()?;
            // Else each change would keep a plan for the scratch file.
            calc.scratch();
            self.calc = Some(calc);
        }
        let calc = self.calc.as_mut().context("no helper")?;
        // From the build's text each time, not by undoing: an edit names a
        // gem's group by its number in the build as it was.
        let mut build = calc.reload(&self.path)?.clone();
        for change in changes {
            build = calc.edit(change, None)?.build;
        }
        let main = self.main(&build);
        let calc = self.calc.as_mut().context("no helper")?;
        let facts = calc.checkup(main)?;
        let (_, values) = calc.output(&[SPEED.to_owned()], false, main)?;
        self.worn = Some(build);
        Ok(Worn {
            facts,
            speed: values.get(SPEED).and_then(Value::as_f64),
        })
    }

    fn try_numbers(&mut self) -> Result<Numbers> {
        let build = self.worn.clone().context("nothing worn")?;
        let main = self.main(&build);
        let mut ask = self.of.ask.clone();
        if let Some(sets) = ask.weapon_sets.as_mut() {
            sets.main = Some(crate::optimize::set2_skill(&build, &sets.skill)?);
        }
        let calc = self.calc.as_mut().context("no helper")?;
        calc.optimize_with(&ask, main, &mut |_| {}, None)?
            .before
            .context("PoB gave no numbers")
    }
}

impl Bench for PobBench<'_> {
    fn wear(&mut self, changes: &[Change]) -> Result<Worn, String> {
        self.try_wear(changes).map_err(|e| {
            let e = format!("{e:#}");
            tracing::debug!(error = %e, "a buy that can't be put in yet");
            e
        })
    }

    fn numbers(&mut self) -> Result<Numbers, String> {
        self.try_numbers().map_err(|e| {
            let e = format!("{e:#}");
            tracing::debug!(error = %e, "no numbers with a buy in");
            e
        })
    }

    fn given_up(&self) -> bool {
        self.of.given_up.load(Relaxed)
    }
}
