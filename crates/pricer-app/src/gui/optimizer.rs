//! The build optimizer's window: pick what to get the most of (the skill's
//! damage, defence, both, or one of Path of Building's stats such as
//! Poison DPS) and what may change (support gems, PoB's uniques, passive
//! points to spend and passives to refund), and Path of Building searches
//! for the changes that give the most. The search runs on a PoB helper of
//! its own, so it goes on with the window closed, for as long as it
//! takes; its best so far shows as it goes, and Stop keeps that. "Put in
//! plan" makes the changes ticked as plan edits, as the other PoB windows
//! do, and Save plan / Drop plan follow right there.
//!
//! The layout is the redesign Ches approved (2026-12-18, mockup
//! "Build optimizer redesign"): one window read top to bottom. Before a
//! search, the set-up: the goal as a sentence ("Get the most [goal] for
//! [skill]", with the value now that every gain is measured from), a toggle
//! card per kind of change saying what it will do, and the Rules folded to
//! one line. Once a search runs, the set-up folds to a line of its own
//! (Edit reopens it) and the results take the window: a progress line
//! naming what's tried, a banner saying how it ended, the goal's value
//! reached, and each change with what it added in the goal's units. What
//! it answers, from Ches's own trouble with the first version: the
//! settings stood as a wall above the results; "+x%" didn't say what it
//! was against (each move's own gain compounds; the steps here add up);
//! a short search couldn't be told from one cut off; Drop plan was only in
//! other windows; the passive search's matches showed out of sight.
//!
//! One search or two? There used to be a "Long search" tab with the same
//! set-up and near enough the same results. Ches (2026-12-24: "at this
//! point they are doing the same thing basically") had it folded in: the
//! set-up's last step asks how long to look. "Quick" is the search above
//! (one answer, then it stops); "Keep searching" is the long search
//! (`long`, a program of its own that runs for days). Both fill one list,
//! "Best builds found" ([`list`]): a row each, one open at a time. Since a
//! long search goes on for days while quick ones are run beside it, each
//! running one keeps a strip at the top with its best and a Stop, and the
//! list says whose results it shows ([`View`]).
//!
//! There was a second tab, "Support gems", ranking every support for one
//! skill by hand. Ches had it taken out (2026-12-24: "the optimizer can
//! just do that for you"): the "Support gems" card of the set-up tries the
//! same gems. `poe2-pricer gems` still prints that list, for agents.
//!
//! The window asks; the app does: [`Optimizer::take_asks`] are the
//! helper's jobs (the goals and points the build has), [`Optimizer::
//! take_start`] a search to start, [`Optimizer::take_edits`] the plan's
//! changes; the answers come back through [`Optimizer::answered`] and
//! [`Optimizer::event`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::build_compare::Side;
use pricer_core::long_search::LongState;
use pricer_core::optimize::{
    ANY_KIND, BALANCE_START, Ending, Group, Move, OptimizeInfo, OptimizeRequest, ROTATION_GOAL,
    RareSource, UniquePrices, WEAPON_KINDS,
};
use pricer_core::pob_items::ItemsInfo;
use pricer_core::rotation::{FightLength, Rotation};
use pricer_core::steps::{self, label as step_label, round_steps};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::craft::stable;

#[path = "optimizer_buys.rs"]
mod buys;
// The build history has its table of stats too.
#[path = "optimizer_compare.rs"]
pub(super) mod compare;
#[path = "optimizer_evolution.rs"]
mod evolution;
#[path = "optimizer_long.rs"]
pub mod long;

use super::panel::{BAD, MUTED, PRICE, RISING};
use crate::pob_calc::{OptimizeEvent, TraderAnswer, TraderAsk};

pub const WINDOW_TITLE: &str = "Build optimizer";

/// The bit set in the id of this window's helper jobs (with
/// [`crate::pob_calc::TRADER`], so none replaces another's).
pub const OPTIMIZER: u64 = 1 << 50;

pub const MIN_SIZE: [f32; 2] = [420.0, 360.0];

/// What the window keeps between runs (`<cache>/pob-calc/optimizer.json`):
/// each build's passives to always have, the slots searched and each
/// slot's budget.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// Node ids, by the build file's path.
    pub always: BTreeMap<String, Vec<u32>>,
    /// The old unique budget (none: any), in `budget_currency`: read from
    /// files written before slots had budgets, and put on every slot (it
    /// is never written again). Uniques have no budget of their own now
    /// (Ches, 2026-12-19): a slot's budget is the one budget.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget: Option<f64>,
    /// The most anything bought for a slot may cost, by PoB's slot name
    /// (`Jewels` for the tree's jewel sockets), in `budget_currency`. A
    /// slot not here: any price. Not per build: the slots are the game's,
    /// the same for every character, and so is what Ches will pay.
    pub slot_budgets: BTreeMap<String, f64>,
    /// Slots the search leaves alone (PoB's names, and `Jewels`).
    pub skip_slots: BTreeSet<String>,
    /// The kinds each weapon slot may take, by the build file's path, then
    /// slot (see [`OptimizeRequest::slot_kinds`]). Per build, unlike the
    /// budgets: "main hand daggers only" is one build's (Ches: on another
    /// build he'd lock the shield instead).
    pub slot_kinds: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    /// The DPS to EHP slider's place, in percent of DPS (100: full DPS,
    /// 0: full EHP), by the build file's path: a levelling character and
    /// one near level 100 want different places.
    pub balance: BTreeMap<String, u32>,
    /// The seconds of life got back that count as EHP, by the build file's
    /// path (none: not looked for). Per build, as the slider it belongs to:
    /// one that attacks from its own life needs it, the next may not.
    pub recovery: BTreeMap<String, f64>,
    /// The weight the slider replaced, from files written before it: read
    /// once, turned into the slider's place that scores the same way, and
    /// never written again.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub survival: BTreeMap<String, f64>,
    /// The trade site's id of the currency the budgets are in: the one
    /// picked beside them (Ches, 2026-12-19: "not just exalted orbs").
    /// Kept apart from poe.ninja's prices, which come in the display
    /// currency and can change between runs: a bare number set as 50
    /// exalted was read as 50 divines after a switch (build-math audit).
    /// The budgets stay in this currency; the search gets them converted
    /// to the prices' ([`Optimizer::request`]). None in files from before
    /// it: taken to be whatever the prices come in, as it always was.
    pub budget_currency: Option<String>,
    /// Where the rares come from, as last picked (none: bought, the
    /// default). Kept so a choice of crafting isn't lost on the next run.
    pub rares_from: Option<pricer_core::optimize::RareSource>,
    /// Weapon set 2's side, for builds searched over both weapon sets, by
    /// the build file's path (its skill is the build's own). Per build,
    /// unlike the slots: a skill is a build's.
    pub weapon_sets: BTreeMap<String, pricer_core::optimize::WeaponSets>,
    /// What there is to spend on upgrades in all, in `budget_currency`
    /// (none: not said). Typed in: the game tells no app what's in a stash.
    pub purse: Option<f64>,
    /// When each long search's family tree was last looked at, by its
    /// file's name.
    pub looked: BTreeMap<String, pricer_core::evolution::Looked>,
}

impl Kept {
    fn read(path: &Path) -> Kept {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn write(&self, path: &Path) {
        let done = serde_json::to_string_pretty(self)
            .map_err(std::io::Error::other)
            .and_then(|t| {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                std::fs::write(path, t)
            });
        if let Err(e) = done {
            tracing::warn!(error = %e, "the optimizer's settings not kept");
        }
    }
}

/// A search: where it stands.
pub enum Run {
    /// Running: its best so far (none yet).
    Running {
        best: Option<OptimizeInfo>,
        stopping: bool,
    },
    Done(Result<OptimizeInfo, String>),
}

/// Whose results the list shows. A quick search and a long one of the same
/// set-up show together whichever of the two this names ([`Optimizer::
/// shown`]): their scores compare, so they are one list.
#[derive(Debug, Clone, PartialEq, Eq)]
enum View {
    /// The quick search last run in this window.
    Quick,
    /// A long search, by its file.
    Long(PathBuf),
}

/// What [`View`] comes to: the quick search's result, a long search's, or
/// both.
struct Shown {
    quick: bool,
    long: Option<(PathBuf, LongState)>,
}

/// A row of the results list.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RowId {
    /// The quick search's answer.
    Quick,
    Find(long::FindId),
}

pub struct Optimizer {
    pub open: bool,
    /// A text box has the keyboard (the window takes it from the game
    /// while one is typed in); whether the window has it now.
    pub typing: bool,
    /// The goals and points the build has (PoB's answer).
    facts: Option<Result<OptimizeInfo, String>>,
    asking: Option<u64>,
    next: u64,
    asks: Vec<(u64, TraderAsk)>,
    pub problem: Option<String>,
    stale: bool,
    skill: Option<String>,
    pub picked_skill: Option<String>,
    pub whose: Option<String>,
    pub mismatch: Option<String>,
    /// What to search for, as set in the window.
    pub ask: OptimizeRequest,
    /// The build `ask`'s points and swaps were set for, and the counts
    /// (unspent, allocated) PoB gave them: while one still stands at its
    /// count it follows the build's next one (see `take_points`).
    points_from: Option<(PathBuf, u32, u32)>,
    /// The time limit, in minutes (0: until done or stopped).
    minutes: u32,
    /// A search to start, for the app.
    start: Option<OptimizeRequest>,
    /// The app is to ask the running search to stop.
    stop: bool,
    /// The app is to ask the running search to skip this phase.
    skip: Option<String>,
    /// The phases Skip was pressed for in the running search: their
    /// buttons stay off until the search says it skipped them (the
    /// driver looks every half second, and a phase's progress line can
    /// take longer than that), so a second press isn't sent.
    skip_asked: Vec<String>,
    /// The kind of change the running search is to keep to (the inner
    /// none: every kind), for the app to hand on, and the one pressed
    /// last, until the search says it's at it.
    focus: Option<Option<steps::Group>>,
    focus_asked: Option<Option<steps::Group>>,
    /// The search last started, as asked (without the prices: only its
    /// set-up is looked at, each frame), and its set-up in words. The
    /// set-up can be changed while it runs (to start a long search beside
    /// it), so what the running search (and its results) says it was asked
    /// can't be read off `ask`.
    run_ask: Option<OptimizeRequest>,
    run_words: Option<SetupWords>,
    /// The last search, and who it was for (the build's file, and
    /// whose it is).
    pub run: Option<Run>,
    pub run_build: Option<PathBuf>,
    pub run_whose: Option<String>,
    /// That build's text (its plan included) when the search started: what
    /// its changes are to, for "Show on tree" to send in game.
    run_text: Result<String, String>,
    /// The skill that search went by, and weapon set 2's.
    run_skills: (Option<String>, Option<String>),
    /// "Compare with my build", of a search's result or a find.
    compare: compare::Comparison,
    /// "Next five buys", of a search's result or a find.
    buying: buys::Buying,
    /// The build in use now (from the app).
    pub build_now: Option<PathBuf>,
    /// The build whose weapon set 2 settings are in `ask` (they're read
    /// from `kept` when the build in use changes).
    weapon_sets_for: Option<String>,
    edits: Vec<TraderAsk>,
    pub editing: usize,
    pub failed: Option<String>,
    /// The changes were put in the plan.
    pub put_in: bool,
    /// The build's plan changed (another window's edit, an undo, a save
    /// elsewhere) since the search started, and not by this window's own
    /// put-in: the search's changes were worked out against the plan as it
    /// was, so they aren't put in now (audit 2026-12-18; only a switch to
    /// another build was caught).
    plan_moved: bool,
    /// This window's own plan edits answered and not yet seen come back as
    /// a build change (each answer is followed by one `build_changed`).
    own_answers: u32,
    /// poe.ninja's prices, the uniques' and more (none: not asked yet).
    prices: Option<Result<UniquePrices, String>>,
    prices_asked: bool,
    /// The slot whose settings show under the set-up's inventory (PoB's
    /// name, or `Jewels`): the one last clicked.
    slot_picked: Option<String>,
    /// A weapon slot set to "Only these" kinds with none ticked yet.
    kinds_ticking: Option<String>,
    /// The amount the "every slot" button puts on every searched slot.
    every_budget: f64,
    /// Where [`Kept`] is, and what it holds.
    store: Option<PathBuf>,
    kept: Kept,
    /// The passive search's words.
    find: String,
    /// The search's tree, for the tree window to show.
    show_tree: Option<super::tree::Preview>,
    /// What the build wears (PoB's Items tab), for the inventory; asked
    /// with the goals.
    gear: Option<ItemsInfo>,
    asking_gear: Option<u64>,
    /// Passives' icons for the rows (the tree's layout, asked once).
    icons: Option<super::tree::Icons>,
    asking_icons: Option<u64>,
    /// The build changed since the layout was asked for: asked again when
    /// a row next needs it.
    icons_stale: bool,
    gear_stale: bool,
    /// What it wore when the last search started.
    run_gear: Option<ItemsInfo>,
    /// A rare of the search's to look for on the trade site.
    price_check: Option<RareCheck>,
    /// A bought rare's listing to open on the trade site (the app finds
    /// its page, as the Trader's "Open" does).
    open_listing: Option<Box<pricer_core::trade::FetchResult>>,
    /// Why the last listing's page couldn't be opened.
    pub open_failed: Option<String>,
    /// The set-up shows in place of the results (Edit pressed). Before
    /// any search there are no results, so the set-up shows anyway. Ches
    /// asked for the settings out of the way once a search runs: they
    /// stood as a wall above its results.
    setup_open: bool,
    /// The Rules section unfolded (it starts folded to one line).
    rules_open: bool,
    /// The results' moves (by index) ticked off: left out of the plan.
    left_out: BTreeSet<usize>,
    /// The passive tree's changes ticked off (they go in together).
    tree_left_out: bool,
    /// The results' tab: one group, or all (none).
    tab: Option<Group>,
    /// The rare whose card is open (its move's index), and which of its
    /// mods are ticked for the trade search.
    rare_open: Option<usize>,
    rare_ticks: Vec<bool>,
    /// When the running search started, for its clock.
    run_started: Option<Instant>,
    /// Its result was on screen: nothing left to call "ready".
    run_seen: bool,
    /// What the last Save plan / Drop plan pressed here did, said once it's
    /// done (Ches couldn't find Drop plan: it now sits by the results).
    plan_done: Option<&'static str>,
    /// "Send to in-game planner" pressed and its file not yet written;
    /// then what came of it (the line to show). Ches's ask (2026-12-19):
    /// the optimizer's plan selectable as the planned build in game.
    sending_planner: bool,
    planner: Option<Result<String, String>>,
    /// The build's skill rotations, each offered as a goal of its own
    /// (Ches, 2026-12-24: without going to the Skill rotation window to
    /// pick one first). Set by the app each frame from that window's kept
    /// rotations ([`Optimizer::set_rotations`]), so one edited there is
    /// what the next search uses. The one picked there is first.
    rotations: Vec<Rotation>,
    /// The rotation picked here as the goal, by name, and the build it was
    /// picked for: another build's rotation of the same name wasn't what
    /// was picked. None: the Skill rotation window's. Kept apart from that
    /// window's own pick, so choosing a goal doesn't change what it shows.
    rotation_picked: Option<(String, String)>,
    /// Where the rotation goal's enemies stand (none: the rotation's own,
    /// as the Skill rotation window has it). Kept here rather than written
    /// to the rotation: Ches asked to set the pack for a search, and the
    /// Skill rotation window's own shouldn't change behind its back. None
    /// so a later change of the rotation's still shows here until this one
    /// is set. (A pack size until the pack layout, 2026-12-20.)
    layout: Option<pricer_core::pack_layout::Layout>,
    /// The length of the rotation goal's fight while it's dragged: the
    /// rotation's own ([`Rotation::fight`]) is set once it's let go of,
    /// and is read again every frame.
    fight_dragged: Option<FightLength>,
    /// The rotation (by name) whose fight's length was just set here, for
    /// the app to write to it ([`Optimizer::take_fight`]). Unlike the
    /// layout it isn't this search's alone: a layout is tried out, how long
    /// bosses last is a fact to say once.
    fight_set: Option<(String, FightLength)>,
    /// The boss timer's averages, for a length that goes by them.
    pub averages: pricer_core::boss_times::Averages,
    /// The long searches.
    pub long: long::LongPage,
    /// The family tree of the one shown.
    evolution: evolution::Evolution,
    /// The set-up's last step: keep searching (a long search) rather than
    /// one quick answer. Not kept between runs: it opens on Quick, which
    /// can't leave a search running for days by a wrong click.
    keep_searching: bool,
    /// Whose results the list shows (none: nothing to show, so the set-up
    /// does).
    view: Option<View>,
    /// The row open. Pinned to the best one when the list first shows, not
    /// "whichever is best": a running search's new best would otherwise
    /// swap the buttons under the pointer for another build's.
    row: Option<RowId>,
    /// The open row was closed: none is, until one is opened.
    rows_closed: bool,
}

/// A rare to look for on the trade site: the game's text for one like it
/// (only the mods ticked), and whether the trade site's own search page is
/// to open once the search is made (else the price panel shows it).
#[derive(Debug, Clone, PartialEq)]
pub struct RareCheck {
    pub text: String,
    pub open_site: bool,
}

impl Optimizer {
    pub fn new() -> Optimizer {
        Optimizer {
            open: false,
            typing: false,
            facts: None,
            asking: None,
            next: 0,
            asks: Vec::new(),
            problem: None,
            stale: false,
            skill: None,
            picked_skill: None,
            whose: None,
            mismatch: None,
            ask: OptimizeRequest::default(),
            points_from: None,
            minutes: 0,
            start: None,
            stop: false,
            skip: None,
            skip_asked: Vec::new(),
            focus: None,
            focus_asked: None,
            run_ask: None,
            run_words: None,
            run: None,
            run_build: None,
            run_whose: None,
            run_text: Err("no search yet".into()),
            run_skills: (None, None),
            compare: compare::Comparison::default(),
            buying: buys::Buying::default(),
            build_now: None,
            weapon_sets_for: None,
            edits: Vec::new(),
            editing: 0,
            failed: None,
            put_in: false,
            plan_moved: false,
            own_answers: 0,
            prices: None,
            prices_asked: false,
            slot_picked: None,
            kinds_ticking: None,
            every_budget: 50.0,
            store: None,
            kept: Kept::default(),
            find: String::new(),
            show_tree: None,
            gear: None,
            asking_gear: None,
            icons: None,
            asking_icons: None,
            icons_stale: false,
            gear_stale: false,
            run_gear: None,
            price_check: None,
            open_listing: None,
            open_failed: None,
            setup_open: false,
            rules_open: false,
            left_out: BTreeSet::new(),
            tree_left_out: false,
            tab: None,
            rare_open: None,
            rare_ticks: Vec::new(),
            run_started: None,
            run_seen: false,
            plan_done: None,
            sending_planner: false,
            planner: None,
            rotations: Vec::new(),
            rotation_picked: None,
            layout: None,
            fight_dragged: None,
            fight_set: None,
            averages: Default::default(),
            long: long::LongPage::default(),
            evolution: evolution::Evolution::default(),
            keep_searching: false,
            view: None,
            row: None,
            rows_closed: false,
        }
    }

    /// A rare to look for on the trade site (its search finds ones like
    /// it).
    pub fn take_price_check(&mut self) -> Option<RareCheck> {
        self.price_check.take()
    }

    /// A bought rare's listing, to find its page on the trade site.
    pub fn take_open_listing(&mut self) -> Option<Box<pricer_core::trade::FetchResult>> {
        self.open_listing.take()
    }

    /// The search's tree, to show in the passive tree window.
    pub fn take_show_tree(&mut self) -> Option<super::tree::Preview> {
        self.show_tree.take()
    }

    /// Where the window's settings are kept: read the first time.
    pub fn set_store(&mut self, path: PathBuf) {
        if self.store.is_some() {
            return;
        }
        self.kept = Kept::read(&path);
        // The old unique budget becomes every slot's (Ches asked that
        // uniques be held to their slot's budget, not one of their own):
        // what was the most for any unique stays the most for any slot.
        if let Some(b) = self.kept.budget.take() {
            if self.kept.slot_budgets.is_empty() {
                for slot in BUDGET_SLOTS.iter() {
                    self.kept.slot_budgets.insert((*slot).to_owned(), b);
                }
            }
            self.kept.write(&path);
        }
        // The old survival weight k (the goal times EHP^k) ordered tries
        // as a DPS share of 1 / (1 + k) does, so a build that had one
        // keeps the trade it was set to.
        if !self.kept.survival.is_empty() {
            for (build, k) in std::mem::take(&mut self.kept.survival) {
                let dps = (100.0 / (1.0 + k.max(0.0))).round() as u32;
                self.kept.balance.entry(build).or_insert(dps);
            }
            self.kept.write(&path);
        }
        if let Some(from) = self.kept.rares_from {
            self.ask.rares_from = from;
        }
        self.store = Some(path);
    }

    fn keep(&self) {
        if let Some(path) = &self.store {
            self.kept.write(path);
        }
    }

    fn build_key(&self) -> Option<String> {
        self.build_now.as_ref().map(|p| p.display().to_string())
    }

    /// The DPS to EHP slider's place for the build in use, in percent of
    /// DPS.
    fn balance(&self) -> u32 {
        self.build_key()
            .and_then(|k| self.kept.balance.get(&k).copied())
            .unwrap_or(BALANCE_START)
            .min(100)
    }

    fn set_balance(&mut self, dps: u32) {
        let Some(key) = self.build_key() else {
            return;
        };
        self.kept.balance.insert(key, dps.min(100));
        self.keep();
    }

    /// The seconds of life got back that count as EHP for the build in use
    /// (none: not looked for).
    fn recovery(&self) -> Option<f64> {
        use pricer_core::optimize::RECOVERY_RANGE;
        let key = self.build_key()?;
        let seconds = self.kept.recovery.get(&key).copied()?;
        // The file may have been edited by hand.
        Some(seconds.clamp(RECOVERY_RANGE.0, RECOVERY_RANGE.1))
    }

    fn set_recovery(&mut self, seconds: Option<f64>) {
        let Some(key) = self.build_key() else {
            return;
        };
        match seconds {
            Some(s) => self.kept.recovery.insert(key, s.round()),
            None => self.kept.recovery.remove(&key),
        };
        self.keep();
    }

    /// The weapon slots' kinds set for the build in use.
    fn slot_kinds(&self) -> BTreeMap<String, Vec<String>> {
        self.build_key()
            .and_then(|k| self.kept.slot_kinds.get(&k).cloned())
            .unwrap_or_default()
    }

    /// Sets a weapon slot's kinds for the build in use (none: the kind
    /// worn).
    fn set_slot_kinds(&mut self, slot: &str, kinds: Vec<String>) {
        let Some(key) = self.build_key() else {
            return;
        };
        let map = self.kept.slot_kinds.entry(key.clone()).or_default();
        if kinds.is_empty() {
            map.remove(slot);
        } else {
            map.insert(slot.to_owned(), kinds);
        }
        if map.is_empty() {
            self.kept.slot_kinds.remove(&key);
        }
        self.keep();
    }

    /// The passives always had, for the build in use.
    pub fn always(&self) -> Vec<u32> {
        self.build_key()
            .and_then(|k| self.kept.always.get(&k).cloned())
            .unwrap_or_default()
    }

    /// Weapon set 2's settings for the build in use, read from what's
    /// kept when the build changed since they were last read.
    fn sync_weapon_sets(&mut self) {
        let key = self.build_key();
        if key == self.weapon_sets_for {
            return;
        }
        self.ask.weapon_sets = key
            .as_ref()
            .and_then(|k| self.kept.weapon_sets.get(k).cloned());
        self.weapon_sets_for = key;
    }

    /// Keeps weapon set 2's settings (or that it's off) for the build in
    /// use.
    fn keep_weapon_sets(&mut self) {
        let Some(key) = self.build_key() else {
            return;
        };
        match &self.ask.weapon_sets {
            Some(ws) => {
                self.kept.weapon_sets.insert(key, ws.clone());
            }
            None => {
                self.kept.weapon_sets.remove(&key);
            }
        }
        self.keep();
    }

    fn set_always(&mut self, ids: Vec<u32>) {
        let Some(key) = self.build_key() else {
            return;
        };
        if ids.is_empty() {
            self.kept.always.remove(&key);
        } else {
            self.kept.always.insert(key, ids);
        }
        self.keep();
    }

