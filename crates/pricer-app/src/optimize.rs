//! `poe2-pricer optimize`: the build optimizer from the command line. Path
//! of Building searches the main skill's support gems, its uniques for
//! each slot and the passive tree for the most of a goal, and the changes
//! are printed in order (best so far as they come). Nothing is changed in
//! the build.

use std::path::PathBuf;

use anyhow::{Context, Result};
use pricer_core::Config;
use pricer_core::optimize::{
    OptimizeInfo, OptimizeRequest, PassiveChoice, ROTATION_GOAL, UniquePrices,
};

pub struct Request {
    pub config: Config,
    pub cache_dir: PathBuf,
    pub file: Option<PathBuf>,
    pub ask: OptimizeRequest,
    /// Unique prices from a file, not poe.ninja.
    pub prices: Option<PathBuf>,
    pub save_prices: Option<PathBuf>,
    /// Passives always had, by name or id.
    pub always: Vec<String>,
    /// Only list the passives these words find.
    pub find_passive: Option<String>,
    /// The skill rotation of this name, for the rotation goal (none: the
    /// one picked for the build).
    pub rotation: Option<String>,
    /// Enemies in the pack for the rotation goal (none: the rotation's).
    pub pack: Option<u32>,
    /// Where the rotation goal's enemies stand (none: the rotation's):
    /// as `rotation --layout`.
    pub layout: Option<String>,
    /// How long the rotation goal's fight lasts (none: the rotation's), as
    /// `rotation --fight`.
    pub fight: Option<String>,
    /// The optimizer window's set-up, as JSON (a long search started from
    /// the window): asked instead of the command line's options.
    pub ask_file: Option<PathBuf>,
    /// The result in the order to buy it, too (the window's "Next buys").
    pub next_buys: bool,
    pub json: bool,
}

/// How bought rares are priced and searched for: in the unique prices'
/// currency (else the display one), with the listing status of the
/// settings, as the price checks. In one place for the optimizer and the
/// long search.
pub(crate) fn trade_as_set(
    ask: &mut OptimizeRequest,
    priced: Option<&UniquePrices>,
    config: &Config,
) {
    ask.currency = priced.map_or_else(|| config.display_currency.clone(), |p| p.currency.clone());
    ask.trade_status = crate::trader::status_of(config.listing_status).to_owned();
}

/// The unique prices: from the file given, else poe.ninja (none, with a
/// warning, if it can't be asked; an error if a budget needs them). `ask`
/// is the set-up searched, which has the budgets: the request's own is only
/// the command line's, without those of a set-up sent by the window.
pub(crate) fn unique_prices(req: &Request, ask: &OptimizeRequest) -> Result<Option<UniquePrices>> {
    if let Some(path) = &req.prices {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("can't read {}", path.display()))?;
        return Ok(Some(serde_json::from_str(&text).with_context(|| {
            format!("{} isn't a unique price list", path.display())
        })?));
    }
    let asked = || -> Result<UniquePrices> {
        let pricer = pricer_net::pricer::Pricer::new(
            &req.config,
            &req.cache_dir,
            &crate::check::endpoints(),
        )?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        Ok(runtime.block_on(pricer.unique_prices())?)
    };
    match asked() {
        Ok(p) => Ok(Some(p)),
        Err(e) if ask.has_budget() => Err(e.context("a budget needs poe.ninja's unique prices")),
        Err(e) => {
            eprintln!("uniques not priced: {e:#}");
            Ok(None)
        }
    }
}

/// The passives a name or id names: one id, or every node of a name
/// (small passives share theirs).
fn passives_named<'a>(list: &'a [PassiveChoice], asked: &str) -> Vec<&'a PassiveChoice> {
    if let Ok(id) = asked.trim().parse::<u32>() {
        return list.iter().filter(|p| p.id == id).collect();
    }
    list.iter()
        .filter(|p| p.name.eq_ignore_ascii_case(asked.trim()))
        .collect()
}

/// The build's kept skill rotation named `name` (none: the one picked).
fn kept_rotation(
    cache_dir: &std::path::Path,
    build: &std::path::Path,
    name: Option<&str>,
) -> Result<pricer_core::rotation::Rotation> {
    let mut kept = crate::rotation::read_kept(&crate::rotation::store(cache_dir));
    let key = crate::rotation::build_key(build);
    if let Some(name) = name
        && kept.names(&key)[0] != name
        && !kept.pick(&key, name)
    {
        anyhow::bail!(
            "this build has no skill rotation named {name:?}; its rotations: {}",
            kept.names(&key).join(", ")
        );
    }
    kept.builds
        .get(&key)
        .filter(|r| !r.steps.is_empty())
        .cloned()
        .context("no skill rotation is kept for this build: make one with `poe2-pricer rotation --step ... --save` or in the Skill rotation window")
}

