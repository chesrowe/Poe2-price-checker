//! One look of the upgrade watch (`pricer_core::upgrade_watch` says what it
//! is and holds its rules): the slot whose turn it is, a search for it on
//! the trade site, Path of Building's verdict on what is new, and what is
//! kept between looks. The Trader's window starts them
//! (`gui/upgrade_watch.rs`); `poe2-pricer upgrades` does one by hand.
//!
//! **Its own helper, only when there is something to weigh.** A look runs on
//! a thread of its own with a `pob-calc` helper of its own, so no window
//! waits for it. That helper takes about 1 GB, beside a game that takes 15
//! (Ches's PC has about 2 left while playing), so it is started only when it
//! is needed: to make a slot's search, which is then kept for hours, and
//! when a search finds listings not judged before. Most looks find nothing
//! new and never start it. It ends with the look.

// The overlay (Windows) uses all of it; the CLI, elsewhere, some.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use pricer_core::Config;
use pricer_core::checkup::Facts;
use pricer_core::pob::{Change, NewItem, SkillAt};
use pricer_core::price::Rates;
use pricer_core::rotation::Rotation;
use pricer_core::trade::FetchResult;
use pricer_core::trader::{
    self, Found, JewelKind, Required, SEARCH_CAP, SearchOptions, TraderInfo, TraderSlot,
};
use pricer_core::upgrade_watch::{
    self as rules, Budget, Find, MOST_LOST, Plan, Slot, TRIED_ON, Target, Watch,
};
use pricer_net::NetError;

use crate::optimize::RareShop;
use crate::pob_calc::Calc;

/// The memory (MB) that must be left before a look starts its helper: the
/// 1 GB it takes, and as much again for what the game asks for meanwhile.
const HELPER_MB: u64 = 2048;
/// The listings fetched in a look: one fetch.
const FETCHED: usize = 10;
/// The most targets one look goes past because they need no search (a slot
/// PoB makes none for): each may cost PoB a minute.
const PASSED: usize = 4;
/// The longest a search's listings wait for the fetch limits to have room to
/// spare. Longer, and the look is given up; the target keeps its turn.
const FETCH_WAIT: Duration = Duration::from_secs(120);

/// What a look goes by.
#[derive(Debug, Clone)]
pub struct Ask {
    pub build: PathBuf,
    /// The skill the numbers are for (the config's `pob_skill`).
    pub skill: String,
    pub budget: Budget,
    /// The least gain, in percent.
    pub least: f64,
    pub skip: Vec<String>,
    /// Look for uniques too (the Trader's "Uniques too").
    pub uniques: bool,
    /// The Trader's options: weights, rotation, augments.
    pub options: SearchOptions,
    /// The Trader's must-have mods.
    pub required: Vec<Required>,
}

impl Ask {
    /// The ask by the config and the Trader's `options`; `None` while no
    /// budget is set.
    pub fn new(config: &Config, build: PathBuf, options: SearchOptions) -> Option<Ask> {
        Some(Ask {
            build,
            skill: config.pob_skill.clone(),
            budget: Budget::parse(&config.upgrade_budget)?,
            least: f64::from(config.upgrade_least),
            skip: config.upgrade_skip.clone(),
            uniques: config.trader_uniques,
            options: SearchOptions {
                // Only what Travel to Hideout can buy at once: an upgrade
                // whose seller must be waited for isn't one to be told of.
                status: "securable".into(),
                // The budget is put on each search, so that another budget
                // doesn't make PoB weigh everything anew.
                max_price: None,
                max_price_type: None,
                // The character's own level: "Highest level" in the window
                // starts empty and is filled once PoB answers, and each
                // change would have every search made anew.
                max_level: None,
                jewel: None,
                kind: None,
                ..options
            },
            required: trader::parse_required(&config.trader_required),
        })
    }

    /// What PoB's searches depend on ([`Watch::settle`]): another of any of
    /// these, and they are made again. The rotation goes in whole, as its
    /// steps can change under the same name.
    fn weighed_by(&self, rotation: Option<&Rotation>) -> String {
        serde_json::json!([
            self.options,
            self.skill,
            self.required,
            self.uniques,
            rotation
        ])
        .to_string()
    }

    fn judged_by(&self) -> String {
        format!("{} {}", self.budget.text(), self.least)
    }
}