    /// Whether poe.ninja's prices are to be asked for now.
    pub fn take_prices_ask(&mut self) -> bool {
        if self.open && self.ask.needs_prices() && self.prices.is_none() && !self.prices_asked {
            self.prices_asked = true;
            return true;
        }
        false
    }

    /// Whether prices asked for are on their way (the Trader asks for them
    /// too, and an answer to it alone isn't the optimizer's to keep).
    pub fn awaits_prices(&self) -> bool {
        self.prices_asked
    }

    pub fn priced(&mut self, prices: Result<UniquePrices, String>) {
        self.prices_asked = false;
        // A file from before budgets kept their currency: its numbers were
        // in the prices' currency, so that is what they are in from now on.
        if let Ok(p) = &prices
            && self.kept.budget_currency.is_none()
        {
            self.kept.budget_currency = Some(p.currency.clone());
            self.keep();
        }
        self.prices = Some(prices);
    }

    /// The currency the budgets are in: the one picked, else the
    /// prices' (once come), else exalted (what the trade site counts in).
    fn budget_currency(&self) -> String {
        self.kept
            .budget_currency
            .clone()
            .or_else(|| self.priced_ok().map(|p| p.currency.clone()))
            .unwrap_or_else(|| "exalted".into())
    }

    /// Picks the currency the budgets are set in. The budgets already set
    /// are converted, so a slot "up to 50 ex" stays worth 50 ex when shown
    /// in divines, rather than turning into 50 divines: a switch is for
    /// typing amounts in another unit, not for raising every budget 400
    /// times. Without rates to convert by (prices not come yet, or a
    /// price file that only knows divines), the numbers stay as they are:
    /// then the pick only names the unit they are read in, and the box
    /// shows that unit beside them, so nothing changes out of sight.
    fn set_budget_currency(&mut self, to: &str) {
        let from = self.budget_currency();
        if from == to {
            return;
        }
        let convert = |amount: f64| -> f64 {
            self.priced_ok()
                .and_then(|p| p.convert(amount, &from, to))
                .unwrap_or(amount)
        };
        let budgets: BTreeMap<String, f64> = self
            .kept
            .slot_budgets
            .iter()
            .map(|(slot, b)| (slot.clone(), convert(*b)))
            .collect();
        let every = convert(self.every_budget);
        self.kept.purse = self.kept.purse.map(convert);
        self.kept.slot_budgets = budgets;
        self.every_budget = every;
        self.kept.budget_currency = Some(to.to_owned());
        self.keep();
    }

    /// A slot's budget, as the picker writes it on the slot (`50 ex`), in
    /// the currency it was set in (not the prices'), so the inventory
    /// says what the box beside it says.
    fn budget_shown(&self, amount: f64) -> String {
        pricer_core::price::Money {
            amount,
            currency: self.budget_currency(),
        }
        .to_string()
    }

    /// Whether the search changes anything in `slot` (or, for `Jewels`,
    /// in the tree's jewel sockets).
    fn slot_searched(&self, slot: &str) -> bool {
        !self.kept.skip_slots.contains(slot)
    }

    /// Leaves `slot` out of the search, or puts it back: a right click on
    /// it in the set-up, kept between runs as its "Search this slot" is.
    /// Its budget stays, for when it's searched again.
    fn toggle_slot(&mut self, slot: &str) {
        if !self.kept.skip_slots.remove(slot) {
            self.kept.skip_slots.insert(slot.to_owned());
        }
        self.keep();
    }

    /// A slot's budget (none: any price).
    fn slot_budget(&self, slot: &str) -> Option<f64> {
        self.kept.slot_budgets.get(slot).copied()
    }

    /// Whether any item change is ticked: the slots matter then.
    fn changes_items(&self) -> bool {
        let a = &self.ask;
        a.items || a.rares || a.anoints || a.socketables || a.flasks || a.jewels
    }

    fn priced_ok(&self) -> Option<&UniquePrices> {
        self.prices.as_ref().and_then(|p| p.as_ref().ok())
    }

    /// The search as asked: the window's settings, the prices and budget,
    /// the passives always had.
    fn request(&self) -> OptimizeRequest {
        let mut ask = self.ask.clone();
        ask.always = self.always();
        // Weapon set 2's side as kept for the build in use (what the
        // set-up shows once drawn; read here so a search started before
        // the set-up was drawn for this build has it too).
        ask.weapon_sets = self
            .build_key()
            .and_then(|k| self.kept.weapon_sets.get(&k).cloned());
        // The skill the numbers are of, so a long search stays that skill's
        // (a rotation's number is the same whatever skill is picked).
        ask.skill = match &self.facts {
            Some(Ok(f)) if ask.goal != ROTATION_GOAL => f.build.main_name().map(str::to_owned),
            _ => None,
        };
        if ask.goal == ROTATION_GOAL {
            // Sent just as it's kept: a long search's file is named from
            // its set-up, the rotation included, so anything added here
            // would lose the searches already kept.
            ask.rotation = self.rotation().cloned();
            if let Some(r) = ask.rotation.as_mut()
                && let Some(l) = self.layout
            {
                r.layout = Some(l);
            }
        }
        // The slots left alone, and each slot's budget. No overall
        // budget: the slots' are the only ones (Ches, 2026-12-19).
        ask.skip_slots = self.kept.skip_slots.iter().cloned().collect();
        ask.slot_kinds = self.slot_kinds();
        // The slider alone weighs damage against EHP: no floor under
        // either beside it, or "full DPS" wouldn't be (Ches, 2026-12-24).
        ask.balance = Some(f64::from(self.balance()) / 100.0);
        // Left out at full DPS, where it decides nothing: two set-ups that
        // search the same must be one, or a long search isn't gone on with.
        ask.recovery = self.recovery();
        ask.recovery = ask.recovery_counted();
        ask.keep = 0.0;
        ask.budget = 0.0;
        // The helper reads a budget of 0 as "any price" (as the CLI's
        // default has it), so a budget set to 0 would try everything,
        // however dear (audit 2026-12-18). Set, it goes as at least a hair
        // above nothing: only what's priced at 0. A slot left alone needs
        // none.
        //
        // The budgets are kept in the currency picked for them; the
        // helper compares them with poe.ninja's prices, which come in the
        // prices' own currency, so they go converted to it. One nothing
        // converts is left off (the slot goes to any price), never sent
        // as a bare number that would mean something else.
        let currency = self.budget_currency();
        ask.slot_budgets = self
            .kept
            .slot_budgets
            .iter()
            .filter(|(slot, _)| self.slot_searched(slot))
            .filter_map(|(slot, b)| {
                let b = match self.priced_ok() {
                    Some(p) => match p.budget_from(*b, Some(&currency)) {
                        Some(v) => v,
                        None => {
                            tracing::warn!(
                                slot = %slot,
                                from = %currency,
                                to = %p.currency,
                                "the optimizer's slot budget can't be converted: left off"
                            );
                            return None;
                        }
                    },
                    None => *b,
                };
                Some((slot.clone(), b.max(f64::MIN_POSITIVE)))
            })
            .collect();
        if ask.needs_prices()
            && let Some(p) = self.priced_ok()
        {
            ask.prices = p.prices.clone();
        }
        // Bought rares are priced in the budgets' currency (the app puts
        // the display currency in when none is known): the prices' once
        // come, as the budgets were converted to it above, else the one
        // they were set in.
        if let Some(p) = self.priced_ok() {
            ask.currency = p.currency.clone();
        } else if !ask.slot_budgets.is_empty() {
            ask.currency = currency;
        }
        ask
    }

    /// The build's rotations as they are now.
    pub fn set_rotations(&mut self, rotations: Vec<Rotation>) {
        self.rotations = rotations;
        // The one picked here was renamed or removed: the Skill rotation
        // window's takes its place (a rename is always of the one shown
        // there, so it's the same rotation), and is picked by its name, or
        // the goal would go on changing with that window's pick.
        let now = self.rotation().map(Rotation::shown_name);
        let key = self.build_key();
        if let (Some((build, name)), Some(now), Some(key)) =
            (self.rotation_picked.as_mut(), now, key)
            && *build == key
        {
            *name = now;
        }
    }

    /// The rotation the rotation goal is of: the one picked here, else the
    /// Skill rotation window's (none: the build has none with steps).
    fn rotation(&self) -> Option<&Rotation> {
        let key = self.build_key();
        self.rotation_picked
            .as_ref()
            .filter(|(build, _)| Some(build) == key.as_ref())
            .and_then(|(_, name)| self.rotations.iter().find(|r| r.shown_name() == *name))
            .or(self.rotations.first())
    }

    /// The goal as the list has it.
    fn goal(&self) -> Goal {
        if self.ask.goal == ROTATION_GOAL
            && let Some(r) = self.rotation()
        {
            return Goal::Rotation(r.shown_name());
        }
        Goal::Stat(self.ask.goal.clone())
    }

    fn set_goal(&mut self, goal: Goal) {
        self.ask.goal = match goal {
            Goal::Stat(stat) => stat,
            Goal::Rotation(name) => {
                self.rotation_picked = self.build_key().map(|build| (build, name));
                ROTATION_GOAL.to_owned()
            }
        };
    }

    /// Enemies in the pack the rotation goal counts.
    fn pack_shown(&self) -> u32 {
        match (self.layout, self.rotation()) {
            (Some(l), _) => l.count() as u32,
            (None, Some(r)) => r.pack(),
            (None, None) => 1,
        }
    }

    pub fn configure(&mut self, config: &pricer_core::Config) {
        let skill = config.pob_skill.trim().to_owned();
        if self.skill.as_ref().is_some_and(|s| *s != skill) {
            self.build_changed();
        }
        self.skill = Some(skill);
        self.long.while_playing = config.long_search_while_playing;
    }

    /// Asks PoB something outside the plan's edits; its id.
    fn ask(&mut self, ask: TraderAsk) -> u64 {
        self.next += 1;
        let id = crate::pob_calc::TRADER | OPTIMIZER | self.next;
        self.asks.push((id, ask));
        id
    }

    pub fn refresh(&mut self) {
        if self.asking_gear.is_none() {
            self.next += 1;
            let id = crate::pob_calc::TRADER | OPTIMIZER | self.next;
            self.asking_gear = Some(id);
            self.asks.push((id, TraderAsk::Items));
        }
        if self.asking.is_some() {
            return;
        }
        self.next += 1;
        let id = crate::pob_calc::TRADER | OPTIMIZER | self.next;
        self.asking = Some(id);
        self.asks.push((id, TraderAsk::OptimizeFacts));
    }

    /// Asks for the tree's layout (passives' icons and what they give) if
    /// it isn't here, or is of the build before a change: only once a row
    /// needs it, since most of the window never does.
    fn need_icons(&mut self) {
        if self.asking_icons.is_none() && (self.icons.is_none() || self.icons_stale) {
            self.icons_stale = false;
            self.asking_icons = Some(self.ask(TraderAsk::Tree));
        }
    }

    pub fn wants_info(&self) -> bool {
        self.facts.is_none() && self.asking.is_none() && self.problem.is_none()
    }

    /// The build was saved, switched, or its plan changed: its goals and
    /// points are asked again. A search running goes on with the build
    /// as it was when it started.
    pub fn build_changed(&mut self) {
        if self.own_answers > 0 {
            self.own_answers -= 1;
        } else if self.run.is_some() && !self.put_in {
            self.plan_moved = true;
        }
        self.stale = self.asking.is_some();
        self.gear_stale = self.asking_gear.is_some();
        self.icons_stale = true;
        if self.open {
            self.refresh();
        } else {
            self.facts = None;
        }
    }

    pub fn take_asks(&mut self) -> Vec<(u64, TraderAsk)> {
        let mut compare = std::mem::take(&mut self.compare);
        compare.next_ask(|ask| self.ask(ask));
        self.compare = compare;
        let mut buying = std::mem::take(&mut self.buying);
        buying.next_ask(|ask| self.ask(ask));
        self.buying = buying;
        std::mem::take(&mut self.asks)
    }

    pub fn take_start(&mut self) -> Option<OptimizeRequest> {
        let ask = self.start.take()?;
        // Every way a search starts comes through here, before anything of
        // the set-up can change.
        self.run_words = match &self.facts {
            Some(Ok(f)) => Some(setup_words(self, f)),
            _ => None,
        };
        self.run_ask = Some(OptimizeRequest {
            prices: Default::default(),
            ..ask.clone()
        });
        Some(ask)
    }

    pub fn take_stop(&mut self) -> bool {
        std::mem::take(&mut self.stop)
    }

    /// The kind of change to keep to, once: the app hands it to the running
    /// search.
    pub fn take_focus(&mut self) -> Option<Option<steps::Group>> {
        self.focus.take()
    }

    /// The rotation whose fight's length was set, and the length, once.
    pub fn take_fight(&mut self) -> Option<(String, FightLength)> {
        self.fight_set.take()
    }

    /// The phase to skip, once: the app hands it to the running search.
    pub fn take_skip(&mut self) -> Option<String> {
        self.skip.take()
    }

    pub fn take_edits(&mut self) -> Vec<TraderAsk> {
        std::mem::take(&mut self.edits)
    }

    pub fn edit_answered(&mut self, answer: &Result<TraderAnswer, String>) {
        self.editing = self.editing.saturating_sub(1);
        self.own_answers += 1;
        match answer {
            // The planner's file goes out after the plan's edits, in the
            // same queue (so it's the plan with them in): its answer is
            // the last.
            Ok(TraderAnswer::Planner(sent)) => {
                self.sending_planner = false;
                self.planner = Some(Ok(sent.line()));
            }
            Err(e) => {
                self.failed = Some(e.clone());
                if self.sending_planner && self.editing == 0 {
                    self.sending_planner = false;
                    self.planner = Some(Err(e.clone()));
                }
            }
            Ok(_) => {}
        }
    }

    pub fn answered(&mut self, id: u64, answer: Result<TraderAnswer, String>) {
        if self.long.find_sent(id, &answer)
            || self.compare.answered(id, &answer)
            || self.buying.answered(id, &answer)
        {
            return;
        }
        if self.asking_icons == Some(id) {
            self.asking_icons = None;
            match (answer, &mut self.icons) {
                (Ok(TraderAnswer::Tree(layout)), Some(icons)) => icons.update(*layout),
                (Ok(TraderAnswer::Tree(layout)), None) => {
                    self.icons = Some(super::tree::Icons::new(*layout));
                }
                // Not asked again until the build changes: the rows keep
                // the icons they had, or go without.
                (other, icons) => {
                    if let Err(e) = other {
                        tracing::warn!(error = %e, "the passives' icons");
                    }
                    icons.get_or_insert_with(|| super::tree::Icons::new(Default::default()));
                }
            }
            return;
        }
        if self.asking_gear == Some(id) {
            self.asking_gear = None;
            if std::mem::take(&mut self.gear_stale) {
                if self.open {
                    self.refresh();
                }
            } else {
                match answer {
                    Ok(TraderAnswer::Items(info)) => self.gear = Some(info),
                    // The inventory shows the search's items alone.
                    Ok(_) | Err(_) => self.gear = None,
                }
            }
            return;
        }
        if self.asking != Some(id) {
            return;
        }
        self.asking = None;
        if std::mem::take(&mut self.stale) {
            if self.open {
                self.refresh();
            }
            return;
        }
        self.facts = Some(match answer {
            Ok(TraderAnswer::Optimized(info)) => Ok(*info),
            Ok(other) => Err(format!("unexpected answer {other:?}")),
            Err(e) => Err(e),
        });
        if let (Some(Ok(info)), Some(build)) = (&self.facts, self.build_now.clone()) {
            let (spare, used) = (info.spare_points, info.used_points);
            self.take_points(build, spare, used);
        }
    }

    /// Sets the points to spend and to swap from PoB's counts: all that's
    /// unspent, and every allocated passive (a swap is kept only when it
    /// gains). One set by hand stays until another build is in use; one
    /// left at its count follows it. They were set once per build until the
    /// 2026-12-26 audit: with a result's passives put in the plan the next
    /// search still spent the points those had used, and a level gained
    /// since the window opened was never spent. A count told by equality,
    /// not "that or more" as the long search does (`follow_points`): there
    /// a set-up only has to outlive a level up, here more points than the
    /// build has may have just been typed, to plan ahead.
    fn take_points(&mut self, build: PathBuf, spare: Option<u32>, used: Option<u32>) {
        let had = self.points_from.take().filter(|(b, ..)| *b == build);
        let left_alone = |now: u32, at: Option<u32>| at.is_none_or(|at| at == now);
        if left_alone(self.ask.points, had.as_ref().map(|h| h.1)) {
            self.ask.points = spare.unwrap_or(0);
        }
        if left_alone(self.ask.respec, had.as_ref().map(|h| h.2)) {
            self.ask.respec = used.unwrap_or(self.ask.respec);
        }
        self.points_from = Some((
            build,
            spare.unwrap_or(0),
            used.or(had.map(|h| h.2)).unwrap_or(self.ask.respec),
        ));
    }

    /// What the running search said.
    pub fn event(&mut self, event: OptimizeEvent) {
        match event {
            OptimizeEvent::Progress(info) => {
                // It's at what was pressed (or was, and that's over).
                if let Some(to) = self.focus_asked {
                    let to = to.map(steps::Group::name);
                    if info.focus.as_deref() == to
                        || (to.is_some() && info.focus_over.as_deref() == to)
                    {
                        self.focus_asked = None;
                    }
                }
                if let Some(Run::Running { best, .. }) = &mut self.run {
                    *best = Some(info);
                }
            }
            OptimizeEvent::Done(result) => {
                // A search that ends in an error keeps the best it had
                // found: until the 2026-12-18 audit a long search's whole
                // result went with one late error. The error is said
                // beside it.
                let found = match &mut self.run {
                    Some(Run::Running { best, .. }) => best.take(),
                    _ => None,
                };
                self.run = Some(Run::Done(match (result, found) {
                    (Err(e), Some(mut best)) => {
                        best.stopped = true;
                        self.failed = Some(format!(
                            "{e} (the search stopped there: its best so far is shown)"
                        ));
                        Ok(best)
                    }
                    (result, _) => result,
                }));
            }
        }
    }

    pub fn running(&self) -> bool {
        matches!(self.run, Some(Run::Running { .. }))
    }

