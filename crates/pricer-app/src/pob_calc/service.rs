//! [`Service`]: the helper the overlay keeps, given its windows' jobs in
//! turn from a thread of its own.

use super::*;

/// A failed start is tried again only after this long (or for another
/// install folder), never in a loop.
pub(super) const RETRY_AFTER: Duration = Duration::from_secs(120);

/// What a ranking stopped for a newer one answers (nobody waits for it).
pub(super) const GIVEN_UP: &str = "a newer ranking took its place";

/// The memory (MB) that must be left for the rankings to get a helper of
/// their own: it takes about 1 GB, and what the game, or the long search,
/// asks for next must still fit. With less, a ranking is done by the one
/// helper there is, and the windows wait for it.
const RANKING_MB: u64 = 2560;

/// How long the rankings' helper is kept with nothing to do: another
/// ranking often follows (a rotation or Rank by changed), and starting
/// PoB takes seconds; but it holds its 1 GB beside the game.
const RANKING_IDLE: Duration = Duration::from_secs(60);

/// The helper, run on a thread of its own for the overlay: the newest job
/// waiting is done (older ones a newer panel replaced are dropped), and
/// each answer is sent back with its panel's id.
///
/// The jobs that take PoB minutes ([`Job::is_ranking`]) have a second
/// helper, on a second thread ([`rankings`]), while there is memory for
/// it. Every window asks here, and with one helper doing one job at a
/// time, Ches's Character window waited 45 minutes for support gems to be
/// ranked by a skill rotation (2026-12-24).
pub struct Service {
    pub(super) jobs: std::sync::mpsc::Sender<Job>,
    /// The loaded build has a plan (edits not saved): the import waits.
    pub(super) plan_open: Arc<std::sync::atomic::AtomicBool>,
    pub answers: Receiver<(u64, Result<CalcAnswer, String>)>,
    /// The Trader's answers, by its job's id.
    pub trader_answers: Receiver<(u64, Result<TraderAnswer, String>)>,
}

/// The service's `wake`, shared with the threads of [`run_aside`].
type Wake = Mutex<Box<dyn Fn() + Send>>;

fn wake_all(wake: &Wake) {
    let wake = wake
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    (*wake)();
}

/// What the service's thread and the rankings' share.
#[derive(Default)]
struct Ranking {
    /// The last list of passives asked for: one under way is given up.
    newest_passives: std::sync::atomic::AtomicU64,
    /// The rankings' helper runs: its memory is already taken.
    pub(super) running: std::sync::atomic::AtomicBool,
}