/// Why a look came to nothing, for the window to say.
#[derive(Debug, Clone, PartialEq)]
pub enum Held {
    /// The trade site's limits have no room to spare: try after this long.
    Busy(Duration),
    /// The PC has too little memory left for PoB just now.
    Memory,
    /// The trade site needs the GGG sign-in, and there is none (or an old
    /// one): nothing works until the player does something about it.
    SignIn(String),
    Failed(String),
}

impl From<NetError> for Held {
    fn from(e: NetError) -> Held {
        match e {
            NetError::RateLimited { retry_in }
            | NetError::Penalized { retry_in, .. }
            | NetError::FailedRecently { retry_in, .. } => Held::Busy(retry_in),
            NetError::NotReady(m) if m == pricer_net::pricer::TRADER_SIGN_IN => Held::SignIn(m),
            e => Held::Failed(e.to_string()),
        }
    }
}

impl From<anyhow::Error> for Held {
    fn from(e: anyhow::Error) -> Held {
        Held::Failed(format!("{e:#}"))
    }
}

/// What a look did.
#[derive(Debug, Clone, PartialEq)]
pub struct Looked {
    /// The slot looked at, by its label; `None`: every slot had its turn
    /// within the hour.
    pub slot: Option<String>,
    /// The upgrades found, already in the watch.
    pub found: Vec<Find>,
    /// Listings that scored well and were refused once worn, and why.
    pub refused: Vec<(String, Vec<String>)>,
}

/// The upgrades among some listings, and those refused with why.
type Judged = (Vec<Find>, Vec<(String, Vec<String>)>);

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// PoB with the build loaded, for the length of a look.
struct Bench {
    calc: Calc,
    main: Option<SkillAt>,
    info: TraderInfo,
}

impl Bench {
    fn start(ask: &Ask, cache_dir: &Path) -> Result<Bench, Held> {
        if crate::free_memory::left_mb().is_some_and(|mb| mb < HELPER_MB) {
            return Err(Held::Memory);
        }
        let dir = crate::pob_calc::resolve(cache_dir)?;
        // Below normal priority: the game wants the processor first.
        let mut calc = Calc::start_with(&dir, &cache_dir.join("pob-calc"), true)?;
        // Items are worn to try them: none of it may be kept as the
        // player's own unsaved changes.
        calc.scratch();
        let main = calc.load(&ask.build)?.skill_named(&ask.skill);
        let info = calc.trader(main, ask.options.weapon_set)?;
        Ok(Bench { calc, main, info })
    }

    fn slot(&self, slot: &str) -> Option<&TraderSlot> {
        self.info.slots.iter().find(|s| s.slot == slot)
    }

    /// The options for one slot: a jewel socket's kind and an off-hand's,
    /// both as worn, and the character's level (what can't be worn yet
    /// isn't an upgrade yet).
    fn options(&self, ask: &Ask, slot: &TraderSlot) -> SearchOptions {
        SearchOptions {
            max_level: self.info.level,
            jewel: slot.jewel.as_ref().map(|_| JewelKind::Regular),
            kind: slot.hand.as_ref().map(|h| h.worn.clone()),
            ..ask.options.clone()
        }
    }

    /// What to look for in `slot`: PoB's search, and its uniques.
    fn plan(&mut self, ask: &Ask, slot: &str, rotation: Option<&Rotation>) -> Result<Plan> {
        let s = self.slot(slot).context("the build has no such slot")?;
        let options = self.options(ask, s);
        let kinds: Vec<String> = options.kind.iter().cloned().collect();
        // Uniques beside regular jewels only where a socket takes any, as
        // in the Trader.
        let uniques = ask.uniques && s.jewel.as_ref().is_none_or(|j| j.kinds.len() > 2);
        let query = match self.calc.trade_query(slot, &options, self.main, rotation) {
            // A query with nothing weighed (a slot no mod helps) isn't one.
            Ok(query) => trader::search_body(&query).map(|_| query),
            // PoB makes none for charms, nor for a flask no mod of which
            // counts: nothing wrong, and their uniques can still help. A
            // helper that ended answers nothing more, though, and must not
            // pass for "nothing to look for here".
            Err(e) => {
                self.calc.trader(self.main, ask.options.weapon_set)?;
                tracing::debug!(why = format!("{e:#}"), slot, "no search for rares");
                None
            }
        };
        let uniques = if uniques {
            self.calc
                .trade_uniques(slot, &kinds, &[], &options, self.main, rotation)
                // The rares are still worth looking for.
                .inspect_err(|e| tracing::warn!(error = format!("{e:#}"), slot, "no uniques"))
                .unwrap_or_default()
                .into_iter()
                // PoB's copy has middling rolls: a good one can do better,
                // so one a little short is still looked for.
                .filter(|u| u.score >= ask.least * 0.8)
                .collect()
        } else {
            Vec::new()
        };
        Ok(Plan {
            query,
            uniques,
            at: unix_now(),
        })
    }