    /// What its tab and the menu's row say of it while it isn't looked at:
    /// a search goes on with the window closed or on another tab.
    pub fn menu_note(&self) -> Option<&'static str> {
        if self.running() || self.long.running().next().is_some() {
            Some("working")
        } else {
            (matches!(self.run, Some(Run::Done(Ok(_)))) && !self.run_seen).then_some("ready")
        }
    }

    /// The bar's words, folded: how the search is doing, since a window
    /// folded out of the way while it runs is watched for just that.
    pub fn bar_title(&self) -> String {
        match &self.run {
            Some(Run::Running { .. }) => {
                let seconds = self.run_started.map_or(0, |t| t.elapsed().as_secs());
                format!("{WINDOW_TITLE}: searching, {}", clock(seconds))
            }
            // Why is said in the window: a bar has no room for it.
            Some(Run::Done(Err(_))) => format!("{WINDOW_TITLE}: failed"),
            Some(Run::Done(Ok(_))) => format!("{WINDOW_TITLE}: ready"),
            _ => WINDOW_TITLE.to_owned(),
        }
    }

    /// The search started: what it's for.
    pub fn started(&mut self, build: PathBuf, whose: Option<String>) {
        self.run = Some(Run::Running {
            best: None,
            stopping: false,
        });
        let calc_dir = self.long.cache_dir.as_deref().map(|c| c.join("pob-calc"));
        self.run_text = crate::pob_calc::build_text(&calc_dir.unwrap_or_default(), &build)
            .map_err(|e| format!("{e:#}"));
        let ask = self.request();
        self.run_skills = (ask.skill, ask.weapon_sets.map(|w| w.skill));
        self.run_build = Some(build);
        self.run_whose = whose;
        self.run_gear = self.gear.clone();
        self.put_in = false;
        self.plan_moved = false;
        self.failed = None;
        // A new search's results start whole: nothing ticked off, every tab.
        self.setup_open = false;
        self.show(View::Quick);
        // Its own row, even beside a long search's better finds: it's what
        // was just asked for.
        self.row = Some(RowId::Quick);
        self.left_out.clear();
        self.tree_left_out = false;
        self.compare.forget_search();
        self.tab = None;
        self.rare_open = None;
        self.run_started = Some(Instant::now());
        self.run_seen = false;
        self.plan_done = None;
        self.planner = None;
        self.skip = None;
        self.skip_asked.clear();
        self.focus = None;
        self.focus_asked = None;
    }

    /// The inventory for a search's result: what the build wore when it
    /// started (else what it wears now), and the search's items.
    fn inventory(&self, best: &OptimizeInfo) -> Vec<pricer_core::inventory::Slot> {
        let gear = self.run_gear.as_ref().or(self.gear.as_ref());
        pricer_core::inventory::slots(gear, &best.moves)
    }

    /// The search's best: what's shown, and what's put in.
    fn best(&self) -> Option<&OptimizeInfo> {
        match &self.run {
            Some(Run::Running { best, .. }) => best.as_ref(),
            Some(Run::Done(Ok(info))) => Some(info),
            _ => None,
        }
    }

    pub fn settled(&self) -> bool {
        self.asking.is_none()
            && self.asking_gear.is_none()
            && self.asks.is_empty()
            && self.start.is_none()
            && self.edits.is_empty()
            && self.editing == 0
            && !self.long.sending()
            && !self.compare.working()
            && !self.buying.working()
            && !self.running()
            && !(self.open && self.facts.is_none() && self.problem.is_none())
    }

    /// Whether the set-up shows (else the results): with nothing to show,
    /// and after Edit. Not while a long search asked for is still to be
    /// heard from: its results are what's coming.
    fn setup_open(&self) -> bool {
        self.setup_open || (self.view.is_none() && !self.long.is_starting())
    }

    /// Shows a search's results, its best row open.
    fn show(&mut self, view: View) {
        self.setup_open = false;
        if self.view.as_ref() != Some(&view) {
            self.view = Some(view);
            self.row = None;
            self.rows_closed = false;
        }
    }

    /// Keeps [`Optimizer::view`] on something there is: a long search just
    /// started once it's heard from; and when what was shown is gone (a
    /// search cleared, another build), the quick result, else a running
    /// long search, else nothing. A stopped long search isn't shown
    /// unasked: with the window opened anew the set-up comes first, and
    /// the searches kept are listed under it.
    fn sync_view(&mut self) {
        if let Some(file) = self.long.take_heard() {
            let setup = self.setup_open;
            self.show(View::Long(file));
            // The set-up being edited meanwhile stays.
            self.setup_open = setup;
        }
        let there = match &self.view {
            Some(View::Quick) => self.run.is_some(),
            Some(View::Long(file)) => self.long.get(file).is_some(),
            None => false,
        };
        if there {
            return;
        }
        let next = if self.run.is_some() {
            Some(View::Quick)
        } else {
            self.long.running().next().map(View::Long)
        };
        if next != self.view {
            self.view = next;
            self.row = None;
            self.rows_closed = false;
        }
    }

    /// Whether the quick search was of this long search's set-up (and of
    /// the build in use): then one list holds both.
    fn quick_is_of(&self, file: &Path, state: &LongState) -> bool {
        let (Some(ask), Some(build), Some(cache)) =
            (&self.run_ask, &self.run_build, &self.long.cache_dir)
        else {
            return false;
        };
        self.run.is_some()
            && self.build_now.as_ref() == Some(build)
            && crate::long_search::is_search(file, &state.ask, cache, build, ask)
    }

    /// The results to list.
    fn shown(&self) -> Shown {
        match &self.view {
            None => Shown {
                quick: false,
                long: None,
            },
            Some(View::Quick) => Shown {
                quick: true,
                long: self.long.find(|f, s| self.quick_is_of(f, s)),
            },
            Some(View::Long(file)) => {
                let long = self.long.get(file).cloned();
                Shown {
                    quick: long.as_ref().is_some_and(|(f, s)| self.quick_is_of(f, s)),
                    long,
                }
            }
        }
    }

    fn quick_row_open(&self) -> bool {
        !self.rows_closed && self.row == Some(RowId::Quick) && self.shown().quick
    }

    /// A row's Open or Close pressed.
    fn open_row(&mut self, id: &RowId, was_open: bool) {
        self.rows_closed = was_open;
        self.row = (!was_open).then(|| id.clone());
    }

    /// Asks for a long search with this set-up, and folds the set-up away.
    fn start_long(&mut self, ask: OptimizeRequest) {
        self.setup_open = false;
        self.long.ask_start(ask);
    }

    /// "Find N is in your plan" is done with once that plan is saved or
    /// dropped. Cleared on the first look that finds no plan after one was
    /// seen (not before: the plan takes a moment to show as unsaved).
    ///
    /// The quick result beside it was worked out on the build without the
    /// find. Dropped, the build is that again; saved, it isn't, and the
    /// result mustn't go in on top (its edits don't tell the window's own
    /// put-ins apart: [`Optimizer::plan_moved`] is for others').
    fn sync_find_in_plan(&mut self, unsaved: bool) {
        if !self.long.plan_done_with(unsaved) {
            return;
        }
        if self.run.is_some()
            && let (Some(cache), Some(build)) = (&self.long.cache_dir, &self.run_build)
        {
            let now = crate::pob_calc::build_text(&cache.join("pob-calc"), build).ok();
            if now.as_ref() != self.run_text.as_ref().ok() {
                self.plan_moved = true;
            }
        }
    }

    /// The window's state, for the harness.
    pub fn state(&self) -> Value {
        let mut v = json!({
            "open": self.open,
            "long": self.long.state(),
            "compare": self.compare.state(),
            // Plan edits asked for and not yet sent to PoB, or on their way
            // (a "Put in plan" changes this at once: the harness tells a
            // click taken by the state changing).
            "edits_pending": self.edits.len() + self.editing,
            "asking": self.asking.is_some(),
            "problem": self.problem,
            "goal": self.ask.goal,
            "points": self.ask.points,
            "respec": self.ask.respec,
            "gems": self.ask.gems,
            "items": self.ask.items,
            "rares": self.ask.rares,
            "rares_from": self.ask.rares_from.word(),
            "open_failed": self.open_failed,
            "anoints": self.ask.anoints,
            "jewels": self.ask.jewels,
            "socketables": self.ask.socketables,
            "flasks": self.ask.flasks,
            "passives": self.ask.passives,
            "running": self.running(),
            "put_in": self.put_in,
            "setup_open": self.setup_open(),
            "keep_searching": self.keep_searching,
            "rules_open": self.rules_open,
            "left_out": self.left_out,
            "tree_left_out": self.tree_left_out,
            "tab": self.tab.map(Group::label),
            "rare_open": self.rare_open,
            "rare_ticks": self.rare_ticks,
            "failed": self.failed,
            "always": self.always(),
            "typing": self.typing,
            "passive_icons": self.icons.as_ref().map(super::tree::Icons::len),
            "balance": self.balance(),
            "slot_picked": self.slot_picked,
            "priced": self.priced_ok().map(|p| p.prices.len()),
            "rotation": self.rotation().map(Rotation::shown_name),
            "rotations": self.rotations.iter().map(Rotation::shown_name).collect::<Vec<_>>(),
            "pack": self.pack_shown(),
            "fight": self.rotation().and_then(Rotation::fight_given),
            "weapon_sets": self.ask.weapon_sets,
        });
        // The slots' budgets are set after the macro, not inside it: one
        // json! with every key passed serde_json's macro recursion limit
        // (128) once the budget's currency was added, and splitting the
        // object is kinder than raising the whole crate's limit.
        v["view"] = json!(self.view.as_ref().map(|v| match v {
            View::Quick => "quick",
            View::Long(_) => "long",
        }));
        v["row"] = json!(self.row.as_ref().map(|r| match r {
            RowId::Quick => "quick".to_owned(),
            RowId::Find((_, at, _)) => format!("find {at}"),
        }));
        v["rows_closed"] = json!(self.rows_closed);
        v["next_buys"] = self.buying.state();
        v["evolution"] = self.evolution.state(self.kept.purse);
        // Only while it's ticked, as a harness check can ask whether it's
        // there, not whether it's null.
        if let Some(seconds) = self.recovery() {
            v["recovery"] = json!(seconds);
        }
        v["slot_budgets"] = json!(self.kept.slot_budgets);
        v["budget_currency"] = json!(self.budget_currency());
        v["skip_slots"] = json!(self.kept.skip_slots);
        v["slot_kinds"] = json!(self.slot_kinds());
        if let Some(Ok(f)) = &self.facts {
            v["spare_points"] = json!(f.spare_points);
            v["goals"] = json!(f.goals.iter().map(|g| &g.stat).collect::<Vec<_>>());
            // The build has a plan not saved (as the other PoB windows'
            // states say).
            v["planned"] = json!(f.edits.unsaved);
        }
        if let Some(Run::Done(Err(e))) = &self.run {
            v["error"] = json!(e);
        }
        match &self.planner {
            Some(Ok(line)) => v["planner"] = json!(line),
            Some(Err(e)) => v["planner_error"] = json!(e),
            None => {}
        }
        if let Some(best) = self.best() {
            v["notes"] = json!(best.notes);
            v["moves"] = json!(
                best.moves
                    .iter()
                    .enumerate()
                    .map(|(at, m)| {
                        json!({
                            "kind": m.kind, "text": m.text, "gain": m.gain,
                            "price": m.price, "wanted": m.wanted,
                            "undone": best.undone(at),
                            "mods": m.rare.as_ref().map(|r| r.lines().collect::<Vec<_>>()),
                            "seller": m.listing.as_ref().map(|b| b.seller()),
                            "asking": m.listing.as_ref().and_then(|b| b.asking()).map(|a| a.to_string()),
                            // PoB's comparison (an item's) and its gem
                            // text (a gem's), as the rows' tooltips show.
                            "lines": (!m.lines.is_empty()).then(|| m.lines.iter().map(|l| &l.text).collect::<Vec<_>>()),
                            "tip": (!m.tip.is_empty()).then_some(&m.tip),
                        })
                    })
                    .collect::<Vec<_>>()
            );
            v["gain_pct"] = json!(best.gain_pct());
            v["stopped"] = json!(best.stopped);
            v["phase"] = json!(best.phase);
            v["skipped"] = json!(best.skipped);
            v["focus"] = json!(best.focus);
            v["focus_over"] = json!(best.focus_over);
            v["focus_asked"] = json!(
                self.focus_asked
                    .map(|g| g.map_or("auto", steps::Group::name))
            );
            v["round"] = json!(best.round);
            v["ending"] = json!(format!("{:?}", best.ending()));
            v["step_gains"] = json!(best.step_gains());
            v["summary"] = json!(best.summary());
            // What weapon set 2 was searched for, and the passives the
            // search gave one set (by node id), when both sets were.
            v["weapon_set2"] = json!(best.weapon_set2);
            v["tree_weapon_sets"] = json!(best.tree_weapon_sets);
            v["inventory"] = json!(
                self.inventory(best)
                    .iter()
                    .map(|s| {
                        json!({
                            "slot": s.place.slot,
                            "worn": s.worn.as_ref().map(|i| &i.name),
                            "new": s.new.as_ref().map(|i| &i.name),
                            "art": s.shown().and_then(|i| i.art.as_ref()),
                            "sockets": s.shown().map(|i| {
                                i.sockets.iter().map(|k| &k.name).collect::<Vec<_>>()
                            }),
                        })
                    })
                    .collect::<Vec<_>>()
            );
        }
        v
    }
}

/// The edge of a box that's on (a change ticked, the running search): the
/// panel's price gold, so "on" reads the same everywhere in the app.
const ON_EDGE: Color32 = Color32::from_rgb(184, 149, 74);
const ON_FILL: Color32 = Color32::from_rgb(45, 42, 32);
const OFF_FILL: Color32 = Color32::from_rgb(36, 37, 46);
const CARD_FILL: Color32 = Color32::from_rgb(31, 32, 40);
const DONE_FILL: Color32 = Color32::from_rgb(30, 42, 30);
const WARN_FILL: Color32 = Color32::from_rgb(46, 36, 26);

/// A box around a part of the window, as the mockup's cards.
fn card<R>(ui: &mut Ui, fill: Color32, edge: Color32, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, edge))
        .corner_radius(6.0)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

fn edge(ui: &Ui) -> Color32 {
    ui.visuals().widgets.noninteractive.bg_stroke.color
}

/// A section's small capitals heading ("1 · WHAT SHOULD GO UP?").
fn heading(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text.to_uppercase())
            .small()
            .strong()
            .color(MUTED),
    );
}

/// A goal in the list: "damage" or one of PoB's stats by its key, or one
/// of the build's skill rotations by its name (they share one key in the
/// request, [`ROTATION_GOAL`], which has the rotation beside it).
#[derive(Debug, Clone, PartialEq)]
enum Goal {
    Stat(String),
    Rotation(String),
}

/// The goals offered: the skill's damage, each rotation's, then PoB's
/// stats. Defence isn't one: it's the left end of the DPS to EHP slider,
/// whichever goal is at its right end. The labels are what the harness
/// scripts (the rotation thread's too) click by.
fn goal_choices(facts: &OptimizeInfo, rotations: &[Rotation]) -> Vec<(Goal, String)> {
    let mut out: Vec<(Goal, String)> = stat_choices(facts)
        .into_iter()
        .map(|(stat, label)| (Goal::Stat(stat), label))
        .collect();
    // Right after the damage: below PoB's dozens of stats they'd be lost.
    out.splice(
        1..1,
        rotations.iter().map(|r| {
            let name = r.shown_name();
            let label = format!("Skill rotation DPS (\"{name}\")");
            (Goal::Rotation(name), label)
        }),
    );
    out
}

/// The goals of one skill, by their keys: its damage, then PoB's stats
/// (all that weapon set 2 can aim at).
fn stat_choices(facts: &OptimizeInfo) -> Vec<(String, String)> {
    let mut out = vec![("damage".to_owned(), "Damage (the skill's DPS)".to_owned())];
    out.extend(
        facts
            .goals
            .iter()
            .map(|g| (g.stat.clone(), g.label.clone())),
    );
    out
}

fn goal_shown(o: &Optimizer, facts: &OptimizeInfo) -> String {
    let goal = o.goal();
    goal_choices(facts, &o.rotations)
        .into_iter()
        .find(|(g, _)| *g == goal)
        .map(|(_, l)| l)
        .unwrap_or_else(|| o.ask.goal.clone())
}

/// One kind of change the search may make, as the set-up's toggles show
/// it: its name, and what it will do with the settings as they are, so
/// what's asked reads without opening anything (Ches couldn't see the
/// points and swaps the passives would use).
struct Kind {
    title: &'static str,
    detail: String,
    hover: &'static str,
}

fn kinds(o: &Optimizer, facts: &OptimizeInfo) -> Vec<Kind> {
    // Uniques have no budget of their own: each slot's holds (Ches).
    let uniques = if o.kept.slot_budgets.is_empty() {
        "any price".to_owned()
    } else {
        "within each slot's budget".to_owned()
    };
    let passives = match (o.ask.points, o.ask.respec) {
        (0, 0) => "nothing to spend or swap".to_owned(),
        (p, 0) => format!("{p} points, no swaps"),
        (0, r) => format!("swaps only, up to {r}"),
        (p, r) => {
            let all = facts.used_points.is_some_and(|u| r >= u);
            if all {
                format!("{p} points, may swap all {r}")
            } else {
                format!("{p} points, may swap {r}")
            }
        }
    };
    vec![
        Kind {
            title: "Support gems",
            detail: if o.ask.goal == ROTATION_GOAL {
                "on every skill in the rotation".into()
            } else {
                "in the skill's support sockets".into()
            },
            hover: "Every support gem that fits, in place of each support the skill has and in \
                    its empty sockets. For the skill rotation, on each of its skills. Empty \
                    sockets are known once your character has been imported (Settings)",
        },
        Kind {
            title: "Uniques",
            detail: uniques,
            hover: "Path of Building's uniques, one slot at a time (weapons keep their type)",
        },
        match o.ask.rares_from {
            RareSource::Trade => Kind {
                title: "Rares",
                detail: "bought on the trade site".into(),
                hover: "Listings on the trade site for each slot: Path of Building's own weighted \
                        search (the Trader's Find best), one search a slot, each listing tried in \
                        the build. Needs the GGG sign-in with trade access; under each slot's \
                        budget",
            },
            RareSource::Craft => Kind {
                title: "Rares",
                detail: "crafted for each slot".into(),
                hover: "Rare items made for each slot: the base's own mods (ones that can roll \
                        together, three prefixes and three suffixes), at the best tiers your \
                        level can wear, rolled mid-range. Slower than buying: minutes a slot",
            },
        },
        Kind {
            title: "Passives",
            detail: passives,
            hover: "Points to spend and passives it may swap: in Rules, below",
        },
        Kind {
            title: "Anoints",
            detail: "on your amulet".into(),
            hover: "The notables the game's anoint recipes give, on your amulet",
        },
        Kind {
            title: "Jewels",
            detail: "in your jewel sockets".into(),
            // Sockets not yet allocated cost points, so they're tried only
            // with Passives ticked (they compete per point with passives).
            hover: "PoB's unique jewels (radius ones too) in your tree's jewel sockets, and your own \
                    radius jewels moved to where they give most. With Passives ticked, sockets your \
                    points can reach are tried too (the socket and the way to it bought with the jewel)",
        },
        Kind {
            title: "Socketables",
            detail: "runes, cores, idols".into(),
            hover: "Runes, soul cores and idols in the sockets your gear has",
        },
        Kind {
            title: "Flasks and charms",
            detail: "uniques, kept up".into(),
            hover: "PoB's unique flasks and charms, each counted as kept up (its slot ticked \
                    active)",
        },
    ]
}

/// The request's flag for a kind, by its title.
fn kind_flag<'a>(ask: &'a mut OptimizeRequest, title: &str) -> &'a mut bool {
    match title {
        "Support gems" => &mut ask.gems,
        "Uniques" => &mut ask.items,
        "Rares" => &mut ask.rares,
        "Passives" => &mut ask.passives,
        "Anoints" => &mut ask.anoints,
        "Jewels" => &mut ask.jewels,
        "Socketables" => &mut ask.socketables,
        _ => &mut ask.flasks,
    }
}

/// A toggle as a card: one widget, a tick box to the harness and to
/// screen readers (named for its kind), drawn as a box with its tick, its
/// name and a line of what it will do. A click anywhere on it toggles it,
/// so it's a big target (the mockup's chips). It is one widget, not a
/// tick box with a click area over it: the area on top hid the tick box
/// from the harness's clicks (it checks what's under the pointer).
fn toggle_card(ui: &mut Ui, on: &mut bool, kind: &Kind) {
    if choice_card(ui, *on, kind, egui::Role::CheckBox) {
        *on = !*on;
    }
}

/// [`toggle_card`]'s card, as a tick box or (one of several) a radio
/// button. True when clicked.
fn choice_card(ui: &mut Ui, on: bool, kind: &Kind, role: egui::Role) -> bool {
    let round = role == egui::Role::RadioButton;
    let (fill, line) = if on {
        (ON_FILL, ON_EDGE)
    } else {
        (OFF_FILL, edge(ui))
    };
    let width = ui.available_width();
    let pad = egui::vec2(8.0, 6.0);
    let tick = 14.0;
    let text_width = width - pad.x * 2.0 - tick - 8.0;
    let title = ui.painter().layout(
        kind.title.to_owned(),
        egui::FontId::proportional(14.0),
        ui.visuals().strong_text_color(),
        text_width,
    );
    let detail = ui.painter().layout(
        kind.detail.clone(),
        egui::FontId::proportional(11.5),
        MUTED,
        text_width,
    );
    let height = pad.y * 2.0 + title.size().y + 2.0 + detail.size().y;
    let (rect, r) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    let r = r.on_hover_text(kind.hover);
    r.widget_info(|| egui::WidgetInfo::selected(role, true, on, kind.title));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let line = if r.hovered() {
            ui.visuals().widgets.hovered.fg_stroke.color
        } else {
            line
        };
        painter.rect(
            rect,
            5.0,
            fill,
            egui::Stroke::new(1.0, line),
            egui::StrokeKind::Inside,
        );
        let top = rect.min + pad;
        let tick_rect = egui::Rect::from_min_size(
            egui::pos2(top.x, top.y + (title.size().y - tick) / 2.0),
            egui::vec2(tick, tick),
        );
        painter.rect(
            tick_rect,
            if round { tick / 2.0 } else { 2.0 },
            ui.visuals().extreme_bg_color,
            egui::Stroke::new(1.0, if on { ON_EDGE } else { MUTED }),
            egui::StrokeKind::Inside,
        );
        if on && round {
            painter.circle_filled(tick_rect.center(), 3.5, PRICE);
        } else if on {
            // The tick, as egui's own tick box draws it.
            let c = tick_rect.shrink(3.0);
            painter.line(
                vec![
                    egui::pos2(c.left(), c.center().y),
                    egui::pos2(c.center().x - 1.0, c.bottom()),
                    egui::pos2(c.right(), c.top()),
                ],
                egui::Stroke::new(2.0, PRICE),
            );
        }
        let text_x = tick_rect.right() + 8.0;
        let title_h = title.size().y;
        painter.galley(egui::pos2(text_x, top.y), title, Color32::PLACEHOLDER);
        painter.galley(
            egui::pos2(text_x, top.y + title_h + 2.0),
            detail,
            Color32::PLACEHOLDER,
        );
    }
    r.clicked()
}

/// "1 · What should go up?": the goal as a sentence, "Get the most [goal]
/// for [skill]", and the goal's value now, which every gain is measured
/// from (Ches couldn't tell what "+x%" was against).
fn goal_card(ui: &mut Ui, o: &mut Optimizer, facts: &OptimizeInfo) {
    card(ui, CARD_FILL, edge(ui), |ui| {
        heading(ui, "1 · What should go up?");
        let choices = goal_choices(facts, &o.rotations);
        let was = o.goal();
        let mut goal = was.clone();
        let shown = goal_shown(o, facts);
        // The rotation goal is the rotation's (every step's skill), not
        // one skill's: the sentence names the rotation where the skill
        // picker would be (the redesign thread's ask).
        let rotation_goal = o.ask.goal == ROTATION_GOAL;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Get the most").size(16.0));
            // Searchable: the goals are every stat PoB works out (dozens).
            super::dropdown::combo(
                ui,
                "optimizer-goal",
                choices.len(),
                |c| {
                    c.selected_text(RichText::new(shown).size(15.0))
                        .height(400.0)
                },
                |ui, search| {
                    for (key, label) in &choices {
                        search.value(ui, &mut goal, key.clone(), label);
                    }
                },
            );
            // Only when it changed: set every frame, a goal that follows
            // the Skill rotation window's pick would be pinned unasked.
            if goal != was {
                o.set_goal(goal);
            }
            if rotation_goal && let Some(r) = o.rotation() {
                ui.label(
                    RichText::new(format!("for the rotation \"{}\"", r.shown_name())).size(16.0),
                );
            } else if let Some(skill) = super::panel::skill_picker_labelled(ui, &facts.build, "for")
            {
                o.picked_skill = Some(skill);
            } else if facts.build.skills.len() < 2
                && let Some(name) = facts.build.main_name()
            {
                ui.label(RichText::new("for").size(16.0));
                let size = super::gem_icons::size_for(ui, egui::TextStyle::Heading);
                super::gem_icons::paint_skill(ui, name, size);
                ui.label(RichText::new(name).size(16.0));
            }
        });
        if rotation_goal && o.rotation().is_some() {
            ui.horizontal(|ui| {
                use pricer_core::pack_layout::{Layout, Preset};
                ui.label("Where the enemies stand").on_hover_text(
                    "The pack the rotation's DPS is counted on: one target, or dots on a grid \
                     in metres, each step reaching the enemies within its area (so increased \
                     Area of Effect counts). As in the Skill rotation window to start with.",
                );
                let own = o.rotation().map(|r| r.layout().label()).unwrap_or_default();
                let shown = match o.layout {
                    Some(l) => l.label(),
                    None => format!("as the rotation's ({own})"),
                };
                egui::ComboBox::from_id_salt("optimizer-layout")
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                o.layout.is_none(),
                                format!("as the rotation's ({own})"),
                            )
                            .clicked()
                        {
                            o.layout = None;
                        }
                        for p in Preset::OFFERED {
                            let on = o.layout.map(|l| l.preset) == Some(p);
                            if ui.selectable_label(on, p.label()).clicked() {
                                o.layout = Some(Layout::of(p));
                            }
                        }
                    });
            });
            fight_row(ui, o);
        }
        balance_row(ui, o, facts);
        weapon_sets_line(ui, o, facts);
        if let Some(now) = now_line(facts) {
            ui.label(RichText::new(now).color(MUTED));
        }
    });
}

/// How long the bosses of the rotation picked last, set on the rotation
/// itself. Not for one whose enemies die: it's played from the start of
/// each pack already.
fn fight_row(ui: &mut Ui, o: &mut Optimizer) {
    let Some((name, kept, kind)) = o
        .rotation()
        .filter(|r| !r.kills)
        .map(|r| (r.shown_name(), r.fight_length(), r.boss_kind()))
    else {
        o.fight_dragged = None;
        return;
    };
    let was = o.fight_dragged.unwrap_or(kept);
    let mut fight = was;
    if super::rotation::fight_length(ui, &mut fight, o.averages.of(kind)) {
        o.fight_dragged = None;
        o.fight_set = Some((name, fight));
    } else if fight != was {
        o.fight_dragged = Some(fight);
    }
}

/// The goal's name beside EHP, short: "DPS", "rotation DPS", "Poison DPS".
fn goal_short(o: &Optimizer, facts: &OptimizeInfo) -> String {
    match o.ask.goal.as_str() {
        "damage" => "DPS".to_owned(),
        ROTATION_GOAL => "rotation DPS".to_owned(),
        _ => goal_shown(o, facts),
    }
}

/// The DPS to EHP slider (Ches, 2026-12-24: "slide it all the way right
/// for full DPS and all the way left for full EHP"), kept per build. The
/// one control that weighs the two: it replaced the survival weight, the
/// Defence and "Damage and defence" goals and the "keep at least 90% of
/// your EHP" rule, which each did part of it in a different place. Its
/// right end is whatever goal is picked above, the skill rotation too.
fn balance_row(ui: &mut Ui, o: &mut Optimizer, facts: &OptimizeInfo) {
    if o.build_key().is_none() {
        return;
    }
    let was = o.balance();
    let mut dps = was;
    let label = goal_short(o, facts);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Full EHP").strong());
        ui.spacing_mut().slider_width = 220.0;
        // Steps of 5: finer places can't be told apart in the results.
        // No number box: the words under it say what the place means.
        let slider = ui.add(
            egui::Slider::new(&mut dps, 0..=100)
                .step_by(5.0)
                .show_value(false),
        );
        ui.label(RichText::new(format!("Full {label}")).strong());
        slider
            // Named in words, not by the label beside it (labelled_by): that
            // leaves the slider no text of its own, and with no number box
            // the harness then can't see it at all (Ches's PC, 2026-12-24).
            .accessible_name("DPS to EHP")
            .on_hover_text(
                "Drag right for more damage, left to survive more. Kept for this build.",
            );
        ui.label(RichText::new(format!("{dps}% {label} · {}% EHP", 100 - dps)).color(MUTED));
    });
    ui.label(RichText::new(pricer_core::optimize::balance_words(dps, &label)).color(MUTED));
    if dps != was {
        o.set_balance(dps);
    }
    recovery_row(ui, o, facts);
}

