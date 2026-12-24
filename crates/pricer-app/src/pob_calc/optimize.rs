//! The build optimizer's searches: a run on a helper of its own, stopped or
//! told to skip by a file, and the trade listings it asks for.

use super::*;

/// Where the app asks a running optimizer to stop (in PoB's settings
/// folder, the only place the helper may look).
pub fn stop_file(calc_dir: &Path) -> PathBuf {
    calc_dir.join("optimize.stop")
}

/// Where the app asks a running optimizer to skip a phase: the phases'
/// names (`passives`), one a line, which the driver reads with the stop
/// file and skips for the rest of that search. A name, not a bare "skip",
/// so a press landing just as the search moves on skips the phase Ches
/// saw running, not the next one.
pub fn skip_file(calc_dir: &Path) -> PathBuf {
    calc_dir.join("optimize.skip")
}

/// What a running optimizer tells the app.
#[derive(Debug)]
pub enum OptimizeEvent {
    /// The best so far.
    Progress(pricer_core::optimize::OptimizeInfo),
    Done(Result<pricer_core::optimize::OptimizeInfo, String>),
}

/// A slot's listings for the optimizer to buy rares from: each found
/// listing with its price in the request's currency (none: it couldn't be
/// put in it), and the search's page.
#[derive(Debug, Clone, Default)]
pub struct RareListings {
    pub listings: Vec<(pricer_core::trade::FetchResult, Option<f64>)>,
    pub url: String,
}

/// Why a slot's listings didn't come.
#[derive(Debug, Clone)]
pub struct RareSearchError {
    pub message: String,
    /// Only this search was held back (the app pacing itself under the
    /// site's limits, nothing sent): the next slot's may still go. Any
    /// other failure (no sign-in, a challenge page) stops the buying.
    pub again: bool,
}

/// What sends the optimizer's searches for rares (blocking: the search
/// waits for it, as PoB's helper waits for the answer).
/// It's given the slot's PoB query and the slot's budget (none: any
/// price), which the driver sends with each slot (a budget per slot:
/// Ches picks them on the window's inventory).
pub type RareSearch<'a> =
    dyn FnMut(&Value, Option<f64>) -> Result<RareListings, RareSearchError> + Send + 'a;

/// Puts each bought rare's listing on its move, by the ref the helper
/// knew it by (its place in `listings`). The ref goes then: it means
/// nothing to another helper, which the move may be handed to in a seed.
pub(super) fn name_listings(
    moves: &mut [pricer_core::optimize::Move],
    listings: &[pricer_core::optimize::Bought],
) {
    for m in moves {
        if let Some(found) = m.trade_ref.take().and_then(|at| listings.get(at)) {
            m.listing = Some(Box::new(found.clone()));
        }
    }
}

/// The helper's answer to a slot's search: the listings' PoB texts, each
/// by its ref in `kept` (where the listing itself is kept, with its
/// search's page), or why there are none.
pub(super) fn rare_listings(
    search: &mut RareSearch<'_>,
    query: &Value,
    budget: Option<f64>,
    kept: &mut Vec<pricer_core::optimize::Bought>,
) -> Value {
    match search(query, budget) {
        Ok(found) => {
            let list: Vec<Value> = found
                .listings
                .into_iter()
                .map(|(result, price)| {
                    let f = pricer_core::trader::Found::new(result);
                    let entry = json!({
                        // The site's id too: Ring 1's and Ring 2's searches
                        // can find the same listing (under two refs), and
                        // one listing can't be bought for both.
                        "ref": kept.len(), "id": f.result.id, "text": f.text,
                        "title": f.title(), "price": price,
                    });
                    kept.push(pricer_core::optimize::Bought {
                        result: f.result,
                        url: found.url.clone(),
                    });
                    entry
                })
                .collect();
            json!({ "ok": true, "listings": list })
        }
        Err(e) => json!({ "ok": false, "error": e.message, "again": e.again }),
    }
}

/// Where the app says which kind of change a running optimizer is to keep
/// to (steps.rs's groups; "auto": every kind), with when it was pressed,
/// so the same kind pressed again is a new press to the driver.
pub fn focus_file(calc_dir: &Path) -> PathBuf {
    calc_dir.join("optimize.focus")
}

