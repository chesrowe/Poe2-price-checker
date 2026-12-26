//! The crafting advisor's part between its sums (`pricer_core::craft::
//! advisor`) and its screen (`gui/advisor.rs`): which item is being crafted,
//! what is asked of the trade site and when, and the answer worked out again
//! as prices come in.
//!
//! How it goes, as Ches asked for it (2026-12-26): an item is brought in, by
//! the price check key while the advisor is on screen or from a price check's
//! Craft button. The steps show at once, by typical prices; then a few real
//! trade searches, one each half minute, settle what the results that matter
//! sell for, and the steps are worked out again after each. The player does
//! the steps in the game and presses the price check key on the item: it is
//! known as the one being crafted ([`Follow`]), so no price check opens; its
//! new modifiers are read and the next steps show. Nothing waits for a
//! Path of Building import.
//!
//! Nothing here draws or touches the network, so its rules are tested on
//! any system.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use pricer_core::craft::advisor::{self, Bench, Costs, Market};
use pricer_core::craft::advisor_words::{self as words, Outcome, Step};
use pricer_core::craft::item::copy_text;
use pricer_core::craft::kit::{Kit, Pool};
use pricer_core::craft::orbs::{self, CraftItem};
use pricer_core::craft::pool;
use pricer_core::craft::session::Session;
use pricer_core::item::Rarity;
use pricer_core::price::{Money, Rates};
use pricer_core::upgrade_watch::Budget;
use pricer_core::{ParsedItem, craft::priced};

/// How many real prices the answer for a base rests on at most. Each is a
/// whole price check: more would keep the trade site's limits busy for
/// little, since after six every result that matters has one near it.
const CHECKS: usize = 6;
/// How long prices are believed, the currencies' and the items'.
const FRESH: Duration = Duration::from_secs(3600);
/// After a failure that names no wait of its own.
const DOWN_WAIT: Duration = Duration::from_secs(60);

/// Which items copied in the game go to the advisor, not to a price check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Follow {
    /// Nothing is being crafted: the first piece of gear copied is it.
    Any,
    /// The item being crafted, as it comes back after a step. The game's
    /// copy has nothing that names one item for sure, so it is known by
    /// what no currency changes: its base and item level.
    Only { base: String, item_level: u32 },
}

impl Follow {
    /// Whether `item` is for the advisor.
    pub fn takes(&self, item: &ParsedItem) -> bool {
        // What the simulator can't craft is price checked as ever.
        let gear = matches!(item.rarity, Rarity::Normal | Rarity::Magic | Rarity::Rare)
            && item.item_level.is_some()
            && pricer_core::category::trade_category(item)
                .is_some_and(|c| !pricer_core::pob::slots_for(c).is_empty());
        gear && match self {
            Follow::Any => true,
            Follow::Only { base, item_level } => {
                item.base_type.as_deref() == Some(base.as_str())
                    && item.item_level == Some(*item_level)
            }
        }
    }
}

/// One craft, ready to show. Sums are in Exalted Orbs.
#[derive(Debug, Clone)]
pub struct Craft {
    pub name: String,
    /// What the first step uses up, by the game's names.
    pub uses: Vec<String>,
    pub cost: f64,
    /// The average profit over selling the item as it is.
    pub profit: f64,
    /// How often it ends worse off, 0 to 1.
    pub losing: f64,
    pub spend_most: f64,
    pub steps: Vec<Step>,
    pub results: Vec<Outcome>,
}

/// The advisor's answer for the item as it is.
#[derive(Debug, Clone)]
pub struct Answer {
    /// What it sells for now.
    pub now: f64,
    pub crafts: Vec<Craft>,
    /// The step instead of a craft, when none makes money on average.
    pub sell: Option<Step>,
    /// Currencies with no price: what uses them isn't tried.
    pub unpriced: Vec<String>,
    pub over_budget: usize,
    /// The item whose real price would settle the most, and its score.
    to_price: Option<(f64, CraftItem)>,
    /// The item's own score.
    score: f64,
}

/// What one answer is worked out from.
struct Question {
    session: Session,
    pool: Pool,
    costs: Arc<Costs>,
    market: Market,
    budget: f64,
    key: String,
}