/// "Look for life regen too" (Ches, 2026-12-25), under the slider because
/// it is part of the slider's EHP side, not a third thing to weigh: he had
/// the slider take the place of every other weight. Under it, where the
/// build stands now as a sum, which already says what's wrong with one
/// that spends its life as fast as it leeches it.
fn recovery_row(ui: &mut Ui, o: &mut Optimizer, facts: &OptimizeInfo) {
    use pricer_core::optimize::{RECOVERY_RANGE, RECOVERY_START};
    let was = o.recovery();
    let mut now = was;
    ui.horizontal_wrapped(|ui| {
        let mut on = was.is_some();
        if ui
            .checkbox(&mut on, "Look for life regen too")
            .on_hover_text(
                "EHP is only how much you can take from full. Ticked, the life you get back \
                 in a fight counts as more EHP: regeneration, leech and life gained on hit, \
                 less what your skill costs in life (Blood Magic) and what drains you \
                 (Berserk). Energy Shield you regenerate or leech counts too.\n\
                 The longer the time, the more regeneration is worth.\n\
                 Not counted: flasks, life recouped, Energy Shield recharge.",
            )
            .changed()
        {
            now = on.then_some(RECOVERY_START);
        }
        if let Some(seconds) = now.as_mut() {
            ui.label("counted over");
            ui.add(
                egui::DragValue::new(seconds)
                    .range(RECOVERY_RANGE.0..=RECOVERY_RANGE.1)
                    .speed(0.1)
                    .max_decimals(0)
                    .update_while_editing(false)
                    .suffix(" seconds"),
            );
        }
    });
    if now.is_some() {
        // Said rather than greyed out: the slider is what has to move.
        if o.balance() == 100 {
            ui.label(
                RichText::new("Not counted at full DPS: slide toward EHP for it to count.")
                    .color(BAD),
            );
        }
        if let Some(back) = &facts.life_back {
            ui.label(RichText::new(back.words()).color(MUTED));
        }
        // Said, as the search's damage is then higher than the other
        // windows show, which go by the Rage set (none).
        if let Some(rage) = facts.rage_assumed {
            super::gem_icons::skill_label(
                ui,
                "Berserk",
                RichText::new(format!(
                    "Counted at full Rage ({rage:.0}) for Berserk, as none is set in Configuration."
                ))
                .color(MUTED),
            );
        }
    }
    if now != was {
        o.set_recovery(now);
    }
}

/// Both weapon sets searched together (Ches, 2026-12-19: "set one for
/// mapping, set two for single target"): a tick, then weapon set 2's goal
/// and skill, and how much each set counts. Kept for each build.
fn weapon_sets_line(ui: &mut Ui, o: &mut Optimizer, facts: &OptimizeInfo) {
    o.sync_weapon_sets();
    let was = o.ask.weapon_sets.clone();
    let mut on = was.is_some();
    let tick = ui.checkbox(&mut on, "Weapon set 2 too").on_hover_text(
        "Search both weapon sets together: the goal above is weapon set 1's, and set 2 gets \
         its own. Set 2's weapons are judged on set 2, armour and jewellery must serve both, \
         and a passive can go to one set when that's worth more (a set 1 passive and a set 2 \
         one share a point, up to 24 each).",
    );
    if tick.changed() {
        o.ask.weapon_sets = on.then(|| pricer_core::optimize::WeaponSets {
            // The skill picked above to start with: the same skill with
            // set 2's weapons is the likeliest second set.
            skill: facts
                .build
                .main_name()
                .map(str::to_owned)
                .or_else(|| facts.build.skills.first().map(|s| s.name.clone()))
                .unwrap_or_default(),
            ..Default::default()
        });
    }
    if let Some(ws) = o.ask.weapon_sets.as_mut() {
        // Set 2's goals: damage or one of PoB's stats, not the rotation
        // (kept for the main skill). The slider above is both sets'.
        let choices = stat_choices(facts);
        let shown = choices
            .iter()
            .find(|(k, _)| *k == ws.goal)
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| ws.goal.clone());
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Weapon set 2: the most").size(15.0));
            super::dropdown::combo(
                ui,
                "optimizer-set2-goal",
                choices.len(),
                |c| {
                    c.selected_text(RichText::new(shown).size(14.0))
                        .height(400.0)
                },
                |ui, search| {
                    for (key, label) in &choices {
                        search.value(ui, &mut ws.goal, key.clone(), label);
                    }
                },
            );
            ui.label(RichText::new("for").size(15.0));
            let skill_shown = if ws.skill.is_empty() {
                "(pick a skill)".to_owned()
            } else {
                ws.skill.clone()
            };
            let mut names: Vec<&str> = Vec::new();
            for s in &facts.build.skills {
                if !names.contains(&s.name.as_str()) {
                    names.push(&s.name);
                }
            }
            let icon = super::gem_icons::size_for(ui, egui::TextStyle::Body);
            let picked = ws.skill.clone();
            super::dropdown::combo(
                ui,
                "optimizer-set2-skill",
                names.len(),
                |c| {
                    if picked.is_empty() {
                        c.selected_text(RichText::new(skill_shown).size(14.0))
                    } else {
                        c.selected_text((
                            super::gem_icons::skill_atom(&picked, icon),
                            RichText::new(skill_shown).size(14.0),
                        ))
                    }
                },
                |ui, search| {
                    for name in &names {
                        let on = ws.skill == *name;
                        if search
                            .skill_row(ui, on, name, *name)
                            .is_some_and(|r| r.picked)
                            && !on
                        {
                            ws.skill = (*name).to_owned();
                        }
                    }
                },
            );
        });
        ui.horizontal(|ui| {
            let (one, _) = ws.shares();
            let mut pct = one;
            ui.label("Set 1 counts");
            if ui
                .add(egui::Slider::new(&mut pct, 0..=100).suffix("%"))
                .on_hover_text(
                    "How much each set's gain counts. Each set is measured against where it \
                     starts, so a 20% gain counts the same in either.",
                )
                .changed()
            {
                ws.weight = f64::from(pct) / 100.0;
            }
            ui.label(format!("set 2 counts {}%", 100 - pct));
        });
    }
    if o.ask.weapon_sets != was {
        o.keep_weapon_sets();
    }
}

/// "Right now: 1,013 Poison DPS · 4,820 EHP": the build's numbers the
/// results are measured from.
fn now_line(facts: &OptimizeInfo) -> Option<String> {
    let dps = facts.build.dps?;
    let mut parts = vec![format!(
        "{} {}",
        pricer_core::pob::dps_number(dps),
        facts.build.dps_label()
    )];
    if let Some(ehp) = facts.build.ehp {
        parts.push(format!("{} EHP", pricer_core::pob::thousands(ehp)));
    }
    Some(format!(
        "Right now: {}. Every gain is measured from these.",
        parts.join(" · ")
    ))
}

/// "2 · What may it change?": a toggle for each kind of change, two
/// across.
fn change_card(ui: &mut Ui, o: &mut Optimizer, facts: &OptimizeInfo) {
    let list = kinds(o, facts);
    card(ui, CARD_FILL, edge(ui), |ui| {
        heading(ui, "2 · What may it change?");
        // Two equal columns, so every card lines up with the ones above.
        for pair in list.chunks(2) {
            ui.columns(2, |cols| {
                for (col, kind) in cols.iter_mut().zip(pair) {
                    let flag = kind_flag(&mut o.ask, kind.title);
                    toggle_card(col, flag, kind);
                }
            });
            ui.add_space(4.0);
        }
        if o.ask.rares {
            rare_source(ui, o);
        }
    });
}

/// Where the rares come from: bought (the default) or crafted. Ches asked
/// for buying (crafting a dagger took 7 minutes, and what it made wasn't
/// for sale) and to keep crafting as a choice.
fn rare_source(ui: &mut Ui, o: &mut Optimizer) {
    let was = o.ask.rares_from;
    ui.horizontal_wrapped(|ui| {
        ui.label("Rares:");
        ui.radio_value(
            &mut o.ask.rares_from,
            RareSource::Trade,
            "buy on the trade site",
        )
        .on_hover_text(
            "Each slot's listings from Path of Building's weighted search, as the Trader \
             finds them; the best for your goal is picked",
        );
        ui.radio_value(&mut o.ask.rares_from, RareSource::Craft, "craft from bases")
            .on_hover_text("Rares made from each base's own mods (slower)");
    });
    if o.ask.rares_from != was {
        o.kept.rares_from = Some(o.ask.rares_from);
        o.keep();
    }
}

/// "4 · Rules": folded to one line saying what holds (Ches: a long wall of
/// settings above the results), unfolded on a click.
fn rules_card(ui: &mut Ui, o: &mut Optimizer, facts: &OptimizeInfo) {
    // A long search has no time limit: it runs until it's stopped.
    let timed = !o.keep_searching;
    card(ui, CARD_FILL, edge(ui), |ui| {
        ui.horizontal(|ui| {
            heading(ui, "4 · Rules");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Words, not arrows: the app's fonts have no ▾.
                let label = if o.rules_open {
                    "Fold rules"
                } else {
                    "Show rules"
                };
                if ui
                    .small_button(label)
                    .on_hover_text(if timed {
                        "Passives, what must not drop, and time"
                    } else {
                        "Passives, and what must not drop"
                    })
                    .clicked()
                {
                    o.rules_open = !o.rules_open;
                }
            });
        });
        if !o.rules_open {
            ui.label(RichText::new(rules_line(o, facts)).color(MUTED));
            return;
        }
        if o.ask.passives {
            ui.label(RichText::new("Passives").strong());
            passive_rules(ui, o, facts);
            always(ui, o, facts);
            super::look::separator(ui);
        }
        ui.label(RichText::new("Keep safe").strong());
        keep_rules(ui, o);
        if !timed {
            return;
        }
        super::look::separator(ui);
        ui.label(RichText::new("Time").strong());
        ui.horizontal(|ui| {
            ui.label("Stop after");
            ui.add(
                egui::DragValue::new(&mut o.minutes)
                    .range(0..=600)
                    .suffix(" min"),
            );
            ui.label(
                RichText::new("(0: when a whole round of changes gains nothing)")
                    .small()
                    .color(MUTED),
            );
        });
    });
}

/// The Rules folded: "keeps resists, speed, mana and stun protection ·
/// 2 passives always kept · stops when nothing gains".
fn rules_line(o: &Optimizer, facts: &OptimizeInfo) -> String {
    let mut keeps = Vec::new();
    if o.ask.keep_resists {
        keeps.push("resists".to_owned());
    }
    if o.ask.keep_speed {
        keeps.push("speed".to_owned());
    }
    if o.ask.keep_mana {
        keeps.push("mana".to_owned());
    }
    if o.ask.keep_stuns {
        keeps.push("stun protection".to_owned());
    }
    let mut parts = Vec::new();
    if !keeps.is_empty() {
        let last = keeps.pop().unwrap_or_default();
        parts.push(if keeps.is_empty() {
            format!("keeps {last}")
        } else {
            format!("keeps {} and {last}", keeps.join(", "))
        });
    }
    // (No tick for it: a gem or item you can't use does nothing.)
    parts.push("requirements always met".into());
    if o.ask.passives {
        let kept = o.always().len();
        if kept > 0 {
            parts.push(format!(
                "{kept} passive{} always kept",
                if kept == 1 { "" } else { "s" }
            ));
        }
    }
    if o.ask.higher_level {
        parts.push("above your level too".into());
    }
    for (slot, kinds) in o.slot_kinds() {
        if o.slot_searched(&slot) {
            parts.push(format!("{slot}: {}", kinds_text(&kinds)));
        }
    }
    parts.push(if o.keep_searching {
        "runs until you stop it".into()
    } else if o.minutes == 0 {
        "stops when nothing more gains".into()
    } else {
        format!("stops after {} min", o.minutes)
    });
    let _ = facts;
    let mut line = parts.join(" · ");
    if let Some(first) = line.get(..1) {
        line = first.to_uppercase() + &line[1..];
    }
    line + "."
}

/// Points to spend and passives it may swap. They start at what the build
/// has (every unspent point, every allocated passive may be swapped: Ches
/// asked for those defaults), and say so beside them.
fn passive_rules(ui: &mut Ui, o: &mut Optimizer, facts: &OptimizeInfo) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Spend");
        ui.add(egui::DragValue::new(&mut o.ask.points).range(0..=130));
        ui.label("points");
        if let Some(spare) = facts.spare_points {
            let note = if o.ask.points == spare {
                format!("(all {spare} you have unspent)")
            } else {
                format!("(you have {spare} unspent)")
            };
            ui.label(RichText::new(note).small().color(MUTED));
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Swap out up to");
        ui.add(egui::DragValue::new(&mut o.ask.respec).range(0..=200))
            .on_hover_text(
                "Your allocated passives it may refund to take better ones instead \
                 (the weakest first; a swap is kept only if it gains)",
            );
        if let Some(used) = facts.used_points {
            ui.label(format!("of your {used}"));
        }
        ui.label(
            RichText::new("(a swap is kept only if it gains)")
                .small()
                .color(MUTED),
        );
    });
}

/// What must not drop.
fn keep_rules(ui: &mut Ui, o: &mut Optimizer) {
    ui.checkbox(&mut o.ask.keep_resists, "Resistances may not drop");
    ui.checkbox(&mut o.ask.keep_speed, "Movement speed may not drop");
    ui.checkbox(&mut o.ask.keep_mana, "Mana may not run out sooner")
        .on_hover_text(
            "Attacking nonstop with the skill (its cost against mana regeneration, \
             leech and gains on hit): if your mana keeps up it must still, and if \
             not it may not run dry sooner",
        );
    ui.checkbox(&mut o.ask.keep_stuns, "Stun protection may not drop")
        .on_hover_text(
            "Enemy hits may not stun you more easily: your stun threshold, against \
             what a hit still deals after your armour, and your chance to avoid \
             stuns. A stun stops whatever you are doing, and EHP doesn't count it",
        );
    ui.checkbox(
        &mut o.ask.higher_level,
        "Try gems and uniques above the character's level",
    );
}

/// poe.ninja's prices (uniques, socketables, the emotions of an anoint):
/// coming, how many, or why none (with a way to ask again). They hold
/// what's tried to the slots' budgets.
fn prices_line(ui: &mut Ui, o: &mut Optimizer) {
    ui.horizontal_wrapped(|ui| match &o.prices {
        None => {
            ui.spinner();
            ui.label(
                RichText::new("Prices from poe.ninja...")
                    .small()
                    .color(MUTED),
            );
        }
        Some(Ok(p)) => {
            ui.label(
                RichText::new(format!(
                    "{} items priced by poe.ninja; one it has no price for isn't \
                         tried in a slot with a budget.",
                    p.prices.len()
                ))
                .small()
                .color(MUTED),
            );
        }
        Some(Err(e)) => {
            ui.label(RichText::new("No prices from poe.ninja").small().color(BAD))
                .on_hover_text(e.as_str());
            if stable(ui, "optimizer-prices-again", |ui| {
                ui.small_button("Try again")
            })
            .clicked()
            {
                o.prices = None;
            }
        }
    });
}

/// The tree's jewel sockets, as one "slot" of the picker: they aren't in
/// the inventory, and a build can have many (the driver reads `Jewels`
/// for every `Jewel <node>` slot).
const JEWELS: &str = "Jewels";

/// Every slot a budget can be set on: the inventory's, and the jewels.
static BUDGET_SLOTS: std::sync::LazyLock<Vec<&'static str>> = std::sync::LazyLock::new(|| {
    pricer_core::inventory::LAYOUT
        .iter()
        .map(|p| p.slot)
        .chain([JEWELS])
        .collect()
});

/// "3 · Which slots, and how much?": the build's inventory, as the
/// results show it (Ches, 2026-12-19: "an in-game inventory view like the
/// results page"), to pick the slots the search may change and the most
/// anything bought for each may cost. One budget a slot, for whatever is
/// bought for it: uniques have none of their own (Ches asked). A click
/// on a slot shows its settings under the inventory, a right click skips
/// it or searches it again (Ches, 2026-12-24); the jewel sockets, not in
/// the inventory, have a button of their own that takes both clicks too.
fn slots_card(ui: &mut Ui, o: &mut Optimizer) {
    card(ui, CARD_FILL, edge(ui), |ui| {
        heading(ui, "3 · Which slots, and how much?");
        ui.label(
            RichText::new(
                "Right-click a slot to skip it, and again to search it. Click one to set the \
                 most anything bought for it may cost: a unique, runes or an \
                 anoint (by poe.ninja's prices), or a rare from the trade site.",
            )
            .small()
            .color(MUTED),
        );
        let slots = pricer_core::inventory::slots(o.gear.as_ref(), &[]);
        let clicked = ui
            .vertical_centered(|ui| {
                super::inventory::pick(
                    ui,
                    &slots,
                    |slot| super::inventory::Mark {
                        searched: o.slot_searched(slot),
                        budget: o.slot_budget(slot).map(|b| o.budget_shown(b)),
                    },
                    o.slot_picked.as_deref(),
                )
            })
            .inner;
        match clicked {
            Some(super::inventory::Picked::Settings(slot)) => {
                o.slot_picked = Some(slot.to_owned());
            }
            // The slot whose settings show stays: skipping several in a
            // row shouldn't move what's under the inventory each time.
            Some(super::inventory::Picked::Toggle(slot)) => o.toggle_slot(slot),
            None => {}
        }
        // Weapon set 2's weapons, when both sets are searched: the
        // inventory shows set 1's. With no budget of their own they take
        // set 1's weapon's (the helper falls back on it).
        if o.ask.weapon_sets.is_some() {
            for (slot, label) in [
                ("Weapon 1 Swap", "Weapon set 2's main hand"),
                ("Weapon 2 Swap", "Weapon set 2's off hand"),
            ] {
                let picked = o.slot_picked.as_deref() == Some(slot);
                let text = format!("{label}: {}", slot_summary(o, slot));
                let r = ui
                    .selectable_label(picked, text)
                    .on_hover_text(super::inventory::skip_hint(o.slot_searched(slot)));
                if r.clicked() {
                    o.slot_picked = Some(slot.to_owned());
                } else if r.secondary_clicked() {
                    o.toggle_slot(slot);
                }
            }
        }
        if o.ask.jewels {
            let picked = o.slot_picked.as_deref() == Some(JEWELS);
            let text = format!("Jewel sockets: {}", slot_summary(o, JEWELS));
            let r = ui.selectable_label(picked, text).on_hover_text(format!(
                "PoB's unique jewels in your tree's allocated jewel sockets: one setting for \
                 them all. {}",
                super::inventory::skip_hint(o.slot_searched(JEWELS))
            ));
            if r.clicked() {
                o.slot_picked = Some(JEWELS.to_owned());
            } else if r.secondary_clicked() {
                o.toggle_slot(JEWELS);
            }
        }
        if let Some(slot) = o.slot_picked.clone() {
            super::look::separator(ui);
            slot_editor(ui, o, &slot);
        }
        super::look::separator(ui);
        every_slot(ui, o);
        if o.ask.needs_prices() {
            prices_line(ui, o);
        }
    });
}

/// A slot's settings in words: "any price", "up to 50 ex", "left alone",
/// and a weapon slot's kinds ("Dagger only", "any kind").
fn slot_summary(o: &Optimizer, slot: &str) -> String {
    if !o.slot_searched(slot) {
        return "left alone".into();
    }
    let price = match o.slot_budget(slot) {
        Some(b) => format!("up to {}", o.budget_shown(b)),
        None => "any price".into(),
    };
    match o.slot_kinds().get(slot) {
        Some(kinds) => format!("{}, {price}", kinds_text(kinds)),
        None => price,
    }
}

/// A weapon slot's kinds in words.
fn kinds_text(kinds: &[String]) -> String {
    if kinds.iter().any(|k| k == ANY_KIND) {
        "any kind".into()
    } else {
        format!("{} only", kinds.join(" or "))
    }
}

/// The slots that take kinds: the weapon slots (Ches's main hand and
/// off-hand; a weapon set's own slots follow them).
fn takes_kinds(slot: &str) -> bool {
    matches!(slot, "Weapon 1" | "Weapon 2")
}

/// A weapon slot's kinds: the kind worn (as always), any that PoB lets it
/// hold, or only those ticked (Ches, 2026-12-19: main hand daggers only,
/// the off-hand free to be whatever does best).
fn kinds_editor(ui: &mut Ui, o: &mut Optimizer, slot: &str) {
    if o.build_key().is_none() {
        return;
    }
    #[derive(PartialEq, Clone, Copy)]
    enum Mode {
        Worn,
        Any,
        Only,
    }
    let was = o.slot_kinds().get(slot).cloned().unwrap_or_default();
    // "Only these" picked, nothing ticked yet: shown as picked (kept in
    // the window, not the file: none ticked is the kind worn).
    let picking = o.kinds_ticking.as_deref() == Some(slot);
    let was_mode = if was.is_empty() && picking {
        Mode::Only
    } else if was.is_empty() {
        Mode::Worn
    } else if was.iter().any(|k| k == ANY_KIND) {
        Mode::Any
    } else {
        Mode::Only
    };
    let mut mode = was_mode;
    let mut ticked: BTreeSet<String> = was.iter().filter(|k| *k != ANY_KIND).cloned().collect();
    ui.horizontal_wrapped(|ui| {
        ui.label("Kinds of item:");
        ui.radio_value(&mut mode, Mode::Worn, "The kind worn")
            .on_hover_text("As it always was: a dagger stays a dagger");
        ui.radio_value(&mut mode, Mode::Any, "Any kind")
            .on_hover_text(
                "Whatever Path of Building lets this hand hold (beside the other hand's \
                 weapon): uniques and rares of every kind",
            );
        ui.radio_value(&mut mode, Mode::Only, "Only these:")
            .on_hover_text("This build only: other builds keep their own");
    });
    if mode == Mode::Only {
        ui.horizontal_wrapped(|ui| {
            for kind in WEAPON_KINDS {
                let mut on = ticked.contains(*kind);
                if ui.checkbox(&mut on, *kind).changed() {
                    if on {
                        ticked.insert((*kind).to_owned());
                    } else {
                        ticked.remove(*kind);
                    }
                }
            }
        });
        if ticked.is_empty() {
            ui.label(
                RichText::new("Tick at least one: none ticked keeps the kind worn.")
                    .small()
                    .color(MUTED),
            );
        }
    }
    let now: Vec<String> = match mode {
        Mode::Worn => Vec::new(),
        Mode::Any => vec![ANY_KIND.to_owned()],
        Mode::Only => ticked.into_iter().collect(),
    };
    o.kinds_ticking = (mode == Mode::Only && now.is_empty()).then(|| slot.to_owned());
    if now != was {
        o.set_slot_kinds(slot, now);
    }
}

/// The picked slot's settings: searched or left alone, and its budget.
fn slot_editor(ui: &mut Ui, o: &mut Optimizer, slot: &str) {
    let label = if slot == JEWELS {
        "Jewel sockets"
    } else {
        slot
    };
    let was_on = o.slot_searched(slot);
    let was_budget = o.slot_budget(slot);
    let mut on = was_on;
    let mut capped = was_budget.is_some();
    // Unset, the box offers the "every slot" amount to start from.
    let mut amount = was_budget.unwrap_or(o.every_budget);
    let currency = o.budget_currency();
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(label).strong());
        ui.checkbox(&mut on, "Search this slot").on_hover_text(
            "Off: the search leaves this slot as it is (no unique, rare, anoint or rune \
             for it)",
        );
        ui.add_enabled_ui(on, |ui| {
            ui.checkbox(&mut capped, "Up to").on_hover_text(
                "The most anything bought for this slot may cost: a unique by poe.ninja's \
                 price (one it has no price for isn't tried), a rare by its listing's",
            );
            ui.add_enabled(
                capped,
                egui::DragValue::new(&mut amount)
                    .range(0.0..=1_000_000.0)
                    .speed(budget_speed(&currency)),
            );
            ui.add_enabled_ui(capped, |ui| currency_picker(ui, o, "slot"));
            if !capped {
                ui.label(RichText::new("(any price)").small().color(MUTED));
            }
        });
    });
    if on && takes_kinds(slot) {
        kinds_editor(ui, o, slot);
    }
    let budget = capped.then_some(amount);
    if (on, budget) != (was_on, was_budget) {
        if on {
            o.kept.skip_slots.remove(slot);
        } else {
            o.kept.skip_slots.insert(slot.to_owned());
        }
        match budget {
            Some(b) => {
                o.kept.slot_budgets.insert(slot.to_owned(), b);
            }
            None => {
                o.kept.slot_budgets.remove(slot);
            }
        }
        // Set in the currency the box shows (the prices', once come).
        // Set in the currency the box shows (read again: the drop-down
        // beside it may have just changed it).
        o.kept.budget_currency = Some(o.budget_currency());
        o.keep();
    }
}

/// The currencies a budget can be set in, by the trade site's id. The
/// three PoE2's trade is priced in (Ches, 2026-12-19, asked for a choice
/// beside "exalted"); poe.ninja's rates convert between all of them.
const BUDGET_CURRENCIES: [&str; 3] = ["exalted", "chaos", "divine"];

/// How fast dragging a budget changes it: a step of 1 is fine for exalted,
/// far too coarse for divines (one is hundreds of exalted).
fn budget_speed(currency: &str) -> f64 {
    match currency {
        "exalted" => 1.0,
        _ => 0.1,
    }
}