/// What a long search's worker says (see [`Calc::optimize_long`]).
#[cfg_attr(not(windows), allow(dead_code))]
pub enum LongEvent {
    /// Where it stands, every few seconds: its cursor (given back on a
    /// resume) and the calculations it ran this run.
    Tick { cursor: Value, tried: u64 },
    /// A polished try among its best ten, or its seed.
    Find(Box<pricer_core::long_search::Find>),
    /// One of [`pricer_core::long_search::LongAsk::rescore`] was tried
    /// (and told as a find before this, if it's any good still).
    TriedAgain(pricer_core::long_search::Combo),
}

/// The long search's hook: told each event; for a tick, true goes on.
pub type LongHook<'a> = dyn FnMut(LongEvent) -> bool + 'a;

pub struct OptimizeRun {
    pub events: Receiver<OptimizeEvent>,
    pub(super) calc_dir: PathBuf,
}

impl OptimizeRun {
    /// Starts the search on the build at `build` (its plan included), for
    /// the skill named `skill` (empty: the build's own main skill).
    pub fn start(
        calc_dir: PathBuf,
        build: PathBuf,
        skill: String,
        ask: pricer_core::optimize::OptimizeRequest,
        mut trade: Option<Box<RareSearch<'static>>>,
        wake: impl Fn() + Send + 'static,
    ) -> OptimizeRun {
        let (tx, events) = channel();
        let dir = calc_dir.clone();
        let _ = std::fs::remove_file(stop_file(&calc_dir));
        let _ = std::fs::remove_file(skip_file(&calc_dir));
        let _ = std::fs::remove_file(focus_file(&calc_dir));
        std::thread::Builder::new()
            .name("pob-optimize".into())
            .spawn(move || {
                let cache = dir.parent().unwrap_or(&dir).to_owned();
                let result = (|| -> Result<pricer_core::optimize::OptimizeInfo> {
                    let pob = resolve(&cache)?;
                    let mut calc = Calc::start(&pob, &dir)?;
                    let loaded = calc.load(&build)?.clone();
                    let main = loaded.skill_named(&skill);
                    // Weapon set 2's skill, found by name in the build as
                    // loaded (the window keeps it by name, as the main one).
                    let mut ask = ask;
                    if let Some(sets) = ask.weapon_sets.as_mut() {
                        sets.main = Some(crate::optimize::set2_skill(&loaded, &sets.skill)?);
                    }
                    calc.optimize_with(
                        &ask,
                        main,
                        &mut |info| {
                            let _ = tx.send(OptimizeEvent::Progress(info));
                            wake();
                        },
                        trade.as_deref_mut(),
                    )
                })();
                let _ = tx.send(OptimizeEvent::Done(result.map_err(|e| format!("{e:#}"))));
                wake();
            })
            .expect("starting the pob-optimize thread");
        OptimizeRun { events, calc_dir }
    }

    /// Asks the search to stop: it answers with its best so far.
    pub fn stop(&self) {
        if let Err(e) = files::write_replacing(&stop_file(&self.calc_dir), "stop") {
            tracing::warn!(error = format!("{e:#}"), "asking the optimizer to stop");
        }
    }

    /// Has the search keep to one kind of change (steps.rs's groups) until
    /// it gains nothing more or another is asked for; none: every kind.
    pub fn focus(&self, group: Option<&str>) {
        let pressed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let text = format!("{} {pressed}", group.unwrap_or("auto"));
        if let Err(e) = files::write_replacing(&focus_file(&self.calc_dir), &text) {
            tracing::warn!(error = format!("{e:#}"), group, "focusing the optimizer");
        }
    }

    /// Asks the search to skip `phase` (the one the window shows running):
    /// it returns with what that phase found so far and goes on to the
    /// next, and doesn't try it again this search. Added to the file's
    /// list (an earlier skip stays skipped), rewritten whole rather than
    /// appended so the driver never reads half a line.
    pub fn skip(&self, phase: &str) {
        let path = skip_file(&self.calc_dir);
        let mut names: Vec<String> = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .filter(|l| !l.is_empty())
            .collect();
        if !names.iter().any(|n| n == phase) {
            names.push(phase.to_owned());
        }
        if let Err(e) = files::write_replacing(&path, &(names.join("\n") + "\n")) {
            tracing::warn!(
                error = format!("{e:#}"),
                phase,
                "asking the optimizer to skip"
            );
        }
    }
}