/// The rankings, on a helper of their own, one at a time (a list of
/// passives its window no longer waits for is stopped on the way). It only
/// reads the build and its plan, from their files as they are at each job:
/// the edits are made in the other helper, which keeps the plan's file up
/// to date.
fn rankings(
    jobs: &Receiver<Job>,
    answers: &std::sync::mpsc::Sender<(u64, Result<TraderAnswer, String>)>,
    wake: &Wake,
    shared: &Arc<Ranking>,
) {
    let mut calc: Option<Calc> = None;
    let mut memo = Memo::default();
    // The plan the helper has the build loaded with.
    let mut plan: Option<String> = None;
    let mut waiting: Vec<Job> = Vec::new();
    loop {
        if waiting.is_empty() {
            match jobs.recv_timeout(RANKING_IDLE) {
                Ok(job) => waiting.push(job),
                Err(RecvTimeoutError::Timeout) => {
                    calc = None;
                    shared.running.store(false, Relaxed);
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        waiting.extend(jobs.try_iter());
        waiting = newest_of_each(waiting);
        let job = waiting.remove(0);
        let Some(ask) = &job.trader else { continue };
        // A build is loaded again when its file changed (`Calc::load`), but
        // a plan changed by the other helper only shows in the plan's file.
        let now = plan_text(&job.calc_dir, &job.build);
        if now != plan {
            if let Some(c) = calc.as_mut() {
                c.forget();
            }
            plan = now;
        }
        let start = |job: &Job| {
            let dir = resolve(job.cache_dir())?;
            let mut c = Calc::start(&dir, &job.calc_dir)?;
            // Its copy of the plan is never written back.
            c.scratch();
            Ok(c)
        };
        shared.running.store(true, Relaxed);
        if let Some(c) = calc.as_mut() {
            c.unwanted = None;
        }
        let id = job.id;
        // Only a newer list of passives replaces one: support gems being
        // ranked are another window's.
        let passives = matches!(ask, TraderAsk::Passives { .. });
        let given_up = {
            let shared = Arc::clone(shared);
            move || passives && shared.newest_passives.load(Relaxed) != id
        };
        // Set once the helper is there: `run_trader` may start it.
        let result = prepare(&mut calc, &mut memo, &job, &start).and_then(|_| {
            if let Some(c) = calc.as_mut() {
                c.unwanted = Some(Box::new(given_up));
            }
            run_trader(&mut calc, &mut memo, &job, ask, &start)
        });
        shared.running.store(calc.is_some(), Relaxed);
        match &result {
            Err(e) if e == GIVEN_UP => tracing::debug!(ask = ask.what(), "{e}"),
            Err(e) => {
                tracing::warn!(error = %e, ask = ask.what(), "Path of Building's calculation");
            }
            Ok(_) => {}
        }
        if answers.send((job.id, result)).is_err() {
            return;
        }
        wake_all(wake);
    }
}

/// The next of the jobs waiting: the first quick one, in the order asked,
/// before any that takes PoB long. (Edits are quick, so what is worked out
/// after them has them; a window whose build changed meanwhile asks again
/// by itself.)
pub(super) fn next_job(waiting: &mut Vec<Job>) -> Job {
    let at = waiting.iter().position(|j| !j.is_long()).unwrap_or(0);
    waiting.remove(at)
}

impl Service {
    /// `wake` is called after each answer (to repaint the panel).
    pub fn new(wake: impl Fn() + Send + 'static) -> Service {
        let (jobs, rx) = channel::<Job>();
        let (tx, answers) = channel();
        let (trader_tx, trader_answers) = channel();
        let plan_open = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let planned = Arc::clone(&plan_open);
        let wake: Arc<Wake> = Arc::new(Mutex::new(Box::new(wake)));
        let (rank_tx, rank_rx) = channel::<Job>();
        let ranking = Arc::new(Ranking::default());
        {
            let (tx, wake, ranking) = (trader_tx.clone(), Arc::clone(&wake), Arc::clone(&ranking));
            std::thread::Builder::new()
                .name("pob-rank".into())
                .spawn(move || rankings(&rank_rx, &tx, &wake, &ranking))
                .expect("starting the pob-rank thread");
        }
        std::thread::Builder::new()
            .name("pob-calc".into())
            .spawn(move || {
                let mut calc: Option<Calc> = None;
                let mut memo = Memo::default();
                let mut waiting: Vec<Job> = Vec::new();
                loop {
                    if waiting.is_empty() {
                        let Ok(first) = rx.recv() else { return };
                        waiting.push(first);
                    }
                    // What was asked during the last job is looked at
                    // before the next: a quick one goes ahead.
                    waiting.extend(rx.try_iter());
                    waiting = newest_of_each(waiting);
                    let job = next_job(&mut waiting);
                    let start = |job: &Job| {
                        resolve(job.cache_dir()).and_then(|dir| Calc::start(&dir, &job.calc_dir))
                    };
                    // On a thread of their own: they start a PoB of
                    // their own, and with a rotation or two take half a
                    // minute that every other window would wait out.
                    if let Some(TraderAsk::PlannerBuild(_) | TraderAsk::Compare(_)) = &job.trader {
                        let (tx, wake) = (trader_tx.clone(), Arc::clone(&wake));
                        std::thread::spawn(move || {
                            let result = run_aside(&job).map_err(|e| format!("{e:#}"));
                            if let Err(e) = &result {
                                tracing::warn!(error = %e, "a search's result");
                            }
                            if tx.send((job.id, result)).is_ok() {
                                wake_all(&wake);
                            }
                        });
                        continue;
                    }
                    // Its own thread as well, telling each step as it is
                    // settled.
                    if let Some(TraderAsk::NextBuys(_)) = &job.trader {
                        let (tx, wake) = (trader_tx.clone(), Arc::clone(&wake));
                        std::thread::spawn(move || {
                            next_buys_aside(&job, &|answer| {
                                if tx.send((job.id, answer)).is_ok() {
                                    wake_all(&wake);
                                }
                            });
                        });
                        continue;
                    }
                    // The rankings' own helper, if it runs or there is
                    // memory for it. (By now the edits asked before this
                    // job are done, and their plan is in its file, which
                    // is where that helper reads it.)
                    let job = if job.is_ranking()
                        && (ranking.running.load(Relaxed)
                            || crate::free_memory::left_mb().is_none_or(|mb| mb >= RANKING_MB))
                    {
                        if matches!(job.trader, Some(TraderAsk::Passives { .. })) {
                            ranking.newest_passives.store(job.id, Relaxed);
                        }
                        match rank_tx.send(job) {
                            Ok(()) => continue,
                            // Its thread is gone: done here.
                            Err(back) => back.0,
                        }
                    } else {
                        job
                    };
                    if let Some(ask) = &job.trader {
                        let result = run_trader(&mut calc, &mut memo, &job, ask, &start);
                        planned.store(calc.as_ref().is_some_and(|c| c.edits().unsaved), Relaxed);
                        if let Err(e) = &result {
                            tracing::warn!(error = %e, ask = ask.what(), "Path of Building's calculation");
                        }
                        if trader_tx.send((job.id, result)).is_err() {
                            return;
                        }
                        wake_all(&wake);
                        continue;
                    }
                    let result = run(&mut calc, &mut memo, &job, &start);
                    if let Err(e) = &result {
                        tracing::warn!(error = %e, "Path of Building's calculation");
                    }
                    planned.store(calc.as_ref().is_some_and(|c| c.edits().unsaved), Relaxed);
                    if job.item.is_some() {
                        if tx.send((job.id, result)).is_err() {
                            return;
                        }
                        wake_all(&wake);
                    }
                }
            })
            .expect("starting the pob-calc thread");
        Service {
            jobs,
            plan_open,
            answers,
            trader_answers,
        }
    }

    /// Whether the loaded build has a plan (edits not saved), as of the
    /// last job done.
    pub fn plan_open(&self) -> bool {
        self.plan_open.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn ask(&self, job: Job) {
        let _ = self.jobs.send(job);
    }
}

/// The jobs waiting, each asker's newest only (an older one a newer panel
/// or craft replaced is dropped), in the order they were asked. So with
/// the Next passives list's: it asks again whenever the build changes and
/// drops the answer to its ask before, and each can take PoB a minute that
/// everything asked after it would wait out for nothing.
pub(super) fn newest_of_each(jobs: Vec<Job>) -> Vec<Job> {
    let mut kept: Vec<Job> = Vec::new();
    for job in jobs {
        if job.id & TRADER == 0 {
            kept.retain(|k| k.id & TRADER != 0 || k.id & CRAFT != job.id & CRAFT);
        }
        let passives = |j: &Job| matches!(j.trader, Some(TraderAsk::Passives { .. }));
        if passives(&job) {
            kept.retain(|k| !passives(k));
        }
        kept.push(job);
    }
    kept
}

/// Failures not to repeat: a start that failed lately for an install, and
/// a build file whose load stopped the helper (until the file changes).
#[derive(Default)]
pub(super) struct Memo {
    pub(super) failed_start: Option<(String, std::time::Instant, String)>,
    /// The build file, its modified time and the install it stopped.
    pub(super) bad_build: Option<(PathBuf, SystemTime, String, String)>,
}

/// Does one job, starting the helper first (with `start`) if it isn't
/// running, unless that failed lately for the same install or the build
/// stopped it last time.
pub(super) fn run(
    calc: &mut Option<Calc>,
    memo: &mut Memo,
    job: &Job,
    start: &dyn Fn(&Job) -> Result<Calc>,
) -> Result<CalcAnswer, String> {
    let build = prepare(calc, memo, job, start)?;
    let Some(c) = calc.as_mut() else {
        return Err("no helper".to_owned());
    };
    let answer = match &job.item {
        Some(item) => c
            .compare(item, build.skill_named(&job.skill))
            .map(|(slots, build)| CalcAnswer { build, slots }),
        None => Ok(CalcAnswer {
            build,
            slots: Vec::new(),
        }),
    };
    if answer.is_err() && !c.alive() {
        *calc = None;
    }
    answer.map_err(|e| format!("{e:#}"))
}

/// The build's kept skill rotation named `name` (none, or a name it no
/// longer has: the Skill rotation window's picked one), if it has steps:
/// what the Trader's "Skill rotation DPS" plays out. Read afresh for each
/// job, so a rotation changed in its window counts from the next search
/// or scoring on.
fn kept_rotation(job: &Job, name: Option<&str>) -> Option<pricer_core::rotation::Rotation> {
    kept_rotation_of(job.cache_dir(), &job.build, name)
}

/// [`kept_rotation`] for a build file and the app's cache (the `trader`
/// command's, which has no job).
pub fn kept_rotation_of(
    cache_dir: &Path,
    build: &Path,
    name: Option<&str>,
) -> Option<pricer_core::rotation::Rotation> {
    let kept = crate::rotation::read_kept(&crate::rotation::store(cache_dir));
    kept.named(&crate::rotation::build_key(build), name)
        .filter(|r| !r.steps.is_empty())
        .cloned()
}

/// The build's kept rotations with steps, the picked one first: the
/// Trader's rotation picker.
pub fn rotation_choices(
    cache_dir: &Path,
    build: &Path,
) -> Vec<pricer_core::trader::RotationChoice> {
    let kept = crate::rotation::read_kept(&crate::rotation::store(cache_dir));
    let key = crate::rotation::build_key(build);
    kept.names(&key)
        .into_iter()
        .filter_map(|name| {
            let r = kept
                .named(&key, Some(&name))
                .filter(|r| !r.steps.is_empty())?;
            Some(pricer_core::trader::RotationChoice {
                name,
                kills: r.kills,
                fight: r.fight_given(),
            })
        })
        .collect()
}

/// Does a Trader job, as [`run`] does a panel's.
pub(super) fn run_trader(
    calc: &mut Option<Calc>,
    memo: &mut Memo,
    job: &Job,
    ask: &TraderAsk,
    start: &dyn Fn(&Job) -> Result<Calc>,
) -> Result<TraderAnswer, String> {
    let build = prepare(calc, memo, job, start)?;
    let Some(c) = calc.as_mut() else {
        return Err("no helper".to_owned());
    };
    let main = build.skill_named(&job.skill);
    let answer = match ask {
        TraderAsk::Info { weapon_set } => c.trader(main, *weapon_set).map(|mut info| {
            // "Skill rotation DPS" offered beside PoB's stats when the
            // build keeps a rotation with steps, with the build's
            // rotations to pick from (a build can keep several).
            info.rotations = rotation_choices(job.cache_dir(), &job.build);
            if !info.rotations.is_empty() {
                info.stats.push(pricer_core::trader::rotation_choice());
            }
            TraderAnswer::Info(info)
        }),
        TraderAsk::Query { slot, options } => {
            let rotation = options
                .wants_rotation()
                .then(|| kept_rotation(job, options.rotation.as_deref()))
                .flatten();
            c.trade_query(slot, options, main, rotation.as_ref())
                .map(TraderAnswer::Query)
        }
        TraderAsk::Uniques {
            slot,
            kinds,
            skip,
            options,
        } => {
            let rotation = options
                .wants_rotation()
                .then(|| kept_rotation(job, options.rotation.as_deref()))
                .flatten();
            c.trade_uniques(slot, kinds, skip, options, main, rotation.as_ref())
                .map(TraderAnswer::Uniques)
        }
        TraderAsk::Score {
            slot,
            items,
            options,
        } => {
            let rotation = options
                .wants_rotation()
                .then(|| kept_rotation(job, options.rotation.as_deref()))
                .flatten();
            c.trade_score(slot, items, options, main, rotation.as_ref())
                .map(TraderAnswer::Scores)
        }
        TraderAsk::Passives {
            depth,
            rotation,
            rotation_name,
            small,
        } => {
            // Ranked by the skill rotation: the one of the build's kept
            // rotations picked beside Rank by (`rotation_name`), else the
            // Skill rotation window's picked one. Asking by name picks
            // nothing in the Skill rotation window: the two windows can
            // look at different rotations (mapping, bossing).
            let kept = rotation
                .then(|| crate::rotation::read_kept(&crate::rotation::store(job.cache_dir())));
            let key = crate::rotation::build_key(&job.build);
            let picked = kept
                .as_ref()
                .and_then(|k| k.named(&key, rotation_name.as_deref()))
                .map(|r| (r, *small));
            let mut answer = c.passives_with(*depth, main, picked);
            if let Ok(info) = answer.as_mut()
                && *rotation
            {
                // The picker's choices, and which one these numbers are.
                if let Some(kept) = kept.as_ref().filter(|k| k.builds.contains_key(&key)) {
                    info.rotations = kept.names(&key);
                }
                info.rotation_name = picked.map(|(r, _)| r.shown_name());
                if info.rotation_problem.is_none() {
                    match picked {
                        None => {
                            info.rotation_problem = Some(
                                "no skill rotation is kept for this build: make one in the Skill rotation window"
                                    .into(),
                            );
                        }
                        // Before, a picked rotation with no steps (a new
                        // one, or the window's pick moved to an empty one)
                        // was never worked out and the list said it was
                        // "working out" for ever.
                        Some((r, _)) if r.steps.is_empty() => {
                            info.rotation_problem = Some(format!(
                                "the rotation \"{}\" has no steps: add some in the Skill rotation window",
                                r.shown_name()
                            ));
                        }
                        Some(_) => {}
                    }
                }
            }
            answer.map(TraderAnswer::Passives)
        }
        TraderAsk::Sheet => c.sheet(main).map(TraderAnswer::Sheet),
        TraderAsk::MapEffect(runs) => c
            .map_effect(runs, main)
            .map(|a| TraderAnswer::MapEffect(Box::new(a))),
        TraderAsk::Checkup => c.checkup(main).map(|f| TraderAnswer::Checkup(Box::new(f))),
        TraderAsk::Calcs => c.calcs(main).map(TraderAnswer::Calcs),
        TraderAsk::Rotation(rotation) => c
            .work_rotation(&build, rotation, main)
            .map(|w| TraderAnswer::Rotation(Box::new(w))),
        TraderAsk::Config => c.config(main).map(TraderAnswer::Config),
        TraderAsk::Skills => c.skills(main).map(TraderAnswer::Skills),
        TraderAsk::Items => c.items(main).map(TraderAnswer::Items),
        TraderAsk::ItemTooltip { id, slot } => c
            .item_tooltip(*id, slot.as_deref(), main)
            .map(TraderAnswer::ItemTooltip),
        TraderAsk::ItemDb {
            kind,
            find,
            kind_of,
        } => c
            .item_db(kind, find, kind_of.as_deref())
            .map(TraderAnswer::ItemDb),
        TraderAsk::NewItemTooltip(item) => c
            .new_item_tooltip(item, main)
            .map(TraderAnswer::NewItemTooltip),
        TraderAsk::ItemMods { item } => c.item_mods(item).map(TraderAnswer::ItemMods),
        TraderAsk::ItemRunes { item, id } => c.item_runes(item, *id).map(TraderAnswer::ItemRunes),
        TraderAsk::RewriteItem { item } => c.item_text(item).map(TraderAnswer::ItemText),
        TraderAsk::ItemAnoints { item } => c.item_anoints(item).map(TraderAnswer::ItemAnoints),
        TraderAsk::AnointItem { item, notable } => c
            .item_anoint(item, notable.as_deref())
            .map(TraderAnswer::ItemText),
        TraderAsk::AddItemMod { item, source, id } => {
            c.item_add_mod(item, source, id).map(TraderAnswer::ItemText)
        }
        TraderAsk::Notes => c.notes().map(TraderAnswer::Notes),
        TraderAsk::BuildCode => c.build_code().map(TraderAnswer::BuildCode),
        // Written here, on the helper's thread: a file in Documents is
        // quick, and the window gets where it went in one answer.
        TraderAsk::Planner { name } => c
            .planner(name.as_deref())
            .and_then(|made| crate::planner::write(&made, None))
            .map(TraderAnswer::Planner),
        // [`Service`] gives these to [`run_aside`]: they need no build here.
        TraderAsk::PlannerBuild(_) | TraderAsk::Compare(_) | TraderAsk::NextBuys(_) => {
            Err(anyhow!("not done here"))
        }
        TraderAsk::Tree => c.tree().map(|t| TraderAnswer::Tree(Box::new(t))),
        TraderAsk::TreeAlloc => c.tree_alloc(main).map(|mut t| {
            // To pick one for the tree's numbers, before any was asked.
            t.rotations = rotation_choices(job.cache_dir(), &job.build)
                .into_iter()
                .map(|r| r.name)
                .collect();
            TraderAnswer::TreeAlloc(Box::new(t))
        }),
        TraderAsk::NodeTooltip { id, rotation } => c.node_tooltip(*id, main).map(|mut tip| {
            if let Some(name) = rotation {
                let kept = crate::rotation::read_kept(&crate::rotation::store(job.cache_dir()));
                let key = crate::rotation::build_key(&job.build);
                let name = Some(name.as_str()).filter(|n| !n.is_empty());
                tip.rotation = kept
                    .named(&key, name)
                    .and_then(|r| c.node_rotation(*id, main, r));
            }
            TraderAnswer::NodeTooltip(tip)
        }),
        TraderAsk::SetConfig(change) => c
            .set_config(change, main)
            .map(|(edited, backup)| TraderAnswer::Configured { edited, backup }),
        TraderAsk::CalcBreakdown { at } => c.calc_breakdown(*at, main).map(TraderAnswer::Breakdown),
        TraderAsk::Breakdown { key, actor } => c
            .breakdown(key, actor.as_deref(), main)
            .map(TraderAnswer::Breakdown),
        TraderAsk::Equip { slot, item } => equip(c, &job.build, &job.calc_dir, slot, item)
            .map(|backup| TraderAnswer::Equipped { backup }),
        TraderAsk::Edit(change) => c.edit(change, main).map(TraderAnswer::Edited),
        TraderAsk::Undo => c.undo(main).map(TraderAnswer::Edited),
        TraderAsk::Redo => c.redo(main).map(TraderAnswer::Edited),
        TraderAsk::Save { anyway } => c.save(*anyway).map(|backup| TraderAnswer::Saved { backup }),
        TraderAsk::DropPlan => c.drop_plan().cloned().map(TraderAnswer::Dropped),
        TraderAsk::OptimizeFacts => c
            .optimize_facts(main)
            .map(|i| TraderAnswer::Optimized(Box::new(i))),
    };
    if answer.is_err() && !c.alive() {
        *calc = None;
    }
    answer.map_err(|e| format!("{e:#}"))
}

/// PoB's "Import Item", saved: the build file replaced whole, its old text
/// kept in the cache. Refused when PoB saved the file meanwhile.
fn equip(c: &mut Calc, build: &Path, calc_dir: &Path, slot: &str, item: &str) -> Result<PathBuf> {
    // Saving the build would save the plan with it.
    if c.edits().unsaved {
        bail!("the build has planned changes not saved: save or drop them first");
    }
    let before =
        std::fs::read_to_string(build).with_context(|| format!("reading {}", build.display()))?;
    let modified = std::fs::metadata(build).and_then(|m| m.modified()).ok();
    let xml = c.trade_equip(build, slot, item)?;
    if std::fs::metadata(build).and_then(|m| m.modified()).ok() != modified {
        bail!("{} was saved meanwhile; try again", build.display());
    }
    let backup = files::keep_backup(&calc_dir.join("backups"), build, &before)?;
    files::write_replacing(build, &xml)?;
    Ok(backup)
}

/// The build optimizer, running on a helper of its own (the app's other
/// Path of Building windows keep theirs), on a thread of its own: it goes
/// on with its window closed, until it's done or stopped.
/// The rotation's DPS from PoB's numbers for each step (`answers`, the
/// helper's for `steps`): the whole pack's when the rotation has one.
/// Nothing (0) when they don't read or the rotation can't be played out.
/// A rotation being played out for the helper's calculations: the
/// rotation, how it is played on the build, and its settled steps.
pub(super) type Rotating = (
    pricer_core::rotation::Rotation,
    pricer_core::rotation::Played,
    Vec<pricer_core::rotation::StepAsk>,
);

pub(super) fn rotation_dps(
    rotation: &pricer_core::rotation::Rotation,
    played: &pricer_core::rotation::Played,
    steps: &[pricer_core::rotation::StepAsk],
    answers: &Value,
) -> Result<f64, String> {
    use pricer_core::rotation::{StepAnswer, learn, simulate_rotation};
    let answers = serde_json::from_value::<Vec<StepAnswer>>(answers.clone())
        .map_err(|e| format!("Path of Building's rotation numbers couldn't be read: {e}"))?;
    let mut known = Vec::new();
    learn(&mut known, steps, answers);
    // Played out, it is an error rather than a 0 (the passive's numbers
    // still go back to the helper as 0): the caller keeps the build's own
    // rotation's reason to show instead of "deals no damage".
    simulate_rotation(rotation, played, &known).map(|r| headline_dps(rotation, &r))
}

/// The DPS a rotation is told by: the whole pack's when it has one.
pub(super) fn headline_dps(
    rotation: &pricer_core::rotation::Rotation,
    result: &pricer_core::rotation::RotationResult,
) -> f64 {
    if rotation.pack() > 1 {
        result.pack_dps
    } else {
        result.dps
    }
}

/// What driver.lua's passives op says when the build's own rotation
/// worked out to 0 DPS (kept in step with it: the app swaps in the reason).
pub(super) const NO_ROTATION_DAMAGE: &str = "the rotation deals no damage";

/// Puts a search's result in the order to buy it, on a PoB of its own,
/// `answer`ing with each step as it is settled.
///
/// Not under `run_aside`'s lock: this takes minutes, and "Send to in-game
/// planner" or a comparison pressed meanwhile would seem to do nothing.
/// One at a time among themselves, as each is another PoB in memory; one
/// given up lets go within a step.
fn next_buys_aside(job: &Job, answer: &dyn Fn(Result<TraderAnswer, String>)) {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(TraderAsk::NextBuys(ask)) = &job.trader else {
        return;
    };
    let start = || {
        let dir = resolve(job.cache_dir())?;
        // Below normal priority: the game wants the processor first.
        Calc::start_with(&dir, &job.calc_dir, true)
    };
    let told = |n: &pricer_core::next_buys::NextBuys| {
        answer(Ok(TraderAnswer::NextBuys(Box::new(n.clone()))));
    };
    let skill = ask.skill.as_deref().or(Some(job.skill.as_str()));
    match ask.work_out(skill, &start, &mut |n| told(n)) {
        Ok(Some(n)) => told(&n),
        // Nobody waits for it.
        Ok(None) => {}
        Err(e) => {
            let e = format!("{e:#}");
            tracing::warn!(error = %e, "the next buys");
            answer(Err(e));
        }
    }
}

/// Does what a search's result is asked for (`PlannerBuild`, `Compare`)
/// with a PoB of its own.
fn run_aside(job: &Job) -> Result<TraderAnswer> {
    // One at a time: each is another PoB in memory, and with the game open
    // there may be little to spare (Ches's PC had 2 GB free, 2026-12-18).
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let start = || resolve(job.cache_dir()).and_then(|dir| Calc::start(&dir, &job.calc_dir));
    match &job.trader {
        Some(TraderAsk::PlannerBuild(result)) => {
            result.send(start()?, None).map(TraderAnswer::Planner)
        }
        Some(TraderAsk::Compare(ask)) => {
            let rotations: Vec<(String, pricer_core::rotation::Rotation)> =
                rotation_choices(job.cache_dir(), &job.build)
                    .into_iter()
                    .filter_map(|c| {
                        let r = kept_rotation(job, Some(&c.name))?;
                        Some((c.name, r))
                    })
                    .collect();
            let skill = ask.skill.as_deref().or(Some(job.skill.as_str()));
            ask.result
                .compare(start()?, skill, ask.second.as_deref(), &rotations)
                .map(|c| TraderAnswer::Compared(Box::new(c)))
        }
        _ => bail!("not one for a helper of its own"),
    }
}