/// The drop-down beside a budget that picks the currency every budget is
/// in. One currency for all of them, not one per slot: the slots are
/// compared and summed against each other ("up to this each"), and one
/// unit keeps the inventory's labels readable. Shown beside each box
/// because that's where one looks for it (Ches's screenshot had it on
/// both); `id` keeps the two drop-downs apart.
fn currency_picker(ui: &mut Ui, o: &mut Optimizer, id: &str) {
    let current = o.budget_currency();
    let mut picked = current.clone();
    // An unusual currency kept from before (the display currency's)
    // stays listed, so it can be seen and changed.
    let extra = (!BUDGET_CURRENCIES.contains(&current.as_str())).then_some(current.clone());
    egui::ComboBox::from_id_salt(("optimizer-budget-currency", id))
        .selected_text(&current)
        .show_ui(ui, |ui| {
            for c in BUDGET_CURRENCIES
                .iter()
                .map(|c| (*c).to_owned())
                .chain(extra)
            {
                ui.selectable_value(&mut picked, c.clone(), c);
            }
        })
        .response
        .on_hover_text(
            "The currency every slot's budget is in. Budgets already set are \
             converted at poe.ninja's rates, so they keep their worth",
        );
    if picked != current {
        o.set_budget_currency(&picked);
    }
}

/// Every slot at once: all searched again, one budget for all, or none.
fn every_slot(ui: &mut Ui, o: &mut Optimizer) {
    let currency = o.budget_currency();
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.label("Every slot:");
        if ui
            .add_enabled(
                !o.kept.skip_slots.is_empty(),
                egui::Button::new("Search all"),
            )
            .on_hover_text("Every slot searched again")
            .clicked()
        {
            o.kept.skip_slots.clear();
            changed = true;
        }
        ui.add(
            egui::DragValue::new(&mut o.every_budget)
                .range(0.0..=1_000_000.0)
                .speed(budget_speed(&currency)),
        );
        currency_picker(ui, o, "every");
        if ui
            .button("Up to this each")
            .on_hover_text("This budget on every slot (and the jewel sockets)")
            .clicked()
        {
            for slot in BUDGET_SLOTS.iter() {
                o.kept
                    .slot_budgets
                    .insert((*slot).to_owned(), o.every_budget);
            }
            o.kept.budget_currency = Some(o.budget_currency());
            changed = true;
        }
        if ui
            .add_enabled(
                !o.kept.slot_budgets.is_empty(),
                egui::Button::new("Any price"),
            )
            .on_hover_text("No budget on any slot")
            .clicked()
        {
            o.kept.slot_budgets.clear();
            changed = true;
        }
    });
    if changed {
        o.keep();
    }
}

/// The passives to always have: kept from refunds, taken first. The
/// search box lists what matches right under it as it's typed (Ches: the
/// old box "didn't work": its matches showed further down, out of sight,
/// and only from three letters).
fn always(ui: &mut Ui, o: &mut Optimizer, facts: &OptimizeInfo) {
    let mut ids = o.always();
    let name = |id: u32| {
        facts
            .passives
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| format!("passive {id}"))
    };
    ui.label("Passives to always have").on_hover_text(
        "Never refunded, and taken with the way to them before anything else when \
             not allocated yet, whatever they add",
    );
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        if ids.is_empty() {
            ui.label(RichText::new("none yet").small().color(MUTED));
        }
        let mut drop = None;
        for id in &ids {
            let r = stable(ui, ("optimizer-always", *id), |ui| {
                ui.small_button(format!("{} ×", name(*id)))
            });
            if r.on_hover_text("Take it off the list").clicked() {
                drop = Some(*id);
            }
        }
        if let Some(id) = drop {
            ids.retain(|x| *x != id);
            changed = true;
        }
    });
    ui.add(
        egui::TextEdit::singleline(&mut o.find)
            .hint_text("Find a passive: a name or stat words")
            .desired_width(f32::INFINITY),
    );
    // Two letters are enough to start ("ES"); one would list half the tree.
    if o.find.trim().len() >= 2 {
        let found: Vec<_> = facts
            .passives
            .iter()
            .filter(|p| !ids.contains(&p.id) && p.matches(&o.find))
            .take(8)
            .collect();
        egui::Frame::new()
            .fill(OFF_FILL)
            .stroke(egui::Stroke::new(1.0, edge(ui)))
            .corner_radius(4.0)
            .inner_margin(4.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if found.is_empty() {
                    ui.label(
                        RichText::new("No passive has those words.")
                            .small()
                            .color(MUTED),
                    );
                }
                for p in found {
                    let label =
                        format!("+ {}{}", p.name, if p.alloc { " (allocated)" } else { "" });
                    let r = stable(ui, ("optimizer-find", p.id), |ui| {
                        ui.add(egui::Button::new(label).frame(false))
                    });
                    if r.on_hover_text(p.stats.join("\n")).clicked() {
                        ids.push(p.id);
                        changed = true;
                    }
                }
            });
    }
    if changed {
        // The passive found is on the list now: the search starts over.
        o.find.clear();
        o.set_always(ids);
    }
}

/// The set-up's cards. One set-up for a quick search and a long one: what
/// Ches will pay, the slots left alone and the slider are kept once, and
/// two copies would leave him guessing which one a search had taken.
fn setup_cards(ui: &mut Ui, o: &mut Optimizer, facts: &OptimizeInfo) {
    goal_card(ui, o, facts);
    ui.add_space(6.0);
    change_card(ui, o, facts);
    ui.add_space(6.0);
    if o.changes_items() {
        slots_card(ui, o);
        ui.add_space(6.0);
    }
    rules_card(ui, o, facts);
    ui.add_space(6.0);
    mode_card(ui, o);
}

/// "5 · How long should it look?": one quick answer, or a long search.
/// Last, beside the button it changes. What only a long search has (how it
/// shares the PC, whole passive trees) shows under it once it's picked,
/// rather than greyed out for everyone else.
fn mode_card(ui: &mut Ui, o: &mut Optimizer) {
    let modes = [
        Kind {
            title: "Quick",
            detail: "One good answer, usually in minutes. Then it stops.".into(),
            hover: "Takes the change that gains most, one after another, until nothing more gains",
        },
        Kind {
            title: "Keep searching",
            detail: "Hours or days, until you stop it. Finds what only pays off together. Runs \
                     with the app closed."
                .into(),
            hover: "Whole passive trees first, then the quick answer, then every unique alone, \
                    every two together (noting pairs worth more together), threes and fours of \
                    the most promising, then it explores, leaning towards the best found. It \
                    runs at low priority, and picks up where it was after a stop or a restart",
        },
    ];
    card(ui, CARD_FILL, edge(ui), |ui| {
        heading(ui, "5 · How long should it look?");
        ui.columns(2, |cols| {
            for (i, (col, kind)) in cols.iter_mut().zip(&modes).enumerate() {
                let long = i == 1;
                if choice_card(col, o.keep_searching == long, kind, egui::Role::RadioButton) {
                    o.keep_searching = long;
                }
            }
        });
        if o.keep_searching {
            long::while_playing(ui, o);
            long::whole_trees(ui, o);
        }
    });
}

/// Why a search with this set-up can't start yet (none: it can), quick or
/// long.
fn not_ready(o: &Optimizer) -> Option<&'static str> {
    // A slot's budget holds uniques, runes and anoints by poe.ninja's
    // prices: without them, every one would be skipped as unpriced.
    if !o.ask.searches_anything() {
        Some("Tick something it may change")
    } else if o.ask.needs_prices() && !o.kept.slot_budgets.is_empty() && o.priced_ok().is_none() {
        Some("Waiting for poe.ninja's prices (the budget needs them)")
    } else {
        None
    }
}

/// The set-up: its cards, and the button that starts the search.
fn setup(ui: &mut Ui, o: &mut Optimizer, facts: &OptimizeInfo, unsaved: bool, height: f32) {
    // The start button stays in sight under the cards, which scroll.
    let room = (height.min(ui.available_height()) - 52.0).max(120.0);
    egui::ScrollArea::vertical()
        .id_salt("optimizer-setup")
        .max_height(room)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            setup_cards(ui, o, facts);
            // With results to go back to, they're listed there.
            if o.view.is_none() {
                long::others(ui, o, None, unsaved);
            }
        });
    o.ask.seconds = o.minutes * 60;
    super::look::separator(ui);
    ui.horizontal_wrapped(|ui| {
        if o.keep_searching {
            long::start_button(ui, o, unsaved);
        } else {
            let why = if o.running() {
                Some("A quick search is running: stop it first")
            } else {
                not_ready(o)
            };
            let r = ui.add_enabled(why.is_none(), gold_button("Find improvements"));
            let r = match why {
                Some(w) => r.on_disabled_hover_text(w),
                None => r.on_hover_text(
                    "Search for the changes that give the most; it goes on with this \
                     window closed",
                ),
            };
            if r.clicked() {
                o.start = Some(o.request());
            }
        }
        if o.view.is_some() && ui.button("Back to results").clicked() {
            o.setup_open = false;
        }
        ui.label(
            RichText::new(if o.keep_searching {
                "Close the window or the app: it carries on."
            } else {
                "It keeps going if you close this window."
            })
            .small()
            .color(MUTED),
        );
    });
}

/// The window's main button.
fn gold_button(label: &str) -> egui::Button<'static> {
    egui::Button::new(
        RichText::new(label)
            .size(15.0)
            .strong()
            .color(Color32::from_rgb(26, 20, 8)),
    )
    .fill(Color32::from_rgb(201, 161, 74))
    .min_size(egui::vec2(0.0, 32.0))
}

/// A set-up in words: the goal with the slider's place, whose skill (or
/// which rotation) it's for, and what may change.
#[derive(Debug, Clone, PartialEq)]
struct SetupWords {
    goal: String,
    /// The skill, for its icon (none: a rotation, which has several, or
    /// a build whose main skill isn't known).
    skill: Option<String>,
    rest: String,
}

fn setup_words(o: &Optimizer, facts: &OptimizeInfo) -> SetupWords {
    let mut ask = o.ask.clone();
    let ticked: Vec<&str> = kinds(o, facts)
        .into_iter()
        .map(|k| k.title)
        .filter(|t| *kind_flag(&mut ask, t))
        .collect();
    // The rotation goal is every step's skill, not the main one's.
    let rotation = (o.ask.goal == ROTATION_GOAL)
        .then_some(o.rotation())
        .flatten();
    let skill = facts.build.main_name().filter(|_| rotation.is_none());
    let whose = match rotation {
        Some(r) => match r.fight_given() {
            Some(s) => format!("\"{}\" in a {s:.0} s fight", r.shown_name()),
            None => format!("\"{}\"", r.shown_name()),
        },
        None => skill.unwrap_or("the main skill").to_owned(),
    };
    let ticked = if ticked.is_empty() {
        "nothing ticked".to_owned()
    } else {
        ticked.join(", ").to_lowercase()
    };
    // The slider's place with the goal: it decides the results as much.
    let dps = o.balance();
    let regen = match o.request().recovery_counted() {
        Some(s) => format!(", life regen over {s:.0} s"),
        None => String::new(),
    };
    SetupWords {
        goal: format!("{} {dps}%, EHP {}%{regen}", goal_short(o, facts), 100 - dps),
        skill: skill.map(str::to_owned),
        rest: format!("for {whose} · {ticked}"),
    }
}

/// The set-up of the search shown, folded to one line: what was asked, and
/// Edit. A long search shown may have been asked something else than the
/// set-up now (each set-up is a search of its own), so the button then says
/// that it opens the set-up for a new one, not that search's to change.
fn setup_line(ui: &mut Ui, o: &mut Optimizer, facts: &OptimizeInfo, shown: &Shown) {
    let (words, now) = match &shown.long {
        Some((file, state)) if !shown.quick => (
            long::setup_words(state),
            long::is_this_setup(o, file, state),
        ),
        _ => (
            o.run_words.clone().unwrap_or_else(|| setup_words(o, facts)),
            true,
        ),
    };
    let (button, hover) = if now {
        (
            "Edit",
            "Change what to search for, and search again. A search that's running keeps the \
             set-up it was started with",
        )
    } else {
        (
            "New search",
            "Open the set-up, for another search. This one keeps its own",
        )
    };
    if folded_setup(ui, &words, button, hover) {
        o.setup_open = true;
    }
}

/// A set-up's words in a card, with the button that opens it at the
/// right. True when it was pressed.
fn folded_setup(ui: &mut Ui, said: &SetupWords, button: &str, hover: &str) -> bool {
    let mut pressed = false;
    card(ui, CARD_FILL, edge(ui), |ui| {
        // The words in a block of fixed width, Edit after it at the right:
        // they wrap before Edit rather than run under it. Bounded both
        // ways on purpose: a right-to-left layout centred across takes all
        // the height there is, and the window, sized by its content, grew
        // with it every frame.
        ui.horizontal(|ui| {
            let words = (ui.available_width() - button_room(ui, button)).max(100.0);
            ui.allocate_ui_with_layout(
                egui::vec2(words, 0.0),
                egui::Layout::left_to_right(egui::Align::Min).with_main_wrap(true),
                |ui| {
                    ui.set_min_width(words);
                    ui.set_max_width(words);
                    ui.label(RichText::new(&said.goal).strong());
                    // The skill's icon before the words (none for "the main
                    // skill"). Not skill_label: its row of its own doesn't
                    // wrap, and a long set-up made the window half as wide
                    // again (seen on the PC, 2026-12-24).
                    if let Some(name) = &said.skill {
                        let size = super::gem_icons::size_for(ui, egui::TextStyle::Body);
                        super::gem_icons::paint_skill(ui, name, size);
                    }
                    ui.label(&said.rest);
                },
            );
            pressed = ui.button(button).on_hover_text(hover).clicked();
        });
    });
    pressed
}

/// The width a button at the right of a row takes, its gap included.
fn button_room(ui: &Ui, label: &str) -> f32 {
    let text = ui.painter().layout_no_wrap(
        label.to_owned(),
        egui::TextStyle::Button.resolve(ui.style()),
        MUTED,
    );
    text.size().x + ui.spacing().button_padding.x * 2.0 + ui.spacing().item_spacing.x + 4.0
}

/// The running search: what it's trying now (each kind ticked off as the
/// round passes it), its clock and calculations, and Stop, which says it
/// keeps the best so far.
fn progress_card(ui: &mut Ui, o: &mut Optimizer) {
    let stopping = matches!(o.run, Some(Run::Running { stopping: true, .. }));
    let best = o.best().cloned();
    let phase = best.as_ref().and_then(|b| b.phase.clone());
    let round = best.as_ref().map_or(1, |b| b.round.max(1));
    let tried = best.as_ref().map_or(0, |b| b.tried);
    let seconds = o.run_started.map_or(0, |t| t.elapsed().as_secs());
    let asked = round_steps(o.run_ask.as_ref().unwrap_or(&o.ask));
    let skipped = best.as_ref().map(|b| b.skipped.clone()).unwrap_or_default();
    card(ui, ON_FILL, ON_EDGE, |ui| {
        ui.horizontal(|ui| {
            ui.spinner();
            let now = match &phase {
                _ if stopping => "Stopping...".to_owned(),
                Some(p) => steps::line(&asked, p),
                None => "Starting...".to_owned(),
            };
            ui.label(RichText::new(now).size(16.0).strong());
            ui.label(
                RichText::new(format!("· round {round}"))
                    .small()
                    .color(MUTED),
            )
            .on_hover_text(
                "Each round tries every kind of change again (what's worth most moves \
                 as the rest changes); it ends when a whole round gains nothing",
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} · {} calculations",
                        clock(seconds),
                        pricer_core::pob::thousands(tried as f64)
                    ))
                    .small()
                    .color(MUTED),
                );
            });
        });
        // This round's kinds: done, now, to come.
        ui.horizontal_wrapped(|ui| {
            let at = phase
                .as_deref()
                .and_then(|p| asked.iter().position(|a| *a == p));
            for (i, p) in asked.iter().enumerate() {
                // A skipped kind reads as struck out for the rest of the
                // search (the driver doesn't try it again), whatever the
                // round.
                if skipped.iter().any(|s| s == p) {
                    ui.label(
                        RichText::new(format!("{} (skipped)", step_label(p)))
                            .small()
                            .strikethrough()
                            .color(MUTED),
                    );
                    continue;
                }
                let (mark, colour) = match at {
                    Some(n) if i < n => ("✓ ", RISING),
                    Some(n) if i == n => ("● ", PRICE),
                    _ => ("", MUTED),
                };
                ui.label(
                    RichText::new(format!("{mark}{}", step_label(p)))
                        .small()
                        .color(colour),
                );
            }
        });
        let focus = best.as_ref().and_then(|b| b.focus.as_deref());
        let focus = focus.and_then(steps::Group::from_name);
        let ask = o.run_ask.as_ref().unwrap_or(&o.ask);
        let pressed = focus_row(ui, ask, focus, o.focus_asked, !stopping, |g| {
            format!(
                "Only {} until nothing more of it gains, then everything again",
                g.label().to_lowercase()
            )
        });
        if let Some(to) = pressed {
            o.focus = Some(to);
            o.focus_asked = Some(to);
        }
        if let (Some(_), Some(best)) = (focus, &best) {
            let ago = best
                .focus_seconds
                .map(|at| format!("{} ago", clock((best.seconds - at).max(0.0) as u64)));
            ui.label(
                RichText::new(steps::gain_words(best.focus_gain, ago))
                    .small()
                    .color(MUTED),
            );
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !stopping,
                    egui::Button::new("Stop and keep the best so far")
                        .min_size(egui::vec2(0.0, 28.0)),
                )
                .clicked()
            {
                o.stop = true;
                if let Some(Run::Running { stopping, .. }) = &mut o.run {
                    *stopping = true;
                }
            }
            // Skip: Ches (2026-12-19) wanted to leave the kind of change
            // being tried (the passives' climb, say) and go on to the next,
            // without stopping the whole search. Named after the phase it
            // skips, so it's plain what goes; off while one is being
            // skipped (pressed, not yet answered) or the search stops.
            if let Some(p) = phase.as_deref().filter(|p| !skipped.iter().any(|s| s == p)) {
                let asked_already = o.skip_asked.iter().any(|s| s == p);
                let label = if asked_already {
                    format!("Skipping {}...", step_label(p).to_lowercase())
                } else {
                    format!("Skip {}", step_label(p).to_lowercase())
                };
                if ui
                    .add_enabled(
                        !stopping && !asked_already,
                        egui::Button::new(label).min_size(egui::vec2(0.0, 28.0)),
                    )
                    .on_hover_text(
                        "Keep what this kind of change found so far and go on to the next; \
                         it isn't tried again in later rounds of this search",
                    )
                    .clicked()
                {
                    o.skip = Some(p.to_owned());
                    o.skip_asked.push(p.to_owned());
                }
            }
            ui.label(
                RichText::new("You can close this window; it keeps going.")
                    .small()
                    .color(MUTED),
            );
        });
    });
    // The clock ticks while nothing else changes.
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs(1));
}

/// "Work on": every kind of change (Auto) or one of them, the one it's at
/// lit (Ches, 2026-12-24: "a button for each step and you could press each
/// to make it focus on each"). Shared by the quick search's card and a long
/// one's strip, so the two read and work alike. `asked`: pressed and not
/// taken up yet, which shows as lit at once, since a long search takes
/// seconds to turn round and a press that shows nothing is pressed again.
/// What was pressed now, if anything. Nothing is drawn when the set-up
/// leaves one kind only.
fn focus_row(
    ui: &mut Ui,
    ask: &OptimizeRequest,
    at: Option<steps::Group>,
    asked: Option<Option<steps::Group>>,
    enabled: bool,
    tip: impl Fn(steps::Group) -> String,
) -> Option<Option<steps::Group>> {
    let groups = steps::groups(ask);
    if groups.is_empty() {
        return None;
    }
    let lit = asked.unwrap_or(at);
    let mut pressed = None;
    ui.horizontal_wrapped(|ui| {
        ui.label("Work on:");
        let all = std::iter::once(None).chain(groups.into_iter().map(Some));
        for group in all {
            let (label, hover) = match group {
                None => (
                    "Auto",
                    "Every kind of change in turn. Only this finds what pays off together, \
                     such as an item that needs other passives"
                        .to_owned(),
                ),
                Some(g) => (g.label(), tip(g)),
            };
            let button = egui::Button::new(label)
                .selected(lit == group)
                .min_size(egui::vec2(0.0, 28.0));
            if ui
                .add_enabled(enabled, button)
                .on_hover_text(hover)
                .clicked()
                && lit != group
            {
                pressed = Some(group);
            }
        }
        if asked.is_some_and(|a| a != at) {
            ui.label(RichText::new("switching...").small().color(MUTED));
        }
    });
    pressed
}

/// `2 min 14 s`, `48 s`.
fn clock(seconds: u64) -> String {
    match seconds {
        s if s < 60 => format!("{s} s"),
        s if s < 3600 => format!("{} min {} s", s / 60, s % 60),
        s => format!("{} h {} min", s / 3600, (s % 3600) / 60),
    }
}

/// How the search ended, in one line at the top of its results: Ches had
/// a short search come back and couldn't tell whether it had been cut off.
///
/// `keep`: "Keep searching from here" is offered (no long search of this
/// set-up yet; one there is has its own Continue), and whether it can be
/// pressed (not with a plan open: a long search works on the build as
/// saved).
fn ending_banner(ui: &mut Ui, o: &mut Optimizer, best: &OptimizeInfo, keep: Option<bool>) {
    let (fill, line, text, colour) = match best.ending() {
        // Not green, nor "gained nothing": there was nothing to go by.
        Ending::Finished if best.tried == 0 => (
            WARN_FILL,
            ON_EDGE,
            if best.notes.is_empty() {
                "Finished without trying anything.".to_owned()
            } else {
                "Finished without trying anything: see why below.".to_owned()
            },
            PRICE,
        ),
        Ending::Finished => (
            DONE_FILL,
            Color32::from_rgb(63, 107, 63),
            format!(
                "Finished. A whole round of every change ticked gained nothing more{}.",
                if best.round > 1 {
                    format!(" (round {})", best.round)
                } else {
                    String::new()
                }
            ),
            RISING,
        ),
        Ending::Stopped => (
            WARN_FILL,
            ON_EDGE,
            "Stopped by you: this is the best found so far; searching longer might find more."
                .to_owned(),
            PRICE,
        ),
        Ending::OutOfTime => (
            WARN_FILL,
            ON_EDGE,
            "The time limit ran out: this is the best found so far; searching longer might \
             find more."
                .to_owned(),
            PRICE,
        ),
    };
    // Skipped kinds weren't tried to the end: "Finished" alone would
    // overstate it, so they're named.
    let text = if best.skipped.is_empty() {
        text
    } else {
        let names: Vec<String> = best
            .skipped
            .iter()
            .map(|p| step_label(p).to_lowercase())
            .collect();
        format!("{text} Skipped by you: {}.", names.join(", "))
    };
    card(ui, fill, line, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(text).color(colour));
            ui.label(
                RichText::new(format!(
                    "{} · {} calculations",
                    clock(best.seconds as u64),
                    pricer_core::pob::thousands(best.tried as f64)
                ))
                .small()
                .color(MUTED),
            );
            if ui
                .small_button("Search again")
                .on_hover_text("With the set-up as it is now")
                .clicked()
            {
                o.start = Some(o.request());
            }
        });
        let Some(can) = keep else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(can, gold_button("Keep searching from here"))
                .on_hover_text(
                    "Start a long search with this set-up. It runs in the background, with the \
                     app closed too, until you stop it",
                )
                .on_disabled_hover_text("Save or drop your plan first")
                .clicked()
            {
                keep_searching_from(o, best);
            }
            ui.label(
                RichText::new("Carries on for hours or days, looking for something better.")
                    .small()
                    .color(MUTED),
            );
        });
    });
}

/// "Keep searching from here": a long search with the quick search's
/// set-up. It starts by working out that same quick answer (up to an hour
/// on a big set-up), so when this one is whole and of the build as it is,
/// it's handed over and the search goes on from it. One cut short isn't:
/// every find would be measured against, and built on, a half-done answer.
fn keep_searching_from(o: &mut Optimizer, best: &OptimizeInfo) {
    let Some(mut ask) = o.run_ask.clone() else {
        return;
    };
    // (Kept without them.)
    if ask.needs_prices()
        && let Some(p) = o.priced_ok()
    {
        ask.prices = p.prices.clone();
    }
    let whole = best.ending() == Ending::Finished && best.skipped.is_empty();
    if whole
        && let (Some(cache), Some(build), Ok(xml)) = (&o.long.cache_dir, &o.run_build, &o.run_text)
    {
        let label = o.run_words.as_ref().map_or("", |w| w.goal.as_str());
        // Not handed over, the search works it out again: slower, not wrong.
        if let Err(e) = crate::long_search::begin_from(cache, build, &ask, xml, best, label) {
            tracing::warn!(error = format!("{e:#}"), "the quick answer not handed on");
        }
    }
    o.start_long(ask);
}