    /// Which of `listings` are upgrades that hold, best first: scored in
    /// the slot as the Trader scores them, then the best few really worn.
    /// `news`: whether an item of this name is still to be told of.
    fn judge(
        &mut self,
        ask: &Ask,
        slot: &str,
        listings: Vec<FetchResult>,
        rotation: Option<&Rotation>,
        news: impl Fn(&str) -> bool,
    ) -> Result<Judged> {
        let s = self
            .slot(slot)
            .context("the build has no such slot")?
            .clone();
        let options = self.options(ask, &s);
        let mut found: Vec<Found> = listings.into_iter().map(Found::new).collect();
        let items: Vec<String> = found.iter().map(|f| f.text.clone()).collect();
        let scores = self
            .calc
            .trade_score(slot, &items, &options, self.main, rotation)?;
        for (f, score) in found.iter_mut().zip(scores) {
            f.scored(score);
        }
        let mut good: Vec<Found> = found
            .into_iter()
            .filter(|f| {
                f.score.as_ref().is_some_and(|s| {
                    s.error.is_none()
                        && s.score.is_some_and(|v| v >= ask.least)
                        && s.details.iter().all(|d| d.change >= -MOST_LOST)
                })
            })
            .collect();
        good.sort_by(|a, b| {
            let of = |f: &Found| f.score.as_ref().and_then(|s| s.score).unwrap_or(0.0);
            of(b).total_cmp(&of(a))
        });
        // The best copy of a unique alone: three of the same one with
        // near enough the same rolls would be told of as three upgrades.
        let mut names = std::collections::BTreeSet::new();
        good.retain(|f| news(&f.title()) && names.insert(f.title()));
        good.truncate(TRIED_ON);
        let (mut finds, mut refused) = (Vec::new(), Vec::new());
        if good.is_empty() {
            return Ok((finds, refused));
        }
        self.calc.trade_worn_mark(&options, self.main, rotation)?;
        let before = self.calc.checkup(self.main)?;
        for f in good {
            let title = f.title();
            let (why, notes, worn) = self.wear(ask, slot, &f.text, &options, rotation, &before)?;
            if !why.is_empty() {
                tracing::info!(slot, item = %title, why = why.join("; "), "not an upgrade once worn");
                refused.push((title, why));
                continue;
            }
            finds.push(Find {
                slot: slot.to_owned(),
                label: s.name().to_owned(),
                worn: s.item.clone(),
                title,
                score: worn.score.unwrap_or_default(),
                details: worn.details,
                lines: worn.lines,
                notes,
                text: f.text,
                listing: f.result,
                at: unix_now(),
                seen: false,
            });
        }
        Ok((finds, refused))
    }

    /// The item really worn, looked at, and taken off again.
    fn wear(
        &mut self,
        ask: &Ask,
        slot: &str,
        text: &str,
        options: &SearchOptions,
        rotation: Option<&Rotation>,
        before: &Facts,
    ) -> Result<(Vec<String>, Vec<String>, rules::Worn)> {
        let change = Change::AddItem {
            item: NewItem::Text { item: text.into() },
            wear: true,
            slot: Some(slot.into()),
            active: false,
        };
        let edited = self.calc.edit(&change, self.main)?;
        // Found by name again: the old item's own skill gone moves the
        // skills after it up.
        let main = edited.build.skill_named(&ask.skill);
        let looked = (|| {
            let after = self.calc.checkup(main)?;
            let worn = self.calc.trade_worn(options, main, rotation);
            anyhow::Ok((after, worn))
        })();
        self.calc.undo(self.main)?;
        let (after, worn) = looked?;
        Ok(match worn {
            Ok(worn) => (
                rules::refused(before, &after, &worn, ask.least),
                rules::notes(before, &after, slot),
                worn,
            ),
            // The rotation can't be played with it: a step used the skill
            // the old item gave. Not an upgrade, and no fault of the look.
            Err(e) => (vec![format!("{e:#}")], Vec::new(), rules::Worn::default()),
        })
    }
}