/// Where weapon set 2's skill, named `name`, sits in the build.
pub(crate) fn set2_skill(
    build: &pricer_core::pob::CalcBuild,
    name: &str,
) -> Result<pricer_core::pob::SkillAt> {
    build.skill_named(name).with_context(|| {
        let names: Vec<&str> = build.skills.iter().map(|s| s.name.as_str()).collect();
        format!(
            "the build has no skill {name:?} for weapon set 2; it has: {}",
            names.join(", ")
        )
    })
}

fn passive_line(p: &PassiveChoice) -> String {
    format!(
        "{:>6}  {:<32} {:<8} {}{}",
        p.id,
        p.name,
        p.kind,
        if p.alloc { "(allocated) " } else { "" },
        p.stats.join("; ")
    )
}

/// The build found and loaded, the goal checked, the passives asked for
/// found, the prices fetched. None when only passives were listed
/// (`--find-passive`).
pub(crate) fn prepare(req: &Request) -> Result<Option<Prepared>> {
    prepare_with(req, None)
}

/// [`prepare`] for a search under way whose build changed: `kept`, the
/// prices it has, do when poe.ninja can't be asked just then (`priced` is
/// none: the caller goes on with them). Without this an outage in that
/// moment read as a build that can't be searched, and the search stayed on
/// the old one.
pub(crate) fn prepare_with(
    req: &Request,
    kept: Option<&std::collections::BTreeMap<String, f64>>,
) -> Result<Option<Prepared>> {
    let path = crate::trader::build_path(req.file.as_deref())?;
    let dir = crate::pob_calc::resolve(&req.cache_dir)?;
    let mut calc = crate::pob_calc::Calc::start(&dir, &req.cache_dir.join("pob-calc"))?;
    let build = calc.load(&path)?.clone();
    // The window's set-up as it sent it (a long search started there),
    // else the command line's.
    let mut ask = match &req.ask_file {
        Some(file) => {
            let text = std::fs::read_to_string(file)
                .with_context(|| format!("can't read {}", file.display()))?;
            serde_json::from_str(&text)
                .with_context(|| format!("{} isn't an optimizer set-up", file.display()))?
        }
        None => req.ask.clone(),
    };
    if req.rotation.is_some() {
        ask.goal = ROTATION_GOAL.into();
    }
    // The set-up's own skill before the config's: a long search goes on
    // for the skill it was started for, whatever is picked in the app by
    // then.
    let skill = ask
        .skill
        .clone()
        .unwrap_or_else(|| req.config.pob_skill.clone());
    let main = build.skill_named(&skill);
    if !skill.is_empty() && main.is_none() {
        let names: Vec<&str> = build.skills.iter().map(|s| s.name.as_str()).collect();
        anyhow::bail!(
            "the build has no skill {skill:?}; it has: {}",
            names.join(", ")
        );
    }
    let facts = calc.optimize_facts(main)?;
    // Named from here on, for the search's file to be its own.
    if ask.skill.is_none() && ask.goal != ROTATION_GOAL {
        ask.skill = facts
            .build
            .main_name()
            .or(build.main_name())
            .map(str::to_owned);
    }
    // The window sends its rotation (its pack set there); the command line
    // takes the build's kept one.
    if ask.goal == ROTATION_GOAL && (ask.rotation.is_none() || req.rotation.is_some()) {
        let mut rotation = kept_rotation(&req.cache_dir, &path, req.rotation.as_deref())?;
        if let Some(n) = req.pack {
            if !(1..=pricer_core::rotation::PACK_MAX).contains(&n) {
                anyhow::bail!("--pack: 1 to {} enemies", pricer_core::rotation::PACK_MAX);
            }
            rotation.pack = n;
            rotation.layout = None;
        }
        if req.layout.is_some() || req.fight.is_some() {
            crate::rotation::Overrides {
                layout: req.layout.clone(),
                fight: req.fight.clone(),
                ..Default::default()
            }
            .apply(&mut rotation)?;
        }
        ask.rotation = Some(rotation);
    }
    let known = ["damage", "defence", "both", ROTATION_GOAL];
    if !known.contains(&ask.goal.as_str()) && !facts.goals.iter().any(|g| g.stat == ask.goal) {
        let stats: Vec<&str> = facts.goals.iter().map(|g| g.stat.as_str()).collect();
        anyhow::bail!(
            "Path of Building shows no {} for this build; goals: damage, defence, both, rotation, {}",
            ask.goal,
            stats.join(", ")
        );
    }
    if ask.points == u32::MAX {
        ask.points = facts.spare_points.unwrap_or(0);
    }
    // Weapon set 2's skill, found in the build as the main one is, and its
    // goal checked against what PoB shows (a rotation is set 1's alone).
    if let Some(sets) = ask.weapon_sets.as_mut() {
        sets.main = Some(set2_skill(&build, &sets.skill)?);
        let known = ["damage"];
        if !known.contains(&sets.goal.as_str()) && !facts.goals.iter().any(|g| g.stat == sets.goal)
        {
            let stats: Vec<&str> = facts.goals.iter().map(|g| g.stat.as_str()).collect();
            anyhow::bail!(
                "weapon set 2 can't be searched for {}; goals: damage, {}",
                sets.goal,
                stats.join(", ")
            );
        }
    }
    if let Some(words) = &req.find_passive {
        let found: Vec<&PassiveChoice> =
            facts.passives.iter().filter(|p| p.matches(words)).collect();
        if found.is_empty() {
            println!("no passive has {words:?}");
        }
        for p in found {
            println!("{}", passive_line(p));
        }
        return Ok(None);
    }
    for asked in &req.always {
        let found = passives_named(&facts.passives, asked);
        if found.is_empty() {
            anyhow::bail!("the tree has no passive {asked:?} (find one with --find-passive)");
        }
        let notable: Vec<&&PassiveChoice> = found.iter().filter(|p| p.kind != "Normal").collect();
        if found.len() > 1 && notable.len() != 1 {
            let lines: Vec<String> = found.iter().map(|p| passive_line(p)).collect();
            anyhow::bail!(
                "{} passives are named {asked:?}; give one by its id:\n{}",
                found.len(),
                lines.join("\n")
            );
        }
        let one = notable.first().map(|p| **p).unwrap_or(found[0]);
        ask.always.push(one.id);
    }
    let mut priced = None;
    if ask.needs_prices() {
        priced = match unique_prices(req, &ask) {
            Err(e) if kept.is_some_and(|k| !k.is_empty()) => {
                eprintln!("prices not refreshed ({e:#}); going on with those it had");
                None
            }
            got => got?,
        };
        if let Some(p) = &priced {
            ask.prices = p.prices.clone();
            if let Some(path) = &req.save_prices {
                std::fs::write(path, serde_json::to_string_pretty(p)?)
                    .with_context(|| format!("can't write {}", path.display()))?;
            }
            if ask.budget > 0.0 {
                eprintln!("anything bought up to {} each", p.show(ask.budget));
            }
            for (slot, b) in &ask.slot_budgets {
                eprintln!("{slot}: up to {}", p.show(*b));
            }
        }
    }
    for (slot, kinds) in &ask.slot_kinds {
        eprintln!("{slot}: {}", kinds.join(" or "));
    }
    eprintln!(
        "build: {}; {} for {}; {} passive points to spend, {} to refund",
        path.display(),
        facts.goal_label(&ask.goal),
        facts
            .build
            .main_name()
            .or(build.main_name())
            .unwrap_or("the main skill"),
        if ask.passives { ask.points } else { 0 },
        if ask.passives { ask.respec } else { 0 },
    );
    if let Some(sets) = &ask.weapon_sets {
        let (one, two) = sets.shares();
        eprintln!(
            "weapon set 2: {} for {}; set 1 counts {one}%, set 2 {two}%",
            facts.goal_label(&sets.goal),
            sets.skill
        );
    }
    // The DPS to EHP balance is part of what's scored: it goes in the name
    // the long search's finds are shown under.
    let goal_label = pricer_core::optimize::balance_label(&facts.goal_label(&ask.goal), &ask);
    let before = facts.before.clone();
    Ok(Some(Prepared {
        path,
        pob: dir,
        ask,
        priced,
        goal_label,
        before,
        calc,
        main,
        spare_points: facts.spare_points,
        used_points: facts.used_points,
    }))
}