fn answer(kit: &Kit, q: &Question, stop: &dyn Fn() -> bool) -> Option<Answer> {
    let bench = Bench::new(kit, &q.session, &q.pool);
    // The same luck every time: the answer changes with the prices, never
    // by itself.
    const SEED: u64 = 1;
    let got = advisor::advise(
        &bench, &q.session, &q.costs, &q.market, q.budget, SEED, stop,
    )?;
    let sell = got.sell().then(|| words::sell_step(&q.session, got.now));
    let to_price = got.to_price(&q.market).map(|item| {
        let item = advisor::worded(&item, kit);
        (bench.score(&item), item)
    });
    let crafts = got
        .crafts
        .iter()
        .map(|a| {
            let results = words::outcomes(a, &q.session, &bench, kit, &q.market, got.now);
            Craft {
                name: words::short_name(&a.first, &kit.data),
                uses: a.uses.clone(),
                cost: a.cost,
                profit: a.profit,
                losing: a.losing,
                spend_most: a.spend_most,
                steps: words::steps(
                    &a.first, &q.session, &bench, kit, &q.costs, &results, &q.key,
                ),
                results,
            }
        })
        .collect();
    Some(Answer {
        now: got.now,
        crafts,
        sell,
        unpriced: got.unpriced,
        over_budget: got.over_budget,
        to_price,
        score: bench.score(&q.session.item),
    })
}

/// The item being crafted.
struct Brought {
    /// As it was last copied.
    found: ParsedItem,
    session: Session,
    pool: Pool,
    /// Its own price was asked for, or needn't be.
    own_asked: bool,
    /// Changed since by a result picked in the window: the copy is older.
    by_hand: bool,
}

/// An answer being worked out on a thread of its own.
struct Working {
    stop: Arc<AtomicBool>,
    done: Arc<Mutex<Option<Option<Answer>>>>,
}

impl Drop for Working {
    /// Nobody waits for it any more: the item or the budget changed.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A question for the network, answered with its number.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// What these currencies cost.
    Costs(Vec<String>),
    /// What this item sells for.
    Price(u64, Box<ParsedItem>),
}

/// Why a question has no answer, and when to ask again (the wait the server
/// named, if it did).
#[derive(Debug, Clone)]
pub struct Refused {
    pub why: String,
    pub wait: Option<Duration>,
    /// It is about this item alone: the others are still worth asking for.
    pub this_item: bool,
}

struct Priced {
    costs: Arc<Costs>,
    rates: Rates,
    /// For which base (each uses its own essences and bones), and when.
    base: String,
    at: Instant,
}

pub struct Advisor {
    /// Its tab is on screen.
    pub open: bool,
    /// The most to spend, as the config writes it: `1 divine`.
    pub budget: String,
    waiting: Option<ParsedItem>,
    item: Option<Brought>,
    /// Why the item brought can't be crafted.
    pub problem: Option<String>,
    priced: Option<Priced>,
    costs_asked: bool,
    /// What each base's items sell for, learned from real prices, and since
    /// when.
    markets: HashMap<String, (Market, Instant)>,
    /// The item asked about: its number, base and score.
    asking: Option<(u64, String, f64)>,
    count: u64,
    /// Nothing is asked before this.
    not_before: Option<Instant>,
    /// Between two trade searches.
    pause: Duration,
    /// Why the last question went unanswered.
    pub note: Option<String>,
    /// Something changed since the answer was worked out.
    stale: bool,
    working: Option<Working>,
    pub answer: Option<Answer>,
    /// Which craft's steps are shown.
    pub shown: usize,
    /// Which of its results is open, for the player to pick what came up.
    pub picking: Option<usize>,
}

impl Advisor {
    /// `pause`: between two trade searches (`crate::shop::pause`).
    pub fn new(budget: &str, pause: Duration) -> Advisor {
        Advisor {
            open: false,
            budget: budget.to_owned(),
            waiting: None,
            item: None,
            problem: None,
            priced: None,
            costs_asked: false,
            markets: HashMap::new(),
            asking: None,
            count: 0,
            not_before: None,
            pause,
            note: None,
            stale: false,
            working: None,
            answer: None,
            shown: 0,
            picking: None,
        }
    }