/// What moved besides the goal and EHP, which the row's head says: mana,
/// movement speed..., weapon set 2's numbers, and the search's notes.
fn other_numbers(ui: &mut Ui, best: &OptimizeInfo) {
    let goal = best.goal.as_deref().unwrap_or("damage");
    let summary = best.summary();
    if best.headline().is_none() {
        for line in summary {
            ui.label(RichText::new(line).color(RISING));
        }
    } else {
        // The first summary line is the goal's own: in the head.
        let skip = usize::from(!matches!(goal, "damage" | "defence"));
        // "Damage 1 to 2" for the damage goal is in the head too (with both
        // weapon sets, "Set 1: Damage ...": the head's number is set 1's).
        let rest: Vec<&str> = summary
            .iter()
            .skip(skip)
            .filter(|l| {
                let l = l.strip_prefix("Set 1: ").unwrap_or(l);
                !((goal == "damage" && l.starts_with("Damage ")) || l.starts_with("EHP "))
            })
            .map(String::as_str)
            .collect();
        // Weapon set 2's numbers on a line of their own.
        let (two, one): (Vec<&str>, Vec<&str>) =
            rest.into_iter().partition(|l| l.starts_with("Set 2: "));
        if !one.is_empty() {
            ui.label(RichText::new(one.join(" · ")).small().color(MUTED));
        }
        if !two.is_empty() {
            let two: Vec<&str> = two
                .iter()
                .map(|l| l.trim_start_matches("Set 2: "))
                .collect();
            let skill = best.weapon_set2.as_ref().and_then(|w| w.skill.as_deref());
            match skill {
                Some(skill) => {
                    super::gem_icons::skill_label(
                        ui,
                        skill,
                        RichText::new(format!("Weapon set 2 ({skill}): {}", two.join(" · ")))
                            .color(RISING),
                    );
                }
                None => {
                    ui.label(
                        RichText::new(format!("Weapon set 2: {}", two.join(" · "))).color(RISING),
                    );
                }
            }
        }
    }
    // The driver's notes, less the two the banner says already.
    for note in &best.notes {
        if note.starts_with("Stopped;") || note.starts_with("The time ran out") {
            continue;
        }
        ui.label(RichText::new(note).small().color(MUTED));
    }
}

/// "Send to in-game planner": the build with the search's changes, written
/// as a PoE2 Build Planner file (`crate::planner`), so the game's passive
/// tree highlights the passives to take. The file is made from the build's
/// plan, so the ticked changes go in the plan first (as "Put in plan"
/// does) when they aren't in yet; both go through the window's one queue
/// of plan edits, in order, so the file has them. It's named "<build>
/// (optimizer)": the build's own file (the Build window's send) stays
/// beside it in the game's list, to switch between.
fn planner_button(ui: &mut Ui, o: &mut Optimizer, best: &OptimizeInfo, busy: bool) {
    let kept = best.changes_kept(&o.left_out, !o.tree_left_out);
    let can = !busy && o.editing == 0 && !o.sending_planner && (o.put_in || !kept.is_empty());
    let clicked = ui
        .add_enabled(can, egui::Button::new("Send to in-game planner"))
        .on_hover_text(
            "Put the ticked changes in the plan (if they aren't yet) and write the build \
             for the game's Build Planner (passive tree, top left), which highlights the \
             passives to take",
        )
        .on_disabled_hover_text("Once the search stops, with something ticked")
        .clicked();
    if o.sending_planner {
        ui.spinner();
    }
    // Clearable at any time (Ches, 2026-12-19): the optimizer's build comes
    // off the game's list (only the file the app wrote; "Drop plan" is for
    // the plan in the app). A plain file delete, done here.
    if ui
        .add_enabled(
            !o.sending_planner,
            egui::Button::new("Remove from in-game planner"),
        )
        .on_hover_text("Take this build's optimizer plan off the game's Build Planner list")
        .clicked()
    {
        let name = crate::pob_calc::optimizer_planner_name(o.build_now.as_deref());
        o.planner = Some(match crate::planner::remove(&name, None) {
            Ok(true) => Ok(format!("Removed {name} from the in-game planner.")),
            Ok(false) => Ok(format!("{name} wasn't in the in-game planner.")),
            Err(e) => Err(format!("{e:#}")),
        });
    }
    if !clicked {
        return;
    }
    if !o.put_in {
        o.edits.extend(kept.into_iter().map(TraderAsk::Edit));
        o.put_in = true;
        o.failed = None;
        o.plan_done = None;
    }
    o.edits.push(TraderAsk::Planner {
        name: Some(crate::pob_calc::optimizer_planner_name(
            o.build_now.as_deref(),
        )),
    });
    o.sending_planner = true;
    o.planner = None;
}

/// The search's result, to compare: the changes ticked, on the build as it
/// was when the search started.
fn compare_ask(o: &Optimizer, best: &OptimizeInfo) -> Result<crate::pob_calc::CompareAsk, String> {
    Ok(crate::pob_calc::CompareAsk {
        result: crate::pob_calc::PlannerBuild {
            name: String::new(),
            xml: o.run_text.clone()?,
            changes: best.changes_kept(&o.left_out, !o.tree_left_out),
            note: None,
        },
        skill: o.run_skills.0.clone(),
        second: o.run_skills.1.clone(),
    })
}

/// The quick result to put in the order to buy it, without what's ticked
/// off.
fn buys_ask(o: &Optimizer, best: &OptimizeInfo) -> Result<crate::pob_calc::NextBuysAsk, String> {
    let tree = !o.tree_left_out;
    Ok(crate::pob_calc::NextBuysAsk::new(
        o.run_text.clone()?,
        pricer_core::next_buys::buys(best, &o.left_out, tree, o.priced_ok()),
        o.run_ask.as_ref().ok_or("search again first")?,
        o.run_skills.0.clone(),
    ))
}

/// The quick result is in the plan: save or drop it, right by the results
/// (Ches couldn't find Drop plan: it was only in other windows).
fn save_or_drop(ui: &mut Ui, o: &mut Optimizer) {
    ui.label(
        RichText::new("In your plan, not saved yet.")
            .strong()
            .color(PRICE),
    )
    .on_hover_text(
        "Every window shows the build with these changes; your build's file is as it was until \
         you save",
    );
    if ui
        .button(RichText::new("Save plan").strong())
        .on_hover_text("Write the plan into the build's file")
        .clicked()
    {
        o.edits.push(TraderAsk::Save { anyway: false });
        o.plan_done = Some("Saved in your build.");
    }
    if ui
        .button("Drop plan")
        .on_hover_text("Back to the build as its file has it")
        .clicked()
    {
        o.edits.push(TraderAsk::DropPlan);
        o.plan_done = Some("Plan dropped: your build is as its file has it.");
        // It can go in again (with other ticks, say).
        o.put_in = false;
    }
}

/// Putting the results in the plan, and then saving or dropping that plan
/// right here (Ches couldn't find Drop plan: it was only in other windows).
fn plan_bar(ui: &mut Ui, o: &mut Optimizer, best: &OptimizeInfo, unsaved: bool) {
    let running = o.running();
    let other_build = (o.run_build.is_some() && o.run_build != o.build_now) || o.plan_moved;
    let kept = best.changes_kept(&o.left_out, !o.tree_left_out).len();
    card(
        ui,
        Color32::from_rgb(18, 19, 24),
        Color32::from_rgb(58, 50, 38),
        |ui| {
            ui.horizontal_wrapped(|ui| {
                if o.put_in && unsaved && o.editing == 0 {
                    save_or_drop(ui, o);
                } else {
                    // A find in the plan: this result is of the build
                    // without it.
                    let find_in = o.long.in_plan();
                    let can = !running
                        && !other_build
                        && !find_in
                        && !o.put_in
                        && o.editing == 0
                        && kept > 0;
                    let label = format!(
                        "Put {kept} change{} in plan",
                        if kept == 1 { "" } else { "s" }
                    );
                    if ui
                        .add_enabled(can, egui::Button::new(RichText::new(label).strong()))
                        .on_hover_text(
                            "Make the changes ticked below in the build's plan; you can save or \
                         drop it here after",
                        )
                        .on_disabled_hover_text(if running {
                            "Once the search stops"
                        } else if find_in {
                            "Save or drop the plan you have open first"
                        } else {
                            "Nothing ticked, or already put in"
                        })
                        .clicked()
                    {
                        o.edits.extend(
                            best.changes_kept(&o.left_out, !o.tree_left_out)
                                .into_iter()
                                .map(TraderAsk::Edit),
                        );
                        o.put_in = true;
                        o.failed = None;
                        o.plan_done = None;
                    }
                    if o.editing > 0 {
                        ui.spinner();
                    } else if let Some(done) = o.plan_done {
                        ui.label(RichText::new(done).color(RISING));
                    }
                }
                if !best.tree_alloc.is_empty()
                    && ui
                        .button("Show on tree")
                        .on_hover_text(
                            "Open the passive tree with this search's passives (what to take in \
                         green, to refund in red), to copy in game; your build stays as it is",
                        )
                        .clicked()
                {
                    o.show_tree = Some(super::tree::Preview {
                        alloc: best.tree_alloc.iter().copied().collect(),
                        what: format!(
                            "the optimizer's tree ({})",
                            best.goal_label(best.goal.as_deref().unwrap_or("damage"))
                        ),
                        fitted: false,
                        // The ticks left out stay out of the gear and
                        // skills; the tree goes whole, as it's shown.
                        send: o.run_text.clone().map(|xml| crate::pob_calc::PlannerBuild {
                            name: crate::pob_calc::optimizer_planner_name(o.run_build.as_deref()),
                            xml,
                            changes: best.changes_kept(&o.left_out, true),
                            note: None,
                        }),
                    });
                }
                if compare::button(ui, o, &compare::Of::Search, !running) {
                    let ask = compare_ask(o, best);
                    o.compare.toggle(compare::Of::Search, ask);
                }
                if buys::button(ui, o, &compare::Of::Search, !running) {
                    let ask = buys_ask(o, best);
                    o.buying.toggle(compare::Of::Search, ask);
                }
                planner_button(ui, o, best, running || other_build);
            });
            match &o.planner {
                Some(Ok(line)) => {
                    ui.label(RichText::new(line).color(RISING));
                }
                Some(Err(e)) => {
                    ui.colored_label(BAD, format!("Not sent to the in-game planner: {e}"));
                }
                None => {}
            }
            if !o.put_in && !running && (!o.left_out.is_empty() || o.tree_left_out) {
                ui.label(
                    RichText::new(
                        "Changes ticked off stay out. The numbers above are the search's, with \
                     everything in; the build's own windows show it with what you put in.",
                    )
                    .small()
                    .color(MUTED),
                );
            }
        },
    );
    if other_build {
        ui.colored_label(
            BAD,
            "The build changed since the search started: search again.",
        );
    }
    if let Some(e) = &o.open_failed {
        ui.colored_label(BAD, format!("The listing's page didn't open: {e}"));
    }
}

/// What a finished search with no change to offer says. One that tried
/// nothing at all mustn't say that what it tried gains nothing: Ches read
/// that as "no anoint is worth having" (2026-12-23), when none had been
/// tried. The driver's notes, above it, say why.
fn nothing_found(tried: u64) -> &'static str {
    if tried == 0 {
        "Nothing was tried, so there may still be something to gain."
    } else {
        "Nothing it tried gains."
    }
}

/// The results page: what was asked, how the quick search stands or ended,
/// a stopped long search's buttons, and the list.
fn results(
    ui: &mut Ui,
    o: &mut Optimizer,
    facts: Option<&OptimizeInfo>,
    unsaved: bool,
    height: f32,
) {
    let mut shown = o.shown();
    let none = OptimizeInfo::default();
    // The quick result's numbers and buttons go by what PoB says of the
    // build; a long search's are all in its file.
    shown.quick &= facts.is_some();
    let facts = facts.unwrap_or(&none);
    if shown.quick || shown.long.is_some() {
        setup_line(ui, o, facts, &shown);
    }
    if !o.running() && shown.quick {
        match &o.run {
            Some(Run::Done(Err(e))) => {
                ui.colored_label(BAD, format!("The search failed: {e}"));
            }
            Some(Run::Done(Ok(best))) => {
                let best = best.clone();
                let keep = (shown.long.is_none() && !o.long.is_starting()).then_some(!unsaved);
                ending_banner(ui, o, &best, keep);
            }
            _ => {}
        }
    }
    if let Some((file, state)) = &shown.long {
        long::stopped_card(ui, o, file, state, unsaved);
    }
    egui::ScrollArea::vertical()
        .id_salt("optimizer-results")
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            if let Some((file, state)) = &shown.long {
                evolution::show(ui, o, file, state);
            }
            if shown.quick || shown.long.is_some() {
                list(ui, o, facts, &shown, unsaved);
            }
            if let Some((file, state)) = &shown.long {
                long::details(ui, o, file, state, unsaved);
            }
            let file = shown.long.as_ref().map(|(f, _)| f.as_path());
            long::others(ui, o, file, unsaved);
        });
}

/// The score a search's result ended at, on the same scale as a long
/// search's finds of that set-up.
fn end_score(best: &OptimizeInfo) -> f64 {
    best.score_end
        .or(best.moves.last().map(|m| m.score_after))
        .unwrap_or(0.0)
}

/// The rows, best first: the quick answer once (the window's own when it
/// has it, which can be ticked and unticked; else the one a long search
/// worked out for itself) and the long search's finds. A tie keeps the
/// find first: it's the one that took more looking.
fn rows(o: &Optimizer, shown: &Shown) -> Vec<RowId> {
    let mut all: Vec<(RowId, f64)> = Vec::new();
    if let Some((file, state)) = &shown.long {
        for f in &state.top {
            all.push((RowId::Find(long::find_id(file, f)), f.score));
        }
        // One opened from the family tree that isn't among the best ten: a
        // cheaper build kept for its price. Listed while it's open.
        if let Some(row @ RowId::Find((of, found_at, score))) = &o.row
            && of == file
            && !o.rows_closed
            && state
                .priced
                .iter()
                .any(|p| p.find.found_at == *found_at && p.find.score.to_bits() == *score)
            && all.iter().all(|(id, _)| id != row)
        {
            all.push((row.clone(), f64::from_bits(*score)));
        }
    }
    match o.best().filter(|b| shown.quick && !b.moves.is_empty()) {
        Some(best) => all.push((RowId::Quick, end_score(best))),
        None => {
            if let Some((file, state)) = &shown.long
                && let Some(seed) = state.seed.as_ref().filter(|s| !s.moves.is_empty())
            {
                all.push((RowId::Find(long::find_id(file, seed)), seed.score));
            }
        }
    }
    all.sort_by(|a, b| b.1.total_cmp(&a.1));
    all.into_iter().map(|(id, _)| id).collect()
}

/// "Best builds found": a line for each, one open at a time. They were
/// each laid out whole on the Long search tab, a screen apiece, so what
/// told them apart (the gain, DPS, EHP) was never in sight together.
fn list(ui: &mut Ui, o: &mut Optimizer, facts: &OptimizeInfo, shown: &Shown, unsaved: bool) {
    let rows = rows(o, shown);
    let quick = o.best().filter(|_| shown.quick).cloned();
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Best builds found").size(16.0).strong());
        let before = shown
            .long
            .as_ref()
            .and_then(|(_, s)| {
                let any = s.top.first().or(s.seed.as_ref());
                s.before.clone().or_else(|| s.before_of(any?))
            })
            .or(quick.as_ref().and_then(|b| b.before.clone()));
        if let Some(b) = before {
            let ehp = b
                .ehp
                .map(|e| format!(" · {} EHP", pricer_core::pob::thousands(e)))
                .unwrap_or_default();
            ui.label(
                RichText::new(format!(
                    "against your build as it is: {} DPS{ehp}",
                    pricer_core::pob::dps_number(b.score)
                ))
                .small()
                .color(MUTED),
            );
        }
    });
    let hold = shown
        .long
        .as_ref()
        .and_then(|(_, state)| long::list_notes(ui, o, state, unsaved, shown.quick));
    if let Some((file, _)) = &shown.long {
        long::sent_find_gone(ui, o, file, &rows);
    }
    // A quick search with nothing to list says why there, with its notes.
    if let Some(best) = quick.as_ref().filter(|b| b.moves.is_empty()) {
        other_numbers(ui, best);
        ui.label(if o.running() {
            "Nothing yet."
        } else {
            nothing_found(best.tried)
        });
    }
    if rows.is_empty() {
        return;
    }
    // The open row can go (a find a better one replaced): the best opens.
    if !o.rows_closed && o.row.as_ref().is_none_or(|r| !rows.contains(r)) {
        o.row = rows.first().cloned();
    }
    for (at, id) in rows.iter().enumerate() {
        let open = !o.rows_closed && o.row.as_ref() == Some(id);
        let (fill, line) = if open {
            (ON_FILL, ON_EDGE)
        } else {
            (CARD_FILL, edge(ui))
        };
        ui.add_space(4.0);
        if open && std::mem::take(&mut o.evolution.bring) {
            ui.scroll_to_cursor(Some(egui::Align::Min));
        }
        card(ui, fill, line, |ui| {
            let pressed = match (id, &quick, &shown.long) {
                (RowId::Quick, Some(best), _) => {
                    let head = quick_head(o, best);
                    let pressed = row_head(ui, at + 1, &head, open, |ui| quick_tip(ui, o, best));
                    if open {
                        quick_body(ui, o, facts, best);
                    }
                    pressed
                }
                (RowId::Find(find), _, Some((file, state))) => {
                    long::find_card(ui, o, file, state, find, at, open, hold.as_deref())
                }
                _ => false,
            };
            if pressed {
                o.open_row(id, open);
            }
        });
    }
}

/// A row's head: what tells it from the others.
struct Head {
    /// Its score over the build's, "+147.2%" (none over nothing): what the
    /// rows are ranked by. Only shown when there's no `sides`.
    gain: Option<String>,
    /// What it does to DPS and to EHP, each a number of its own (Ches,
    /// 2026-12-24: one "+28%" didn't say what it was of).
    sides: Vec<Side>,
    /// The build's skill rotations it lowers ("Bossing -42.1%"), once
    /// "Compare with my build" has worked them out.
    lowers: Vec<String>,
    /// Where it's from, and when.
    how: String,
}

/// "+30.7% Poison DPS  +29.4% EHP", a loss in red. `size`: the text's,
/// the style's own when none. What was hovered, for a tooltip.
fn side_labels(ui: &mut Ui, sides: &[Side], size: Option<f32>) -> Option<egui::Response> {
    let mut all: Option<egui::Response> = None;
    for (i, side) in sides.iter().enumerate() {
        if i > 0 {
            // A gap, not a "·": it was left alone at the end of a line
            // when the next number went to the one below.
            ui.add_space(6.0);
        }
        let mut text =
            RichText::new(side.text())
                .strong()
                .color(if side.worse() { BAD } else { RISING });
        if let Some(size) = size {
            text = text.size(size);
        }
        // Whole on the next line when it doesn't fit: "+33.6%" at the end
        // of one and "EHP" on the next isn't read as one number.
        let r = ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend));
        all = Some(match all {
            Some(a) => a | r,
            None => r,
        });
    }
    all
}

/// Draws a row's head; true when its button was pressed. `tip`: the
/// numbers' hover.
fn row_head(ui: &mut Ui, rank: usize, head: &Head, open: bool, tip: impl FnOnce(&mut Ui)) -> bool {
    let label = if open { "Close" } else { "Open" };
    let mut pressed = false;
    // As folded_setup's: the words in a block of fixed width, the button
    // after it (a right-to-left layout would grow the window each frame).
    ui.horizontal(|ui| {
        let words = (ui.available_width() - button_room(ui, label)).max(100.0);
        ui.allocate_ui_with_layout(
            egui::vec2(words, 0.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(words);
                ui.set_max_width(words);
                ui.label(RichText::new(rank.to_string()).strong().color(PRICE));
                ui.vertical(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        let shown = match &head.gain {
                            // Kept without its numbers: the score alone,
                            // and said to be one.
                            Some(gain) if head.sides.is_empty() => {
                                let colour = if gain.starts_with('-') { BAD } else { RISING };
                                let text = RichText::new(format!("{gain} score"));
                                Some(ui.label(text.size(18.0).strong().color(colour)))
                            }
                            _ => side_labels(ui, &head.sides, Some(18.0)),
                        };
                        if let Some(shown) = shown {
                            shown.on_hover_ui(tip);
                        }
                    });
                    // What they come to, and where it's from.
                    let mut small: Vec<String> = head
                        .sides
                        .iter()
                        .map(|s| format!("{} {}", pricer_core::pob::dps_number(s.after), s.name))
                        .collect();
                    small.push(head.how.clone());
                    ui.label(RichText::new(small.join(" · ")).small().color(MUTED));
                    if !head.lowers.is_empty() {
                        ui.colored_label(BAD, format!("Lowers {}", head.lowers.join(", ")));
                    }
                });
            },
        );
        pressed = ui.button(label).clicked();
    });
    pressed
}

/// The name of the goal a quick result was searched for.
fn quick_label(best: &OptimizeInfo) -> String {
    match best.goal.as_deref().unwrap_or("damage") {
        "damage" => best.build.dps_label().to_owned(),
        goal => best.goal_label(goal),
    }
}

fn quick_head(o: &Optimizer, best: &OptimizeInfo) -> Head {
    let label = quick_label(best);
    let sides = match (&best.before, &best.after, &o.run_ask) {
        (Some(b), Some(a), Some(ask)) => pricer_core::build_compare::sides(&label, ask, b, a),
        _ => Vec::new(),
    };
    // The score the search went by (DPS and EHP as the slider weighs
    // them), as the finds beside it are ranked.
    let start = best
        .goal_start
        .or(best.before.as_ref().map(|b| b.score))
        .filter(|s| s.abs() > 1e-12);
    Head {
        gain: start.map(|s| format!("{:+.1}%", (end_score(best) / s - 1.0) * 100.0)),
        sides,
        lowers: o.compare.lowers(&compare::Of::Search),
        how: if o.running() {
            "Best so far, still searching".to_owned()
        } else {
            "Quick answer".to_owned()
        },
    }
}

/// The quick answer's numbers explained, as a find's `gain_tip`.
fn quick_tip(ui: &mut Ui, o: &Optimizer, best: &OptimizeInfo) {
    use pricer_core::build_compare::{score_words, short_rows};
    ui.set_max_width(460.0);
    let label = best.goal_label(best.goal.as_deref().unwrap_or("damage"));
    if let Some(ask) = &o.run_ask {
        ui.label(RichText::new(score_words(&label, ask)).color(MUTED));
    }
    if let (Some(b), Some(a)) = (&best.before, &best.after) {
        ui.add_space(4.0);
        compare::rows_table(ui, "quick-gain", &short_rows(&label, b, a));
    }
}