/// What the optimizer's bought rares are searched with: the app's
/// Pricer (its limiter shared with everything else the app sends, rule
/// 4), the sign-in's place, and what a slot's search asks for.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct RareShop {
    pub pricer: std::sync::Arc<pricer_net::pricer::Pricer>,
    /// A multi-threaded runtime's: the optimizer's own thread blocks on
    /// it (a current-thread runtime's handle can't drive its timers).
    pub handle: tokio::runtime::Handle,
    pub cache_dir: PathBuf,
    pub contact: String,
    /// Listings fetched per slot (the Trader's own setting).
    pub want: usize,
    /// The currency prices (and each slot's budget) are put in (the
    /// unique prices').
    pub currency: String,
    /// The uniques' copies looked up (see [`RareShop::copy_async`]), kept a
    /// while: a long search's workers each ask for the same ones.
    pub copies: CopiesKept,
}

/// Listings of uniques' copies by their search, for an hour (as long as
/// poe.ninja's prices are kept).
pub(crate) type CopiesKept = std::sync::Arc<
    std::sync::Mutex<pricer_net::cache::TtlCache<String, crate::pob_calc::RareListings>>,
>;

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn copies_kept() -> CopiesKept {
    let hour = std::time::Duration::from_secs(3600);
    std::sync::Arc::new(std::sync::Mutex::new(pricer_net::cache::TtlCache::new(
        hour,
    )))
}