/// Each slot's item in the build as the player has it: with the plan of
/// unsaved changes, if there is one, as every window shows it.
fn worn(ask: &Ask, cache_dir: &Path) -> Result<BTreeMap<String, String>> {
    let plan = crate::pob_calc::plan_file(&cache_dir.join("pob-calc"), &ask.build);
    let xml = match std::fs::read_to_string(plan) {
        Ok(xml) => xml,
        Err(_) => std::fs::read_to_string(&ask.build)
            .with_context(|| format!("reading {}", ask.build.display()))?,
    };
    let build = pricer_core::pob::read(&xml).context("reading the build")?;
    Ok(rules::worn_items(&build))
}

/// One look: at most one search and one fetch. `watch` is brought up to
/// date also when it fails.
pub fn look(ask: &Ask, shop: &RareShop, watch: &mut Watch) -> Result<Looked, Held> {
    let rotation = if ask.options.wants_rotation() {
        crate::pob_calc::kept_rotation_of(
            &shop.cache_dir,
            &ask.build,
            ask.options.rotation.as_deref(),
        )
    } else {
        None
    };
    let rotation = rotation.as_ref();
    watch.settle(
        &ask.weighed_by(rotation),
        &ask.judged_by(),
        worn(ask, &shop.cache_dir)?,
        unix_now(),
    );
    let pricer = &shop.pricer;
    // Asked before PoB is put to work for a search that can't go.
    pricer.watch_room()?;
    let rates = shop.handle.block_on(pricer.current_rates());
    let rates = rates.as_ref();
    let max = ask.budget.exalted(rates).ok_or_else(|| {
        Held::Failed("poe.ninja's exchange rates are needed to compare prices".into())
    })?;
    // The uniques poe.ninja prices over the budget: no search is spent on
    // them. Without its prices none is looked for, only rares.
    let dear = ask.uniques.then(|| {
        shop.handle
            .block_on(pricer.unique_prices())
            .map(|p| trader::too_dear(&p, ask.budget.0.amount, &ask.budget.0.currency))
    });
    let affordable = |name: &str| match &dear {
        Some(Ok(dear)) => !dear.iter().any(|d| d == name),
        _ => false,
    };
    let mut bench: Option<Bench> = None;
    let mut trouble = None;
    for _ in 0..PASSED {
        if watch.slots.is_empty() {
            watch.slots = slots_of(use_bench(&mut bench, ask, shop)?);
        }
        let Some(target) = watch.next(&ask.skip, affordable, unix_now()) else {
            break;
        };
        let slot = target.slot().to_owned();
        if watch.plan(&slot, unix_now()).is_none() {
            let b = use_bench(&mut bench, ask, shop)?;
            watch.slots = slots_of(b);
            match b.plan(ask, &slot, rotation) {
                Ok(plan) => {
                    watch.plans.insert(slot, plan);
                }
                // One slot PoB fails on mustn't hold up the others: it
                // loses its turn, and is tried again in an hour.
                Err(e) => {
                    tracing::warn!(error = format!("{e:#}"), %slot, "no upgrade search made");
                    watch.looked(&target, unix_now());
                    trouble = Some(e);
                }
            }
            // The next one is picked again: the plan may say there is
            // nothing to look for in this slot after all.
            continue;
        }
        let (found, refused) = search(ask, shop, watch, &target, max, rates, &mut bench, rotation)?;
        let label = watch
            .slots
            .iter()
            .find(|s| s.slot == slot)
            .map_or(slot, |s| s.label.clone());
        return Ok(Looked {
            slot: Some(label),
            found,
            refused,
        });
    }
    match trouble {
        Some(e) => Err(e.into()),
        None => Ok(Looked {
            slot: None,
            found: Vec::new(),
            refused: Vec::new(),
        }),
    }
}

fn use_bench<'a>(
    bench: &'a mut Option<Bench>,
    ask: &Ask,
    shop: &RareShop,
) -> Result<&'a mut Bench, Held> {
    if bench.is_none() {
        *bench = Some(Bench::start(ask, &shop.cache_dir)?);
    }
    Ok(bench.as_mut().expect("just started"))
}