/// The quick answer opened: what to do with it, the inventory (the game's),
/// the tabs, and every change with what it added.
fn quick_body(ui: &mut Ui, o: &mut Optimizer, facts: &OptimizeInfo, best: &OptimizeInfo) {
    if let Some(whose) = &o.run_whose {
        ui.label(RichText::new(format!("For {whose}.")).small().color(MUTED));
    }
    other_numbers(ui, best);
    plan_bar(ui, o, best, facts.edits.unsaved);
    let inventory = o.inventory(best);
    let items_moved = inventory.iter().any(|s| s.move_at.is_some());
    let shown: Vec<usize> = (0..best.moves.len())
        .filter(|at| !best.undone(*at))
        .collect();
    tabs(ui, o, best, &shown);
    let mut want_icons = false;
    let steps = best.step_gains();
    let sides = best.step_sides();
    if o.compare.is_open(&compare::Of::Search) {
        let ask = compare_ask(o, best);
        o.compare.follow(&compare::Of::Search, ask);
        compare::show(ui, o, &compare::Of::Search, None);
        ui.add_space(6.0);
    }
    let priced = o.priced_ok().cloned();
    if o.buying.is_open(&compare::Of::Search) {
        let ask = buys_ask(o, best);
        o.buying.follow(&compare::Of::Search, ask);
        let searched = o.run_ask.clone();
        buys::show(
            ui,
            o,
            &buys::Bought {
                of: &compare::Of::Search,
                moves: &best.moves,
                ask: searched.as_ref(),
                label: &quick_label(best),
                slots: &inventory,
                priced: priced.as_ref(),
            },
        );
        ui.add_space(6.0);
    }
    if items_moved && matches!(o.tab, None | Some(Group::Gear)) {
        ui.vertical_centered(|ui| {
            super::inventory::show(ui, &inventory, &best.moves, priced.as_ref());
        });
        ui.add_space(6.0);
    }
    // The header, in the rows' columns.
    ui.horizontal(|ui| {
        let change_w = change_width(ui);
        ui.add_space(TICK_W + 8.0);
        let head = |t: &str| RichText::new(t).small().strong().color(MUTED);
        ui.allocate_ui_with_layout(
            egui::vec2(change_w, 14.0),
            egui::Layout::left_to_right(egui::Align::Min),
            |ui| {
                ui.set_width(change_w);
                ui.label(head("CHANGE"));
            },
        );
        ui.allocate_ui_with_layout(
            egui::vec2(GAIN_W, 14.0),
            egui::Layout::top_down(egui::Align::Max),
            |ui| {
                ui.set_width(GAIN_W);
                ui.label(head(&goal_units(best).to_uppercase()))
                    .on_hover_text(
                        "What each change added on top of the ones above it, so they \
                     add up to the whole gain; the percent is of where you started",
                    );
            },
        );
        ui.allocate_ui_with_layout(
            egui::vec2(PRICE_W, 14.0),
            egui::Layout::top_down(egui::Align::Max),
            |ui| {
                ui.set_width(PRICE_W);
                ui.label(head("PRICE"));
            },
        );
    });
    for &at in &shown {
        let m = &best.moves[at];
        if o.tab.is_some_and(|t| t != m.group()) {
            continue;
        }
        ui.separator();
        // The slot this change fills, if the inventory lays it
        // out: the row's tooltip compares with what's worn there.
        let slot = inventory.iter().find(|s| s.move_at == Some(at));
        row(
            ui,
            o,
            best,
            at,
            m,
            steps[at],
            sides[at],
            priced.as_ref(),
            slot,
            &mut want_icons,
        );
        // A rare's card, the list's whole width, under its row.
        if o.rare_open == Some(at)
            && let Some(rare) = &m.rare
        {
            rare_card(ui, o, rare);
        }
    }
    let hidden = best.moves.len() - shown.len();
    if hidden > 0 {
        ui.label(
            RichText::new(format!(
                "{hidden} passive {} taken back later in the search {} not listed.",
                if hidden == 1 { "change" } else { "changes" },
                if hidden == 1 { "is" } else { "are" },
            ))
            .small()
            .color(MUTED),
        )
        .on_hover_text(
            "A passive refunded and then taken again on the way to another (or \
             taken and later refunded): the list shows only what changes in the end",
        );
    }
    if let Some(p) = &priced {
        let (cost, unpriced) = best.uniques_cost();
        if cost > 0.0 {
            let more = if unpriced > 0 {
                format!(", {unpriced} without a price")
            } else {
                String::new()
            };
            ui.label(
                RichText::new(format!("The items cost about {}{more}.", p.show(cost))).color(MUTED),
            );
        }
    }
    if !best.lines.is_empty() {
        ui.add_space(6.0);
        egui::CollapsingHeader::new("All of Path of Building's numbers")
            .id_salt("optimizer-lines")
            .show(ui, |ui| {
                for line in &best.lines {
                    let Some(text) = pricer_core::optimize::tidy_line(&line.text) else {
                        continue;
                    };
                    let colour = if line.good { RISING } else { BAD };
                    ui.label(RichText::new(text).color(colour));
                }
            });
    }
    // A passive's row: the tree's layout is asked for, once, for its icon.
    if want_icons {
        o.need_icons();
    }
}

/// The unit the steps' numbers are in: `Poison DPS`, `EHP`; for `both`,
/// a percent only. With the slider the rows name their two numbers.
fn goal_units(best: &OptimizeInfo) -> String {
    if best.two_sides {
        return "Adds".to_owned();
    }
    match best.goal.as_deref().unwrap_or("damage") {
        "damage" => best.build.dps_label().to_owned(),
        "defence" => "EHP".to_owned(),
        "both" => "Gain".to_owned(),
        g => best.goal_label(g),
    }
}

/// "All 12 · Gear 4 · Gems 3 · Passives 5".
fn tabs(ui: &mut Ui, o: &mut Optimizer, best: &OptimizeInfo, shown: &[usize]) {
    ui.horizontal(|ui| {
        let count = |g: Option<Group>| {
            shown
                .iter()
                .filter(|at| g.is_none_or(|g| best.moves[**at].group() == g))
                .count()
        };
        if ui
            .selectable_label(o.tab.is_none(), format!("All {}", count(None)))
            .clicked()
        {
            o.tab = None;
        }
        for g in Group::ALL {
            let n = count(Some(g));
            if n == 0 {
                continue;
            }
            if ui
                .selectable_label(o.tab == Some(g), format!("{} {n}", g.label()))
                .clicked()
            {
                o.tab = Some(g);
            }
        }
    });
}

/// One change: its tick (in the plan or not), its picture (a gem's, a
/// passive's: Ches asked for the game's art on these rows), what it is,
/// what it added, its price.
#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut Ui,
    o: &mut Optimizer,
    best: &OptimizeInfo,
    at: usize,
    m: &Move,
    step: f64,
    sides: Option<pricer_core::optimize::Sides>,
    priced: Option<&UniquePrices>,
    slot: Option<&pricer_core::inventory::Slot>,
    want_icons: &mut bool,
) {
    // The tick: a passive's is the whole tree's (they go in together).
    let mut keep = if m.is_passive() {
        !o.tree_left_out
    } else {
        !o.left_out.contains(&at)
    };
    let editable = !o.put_in && !o.running();
    let hover = if m.is_passive() {
        "Passives go in the plan together (one may hang on another): this ticks all of them"
    } else {
        "Untick to leave this change out of the plan"
    };
    // Fixed widths for the tick, the numbers and the price, the change
    // taking the rest: a grid's columns, sized by their cells, squeezed
    // the change's words to a letter or two a line on Ches's PC.
    let change_w = change_width(ui);
    let cell = |align| egui::Layout::top_down(align);
    // An item's change: the item it puts on, for its picture and its
    // tooltip (the slot's, when the inventory lays the slot out, has
    // what's worn there too).
    let item = slot
        .and_then(|s| s.new.clone())
        .or_else(|| pricer_core::inventory::move_item(m));
    let worn = slot.and_then(|s| s.worn.as_ref());
    let slot_name = slot.map_or("", |s| s.place.slot);
    ui.horizontal_top(|ui| {
        let r = ui
            .allocate_ui_with_layout(egui::vec2(TICK_W, ROW_ICON), cell(egui::Align::Min), |ui| {
                stable(ui, ("optimizer-keep", at), |ui| {
                    ui.add_enabled(editable, egui::Checkbox::without_text(&mut keep))
                })
            })
            .inner;
        if r.on_hover_text(hover).changed() {
            if m.is_passive() {
                o.tree_left_out = !keep;
            } else if keep {
                o.left_out.remove(&at);
            } else {
                o.left_out.insert(at);
            }
        }
        let dim = !keep;
        ui.allocate_ui_with_layout(
            egui::vec2(change_w, ROW_ICON),
            egui::Layout::left_to_right(egui::Align::Min),
            |ui| {
                ui.set_width(change_w);
                match &m.change {
                    pricer_core::pob::Change::AddGem { name, .. } => {
                        let r = ui
                            .scope(|ui| super::gem_icons::show(ui, name, ROW_ICON))
                            .response;
                        if !m.tip.is_empty() {
                            r.on_hover_ui(|ui| gem_tip(ui, m));
                        }
                    }
                    pricer_core::pob::Change::Alloc { node, .. }
                    | pricer_core::pob::Change::Dealloc { node } => {
                        *want_icons = true;
                        match o.icons.as_mut() {
                            Some(icons) => {
                                // A socket has no art: its jewel's.
                                let r = match socket_jewel(&best.moves, m) {
                                    Some(j) => super::inventory::picture(ui, &j, ROW_ICON),
                                    None => icons.show(ui, *node, ROW_ICON),
                                };
                                r.on_hover_ui(|ui| icons.tip(ui, &passive_row(best, m, *node)));
                            }
                            None => {
                                ui.allocate_space(egui::vec2(ROW_ICON, ROW_ICON));
                            }
                        }
                    }
                    _ => match &item {
                        // An item's picture, as the inventory shows it
                        // (Ches asked for it on the item rows).
                        Some(new) => {
                            let r = super::inventory::picture(ui, new, ROW_ICON);
                            r.on_hover_ui(|ui| {
                                super::inventory::compare(ui, slot_name, new, worn, m, priced)
                            });
                        }
                        None => {
                            ui.allocate_space(egui::vec2(ROW_ICON, ROW_ICON));
                        }
                    },
                }
                ui.vertical(|ui| {
                    ui.set_max_width(change_w - ROW_ICON - 8.0);
                    ui.label(
                        RichText::new(m.kind_label().to_uppercase())
                            .small()
                            .color(MUTED),
                    );
                    let text = RichText::new(pricer_core::optimize::words(&best.moves, m));
                    let r = ui.label(if dim { text.color(MUTED) } else { text });
                    // The item's name too shows the comparison: the
                    // picture is small to aim at.
                    if let Some(new) = &item {
                        r.on_hover_ui(|ui| {
                            super::inventory::compare(ui, slot_name, new, worn, m, priced)
                        });
                    } else if !m.tip.is_empty() {
                        r.on_hover_ui(|ui| gem_tip(ui, m));
                    } else if let (
                        Some(icons),
                        pricer_core::pob::Change::Alloc { node, .. }
                        | pricer_core::pob::Change::Dealloc { node },
                    ) = (o.icons.as_mut(), &m.change)
                    {
                        r.on_hover_ui(|ui| icons.tip(ui, &passive_row(best, m, *node)));
                    }
                    if let Some(skill) = &m.skill {
                        super::gem_icons::skill_label_small(
                            ui,
                            skill,
                            RichText::new(format!("on {skill}")).small().color(MUTED),
                        );
                    }
                    if let Some(bought) = &m.listing {
                        listing_buttons(ui, o, bought, ("optimizer", at));
                    }
                    if let Some(rare) = &m.rare {
                        let open = o.rare_open == Some(at);
                        let label = if open {
                            "Hide its mods"
                        } else {
                            "Find similar on trade..."
                        };
                        if stable(ui, ("optimizer-rare-open", at), |ui| ui.small_button(label))
                            .on_hover_text("Its mods, to pick which to search the trade site for")
                            .clicked()
                        {
                            o.rare_open = if open { None } else { Some(at) };
                            o.rare_ticks = vec![true; rare.mods.len()];
                        }
                    }
                });
            },
        );
        // What it added: in the goal's units (but for `both`), and as a share
        // of the start, which every row shares (so they add up).
        ui.allocate_ui_with_layout(egui::vec2(GAIN_W, ROW_ICON), cell(egui::Align::Max), |ui| {
            ui.set_width(GAIN_W);
            let colour = if dim {
                MUTED
            } else if step < 0.0 {
                BAD
            } else {
                RISING
            };
            let share = best.share_of_start(step);
            if let Some(s) = sides {
                // EHP weighed in: what it did to each, as shares of the
                // start. The score they were weighed into is in no unit
                // anyone reads.
                for (name, v) in [("DPS", s.goal), ("EHP", s.ehp)] {
                    let colour = match v {
                        _ if dim || v.abs() < 0.05 => MUTED,
                        v if v < 0.0 => BAD,
                        _ => RISING,
                    };
                    // A hair under nothing reads "0%", not "-0.0%" (nor
                    // "±0%": the game's font has no ±).
                    let shown = if v.abs() < 0.05 {
                        "0%".to_owned()
                    } else {
                        format!("{v:+.1}%")
                    };
                    ui.label(
                        RichText::new(format!("{name} {shown}"))
                            .strong()
                            .color(colour),
                    )
                    .on_hover_text(match name {
                        "DPS" => "What it adds to what you asked to go up, against the start",
                        _ => "What it adds to your EHP, against the start",
                    });
                }
                // Only where it does something: most changes don't, and a
                // third "0" on every row would bury the two that count.
                if let Some(v) = s.life_back.map(f64::round).filter(|v| *v != 0.0) {
                    let colour = match v {
                        _ if dim => MUTED,
                        v if v < 0.0 => BAD,
                        _ => RISING,
                    };
                    ui.label(
                        RichText::new(format!("{v:+.0} life/s"))
                            .strong()
                            .color(colour),
                    )
                    .on_hover_text(
                        "The life you get back each second while attacking, against \
                             before this change: regeneration and leech, less what your \
                             skill costs in life",
                    );
                }
            // Both weapon sets' gains added are no number of DPS: a share.
            } else if best.headline().is_some() && best.weapon_set2.is_none() {
                ui.label(
                    RichText::new(format!(
                        "{}{}",
                        if step >= 0.0 { "+" } else { "-" },
                        pricer_core::pob::dps_number(step.abs())
                    ))
                    .strong()
                    .color(colour),
                );
                if let Some(s) = share {
                    ui.label(
                        RichText::new(format!("{s:+.0}% of start"))
                            .small()
                            .color(MUTED),
                    );
                }
            } else if let Some(s) = share {
                ui.label(RichText::new(format!("{s:+.1}%")).strong().color(colour));
            }
            // A respec row's worth in the finished plan: its own gain above
            // is counted from where the refunds before it left the build.
            if let Some(net) = m.net {
                ui.label(
                    RichText::new(format!("{net:+.1}% in the plan"))
                        .small()
                        .color(MUTED),
                )
                .on_hover_text(
                    "The finished plan with this change against the plan without it. \
                         The number above counts from where the refunds before it left \
                         the build, which can make a passive look worth far more (or less) \
                         than it is.",
                );
            }
            if m.wanted {
                ui.label(RichText::new("you asked for it").small().color(MUTED));
            }
        });
        ui.allocate_ui_with_layout(
            egui::vec2(PRICE_W, ROW_ICON),
            cell(egui::Align::Max),
            |ui| {
                ui.set_width(PRICE_W);
                match (priced, m.kind.as_str(), m.price) {
                    // A bought rare: its asking price, as listed.
                    _ if m.listing.is_some() => match m.listing.as_ref().and_then(|b| b.asking()) {
                        Some(a) => ui.label(a.to_string()),
                        None => ui.label(RichText::new("no price").small().color(MUTED)),
                    },
                    // (Jewels, flasks and charms too: one cost a friend of
                    // Ches 10 divines, and its row said nothing of it.)
                    (Some(p), "item" | "jewel" | "flask", Some(v)) => ui.label(p.show(v)),
                    (Some(_), "item" | "jewel" | "flask", None) if m.is_bought() => {
                        ui.label(RichText::new("no price").small().color(MUTED))
                    }
                    _ => ui.label(""),
                };
            },
        );
    });
}

/// A bought rare's seller, its page and the way to its hideout. `id`: the
/// list it's in and its move, as two lists on screen can have the same.
fn listing_buttons(
    ui: &mut Ui,
    o: &mut Optimizer,
    bought: &pricer_core::optimize::Bought,
    id: (&'static str, usize),
) {
    // The seller on a line of its own, and the buttons
    // on one that doesn't wrap: in a wrapping line each
    // button (its own scope) got only the width left
    // over, and "Travel" ran down it a letter a line.
    if !bought.seller().is_empty() {
        ui.label(
            RichText::new(format!("sold by {}", bought.seller()))
                .small()
                .color(MUTED),
        );
    }
    ui.horizontal(|ui| {
        if stable(ui, ("listing-open", id), |ui| {
            ui.small_button("Open on trade site")
        })
        .on_hover_text("This listing on the trade site, in your browser")
        .clicked()
        {
            o.open_failed = None;
            o.open_listing = Some(Box::new(bought.result.clone()));
        }
        // Ches's ask (2026-12-19): travel straight to the
        // seller of what the optimizer found to buy.
        stable(ui, ("listing-travel", id), |ui| {
            super::travel::button(ui, &bought.result, "Travel")
        });
    });
    super::travel::note(ui, [bought.result.id.as_str()]);
}

/// A gem's text, as Path of Building's own gem tooltip has it (its
/// name, tags, level, what it does), in PoB's colours: shown when a gem's
/// row in the change list is hovered, its picture or its words (Ches,
/// 2026-12-19: "hovering over a support gem in the change list should
/// show its item text"). The driver sends it with the move, so the
/// tooltip needs no question to PoB while the mouse is over it.
pub(super) fn gem_tip(ui: &mut Ui, m: &Move) {
    ui.set_max_width(420.0);
    for line in &m.tip {
        if line.is_empty() {
            ui.separator();
        } else {
            ui.label(super::sheet::coloured(ui, line));
        }
    }
}

/// The jewel that goes in the socket `m` allocates, to draw.
fn socket_jewel(moves: &[Move], m: &Move) -> Option<pricer_core::inventory::Shown> {
    pricer_core::inventory::move_item(pricer_core::optimize::jewel_for(moves, m)?)
}

/// A quick answer's passive row, for its tooltip (Ches, 2026-12-24, of a
/// find's list: "let you hover over it to see what the passives do"; the
/// same rows here had their icons and no tooltip). This search is the
/// app's own version, so it always says the way.
fn passive_row<'a>(best: &'a OptimizeInfo, m: &Move, node: u32) -> super::tree::Row<'a> {
    super::tree::Row {
        nodes: vec![node],
        way: m.way.clone(),
        jewel: socket_jewel(&best.moves, m),
        untold: m.on_the_way().saturating_sub(m.way.len()),
        chosen: Some(&best.tree_chosen),
    }
}

/// The change column's width: what's left of the list's after the fixed
/// columns, the gaps between them, and the room on the right the list's
/// scroll bar is drawn over. egui's bars float over a scroll area's
/// content (they take no room of their own), and the price column, right
/// up against the edge, had its last letters drawn under the bar (Ches's
/// screenshot, 2026-12-19: "3 c" read "3 C" half hidden, "PRICE" too).
fn change_width(ui: &Ui) -> f32 {
    let s = ui.spacing();
    let gutter = s.scroll.bar_width + s.scroll.bar_inner_margin + s.scroll.bar_outer_margin;
    (ui.available_width() - TICK_W - GAIN_W - PRICE_W - 3.0 * s.item_spacing.x - gutter).max(140.0)
}

/// The rows' pictures: a gem's, a passive's, an item's.
const ROW_ICON: f32 = 28.0;
/// The rows' fixed columns: the tick, what it added, the price.
const TICK_W: f32 = 22.0;
const GAIN_W: f32 = 110.0;
const PRICE_W: f32 = 70.0;

/// A rare the search made, as the game shows an item (its name and base
/// on the header, its mods in the game's blue), each mod with a tick:
/// "Find similar on trade" looks for ones with the mods ticked (Ches asked
/// to find items like the optimizer's rares on the trade site). The price
/// panel then searches as it does for any rare (the mods that rarely add
/// to a price start off there, and its filters can be changed); "Open on
/// trade site" goes straight to the site's search page with the same.
fn rare_card(ui: &mut Ui, o: &mut Optimizer, rare: &pricer_core::optimize::Rare) {
    if o.rare_ticks.len() != rare.mods.len() {
        o.rare_ticks = vec![true; rare.mods.len()];
    }
    egui::Frame::new()
        .fill(Color32::from_rgb(14, 13, 11))
        .stroke(egui::Stroke::new(1.0, Color32::from_rgb(107, 90, 46)))
        .corner_radius(4.0)
        .inner_margin(8.0)
        .show(ui, |ui| {
            // The list's width, no more (in a grid it took the screen's).
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(pricer_core::optimize::RARE_NAME)
                        .strong()
                        .color(Color32::from_rgb(255, 228, 122)),
                );
                ui.label(
                    RichText::new(&rare.base)
                        .strong()
                        .color(Color32::from_rgb(255, 228, 122)),
                );
                ui.label(
                    RichText::new(format!(
                        "Item level {} · Requires level {}",
                        rare.item_level, rare.level
                    ))
                    .small()
                    .color(MUTED),
                );
            });
            for line in &rare.implicits {
                ui.label(RichText::new(line).color(Color32::from_rgb(184, 218, 242)));
            }
            ui.separator();
            for (i, m) in rare.mods.iter().enumerate() {
                let text = m.lines.join(" / ");
                let tag = if m.kind == "prefix" {
                    "prefix"
                } else {
                    "suffix"
                };
                ui.horizontal(|ui| {
                    stable(ui, ("optimizer-rare-mod", i), |ui| {
                        ui.checkbox(
                            &mut o.rare_ticks[i],
                            RichText::new(text).color(super::inventory::MOD_TEXT),
                        )
                    });
                    ui.label(RichText::new(tag).small().color(MUTED));
                });
            }
            ui.label(
                RichText::new(
                    "Untick the mods that don't matter to you. The price panel leaves out \
                     the ones that rarely add to a price, as for any rare, and sets each \
                     mod's least roll (change them there).",
                )
                .small()
                .color(MUTED),
            );
            let any = o.rare_ticks.iter().any(|t| *t);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        any,
                        egui::Button::new(RichText::new("Find similar on trade").strong()),
                    )
                    .on_hover_text(
                        "Search the trade site for rares like this, in the price panel: \
                         listings, their prices, filters to change",
                    )
                    .clicked()
                {
                    o.price_check = Some(RareCheck {
                        text: rare.game_text_with(&o.rare_ticks),
                        open_site: false,
                    });
                }
                if ui
                    .add_enabled(any, egui::Button::new("Open on trade site"))
                    .on_hover_text("The same search, opened on the trade site in your browser")
                    .clicked()
                {
                    o.price_check = Some(RareCheck {
                        text: rare.game_text_with(&o.rare_ticks),
                        open_site: true,
                    });
                }
            });
        });
}

/// The tab strip at the window's top.
pub fn contents(ui: &mut Ui, o: &mut Optimizer, height: f32) {
    o.run_seen = !o.running();
    o.long.refresh(o.build_now.as_deref());
    // The long searches' files change on their own: look again in a moment.
    ui.ctx().request_repaint_after(long::READ_EVERY);
    o.sync_view();
    let facts = match &o.facts {
        Some(Ok(f)) => Some(f.clone()),
        _ => None,
    };
    let unsaved = facts.as_ref().is_some_and(|f| f.edits.unsaved);
    o.sync_find_in_plan(unsaved);
    // What runs, before all else, whatever the window shows (Ches,
    // 2026-12-24: the step it's on, "draw this at the top"). The quick
    // search's stood under the set-up line and went while the set-up was
    // open.
    if o.running() {
        progress_card(ui, o);
        if !o.shown().quick && ui.button("Show its results").clicked() {
            o.show(View::Quick);
            o.row = Some(RowId::Quick);
        }
    }
    long::strips(ui, o);
    if let Some(e) = &o.failed {
        ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
    }
    if let Some(problem) = &o.problem {
        super::no_build::show(ui, problem);
        return;
    }
    if facts.is_none() {
        no_facts(ui, o);
    }
    if facts.is_some()
        && let Some(whose) = &o.whose
    {
        ui.label(RichText::new(format!("Path of Building's numbers for {whose}.")).color(MUTED));
    }
    if let Some(m) = &o.mismatch {
        ui.colored_label(BAD, m);
    }
    if unsaved && !o.put_in {
        // Another window's plan, or a find's.
        super::sheet::plan_buttons(
            ui,
            "Planned changes not saved. A quick search starts from the build with them, a long \
             one from the build as saved.",
            &mut o.edits,
        );
    } else if unsaved && o.editing == 0 && (o.setup_open() || !o.quick_row_open()) {
        // This window's own, and the row that has these buttons is shut.
        ui.horizontal_wrapped(|ui| save_or_drop(ui, o));
    }
    long::find_in_plan_line(ui, o);
    match &facts {
        Some(f) if o.setup_open() => setup(ui, o, f, unsaved, height),
        // The long searches can be seen to whatever PoB says.
        None if o.setup_open() => {
            long::others(ui, o, None, unsaved);
        }
        _ => results(ui, o, facts.as_ref(), unsaved, height),
    }
}