#[cfg_attr(not(windows), allow(dead_code))]
impl RareShop {
    /// A slot's search sent (PoB's weighted query, capped at the slot's
    /// `budget`, in the shop's currency; none: any price) and its listings
    /// fetched, each priced in the shop's currency; over the budget, or
    /// not to be priced with one, left out (as a unique without a price is
    /// under a budget). The budget comes with each slot's search, not with
    /// the shop: each slot has its own (picked on the window's inventory).
    pub fn search(
        &self,
        query: &serde_json::Value,
        budget: Option<f64>,
    ) -> Result<crate::pob_calc::RareListings, crate::pob_calc::RareSearchError> {
        self.handle.block_on(self.search_async(query, budget))
    }

    async fn search_async(
        &self,
        query: &serde_json::Value,
        budget: Option<f64>,
    ) -> Result<crate::pob_calc::RareListings, crate::pob_calc::RareSearchError> {
        use crate::pob_calc::{RareListings, RareSearchError};
        // One copy of a unique, not a slot's weighted search.
        if let Some(copy) = query.get("copy_of") {
            return self.copy_async(copy).await;
        }
        let stop = |message: String| RareSearchError {
            message,
            again: false,
        };
        // The real site takes weighted searches only signed in (PoB's
        // sign-in with trade, rule 7), as the Trader's; a stand-in needs none.
        let bearer = if self.pricer.trades_on_the_real_site() {
            Some(self.bearer().await.map_err(stop)?)
        } else {
            None
        };
        let rates = self.pricer.current_rates().await;
        let mut query = query.clone();
        if let Some(budget) = budget {
            // The site's filter is in exalted equivalent; conversion lives
            // in Rates (one source of truth). Without rates the cap is
            // only put on when the budget is in exalted already; the
            // listings are filtered below either way.
            let max = if self.currency == "exalted" {
                Some(budget)
            } else {
                rates.as_ref().and_then(|r| {
                    let value = r.to_primary(budget, &self.currency)?;
                    Some(r.from_primary(value, "exalted")?.amount)
                })
            };
            if let Some(max) = max {
                query = pricer_core::trader::with_max_price(&query, max);
            }
        }
        let found = self
            .pricer
            .trader_search(&query, self.want, bearer.as_ref())
            .await
            .map_err(search_error)?;
        let rates = rates.or(found.rates);
        let listings = found
            .results
            .into_iter()
            .filter_map(|result| {
                let price = self.price_of(&result, rates.as_ref());
                match (budget, price) {
                    (Some(b), Some(p)) if p > b => None,
                    (Some(_), None) => None,
                    _ => Some((result, price)),
                }
            })
            .collect();
        Ok(RareListings {
            listings,
            url: found.url,
        })
    }

    /// A listing's asking price in the shop's currency.
    fn price_of(
        &self,
        result: &pricer_core::trade::FetchResult,
        rates: Option<&pricer_core::price::Rates>,
    ) -> Option<f64> {
        let p = result.listing.price.as_ref()?;
        if p.currency == self.currency {
            return Some(p.amount);
        }
        let r = rates?;
        Some(
            r.from_primary(r.to_primary(p.amount, &p.currency)?, &self.currency)?
                .amount,
        )
    }