fn slots_of(bench: &Bench) -> Vec<Slot> {
    bench
        .info
        .slots
        .iter()
        // A socket that takes no regular jewel has nothing the site can be
        // asked for in one search.
        .filter(|s| {
            s.jewel
                .as_ref()
                .is_none_or(|j| j.kinds.contains(&JewelKind::Regular))
        })
        .map(|s| Slot {
            slot: s.slot.clone(),
            label: s.name().to_owned(),
        })
        .collect()
}

/// The search for one target, and PoB's verdict on what it finds.
#[allow(clippy::too_many_arguments)]
fn search(
    ask: &Ask,
    shop: &RareShop,
    watch: &mut Watch,
    target: &Target,
    max: f64,
    rates: Option<&Rates>,
    bench: &mut Option<Bench>,
    rotation: Option<&Rotation>,
) -> Result<Judged, Held> {
    let slot = target.slot();
    let plan = watch.plan(slot, unix_now()).cloned().unwrap_or_default();
    let (query, unique) = match target {
        Target::Rares { .. } => (plan.query.clone(), false),
        Target::Unique { name, .. } => (
            plan.uniques
                .iter()
                .find(|u| u.name == *name)
                .map(|u| trader::unique_query(u, &ask.options, &[])),
            true,
        ),
    };
    let query = query.context("nothing to search for")?;
    let query = trader::with_max_price(&trader::with_required(&query, &ask.required), max);
    // The sign-in goes only with PoB's weighted searches, and only to the
    // real site (rule 7), exactly as the Trader's do.
    let bearer = if !unique && shop.pricer.trades_on_the_real_site() {
        Some(shop.handle.block_on(shop.bearer()).map_err(Held::SignIn)?)
    } else {
        None
    };
    let bearer = bearer.as_ref();
    let found = shop
        .handle
        .block_on(shop.pricer.watch_search(&query, unique, bearer));
    let found = match found {
        Ok(found) => found,
        Err(e) => {
            let held = Held::from(e);
            // A search the site refuses would be refused at once again: the
            // others have their turn first.
            if matches!(held, Held::Failed(_)) {
                watch.looked(target, unix_now());
            }
            return Err(held);
        }
    };
    let ids = watch.unjudged(slot, &found.result, FETCHED);
    if ids.is_empty() {
        watch.looked(target, unix_now());
        return Ok(Default::default());
    }
    let listings = shop.handle.block_on(async {
        let fetch = || shop.pricer.watch_fetch(&found.id, &ids, unique, bearer);
        match fetch().await {
            // Once, and only into room the limits then have to spare.
            Err(NetError::RateLimited { retry_in }) if retry_in <= FETCH_WAIT => {
                tokio::time::sleep(retry_in).await;
                fetch().await
            }
            other => other,
        }
    })?;
    // The site stops counting at its cap, and sorts only what it counted:
    // the next look asks for heavier ones, as the Trader's second search
    // does at once.
    if !unique
        && found.total >= SEARCH_CAP
        && let Some(top) = listings
            .iter()
            .filter_map(|r| trader::listed_weight(&r.item))
            .reduce(f64::max)
        && let Some(q) = watch.plans.get_mut(slot).and_then(|p| p.query.as_mut())
    {
        *q = trader::with_min_weight(q, trader::raised_min(trader::min_weight(q), top));
    }
    let new: Vec<FetchResult> = listings
        .into_iter()
        .filter(|r| {
            let in_reach = r
                .listing
                .price
                .as_ref()
                .is_some_and(|p| ask.budget.allows(p, rates));
            in_reach && !watch.told(&r.id)
        })
        .collect();
    let (finds, refused) = if new.is_empty() {
        Default::default()
    } else {
        use_bench(bench, ask, shop)?.judge(ask, slot, new, rotation, |title| {
            !watch.told_of(slot, title)
        })?
    };
    // Judged only now: had PoB failed, they'd be looked at again.
    let now = unix_now();
    for id in &ids {
        watch.judge(slot, id, now);
    }
    watch.looked(target, now);
    // Best first in the look, newest look first in the list.
    for find in finds.iter().rev() {
        watch.add(find.clone());
    }
    Ok((finds, refused))
}

/// Where the watches are kept, by build.
fn store(cache_dir: &Path) -> PathBuf {
    cache_dir.join("upgrades.json")
}