    /// An item to craft, or the one being crafted as a step left it. Opened
    /// once the simulator's data is in ([`Self::tick`]).
    pub fn bring(&mut self, item: ParsedItem) {
        self.waiting = Some(item);
    }

    /// Puts the item away, for another to be brought.
    pub fn put_away(&mut self) {
        self.waiting = None;
        self.item = None;
        self.problem = None;
        self.changed();
        self.answer = None;
    }

    /// Which copied items are for it now; `None` while it isn't on screen.
    pub fn follow(&self) -> Option<Follow> {
        self.open.then(|| match &self.item {
            None => Follow::Any,
            Some(b) => Follow::Only {
                base: b.session.base.name.clone(),
                item_level: b.session.item.item_level,
            },
        })
    }

    pub fn session(&self) -> Option<&Session> {
        self.item.as_ref().map(|b| &b.session)
    }

    /// The base's pool, for the tiers.
    pub fn entries<'a>(&self, kit: &'a Kit) -> Vec<pool::Entry<'a>> {
        self.item
            .as_ref()
            .map(|b| kit.entries(&b.pool))
            .unwrap_or_default()
    }

    /// The item's picture and name plate come from the copy.
    pub fn found(&self) -> Option<&ParsedItem> {
        self.item.as_ref().map(|b| &b.found)
    }

    /// The item as it is now, for the simulator to open.
    pub fn to_simulate(&self) -> Option<ParsedItem> {
        let b = self.item.as_ref()?;
        let mut item = b.found.clone();
        if b.by_hand {
            item = priced::as_checked(&b.found, &b.session.item, |_| None);
            item.copied = copy_text(&b.found.copied, &b.session.item);
        }
        Some(item)
    }

    /// The answer no longer fits: it is worked out again.
    fn changed(&mut self) {
        self.stale = true;
        self.working = None;
    }

    pub fn set_budget(&mut self, text: String) {
        if self.budget != text {
            self.budget = text;
            self.changed();
        }
    }

    /// The player says which result came up, instead of copying the item.
    pub fn got(&mut self, item: CraftItem) {
        if let Some(b) = &mut self.item {
            b.session = Session::new(item, b.session.base.clone());
            b.own_asked = false;
            b.by_hand = true;
        }
        self.shown = 0;
        self.picking = None;
        self.answer = None;
        self.changed();
    }

    /// A budget in Exalted Orbs; `None` when none is set, or no rate says.
    fn budget_exalted(&self) -> Option<f64> {
        let rates = self.priced.as_ref().map(|p| &p.rates);
        Budget::parse(&self.budget)?.exalted(rates)
    }

    fn market(&self) -> Market {
        self.session()
            .and_then(|s| self.markets.get(&s.base.name))
            .filter(|(_, since)| since.elapsed() < FRESH)
            .map(|(m, _)| m.clone())
            .unwrap_or_default()
    }

    /// How many real trade searches the prices rest on.
    pub fn checks(&self) -> usize {
        self.market().checks()
    }

    /// What it costs to know: the currencies' prices are in.
    pub fn has_costs(&self) -> bool {
        self.priced.is_some()
    }

    pub fn has_budget(&self) -> bool {
        Budget::parse(&self.budget).is_some()
    }

    pub fn working(&self) -> bool {
        self.working.is_some() || self.stale
    }

    /// A trade search is out, or another will follow.
    pub fn pricing(&self) -> bool {
        self.asking.is_some() || self.next_price().is_some()
    }

    /// Called each frame while the tab is on screen: takes in an item or an
    /// answer, and starts working one out. `wake` is called from the thread
    /// once it is done.
    pub fn tick(&mut self, kit: &Arc<Kit>, key: &str, wake: impl Fn() + Send + 'static) {
        if let Some(item) = self.waiting.take() {
            self.open_item(kit, item);
        }
        let done = self
            .working
            .as_ref()
            .and_then(|w| w.done.lock().unwrap_or_else(PoisonError::into_inner).take());
        if let Some(answer) = done {
            self.working = None;
            if let Some(answer) = answer {
                // The same craft stays open when the order changed under it.
                let open = self.answer.as_ref().and_then(|a| {
                    // The first is "the best", whatever that is.
                    a.crafts.get(self.shown).filter(|_| self.shown > 0)
                });
                self.shown = open
                    .and_then(|c| {
                        answer
                            .crafts
                            .iter()
                            .position(|n| n.uses == c.uses && n.name == c.name)
                    })
                    .unwrap_or(0);
                self.answer = Some(answer);
            }
        }
        if !self.stale || self.working.is_some() {
            return;
        }
        let (Some(b), Some(p), Some(budget)) = (&self.item, &self.priced, self.budget_exalted())
        else {
            return;
        };
        if p.base != b.session.base.name {
            return;
        }
        let q = Question {
            session: b.session.clone(),
            pool: b.pool.clone(),
            costs: Arc::clone(&p.costs),
            market: self.market(),
            budget,
            key: key.to_owned(),
        };
        let stop = Arc::new(AtomicBool::new(false));
        let done = Arc::new(Mutex::new(None));
        let (kit, stopped, out) = (Arc::clone(kit), Arc::clone(&stop), Arc::clone(&done));
        let started = std::thread::Builder::new()
            .name("craft advisor".into())
            .spawn(move || {
                let got = answer(&kit, &q, &|| stopped.load(Ordering::Relaxed));
                *out.lock().unwrap_or_else(PoisonError::into_inner) = Some(got);
                wake();
            });
        match started {
            Ok(_) => {
                self.stale = false;
                self.working = Some(Working { stop, done });
            }
            Err(e) => self.note = Some(format!("The sums couldn't be started: {e}")),
        }
    }

    fn open_item(&mut self, kit: &Kit, item: ParsedItem) {
        self.problem = None;
        self.shown = 0;
        match kit.open(&item) {
            Ok((session, pool)) => {
                // Copied again with nothing changed: nothing to work out.
                if self
                    .item
                    .as_ref()
                    .is_some_and(|b| b.session.item == session.item)
                {
                    return;
                }
                self.answer = None;
                self.picking = None;
                self.item = Some(Brought {
                    found: item,
                    session,
                    pool,
                    own_asked: false,
                    by_hand: false,
                });
                self.changed();
            }
            Err(e) => {
                self.item = None;
                self.answer = None;
                self.problem = Some(e);
            }
        }
    }

    /// The next item to price: the one in hand first (all else is judged
    /// against it), then those the answer hangs on.
    fn next_price(&self) -> Option<(f64, CraftItem)> {
        let (b, a) = (self.item.as_ref()?, self.answer.as_ref()?);
        if !b.own_asked {
            return Some((a.score, b.session.item.clone()));
        }
        if self.checks() >= CHECKS {
            return None;
        }
        a.to_price.clone()
    }

    /// What to ask the network now, noted as asked.
    pub fn ask(&mut self, kit: &Kit) -> Option<Ask> {
        if !self.open || self.not_before.is_some_and(|t| Instant::now() < t) {
            return None;
        }
        let b = self.item.as_ref()?;
        let base = &b.session.base.name;
        let costs = self
            .priced
            .as_ref()
            .is_some_and(|p| p.base == *base && p.at.elapsed() < FRESH);
        if !costs {
            if self.costs_asked {
                return None;
            }
            self.costs_asked = true;
            return Some(Ask::Costs(advisor::currencies(kit, &b.session)));
        }
        // Not while an answer is being worked out: it may want another item.
        if self.asking.is_some() || self.working() {
            return None;
        }
        let (score, item) = self.next_price()?;
        let b = self.item.as_mut()?;
        let entries = kit.entries(&b.pool);
        let tier = |id: &str| Some(orbs::tier(kit.find(id)?, &entries) as u32);
        let item = priced::as_checked(&b.found, &item, tier);
        b.own_asked = true;
        self.count += 1;
        self.asking = Some((self.count, b.session.base.name.clone(), score));
        Some(Ask::Price(self.count, Box::new(item)))
    }

    /// How long until it may ask again, to be woken then.
    pub fn wake(&self) -> Option<Duration> {
        self.not_before?.checked_duration_since(Instant::now())
    }

    pub fn costs_answered(&mut self, result: Result<(Costs, Rates), Refused>) {
        self.costs_asked = false;
        match result {
            Ok((costs, rates)) => {
                self.note = None;
                if let Some(s) = self.session() {
                    self.priced = Some(Priced {
                        costs: Arc::new(costs),
                        rates,
                        base: s.base.name.clone(),
                        at: Instant::now(),
                    });
                }
                self.changed();
            }
            Err(e) => self.refused(e),
        }
    }

    /// What the item asked about as `n` sells for, in Exalted Orbs; `None`
    /// inside: nothing like it is on sale.
    pub fn price_answered(&mut self, n: u64, result: Result<Option<f64>, Refused>) {
        let Some((_, base, score)) = self.asking.take_if(|(asked, ..)| *asked == n) else {
            return;
        };
        let answered = match result {
            Ok(price) => {
                self.note = None;
                price
            }
            // The site couldn't take this one: as good as no price.
            Err(e) if e.this_item => {
                self.note = Some(e.why);
                None
            }
            Err(e) => {
                // Asked again after the wait: the item in hand too.
                if let Some(b) = &mut self.item {
                    b.own_asked = false;
                }
                return self.refused(e);
            }
        };
        let (market, _) = match self.markets.get_mut(&base) {
            Some(kept) if kept.1.elapsed() < FRESH => kept,
            _ => {
                self.markets
                    .insert(base.clone(), (Market::default(), Instant::now()));
                self.markets.get_mut(&base).expect("just put in")
            }
        };
        match answered {
            Some(price) => market.learn(score, price),
            None => market.no_price(score),
        }
        self.not_before = Some(Instant::now() + self.pause);
        self.changed();
    }

    /// Nothing more is asked until the wait is over (rule 4: never retried
    /// in a loop).
    fn refused(&mut self, e: Refused) {
        let wait = e.wait.map_or(DOWN_WAIT, |w| w + self.pause);
        self.not_before = Some(Instant::now() + wait);
        self.note = Some(e.why);
    }

    /// An amount of Exalted Orbs as prices are shown: in divines once it is
    /// worth one. Its sign goes with it.
    pub fn money(&self, exalted: f64) -> Money {
        let shown = self.priced.as_ref().and_then(|p| {
            let value = p.rates.to_primary(exalted.abs(), "exalted")?;
            p.rates.show(value, "exalted")
        });
        let mut money = shown.unwrap_or(Money {
            amount: exalted.abs(),
            currency: "exalted".into(),
        });
        // Whole orbs: these are averages, and a decimal would claim more.
        if money.currency == "exalted" && money.amount >= 10.0 {
            money.amount = money.amount.round();
        } else {
            money.amount = (money.amount * 10.0).round() / 10.0;
        }
        money.amount *= exalted.signum();
        money
    }

    /// Nothing is out or due: what is on screen stays as it is.
    pub fn settled(&self) -> bool {
        if !self.open || (self.item.is_none() && self.waiting.is_none()) {
            return true;
        }
        self.waiting.is_none()
            && !self.costs_asked
            && self.asking.is_none()
            && (self.wake().is_some()
                || !self.has_budget()
                || (self.priced.is_some() && !self.working() && self.next_price().is_none()))
    }

    /// For the harness.
    pub fn state(&self) -> serde_json::Value {
        let step = |s: &Step| serde_json::json!({"title": s.title, "note": s.note, "cost": s.cost});
        serde_json::json!({
            "budget": self.budget,
            "problem": self.problem,
            "note": self.note,
            "checks": self.checks(),
            "working": self.working(),
            "item": self.session().map(|s| serde_json::json!({
                "base": s.base.name,
                "rarity": format!("{:?}", s.item.rarity),
                "mods": s.item.mods.iter().map(|m| m.lines.join(" / ")).collect::<Vec<_>>(),
            })),
            "answer": self.answer.as_ref().map(|a| serde_json::json!({
                "now": a.now,
                "sell": a.sell.as_ref().map(step),
                "unpriced": a.unpriced,
                "over_budget": a.over_budget,
                "crafts": a.crafts.iter().map(|c| serde_json::json!({
                    "name": c.name,
                    "uses": c.uses,
                    "cost": c.cost,
                    "profit": c.profit,
                    "losing": c.losing,
                    "spend_most": c.spend_most,
                    "steps": c.steps.iter().map(step).collect::<Vec<_>>(),
                    "results": c.results.iter().map(|r| serde_json::json!({
                        "keep_going": r.keep_going,
                        "gain": r.gain,
                        "share": r.share,
                        "worth": r.worth,
                        "kinds": r.kinds,
                    })).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            })),
            "shown": self.shown,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pricer_core::craft::coe::CoeData;
    use pricer_core::craft::{Affix, BaseDef, CraftData, ModDef, StatRange, desc};

    /// An Iron Ring that rolls life, and one good suffix 1 time in 4.
    fn kit() -> Arc<Kit> {
        let def = |id: &str, affix, family: &str| ModDef {
            id: id.into(),
            name: id.into(),
            affix,
            level: 1,
            families: vec![family.into()],
            stats: vec![StatRange {
                id: format!("{family}_stat"),
                min: 10,
                max: 20,
            }],
            enchant: false,
        };
        let words = [
            ("Life", "to maximum Life"),
            ("Chaos", "to Chaos Resistance"),
            ("Kill", "Life gained on Kill"),
        ];
        let text: String = words
            .iter()
            .map(|(f, w)| format!("description\n\t1 {f}_stat\n\t1\n\t\t# \"{{0:+d}} {w}\"\n"))
            .collect();
        let data = CraftData {
            mods: vec![
                def("Life1", Affix::Prefix, "Life"),
                def("Chaos1", Affix::Suffix, "Chaos"),
                def("Kill1", Affix::Suffix, "Kill"),
            ],
            bases: vec![BaseDef {
                id: "Ring1".into(),
                name: "Iron Ring".into(),
                class: "Rings".into(),
                drop_level: 1,
            }],
            descriptions: desc::parse(&text, |_| true),
            ..CraftData::default()
        };
        let mut coe = CoeData::default();
        coe.base_class.insert("Ring1".into(), 1);
        coe.class_mods.insert(
            1,
            [("Life1", 100), ("Chaos1", 100), ("Kill1", 300)]
                .map(|(id, w)| (id.to_owned(), w))
                .to_vec(),
        );
        Arc::new(Kit::new(data, coe))
    }

    fn ring(level: u32, mods: &str) -> ParsedItem {
        pricer_core::parse(&format!(
            "Item Class: Rings\nRarity: Rare\nDusk Loop\nIron Ring\n--------\n\
             Item Level: {level}\n--------\n\
             {{ Prefix Modifier \"Life1\" (Tier: 1) }}\n+15 to maximum Life\n{mods}"
        ))
        .unwrap()
    }

    const CHAOS: &str = "{ Suffix Modifier \"Chaos1\" (Tier: 1) }\n+12 to Chaos Resistance\n";

    fn rates() -> Rates {
        Rates::from_overview(
            &serde_json::from_str(include_str!(
                "../../../fixtures/http/ninja/exchange_currency.json"
            ))
            .unwrap(),
        )
        .unwrap()
    }

    /// Ticks until nothing is being worked out.
    fn settle(a: &mut Advisor, kit: &Arc<Kit>) {
        for _ in 0..500 {
            a.tick(kit, "Ctrl+D", || {});
            if !a.working() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("no answer: {}", a.state());
    }

    fn with_costs(kit: &Arc<Kit>) -> Advisor {
        let mut a = Advisor::new("1 divine", Duration::ZERO);
        a.open = true;
        a.bring(ring(80, ""));
        a.tick(kit, "Ctrl+D", || {});
        let Some(Ask::Costs(names)) = a.ask(kit) else {
            panic!("the currencies' prices come first");
        };
        assert!(names.contains(&"Exalted Orb".to_owned()));
        assert_eq!(a.ask(kit), None, "asked once");
        a.costs_answered(Ok((
            Costs::from([("Exalted Orb".to_owned(), 1.0)]),
            rates(),
        )));
        settle(&mut a, kit);
        a
    }

    #[test]
    fn it_prices_the_item_then_what_it_could_become_one_search_at_a_time() {
        let kit = kit();
        let mut a = with_costs(&kit);
        // Steps at once, before any trade search.
        assert!(!a.answer.as_ref().unwrap().crafts.is_empty());
        assert_eq!(a.checks(), 0);
        let mut asked = Vec::new();
        while let Some(Ask::Price(n, item)) = a.ask(&kit) {
            assert_eq!(a.ask(&kit), None, "one at a time");
            asked.push(item.mods.len());
            let good = item
                .mods
                .iter()
                .any(|m| m.lines.iter().any(|l| l.text.contains("Chaos")));
            a.price_answered(n, Ok(Some(if good { 200.0 } else { 2.0 })));
            settle(&mut a, &kit);
        }
        assert_eq!(asked[0], 1, "the item itself first: {asked:?}");
        assert!((2..=CHECKS + 1).contains(&asked.len()), "{asked:?}");
        assert!(a.settled());
        let got = a.answer.as_ref().unwrap();
        assert!(got.sell.is_none() && got.crafts[0].profit > 0.0);
        assert_eq!(got.crafts[0].uses, ["Exalted Orb"]);
        assert_eq!(a.state()["answer"]["crafts"][0]["name"], "Exalted Orb");
    }

    #[test]
    fn the_item_copied_again_goes_on_and_others_are_price_checked() {
        let kit = kit();
        let mut a = Advisor::new("1 divine", Duration::ZERO);
        assert_eq!(
            a.follow(),
            None,
            "not on screen: every copy is a price check"
        );
        a.open = true;
        assert!(a.follow().unwrap().takes(&ring(80, "")));
        let orb = pricer_core::parse(
            "Item Class: Stackable Currency\nRarity: Currency\nExalted Orb\n--------\n\
             Stack Size: 1/20\n",
        )
        .unwrap();
        assert!(!a.follow().unwrap().takes(&orb));

        let mut a = with_costs(&kit);
        let follow = a.follow().unwrap();
        assert!(follow.takes(&ring(80, CHAOS)));
        assert!(!follow.takes(&ring(79, CHAOS)), "another ring");
        assert_eq!(a.session().unwrap().item.mods.len(), 1);
        a.bring(ring(80, CHAOS));
        settle(&mut a, &kit);
        assert_eq!(a.session().unwrap().item.mods.len(), 2);
        // Put away, any item is the next one.
        a.put_away();
        assert_eq!(a.follow(), Some(Follow::Any));
    }

    #[test]
    fn a_result_picked_by_hand_becomes_the_item() {
        let kit = kit();
        let mut a = with_costs(&kit);
        let c = &a.answer.as_ref().unwrap().crafts[0];
        let landed = c.results[0].landed[0].item.clone();
        let mods = landed.mods.len();
        a.got(landed);
        settle(&mut a, &kit);
        assert_eq!(a.session().unwrap().item.mods.len(), mods);
        let again = pricer_core::parse(&a.to_simulate().unwrap().copied).unwrap();
        assert_eq!(again.mods.len(), mods);
    }

    #[test]
    fn a_refusal_is_waited_out_and_asked_again() {
        let kit = kit();
        let mut a = with_costs(&kit);
        let Some(Ask::Price(n, _)) = a.ask(&kit) else {
            panic!("a price is due");
        };
        a.price_answered(
            n,
            Err(Refused {
                why: "rate limited".into(),
                wait: Some(Duration::from_secs(20)),
                this_item: false,
            }),
        );
        assert_eq!(a.ask(&kit), None);
        assert!(a.wake().is_some_and(|w| w > Duration::from_secs(15)));
        a.not_before = None;
        assert!(matches!(a.ask(&kit), Some(Ask::Price(m, _)) if m == n + 1));
        // An answer to a question nobody waits for changes nothing.
        a.price_answered(n, Ok(Some(5.0)));
        assert_eq!(a.checks(), 0);
    }
}