/// Until Path of Building has worked the build out (or why it can't).
fn no_facts(ui: &mut Ui, o: &mut Optimizer) {
    if let Some(Err(e)) = &o.facts {
        ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
        if ui.button("Try again").clicked() {
            o.facts = None;
            o.refresh();
        }
    } else {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Path of Building is working your character out...");
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Audit (2026-12-18): "Put N changes in plan" applied a long
    /// search's result to a plan another window had changed meanwhile. A
    /// change not of this window's own making stops it; its own don't.
    #[test]
    fn a_plan_changed_elsewhere_since_the_search_isnt_put_in_to() {
        let mut o = Optimizer::new();
        o.started(PathBuf::from("b.xml"), None);
        o.event(OptimizeEvent::Done(Ok(OptimizeInfo::default())));
        // Its own edit, answered, then the build change it makes.
        o.edit_answered(&Err("x".into()));
        o.build_changed();
        assert!(!o.plan_moved);
        // Another window's edit.
        o.build_changed();
        assert!(o.plan_moved);
        // A new search starts afresh.
        o.started(PathBuf::from("b.xml"), None);
        assert!(!o.plan_moved);
    }

    /// Audit (2026-12-26): the points were taken from PoB once per build, so
    /// a search after a result's passives went in the plan (or a level up)
    /// spent points the character no longer had.
    #[test]
    fn the_points_follow_the_build_until_set_by_hand() {
        let mut o = Optimizer::new();
        o.build_now = Some(PathBuf::from("a.xml"));
        let facts = |o: &mut Optimizer, spare, used| {
            o.asking = Some(7);
            let info = OptimizeInfo {
                spare_points: Some(spare),
                used_points: Some(used),
                ..OptimizeInfo::default()
            };
            o.answered(7, Ok(TraderAnswer::Optimized(Box::new(info))));
            (o.ask.points, o.ask.respec)
        };
        assert_eq!(facts(&mut o, 3, 80), (3, 80));
        assert_eq!(facts(&mut o, 0, 83), (0, 83), "spent in the plan");
        assert_eq!(facts(&mut o, 1, 83), (1, 83), "a level gained");
        // Set by hand: kept, whatever the build has.
        o.ask.points = 10;
        assert_eq!(facts(&mut o, 2, 83), (10, 83));
        assert_eq!(facts(&mut o, 0, 85), (10, 85));
        // Another build's are its own.
        o.build_now = Some(PathBuf::from("b.xml"));
        assert_eq!(facts(&mut o, 4, 20), (4, 20));
    }

    /// Ches (2026-12-23): only Anoints ticked, a budget on the amulet. The
    /// prices the window already had weren't sent (only the uniques' kinds
    /// got them), so the helper skipped every anoint as unpriced.
    #[test]
    fn anoints_alone_are_sent_with_the_prices() {
        let mut o = Optimizer::new();
        o.priced(Ok(UniquePrices {
            currency: "exalted".into(),
            prices: [("Diluted Liquid Ire".to_owned(), 2.0)].into(),
            ..UniquePrices::default()
        }));
        o.ask.items = false;
        o.ask.rares = false;
        o.ask.jewels = false;
        o.ask.flasks = false;
        o.ask.socketables = false;
        o.ask.anoints = true;
        o.kept.slot_budgets.insert("Amulet".into(), 50.0);
        assert_eq!(o.request().prices.get("Diluted Liquid Ire"), Some(&2.0));
    }

    /// Ches (2026-12-24): a right click on a slot skips it, another brings
    /// it back as it was, its budget with it.
    #[test]
    fn a_slot_right_clicked_is_skipped_until_the_next_one() {
        let mut o = Optimizer::new();
        o.kept.slot_budgets.insert("Gloves".into(), 50.0);
        o.toggle_slot("Gloves");
        o.toggle_slot(JEWELS);
        let ask = o.request();
        assert_eq!(ask.skip_slots, ["Gloves", JEWELS]);
        assert!(!ask.slot_budgets.contains_key("Gloves"));
        o.toggle_slot("Gloves");
        assert_eq!(o.request().skip_slots, [JEWELS]);
        assert_eq!(o.slot_budget("Gloves"), Some(50.0));
    }

    /// Audit (2026-12-18): a unique budget ticked on and set to 0 went to
    /// the helper as 0, its "any price". The same holds for a slot's.
    #[test]
    fn a_budget_of_nothing_isnt_any_price() {
        let mut o = Optimizer::new();
        o.priced(Ok(UniquePrices {
            currency: "exalted".into(),
            per_divine: Some(400.0),
            ..UniquePrices::default()
        }));
        o.kept.slot_budgets.insert("Helmet".into(), 0.0);
        assert!(o.request().slot_budgets["Helmet"] > 0.0);
        o.kept.slot_budgets.clear();
        assert!(o.request().slot_budgets.is_empty());
        // No overall budget: the slots' are the only ones.
        assert_eq!(o.request().budget, 0.0);
    }

    /// Ches (2026-12-19): the slots picked on the inventory go to the
    /// search, left-alone ones without a budget (they need none), and
    /// the budgets in the currency they were set in.
    #[test]
    fn the_slots_picked_go_to_the_search() {
        let mut o = Optimizer::new();
        o.kept.skip_slots.insert("Ring 2".into());
        o.kept.slot_budgets.insert("Ring 2".into(), 5.0);
        o.kept.slot_budgets.insert("Helmet".into(), 30.0);
        o.kept.budget_currency = Some("exalted".into());
        let ask = o.request();
        assert_eq!(ask.skip_slots, vec!["Ring 2".to_owned()]);
        assert_eq!(
            ask.slot_budgets,
            BTreeMap::from([("Helmet".to_owned(), 30.0)])
        );
        assert_eq!(ask.currency, "exalted");
        assert_eq!(slot_summary(&o, "Ring 2"), "left alone");
        assert_eq!(slot_summary(&o, "Belt"), "any price");
        assert!(slot_summary(&o, "Helmet").starts_with("up to 30"));
    }

    /// Ches (2026-12-19): a weapon slot's kinds are the build's own: the
    /// build in use sends them, another build doesn't, and "none ticked"
    /// is the kind worn.
    #[test]
    fn weapon_kinds_are_per_build() {
        let mut o = Optimizer::new();
        o.build_now = Some(PathBuf::from("/b/shadow.xml"));
        o.set_slot_kinds("Weapon 1", vec!["Dagger".into()]);
        o.set_slot_kinds("Weapon 2", vec![ANY_KIND.into()]);
        let ask = o.request();
        assert_eq!(ask.slot_kinds["Weapon 1"], vec!["Dagger".to_owned()]);
        assert_eq!(ask.slot_kinds["Weapon 2"], vec!["any".to_owned()]);
        assert_eq!(slot_summary(&o, "Weapon 1"), "Dagger only, any price");
        assert_eq!(slot_summary(&o, "Weapon 2"), "any kind, any price");
        o.set_slot_kinds("Weapon 2", Vec::new());
        assert!(!o.request().slot_kinds.contains_key("Weapon 2"));
        o.build_now = Some(PathBuf::from("/b/other.xml"));
        assert!(o.request().slot_kinds.is_empty());
    }

    /// Life regen is looked for per build, kept, and asked for only where
    /// the slider lets it count.
    #[test]
    fn life_regen_is_looked_for_per_build() {
        let mut o = Optimizer::new();
        o.build_now = Some("a.xml".into());
        assert_eq!(o.request().recovery, None);
        o.set_recovery(Some(10.0));
        assert_eq!(o.request().recovery, Some(10.0));
        o.set_balance(100);
        assert_eq!(o.request().recovery, None, "nothing to add it to");
        assert_eq!(o.recovery(), Some(10.0), "but still ticked");
        o.set_balance(50);
        o.build_now = Some("b.xml".into());
        assert_eq!(o.request().recovery, None);
        o.build_now = Some("a.xml".into());
        assert_eq!(o.request().recovery, Some(10.0));
        o.set_recovery(None);
        assert!(o.kept.recovery.is_empty());
    }

    /// The DPS to EHP slider's place is the build's own, goes to the
    /// search, and is the only thing weighing the two: no floor beside it.
    #[test]
    fn the_balance_is_per_build() {
        let mut o = Optimizer::new();
        o.build_now = Some(PathBuf::from("/b/shadow.xml"));
        assert_eq!(o.request().balance, Some(0.75));
        for (at, share) in [(100, 1.0), (0, 0.0), (40, 0.4)] {
            o.set_balance(at);
            assert_eq!(o.request().balance, Some(share));
            assert_eq!(o.request().keep, 0.0);
        }
        o.build_now = Some(PathBuf::from("/b/other.xml"));
        assert_eq!(o.request().balance, Some(0.75));
    }

    /// The survival weight kept from before the slider becomes the
    /// slider's place that weighs the same, and isn't written again.
    #[test]
    fn an_old_survival_weight_becomes_the_sliders_place() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("optimizer.json");
        std::fs::write(&path, r#"{"survival": {"/b/shadow.xml": 3.0}}"#).unwrap();
        let mut o = Optimizer::new();
        o.set_store(path.clone());
        o.build_now = Some(PathBuf::from("/b/shadow.xml"));
        assert_eq!(o.balance(), 25);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("survival"), "{text}");
    }

    /// A unique budget kept from before slots had budgets becomes every
    /// slot's (uniques have no budget of their own now), and isn't
    /// written again.
    #[test]
    fn an_old_unique_budget_becomes_every_slots() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("optimizer.json");
        std::fs::write(&path, r#"{"budget": 40.0, "budget_currency": "exalted"}"#).unwrap();
        let mut o = Optimizer::new();
        o.set_store(path.clone());
        assert_eq!(o.slot_budget("Helmet"), Some(40.0));
        assert_eq!(o.slot_budget("Flask 1"), Some(40.0));
        assert_eq!(o.slot_budget(JEWELS), Some(40.0));
        let kept = Kept::read(&path);
        assert_eq!(kept.budget, None);
        assert_eq!(kept.slot_budgets.get("Ring 1"), Some(&40.0));
        assert!(
            !std::fs::read_to_string(&path)
                .unwrap()
                .contains("\"budget\"")
        );
    }

    /// The set-up can change while a search runs (for a long search beside
    /// it): the running one still says what it was asked.
    #[test]
    fn a_running_search_keeps_the_set_up_it_was_asked() {
        let mut o = Optimizer::new();
        o.build_now = Some(PathBuf::from("/b/shadow.xml"));
        o.facts = Some(Ok(OptimizeInfo::default()));
        o.set_balance(50);
        o.start = Some(o.request());
        assert!(o.take_start().is_some());
        o.started(PathBuf::from("/b/shadow.xml"), None);
        o.ask.gems = false;
        o.set_balance(100);
        assert!(round_steps(o.run_ask.as_ref().unwrap()).contains(&"gems"));
        let words = o.run_words.clone().unwrap();
        assert_eq!(words.goal, "DPS 50%, EHP 50%");
        assert!(words.rest.contains("support gems"), "{}", words.rest);
        let now = setup_words(&o, &OptimizeInfo::default());
        assert_eq!(now.goal, "DPS 100%, EHP 0%");
        assert!(!now.rest.contains("support gems"), "{}", now.rest);
    }

    fn find(score: f64, item: &str) -> pricer_core::long_search::Find {
        serde_json::from_value(json!({
            "stage": "pairs", "score": score, "found_at": 5,
            "moves": [{"kind": "item", "text": item, "gain": "", "score_after": score,
                       "change": {"kind": "alloc", "node": 1}}],
        }))
        .unwrap()
    }

    /// A quick search's answer and a long search's finds of the same
    /// set-up are one list, best first, the quick answer in it once: the
    /// window's own while it has it, the long search's else. Another
    /// set-up's search isn't listed with them.
    #[test]
    fn quick_and_long_results_of_a_set_up_are_one_list() {
        let dir = tempfile::tempdir().unwrap();
        let build = dir.path().join("b.xml");
        std::fs::write(&build, "<PathOfBuilding2/>").unwrap();
        let mut o = Optimizer::new();
        o.build_now = Some(build.clone());
        o.long.cache_dir = Some(dir.path().to_owned());
        assert!(o.setup_open(), "nothing to show yet");
        o.start = Some(o.request());
        o.take_start().unwrap();
        o.started(build.clone(), None);
        assert!(!o.setup_open());
        let quick = OptimizeInfo {
            moves: find(120.0, "Gloves").moves,
            ..OptimizeInfo::default()
        };
        o.event(OptimizeEvent::Done(Ok(quick)));

        let asked = o.run_ask.clone().unwrap();
        let keep = |ask: &OptimizeRequest| {
            let file = crate::long_search::state_path(dir.path(), &build, ask);
            let mut state = LongState::new(build.display().to_string(), "h".into(), ask.clone(), 1);
            state.status = pricer_core::long_search::Status::Stopped;
            state.seed = Some(find(120.0, "Gloves"));
            state.top = vec![find(150.0, "Belt"), find(130.0, "Boots")];
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, serde_json::to_string(&state).unwrap()).unwrap();
            file
        };
        let mut other = asked.clone();
        other.gems = !other.gems;
        let other = keep(&other);
        o.long.refresh(Some(&build));
        o.sync_view();
        assert_eq!(rows(&o, &o.shown()), [RowId::Quick]);

        let mut o2 = o;
        let same = keep(&asked);
        o2.build_now = Some(build.clone());
        o2.long.refresh(None);
        o2.long.refresh(Some(&build));
        let listed = rows(&o2, &o2.shown());
        assert_eq!(listed.len(), 3, "{listed:?}");
        assert_eq!(listed[2], RowId::Quick);
        // Shown by the long search, the same list.
        o2.show(View::Long(same.clone()));
        assert_eq!(rows(&o2, &o2.shown()), listed);
        // The other set-up's: its own quick answer, not the window's.
        o2.show(View::Long(other));
        let shown = o2.shown();
        assert!(!shown.quick);
        assert!(!rows(&o2, &shown).contains(&RowId::Quick));
        assert_eq!(rows(&o2, &shown).len(), 3);
        // What's shown is cleared: back to the quick result.
        o2.show(View::Long(same.clone()));
        std::fs::remove_file(&same).unwrap();
        o2.long.refresh(None);
        o2.long.refresh(Some(&build));
        o2.sync_view();
        assert_eq!(o2.view, Some(View::Quick));
    }

    /// Ches (2026-12-24): every rotation of the build's is a goal, not only
    /// the Skill rotation window's pick. One picked here stays when that
    /// window picks another, follows a rename, and is that build's alone.
    #[test]
    fn every_rotation_is_a_goal_and_the_one_picked_stays() {
        let named = |name: &str| Rotation {
            name: name.into(),
            steps: vec![pricer_core::rotation::Step::new(name)],
            ..Rotation::default()
        };
        let (boss, maps) = (named("Bossing"), named("Mapping"));
        let mut o = Optimizer::new();
        o.build_now = Some(PathBuf::from("/b/shadow.xml"));
        o.set_rotations(vec![boss.clone(), maps.clone()]);
        let facts = OptimizeInfo::default();
        let labels: Vec<String> = goal_choices(&facts, &o.rotations)
            .into_iter()
            .map(|(_, l)| l)
            .collect();
        assert_eq!(
            labels,
            [
                "Damage (the skill's DPS)",
                "Skill rotation DPS (\"Bossing\")",
                "Skill rotation DPS (\"Mapping\")"
            ]
        );

        // A goal kept from before one could be picked: the window's, and
        // sent just as kept, so its long search is still found.
        o.ask.goal = ROTATION_GOAL.into();
        assert_eq!(o.request().rotation, Some(boss.clone()));

        o.set_goal(Goal::Rotation("Mapping".into()));
        assert_eq!(o.request().rotation, Some(maps.clone()));
        assert_eq!(goal_shown(&o, &facts), labels[2]);
        // The Skill rotation window picks another: this one's stays.
        o.set_rotations(vec![maps.clone(), boss.clone()]);
        o.set_goal(Goal::Rotation("Bossing".into()));
        o.set_rotations(vec![boss.clone(), maps.clone()]);
        assert_eq!(o.request().rotation, Some(boss.clone()));
        // Renamed there, then another picked there: still the same one.
        let renamed = Rotation {
            name: "Pinnacle".into(),
            ..boss
        };
        o.set_rotations(vec![renamed.clone(), maps.clone()]);
        o.set_rotations(vec![maps.clone(), renamed.clone()]);
        assert_eq!(o.request().rotation, Some(renamed.clone()));
        // Another build's rotation of that name wasn't what was picked.
        o.build_now = Some(PathBuf::from("/b/other.xml"));
        o.set_rotations(vec![maps.clone(), renamed]);
        assert_eq!(o.request().rotation, Some(maps));
    }

    /// A row stays open while better ones come in above it; closed, none
    /// opens by itself.
    #[test]
    fn a_closed_row_stays_closed() {
        let mut o = Optimizer::new();
        o.open_row(&RowId::Quick, false);
        assert_eq!((o.row.clone(), o.rows_closed), (Some(RowId::Quick), false));
        o.open_row(&RowId::Quick, true);
        assert_eq!((o.row.clone(), o.rows_closed), (None, true));
    }

    /// Audit (2026-12-18): a search that ended in an error dropped the
    /// best it had found so far.
    #[test]
    fn a_search_ending_in_an_error_keeps_its_best() {
        let mut o = Optimizer::new();
        o.started(PathBuf::from("b.xml"), None);
        let best = OptimizeInfo {
            round: 3,
            ..OptimizeInfo::default()
        };
        o.event(OptimizeEvent::Progress(best));
        o.event(OptimizeEvent::Done(Err("the helper stopped".into())));
        assert_eq!(o.best().map(|b| b.round), Some(3));
        assert!(
            o.failed
                .as_deref()
                .is_some_and(|f| f.contains("the helper stopped"))
        );
        // With nothing found, the error stands alone.
        let mut o = Optimizer::new();
        o.started(PathBuf::from("b.xml"), None);
        o.event(OptimizeEvent::Done(Err("no".into())));
        assert!(o.best().is_none());
        assert!(matches!(o.run, Some(Run::Done(Err(_)))));
    }

    #[test]
    fn a_folded_window_says_how_the_search_is_doing() {
        let mut o = Optimizer::new();
        assert_eq!(o.bar_title(), "Build optimizer");
        o.started(PathBuf::from("b.xml"), None);
        assert_eq!(o.bar_title(), "Build optimizer: searching, 0 s");
        o.event(OptimizeEvent::Done(Ok(OptimizeInfo::default())));
        assert_eq!(o.bar_title(), "Build optimizer: ready");
        o.event(OptimizeEvent::Done(Err("no".into())));
        assert_eq!(o.bar_title(), "Build optimizer: failed");
    }

    /// Its tab and the menu's row tell of a search nobody is looking at,
    /// until its results have been on screen.
    #[test]
    fn a_search_out_of_sight_says_when_it_is_ready() {
        let mut o = Optimizer::new();
        assert_eq!(o.menu_note(), None);
        o.started(PathBuf::from("b.xml"), None);
        assert_eq!(o.menu_note(), Some("working"));
        o.event(OptimizeEvent::Done(Ok(OptimizeInfo::default())));
        assert_eq!(o.menu_note(), Some("ready"));
        o.run_seen = true;
        assert_eq!(o.menu_note(), None);
        // The next search's results are news again.
        o.started(PathBuf::from("b.xml"), None);
        o.event(OptimizeEvent::Done(Ok(OptimizeInfo::default())));
        assert_eq!(o.menu_note(), Some("ready"));
    }

    /// A budget kept as 50 exalted, and prices that come in divines (the
    /// display currency changed since): the window must ask for 50
    /// exalted's worth of divines, not 50 divines (build-math audit).
    #[test]
    fn a_kept_budget_is_read_in_its_own_currency() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("optimizer.json");
        let kept = || Kept {
            slot_budgets: BTreeMap::from([("Helmet".to_owned(), 50.0)]),
            budget_currency: Some("exalted".into()),
            ..Kept::default()
        };
        kept().write(&path);
        let mut o = Optimizer::new();
        o.set_store(path.clone());
        o.priced(Ok(UniquePrices {
            currency: "divine".into(),
            per_divine: Some(1.0),
            ..UniquePrices::default()
        }));
        // A price file has no rates: exalted -> divine can't be converted,
        // so the search gets no budget for it rather than 50 divines. The
        // window keeps it as set (50 exalted), to convert once rates come.
        assert_eq!(o.slot_budget("Helmet"), Some(50.0));
        assert!(o.request().slot_budgets.is_empty());
        let read = Kept::read(&path);
        assert_eq!(read.slot_budgets.get("Helmet"), Some(&50.0));

        // With rates, 50 exalted at 400 a divine is 0.125 divine.
        kept().write(&path);
        let rates: pricer_core::ninja::ExchangeOverview = serde_json::from_str(
            r#"{"core": {"primary": "divine", "secondary": "exalted", "items": [],
                         "rates": {"exalted": 400}},
                "lines": [], "items": []}"#,
        )
        .unwrap();
        let rates = pricer_core::price::Rates::from_overview(&rates).unwrap();
        let mut o = Optimizer::new();
        o.set_store(path.clone());
        o.ask.items = true;
        o.priced(Ok(UniquePrices::from_overviews(
            &[],
            Some(&rates),
            "divine",
        )));
        assert!((o.request().slot_budgets["Helmet"] - 0.125).abs() < 1e-9);
        assert_eq!(o.request().currency, "divine");
        // Kept as set: in exalted, the currency picked for it.
        let read = Kept::read(&path);
        assert_eq!(read.budget_currency.as_deref(), Some("exalted"));
        assert_eq!(read.slot_budgets.get("Helmet"), Some(&50.0));
    }

    /// Ches (2026-12-19): the budgets' currency is picked, not only
    /// exalted. Picking divines converts the budgets already set (50 ex at
    /// 400 a divine is 0.125 div), the search still gets them in the
    /// prices' currency, and the inventory shows them in divines.
    #[test]
    fn the_budgets_currency_can_be_picked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("optimizer.json");
        let rates: pricer_core::ninja::ExchangeOverview = serde_json::from_str(
            r#"{"core": {"primary": "divine", "secondary": "exalted", "items": [],
                         "rates": {"exalted": 400, "chaos": 20}},
                "lines": [], "items": []}"#,
        )
        .unwrap();
        let rates = pricer_core::price::Rates::from_overview(&rates).unwrap();
        let mut o = Optimizer::new();
        o.set_store(path.clone());
        o.ask.items = true;
        o.priced(Ok(UniquePrices::from_overviews(
            &[],
            Some(&rates),
            "exalted",
        )));
        // Prices in exalted, and a budget set before any pick: exalted.
        assert_eq!(o.budget_currency(), "exalted");
        o.kept.slot_budgets.insert("Helmet".into(), 50.0);
        o.every_budget = 400.0;

        o.set_budget_currency("divine");
        assert_eq!(o.budget_currency(), "divine");
        assert!((o.slot_budget("Helmet").unwrap() - 0.125).abs() < 1e-9);
        assert!((o.every_budget - 1.0).abs() < 1e-9);
        assert!(slot_summary(&o, "Helmet").contains("div"));
        // The search's budget is in the prices' exalted: still 50.
        let ask = o.request();
        assert!((ask.slot_budgets["Helmet"] - 50.0).abs() < 1e-9);
        assert_eq!(ask.currency, "exalted");
        // Kept between runs, with its currency.
        let read = Kept::read(&path);
        assert_eq!(read.budget_currency.as_deref(), Some("divine"));

        // 2 divines typed in, then chaos picked: 40 chaos, 800 exalted.
        o.kept.slot_budgets.insert("Helmet".into(), 2.0);
        o.set_budget_currency("chaos");
        assert!((o.slot_budget("Helmet").unwrap() - 40.0).abs() < 1e-9);
        assert!((o.request().slot_budgets["Helmet"] - 800.0).abs() < 1e-9);
    }

    /// Without rates (prices not come yet), a pick only renames the unit:
    /// the numbers stay, and the search is asked in that currency.
    #[test]
    fn a_pick_without_rates_keeps_the_numbers() {
        let mut o = Optimizer::new();
        o.kept.slot_budgets.insert("Helmet".into(), 3.0);
        o.set_budget_currency("divine");
        assert_eq!(o.slot_budget("Helmet"), Some(3.0));
        let ask = o.request();
        assert_eq!(ask.slot_budgets["Helmet"], 3.0);
        assert_eq!(ask.currency, "divine");
    }
}