    /// The cheapest listings of one copy of a unique (`copy`: a
    /// [`pricer_core::trader::UniqueCopy`]), for its price: poe.ninja has
    /// one price a name, the cheapest copy's whatever its mods. One search
    /// and one fetch, anonymous as every search but the weighted ones
    /// (rule 7), through the app's limiter (rule 4). None when the site
    /// doesn't know one of its mods: the price isn't known then.
    async fn copy_async(
        &self,
        copy: &serde_json::Value,
    ) -> Result<crate::pob_calc::RareListings, crate::pob_calc::RareSearchError> {
        let bad = |message: String| crate::pob_calc::RareSearchError {
            message,
            again: false,
        };
        let copy: pricer_core::trader::UniqueCopy =
            serde_json::from_value(copy.clone()).map_err(|e| bad(e.to_string()))?;
        let stats = self.pricer.trade_stats().await.map_err(search_error)?;
        let query = match pricer_core::trader::copy_query(&copy, &stats) {
            Ok(query) => query,
            Err(unknown) => {
                tracing::warn!(name = %copy.name, %unknown, "the trade site has no such mod");
                // Not "none for sale": nobody was asked. Only this one goes
                // without a price (`again`), the next may be known.
                return Err(crate::pob_calc::RareSearchError {
                    message: format!("the trade site's list has no \"{unknown}\""),
                    again: true,
                });
            }
        };
        let key = query.to_string();
        let lock = || {
            self.copies
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        };
        let kept = lock().get(&key);
        if let Some(kept) = kept {
            return Ok(kept);
        }
        let found = self
            .pricer
            .unique_listings(&query, pricer_core::trader::LISTINGS_PER_UNIQUE)
            .await
            .map_err(search_error)?;
        let listings = found
            .results
            .into_iter()
            .map(|result| {
                let price = self.price_of(&result, found.rates.as_ref());
                (result, price)
            })
            .collect();
        let found = crate::pob_calc::RareListings {
            listings,
            url: found.url,
        };
        lock().insert(key, found.clone());
        Ok(found)
    }

    #[cfg(windows)]
    pub(crate) async fn bearer(&self) -> Result<pricer_net::trade::Bearer, String> {
        crate::pob_import::trade_bearer(&self.contact, &self.cache_dir)
            .await
            .map_err(|e| format!("{e:#}"))
    }

    /// GGG's sign-in is kept with DPAPI, on Windows only.
    #[cfg(not(windows))]
    pub(crate) async fn bearer(&self) -> Result<pricer_net::trade::Bearer, String> {
        let _ = (&self.contact, &self.cache_dir);
        Err(
            "buying rares on the real trade site needs the GGG sign-in, kept on Windows only"
                .into(),
        )
    }
}

/// Why a search failed, for the driver. Held back by this app's own pacing
/// (nothing sent): only this one goes without; anything else stops the
/// asking.
#[cfg_attr(not(windows), allow(dead_code))]
fn search_error(e: pricer_net::NetError) -> crate::pob_calc::RareSearchError {
    use pricer_net::NetError;
    crate::pob_calc::RareSearchError {
        again: matches!(
            e,
            NetError::RateLimited { .. } | NetError::FailedRecently { .. }
        ),
        message: e.to_string(),
    }
}

/// What a search needs, made ready from the request: the build, PoB,
/// what's asked (prices in), and the unique prices.
pub(crate) struct Prepared {
    pub path: PathBuf,
    /// The PoB folder the helper runs.
    pub pob: PathBuf,
    pub ask: OptimizeRequest,
    pub priced: Option<UniquePrices>,
    /// The goal's label ("Poison DPS").
    pub goal_label: String,
    pub before: Option<pricer_core::optimize::Numbers>,
    /// A helper with the build loaded (the CLI's search runs on it).
    pub calc: crate::pob_calc::Calc,
    pub main: Option<pricer_core::pob::SkillAt>,
    /// PoB's count of the build's passive points not spent, and spent
    /// (a long search follows them as the character levels).
    pub spare_points: Option<u32>,
    pub used_points: Option<u32>,
}