fn all_kept(cache_dir: &Path) -> BTreeMap<String, Watch> {
    std::fs::read_to_string(store(cache_dir))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// What is kept for `build` (new when nothing is).
pub fn kept(cache_dir: &Path, build: &Path) -> Watch {
    all_kept(cache_dir)
        .remove(&crate::rotation::build_key(build))
        .unwrap_or_default()
}

pub fn keep(cache_dir: &Path, build: &Path, watch: &Watch) -> Result<()> {
    let mut all = all_kept(cache_dir);
    all.insert(crate::rotation::build_key(build), watch.clone());
    std::fs::create_dir_all(cache_dir)?;
    crate::pob_calc::files::write_replacing(&store(cache_dir), &serde_json::to_string(&all)?)
}

/// `poe2-pricer upgrades`.
pub struct Request {
    pub config: Config,
    pub cache_dir: PathBuf,
    pub file: Option<PathBuf>,
    pub looks: usize,
    pub rotation: Option<String>,
    pub json: bool,
}

/// Looks by hand, for agents: `looks` of them one after the other, by the
/// config's budget and the Trader's weights, kept apart from the overlay's
/// own (nothing is written).
pub fn run(req: Request) -> Result<()> {
    let build = crate::trader::build_path(req.file.as_deref())?;
    let options = crate::trader::options(&req.config, Some("securable"));
    let options = SearchOptions {
        rotation: req.rotation.clone(),
        ..options
    };
    let ask = Ask::new(&req.config, build, options)
        .context("set a budget first: --budget \"3 divine\"")?;
    let pricer =
        pricer_net::pricer::Pricer::new(&req.config, &req.cache_dir, &crate::check::endpoints())?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?;
    let shop = RareShop {
        pricer: std::sync::Arc::new(pricer),
        handle: runtime.handle().clone(),
        cache_dir: req.cache_dir.clone(),
        contact: req.config.contact_email.clone(),
        want: FETCHED,
        currency: req.config.display_currency.clone(),
        copies: crate::optimize::copies_kept(),
    };
    let mut watch = Watch::default();
    for _ in 0..req.looks {
        let looked = match look(&ask, &shop, &mut watch) {
            Ok(looked) => looked,
            Err(Held::Busy(wait)) => {
                anyhow::bail!("no room to spare: try again in {}s", wait.as_secs().max(1))
            }
            Err(Held::Memory) => anyhow::bail!("too little memory left for Path of Building"),
            Err(Held::SignIn(m) | Held::Failed(m)) => anyhow::bail!(m),
        };
        let Some(slot) = &looked.slot else {
            println!("Every slot was looked at within the hour.");
            break;
        };
        if req.json {
            println!(
                "{}",
                serde_json::json!({
                    "slot": slot, "found": looked.found, "refused": looked.refused,
                })
            );
            continue;
        }
        println!("{slot}: {} found", looked.found.len());
        for f in &looked.found {
            let price = f.price().map_or_else(String::new, |p| p.to_string());
            println!("  {} for {price}: {}", f.title, f.changes());
            for n in &f.notes {
                println!("    {n}");
            }
        }
        for (title, why) in &looked.refused {
            println!("  not {title}: {}", why.join("; "));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_watch_is_kept_for_each_build() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = Watch::default();
        w.last = Some(7);
        keep(dir.path(), Path::new("a.xml"), &w).unwrap();
        keep(dir.path(), Path::new("b.xml"), &Watch::default()).unwrap();
        assert_eq!(kept(dir.path(), Path::new("a.xml")), w);
        assert_eq!(kept(dir.path(), Path::new("b.xml")), Watch::default());
        assert_eq!(kept(dir.path(), Path::new("c.xml")), Watch::default());
    }

    #[test]
    fn a_look_needs_a_budget_and_buys_at_once() {
        let mut config = Config::default();
        let options = crate::trader::options(&config, Some("online"));
        assert!(Ask::new(&config, "a.xml".into(), options.clone()).is_none());
        config.upgrade_budget = "3 divine".into();
        let ask = Ask::new(&config, "a.xml".into(), options).unwrap();
        assert_eq!(ask.options.status, "securable");
        // A new budget judges anew without PoB weighing everything again.
        config.upgrade_budget = "4 divine".into();
        let other = Ask::new(&config, "a.xml".into(), ask.options.clone()).unwrap();
        assert_eq!(ask.weighed_by(None), other.weighed_by(None));
        assert_ne!(ask.judged_by(), other.judged_by());
    }
}