pub fn run(req: Request) -> Result<()> {
    let Some(Prepared {
        ask,
        priced,
        mut calc,
        main,
        ..
    }) = prepare(&req)?
    else {
        return Ok(());
    };
    let mut ask = ask;
    let mut shown = 0;
    let json = req.json;
    // A stop file left from an earlier search would stop this one at its
    // first look; `Calc::optimize` honours one it finds (a Stop pressed
    // while a search starts), so a stale one is cleared here.
    let _ = std::fs::remove_file(crate::pob_calc::stop_file(&req.cache_dir.join("pob-calc")));
    // Likewise a skip list left from the window's last search.
    let _ = std::fs::remove_file(crate::pob_calc::skip_file(&req.cache_dir.join("pob-calc")));
    // Bought rares: priced in the unique prices' currency (else the
    // display one), and under the same budget as a unique.
    trade_as_set(&mut ask, priced.as_ref(), &req.config);
    let asking = ask.asks_the_trade_site();
    // Its own runtime, multi-threaded: the search's thread blocks on it
    // while a slot's listings come (see RareShop::handle).
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?;
    let shop = if asking {
        let pricer = pricer_net::pricer::Pricer::new(
            &req.config,
            &req.cache_dir,
            &crate::check::endpoints(),
        );
        Some(pricer.map(|pricer| RareShop {
            pricer: std::sync::Arc::new(pricer),
            handle: runtime.handle().clone(),
            cache_dir: req.cache_dir.clone(),
            contact: req.config.contact_email.clone(),
            want: req.config.trader_listings as usize,
            currency: ask.currency.clone(),
            copies: copies_kept(),
        }))
    } else {
        None
    };
    let mut search = |query: &serde_json::Value, budget: Option<f64>| match &shop {
        Some(Ok(shop)) => shop.search(query, budget),
        Some(Err(e)) => Err(crate::pob_calc::RareSearchError {
            message: e.to_string(),
            again: false,
        }),
        None => Err(crate::pob_calc::RareSearchError {
            message: "the trade site is not at hand".into(),
            again: false,
        }),
    };
    let info = calc.optimize_with(
        &ask,
        main,
        &mut |p| {
            if !json {
                for m in p.moves.iter().skip(shown) {
                    // A move with no gain of its own (set 2's skill
                    // turned on for set 2) has nothing in brackets.
                    if m.gain.is_empty() {
                        eprintln!("  … {}", m.text);
                    } else {
                        eprintln!("  … {} ({})", m.text, m.gain);
                    }
                }
                shown = p.moves.len();
            }
        },
        Some(&mut search),
    )?;
    let order = if req.next_buys {
        drop(calc);
        next_buys(&req, &ask, &info, priced.as_ref())?
    } else {
        None
    };
    if json {
        let mut out = serde_json::to_value(&info)?;
        if let Some(n) = &order {
            out["next_buys"] = serde_json::to_value(n)?;
        }
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }
    print(&info, priced.as_ref());
    if let Some(n) = &order {
        print_next_buys(&info, n, priced.as_ref());
    }
    Ok(())
}

/// The search's result in the order to buy it, as the window works it out.
fn next_buys(
    req: &Request,
    ask: &OptimizeRequest,
    info: &OptimizeInfo,
    priced: Option<&UniquePrices>,
) -> Result<Option<pricer_core::next_buys::NextBuys>> {
    let path = crate::trader::build_path(req.file.as_deref())?;
    let calc_dir = req.cache_dir.join("pob-calc");
    let ask = crate::pob_calc::NextBuysAsk::new(
        crate::pob_calc::build_text(&calc_dir, &path)?,
        pricer_core::next_buys::buys(info, &Default::default(), true, priced),
        ask,
        ask.skill.clone(),
    );
    let dir = crate::pob_calc::resolve(&req.cache_dir)?;
    let skill = ask.skill.as_deref().or(Some(req.config.pob_skill.as_str()));
    ask.work_out(
        skill,
        &|| crate::pob_calc::Calc::start_with(&dir, &calc_dir, true),
        &mut |n| eprintln!("  … next buys: {} settled", n.steps.len()),
    )
}

fn print_next_buys(
    info: &OptimizeInfo,
    n: &pricer_core::next_buys::NextBuys,
    priced: Option<&UniquePrices>,
) {
    let money = |v: f64| priced.map_or_else(|| format!("{v:.1}"), |p| p.show(v));
    println!("in the order to buy them:");
    for (at, s) in n.steps.iter().enumerate() {
        let price = match s.price {
            _ if s.free => "free".to_owned(),
            Some(p) => money(p),
            None => "no price".to_owned(),
        };
        let before = n.before_step(at);
        println!(
            "  {}. {price}: goal {:.0} to {:.0}, EHP {:.0} to {:.0}",
            at + 1,
            before.score,
            s.after.score,
            before.ehp.unwrap_or(0.0),
            s.after.ehp.unwrap_or(0.0)
        );
        for m in &s.moves {
            println!("       {}", info.moves[*m].text);
        }
        for why in &s.mends {
            println!("       (together: {why})");
        }
    }
    if n.left > 0 {
        println!("  {} more after these", n.left);
    }
}

fn print(info: &OptimizeInfo, priced: Option<&UniquePrices>) {
    println!(
        "PoB ran {} calculations in {:.0}s",
        info.tried, info.seconds
    );
    for note in &info.notes {
        println!("{note}");
    }
    if info.moves.is_empty() {
        println!("nothing found that gains");
        return;
    }
    println!("changes, in order:");
    for m in &info.moves {
        let price = match (priced, m.kind.as_str()) {
            (Some(p), "item" | "jewel" | "flask") if m.is_bought() => m
                .price
                .map(|v| format!("  {}", p.show(v)))
                .unwrap_or_else(|| "  no price".into()),
            _ => String::new(),
        };
        // A bought rare: its asking price as listed, and who sells it.
        let price = match &m.listing {
            Some(b) => format!(
                "  {} from {}",
                b.asking()
                    .map_or_else(|| "no price".into(), |a| a.to_string()),
                b.seller()
            ),
            None => price,
        };
        let text = match &m.skill {
            Some(skill) => format!("{} (on {skill})", m.text),
            None => m.text.clone(),
        };
        println!("  {:<12} {text:<50} {}{price}", m.kind_label(), m.gain);
        if let Some(b) = &m.listing {
            println!("  {:<12} found by {}", "", b.url);
        }
    }
    if let Some(p) = priced {
        let (cost, unpriced) = info.uniques_cost();
        if cost > 0.0 || unpriced > 0 {
            let more = if unpriced > 0 {
                format!(" ({unpriced} without a price)")
            } else {
                String::new()
            };
            println!("items bought cost about {}{more}", p.show(cost));
        }
    }
    for line in info.summary() {
        println!("{line}");
    }
    for line in &info.lines {
        if let Some(text) = pricer_core::optimize::tidy_line(&line.text) {
            println!("  {text}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window's set-up (its file) has the budgets, not the command
    /// line: with one and no prices, nothing a budget covers could be
    /// tried, and a long search went on for days all the same (until
    /// 2026-12-24). Said at once instead.
    #[test]
    #[ignore = "needs POE2_PRICER_POB_DIR (a clone of PathOfBuilding-PoE2) and the built helper"]
    fn a_budget_in_the_windows_set_up_needs_prices() {
        std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let cache = tempfile::tempdir().unwrap();
        let build = cache.path().join("build.xml");
        std::fs::write(&build, include_str!("../../../fixtures/pob/build.xml")).unwrap();
        let set_up = cache.path().join("ask.json");
        let ask_with = |budget: f64| {
            let ask = OptimizeRequest {
                budget,
                ..OptimizeRequest::default()
            };
            std::fs::write(&set_up, serde_json::to_string(&ask).unwrap()).unwrap();
            Request {
                // No contact: nothing can be asked of poe.ninja.
                config: Config::default(),
                cache_dir: cache.path().to_owned(),
                file: Some(build.clone()),
                ask: OptimizeRequest::default(),
                prices: None,
                save_prices: None,
                always: Vec::new(),
                find_passive: None,
                rotation: None,
                pack: None,
                layout: None,
                fight: None,
                ask_file: Some(set_up.clone()),
                next_buys: false,
                json: false,
            }
        };
        let said = prepare(&ask_with(50.0)).map(|_| ()).unwrap_err();
        assert!(format!("{said:#}").contains("a budget needs"), "{said:#}");
        // Its build changed while poe.ninja is out: the prices it has do.
        let had = [("Andvarius".to_owned(), 1.0)].into();
        let on = prepare_with(&ask_with(50.0), Some(&had)).unwrap().unwrap();
        assert!(on.priced.is_none());
        assert!(prepare(&ask_with(0.0)).unwrap().unwrap().priced.is_none());
    }
}
