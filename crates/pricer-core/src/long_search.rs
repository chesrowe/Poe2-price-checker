//! The long search: the build optimizer left running for days (Ches,
//! 2026-12-19: "I could leave it running for days ... there might be some
//! secret combination out there that is perfect for us").
//!
//! The search itself runs in PoB's helper (driver.lua's `long_search`):
//! whole passive trees for the build as it stands, the greedy
//! optimizer's answer (the "seed"), then every
//! combination of unique jewellery, every two and three uniques in
//! different slots, then simulated annealing for as long as it's let run.
//! Each helper ("worker") reports finds and, every few seconds, where it
//! stands (its cursor). This module is what the app keeps of all that, on
//! disk between runs: the best ten builds found (distinct ones), the tally
//! of each find that beat the best before it (Ches asked for "a tally of
//! each combination that it found that beat the last"), and each
//! worker's cursor, for a resume. Pure: the app reads and writes the file
//! (`pricer-app`'s `long_search.rs`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::optimize::{Move, Numbers, OptimizeRequest};
use crate::pob::Change;

/// How many distinct finds are kept (the window and `--status` show them).
pub const TOP: usize = 10;

/// What the file's layout is; a file of another version is started again.
pub const VERSION: u32 = 1;

/// A combination of uniques: slot name (PoB's) -> unique name (PoB's
/// full name, "Seed of Cataclysm, Lazuli Ring").
pub type Combo = BTreeMap<String, String>;

/// One polished try a worker reported: its combination, and the whole
/// plan that makes it (the seed's changes, the combination's uniques,
/// and what was polished around them), as the greedy's answer has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Find {
    #[serde(default)]
    pub combo: Combo,
    /// The stage that found it: `seed`, `rescore`, `trees`, `jewelry`,
    /// `pairs`, `triples` or `explore`.
    #[serde(default)]
    pub stage: String,
    /// The goal's score (as the greedy's `score_after`: the goal, plus a
    /// tie-break by damage for a stat that may be nothing).
    pub score: f64,
    #[serde(default)]
    pub worker: u32,
    #[serde(default)]
    pub after: Option<Numbers>,
    #[serde(default)]
    pub moves: Vec<Move>,
    /// The worker's calculations when it found this (its own count).
    #[serde(default)]
    pub tried: u64,
    #[serde(default)]
    pub tree_alloc: Vec<u32>,
    #[serde(default)]
    pub tree_chosen: BTreeMap<String, String>,
    /// Which of its passives are one weapon set's (1 or 2). Missing from
    /// finds until 2026-12-23: put in the plan, a passive the search had
    /// allocated to one set went in as shared, and cost a point more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree_weapon_sets: Option<BTreeMap<String, u8>>,
    /// When it was found (Unix seconds; the app sets it).
    #[serde(default)]
    pub found_at: u64,
    /// The score of the build as it stood when this was found, nothing
    /// changed: what its gain is told against. Kept with the find because
    /// the build changes under a search that runs for days. None: a find
    /// from before 2026-12-24.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<f64>,
    /// The build's own numbers, nothing changed, as the helper tells them
    /// with each find. [`LongState::add_find`] moves them to
    /// [`LongState::before`]: the same for every find of a build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Numbers>,
}

impl Find {
    /// What makes two finds the same build, for the top ten: the items
    /// its plan puts in (uniques, crafted rares, jewels, flasks), not its
    /// gems or passives. Two tries with the same uniques that polished to
    /// different supports are one find (the better kept): ten variations
    /// of one combination would hide the other nine combinations.
    pub fn key(&self) -> String {
        let mut items: Vec<String> = self
            .moves
            .iter()
            .filter(|m| matches!(m.kind.as_str(), "item" | "rare" | "jewel" | "flask"))
            .map(|m| m.text.clone())
            .collect();
        items.sort();
        items.join("; ")
    }

    /// As the optimizer's answer, for its edits ([`OptimizeInfo::changes`]:
    /// the tree as one change, then the rest in order).
    pub fn info(&self) -> crate::optimize::OptimizeInfo {
        crate::optimize::OptimizeInfo {
            moves: self.moves.clone(),
            tree_alloc: self.tree_alloc.clone(),
            tree_chosen: self.tree_chosen.clone(),
            tree_weapon_sets: self.tree_weapon_sets.clone(),
            after: self.after.clone(),
            ..Default::default()
        }
    }

    /// The items its plan puts in, for a line of the tally.
    pub fn items(&self) -> Vec<String> {
        self.moves
            .iter()
            .filter(|m| matches!(m.kind.as_str(), "item" | "rare" | "jewel" | "flask"))
            .map(|m| m.text.clone())
            .collect()
    }
}

/// A line of the tally: a find that beat every find before it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TallyEntry {
    /// Unix seconds.
    pub at: u64,
    /// Seconds searched by then (all runs, as `LongState::seconds`).
    #[serde(default)]
    pub seconds: f64,
    pub stage: String,
    pub score: f64,
    /// Its items (as [`Find::items`]).
    #[serde(default)]
    pub items: Vec<String>,
    /// Why it's here when it isn't a find: a change of build said in the
    /// tally ("The build changed: finds tried again on it").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The build's own score then ([`Find::start`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<f64>,
}

impl TallyEntry {
    /// Its gain over the build as it was then. Against that build and
    /// nothing else: measured against whatever the search had now, a find
    /// told as "+57.8%" turned into "-78.6%" once the optimizer's own
    /// answer came in (Ches's card, 2026-12-24). None when that build's
    /// score wasn't kept: no figure is better than one that moves.
    pub fn gain_text(&self) -> Option<String> {
        percent_over(self.score, self.start?)
    }
}

/// Where the search is, as the app last heard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    Running,
    /// Held while the game is in front.
    Paused,
    Stopped,
    /// The helper ended with an error (said in `LongState::error`).
    Failed,
}

/// What a worker said of where it stands (driver.lua's `cursor()`), kept
/// as it came (the helper reads it back on a resume) with the bits the
/// app shows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WorkerState {
    /// The helper's own cursor, given back on a resume.
    #[serde(default)]
    pub cursor: serde_json::Value,
    /// Calculations this worker ran, every run added.
    #[serde(default)]
    pub tried: u64,
    /// Its cursors while kept to one kind of change, by the kind's name
    /// (steps.rs's groups): each goes on where it was when that kind is
    /// asked for again, and `cursor` waits for the whole search's turn.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub focused: BTreeMap<String, serde_json::Value>,
    /// Which of them it's at (none: `cursor`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<String>,
}

impl WorkerState {
    /// The cursor of what it's at now.
    fn live(&self) -> &serde_json::Value {
        self.focus
            .as_ref()
            .and_then(|f| self.focused.get(f))
            .unwrap_or(&self.cursor)
    }

    fn cursors_mut(&mut self) -> impl Iterator<Item = &mut serde_json::Value> {
        std::iter::once(&mut self.cursor).chain(self.focused.values_mut())
    }

    /// Keeps what the worker said of where it stands.
    pub fn at(&mut self, focus: Option<&str>, cursor: serde_json::Value) {
        self.focus = focus.map(str::to_owned);
        match focus {
            Some(f) => {
                self.focused.insert(f.to_owned(), cursor);
            }
            None => self.cursor = cursor,
        }
    }

    /// What a worker about to start goes on from. The first time on the
    /// passives alone, with the trees the whole search found: they're the
    /// best there are to search around.
    pub fn resume(&self, focus: Option<&str>) -> Option<serde_json::Value> {
        let kept = match focus {
            None => Some(self.cursor.clone()),
            Some(f) => self.focused.get(f).cloned().or_else(|| {
                let trees = self.cursor.get("trees")?;
                Some(serde_json::json!({ "trees": trees }))
            }),
        };
        kept.filter(|c| !c.is_null())
    }

    /// It isn't at any step now (not started yet, or its helper ended).
    /// Its last one stayed in the file, and a search started again showed
    /// a worker still waiting as the one furthest behind.
    pub fn away(&mut self) {
        for c in self.cursors_mut() {
            if let Some(c) = c.as_object_mut() {
                c.remove("step");
            }
        }
    }

    /// The step it says it's on (steps.rs's names).
    pub fn step(&self) -> Option<&str> {
        self.live()["step"].as_str()
    }
    /// What it's doing now: `seed`, `rescore`, `jewelry`, `pairs`,
    /// `triples` or `explore`.
    pub fn doing(&self) -> &str {
        self.live()["doing"].as_str().unwrap_or("seed")
    }

    /// While it searches whole passive trees: how many it has weighed by
    /// their passives' worths, and how many of those Path of Building
    /// worked out in full.
    pub fn trees(&self) -> Option<(u64, u64)> {
        if self.doing() != "trees" {
            return None;
        }
        let count = |k: &str| self.live()["trees"][k].as_f64().unwrap_or(0.0) as u64;
        Some((count("weighed"), count("worked")))
    }

    /// Combinations of its stage (of the current size) it has looked at,
    /// and how many there are for it (none while exploring: that never
    /// ends).
    pub fn progress(&self) -> Option<(u64, u64)> {
        // The trees come before (or between) the combinations: the counts
        // there are those the stages stopped at.
        if self.doing() == "trees" {
            return None;
        }
        let total = self.live()["total"].as_u64()?;
        Some((self.live()["done"].as_u64().unwrap_or(0), total))
    }
}

/// What came of keeping the search to one kind of change, since it was
/// last asked to.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FocusNote {
    /// The best score when it was asked for (none known yet: the first
    /// find says what the build had), and the best it found.
    #[serde(default)]
    pub from: Option<f64>,
    #[serde(default)]
    pub best: Option<f64>,
    /// When it last found something better (Unix seconds).
    #[serde(default)]
    pub last: Option<u64>,
    /// It ran out of things to try.
    #[serde(default)]
    pub over: bool,
}

impl FocusNote {
    /// What it gained, as a share of the score it started from.
    pub fn gain(&self) -> Option<f64> {
        let from = self.from.filter(|f| *f > 0.0)?;
        Some(self.best? / from - 1.0)
    }
}

/// Everything kept of one long search: its file in the app's cache.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LongState {
    #[serde(default)]
    pub version: u32,
    /// Its finds are known to keep the passives an off-hand needs
    /// ([`LongState::drop_refunds_of`]). Missing: a search kept from before
    /// 2026-12-26, whose finds may not.
    #[serde(default)]
    pub refunds_checked: bool,
    /// The build file searched.
    #[serde(default)]
    pub build: String,
    /// A hash of the build file's text when the search last started: a
    /// change means the finds are for an older build (they're tried again).
    #[serde(default)]
    pub build_hash: String,
    /// What was asked (goal, slots and budgets, what may change), so a
    /// resume asks the same; the prices are fetched afresh each run.
    #[serde(default)]
    pub ask: OptimizeRequest,
    /// The goal's label, for showing ("Poison DPS").
    #[serde(default)]
    pub goal_label: String,
    /// The build's numbers before any change.
    #[serde(default)]
    pub before: Option<Numbers>,
    /// The greedy optimizer's answer (the seed) of the latest run.
    #[serde(default)]
    pub seed: Option<Find>,
    /// The best ten distinct finds, best first.
    #[serde(default)]
    pub top: Vec<Find>,
    #[serde(default)]
    pub tally: Vec<TallyEntry>,
    /// Each worker's state, by its number.
    #[serde(default)]
    pub workers: BTreeMap<u32, WorkerState>,
    /// When it was first started (Unix seconds).
    #[serde(default)]
    pub started: u64,
    /// Seconds spent searching, every run added (not time stopped).
    #[serde(default)]
    pub seconds: f64,
    #[serde(default)]
    pub status: Status,
    #[serde(default)]
    pub error: Option<String>,
    /// When the app last heard from a worker (Unix seconds): a running
    /// status with an old heartbeat is a search whose program was ended
    /// (closed, the PC restarted).
    #[serde(default)]
    pub heartbeat: u64,
    /// Its process, while running (the window's Stop needs no more than
    /// the stop file; this is shown).
    #[serde(default)]
    pub pid: Option<u32>,
    /// PoB's count of the build's passive points not spent and spent, as
    /// the search last had it: points asked as "all of them" follow the
    /// build's new count when it changes (a level up), also across a stop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<[u32; 2]>,
    /// The finds of a build that changed since, waiting to be tried again
    /// on the new one; each goes once a worker has tried it. Kept on disk:
    /// they were only in the program's memory, so one that ended before it
    /// got to them (a crash, a Stop, the build changing again) lost them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retry: Vec<Find>,
    /// What holds the search up while it still runs, in words for the
    /// window ("waiting for free memory"). None: nothing does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<String>,
    /// The one kind of change it keeps to (steps.rs's groups; none: every
    /// kind), as Ches asked for (2026-12-24), and what came of each.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub foci: BTreeMap<String, FocusNote>,
    /// The best a focus left behind: what the whole search goes on from
    /// (it went on from the optimizer's own answer, so what the focus
    /// gained would have been lost to every build tried after it). Kept
    /// rather than looked up, as a better find can take its place on the
    /// list, and the next start would then begin from the worse answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<Find>,
    /// The program running it looks for a focus asked for. One started by
    /// an older version (it runs from its own copy, for days) doesn't, and
    /// the window then shows no buttons that would do nothing.
    #[serde(default)]
    pub takes_focus: bool,
}

/// How long without a word before a running search counts as ended.
///
/// The search says it lives every few seconds whatever its workers are at.
/// One started before 2026-12-24 says so only between steps, and a step
/// over whole passive trees took 223 s on Ches's PC: at two minutes the
/// window called his running search ended and offered to start it again.
pub const HEARTBEAT_STALE: u64 = 300;

impl LongState {
    pub fn new(build: String, build_hash: String, ask: OptimizeRequest, now: u64) -> LongState {
        LongState {
            version: VERSION,
            refunds_checked: true,
            build,
            build_hash,
            ask,
            started: now,
            heartbeat: now,
            ..LongState::default()
        }
    }

    /// The best score found (none yet: nothing found).
    pub fn best(&self) -> Option<f64> {
        self.top.first().map(|f| f.score)
    }

    /// Whether the process searching is alive, as far as the file says.
    pub fn alive(&self, now: u64) -> bool {
        matches!(self.status, Status::Running | Status::Paused)
            && now.saturating_sub(self.heartbeat) <= HEARTBEAT_STALE
    }

    /// Calculations all workers ran, every run added.
    pub fn tried(&self) -> u64 {
        self.workers.values().map(|w| w.tried).sum()
    }

    /// A worker's find, kept if it's among the best ten distinct builds
    /// (a find of a build kept already replaces it only when better), and
    /// added to the tally when it beats every find before it. True when
    /// it's a new best. The seed is kept apart (it's what finds are
    /// measured against) and goes in the tally as its first line.
    pub fn add_find(&mut self, mut find: Find, now: u64) -> bool {
        find.found_at = now;
        if let Some(before) = find.before.take() {
            self.before = Some(before);
        }
        find.start = find.start.or_else(|| self.start());
        if find.stage == "seed" {
            // Each run's seed is the same greedy answer (unless the build
            // or the prices changed): one tally line, the first time.
            let first = self.seed.is_none();
            self.seed = Some(find.clone());
            // Trees are found before the seed is in (driver.lua's
            // trees_first): those it beats aren't finds after all, and it
            // is a new best itself only if it beats them all.
            let best = self.best();
            // (No best is no tree to beat: on a build that changed, the
            // tally said "the build changed" and then nothing.)
            let led = best.is_none_or(|b| find.score > b + tie(b));
            self.top.retain(|f| f.score > find.score + tie(find.score));
            if first && led {
                self.push_tally(&find, now);
            }
            return false;
        }
        // Only what beats the optimizer's own answer is a find: the rest
        // (a combination that does less) would fill the list with builds
        // nobody wants (the first run on the fixture showed six of ten
        // below the seed).
        if self
            .seed
            .as_ref()
            .is_some_and(|s| find.score <= s.score + tie(s.score))
        {
            return false;
        }
        let new_best = self.best().is_none_or(|b| find.score > b + tie(b));
        if let Some(note) = self.foci.get_mut(&find.stage) {
            let from = *note.from.get_or_insert(find.start.unwrap_or(0.0));
            let had = note.best.unwrap_or(from);
            if find.score > had + tie(had) {
                (note.best, note.last) = (Some(find.score), Some(now));
            }
        }
        let key = find.key();
        if let Some(at) = self.top.iter().position(|f| f.key() == key) {
            if self.top[at].score >= find.score {
                return false;
            }
            self.top.remove(at);
        }
        if self.top.len() >= TOP && self.top.last().is_some_and(|f| f.score >= find.score) {
            return false;
        }
        if new_best {
            self.push_tally(&find, now);
        }
        let at = self
            .top
            .iter()
            .position(|f| f.score < find.score)
            .unwrap_or(self.top.len());
        self.top.insert(at, find);
        self.top.truncate(TOP);
        new_best
    }

    fn push_tally(&mut self, find: &Find, now: u64) {
        self.tally.push(TallyEntry {
            at: now,
            seconds: self.seconds,
            stage: find.stage.clone(),
            score: find.score,
            items: find.items(),
            note: None,
            start: find.start,
        });
    }

    /// The build changed since the finds were made (Ches levels up, takes
    /// passives, unlocks sockets while it runs, and the app imports the
    /// character): the finds are kept aside to be tried again on it (their
    /// combinations, returned), the best starts again, and the tally says
    /// so (its history stays: what beat what, then). The workers' places
    /// in the stages are kept, for the helper to go on from if its list of
    /// uniques is the same. After a change it seldom is: since 2026-12-20
    /// the list goes best first, by gains measured on the build, so the
    /// singles, pairs, threes and fours start again (an hour or two), on
    /// purpose: what was scored on the old build says little of this one.
    /// The exploring goes on where it was. What a cursor holds of the old build's
    /// scores (the best, the annealing's score) goes: they'd be measured
    /// against a build that's gone.
    ///
    /// Finds still waiting from the change before stay waiting. Finds of
    /// whole passive trees alone have no combination: their trees are in
    /// the workers' cursors, and tried again from there.
    pub fn build_changed(&mut self, hash: String, now: u64) -> Vec<Combo> {
        for f in std::mem::take(&mut self.top) {
            self.try_again(f);
        }
        self.seed = None;
        self.base = None;
        // The old build's; the first find on the new one brings its own.
        self.before = None;
        self.forget_scores();
        self.build_hash = hash;
        self.note(
            "Your build changed: what was found is tried again on it",
            now,
        );
        self.to_retry()
    }

    /// Drops the finds that refunded one of `held`: the build's passives a
    /// worn off-hand can't be held without. Until v0.1.240 the search took
    /// such a refund (Giant's Blood under two two-handers) for free, and the
    /// score it gave is of a build the game empties a hand of. Kept, it would
    /// stay the best for good, as no real build reaches it, and where the
    /// search starts from: a friend of Ches's was told to refund it
    /// (2026-12-26). Their combinations are tried again. How many went.
    ///
    /// Once per search (`refunds_checked`): later finds are made by the rule
    /// itself, and one that swapped the off-hand may have refunded the
    /// passive rightly. Dropping that too, this once, only costs a retry.
    pub fn drop_refunds_of(&mut self, held: &[u32], now: u64) -> usize {
        if std::mem::replace(&mut self.refunds_checked, true) {
            return 0;
        }
        let gone = |f: &Find| {
            held.iter().any(|id| {
                if f.tree_alloc.is_empty() {
                    // A find with no tree kept says it by its changes alone.
                    f.moves
                        .iter()
                        .any(|m| matches!(m.change, Change::Dealloc { node, .. } if node == *id))
                } else {
                    !f.tree_alloc.contains(id)
                }
            })
        };
        let mut dropped = 0;
        for f in std::mem::take(&mut self.top) {
            if gone(&f) {
                dropped += 1;
                self.try_again(f);
            } else {
                self.top.push(f);
            }
        }
        for start in [&mut self.seed, &mut self.base] {
            if start.as_ref().is_some_and(gone) {
                *start = None;
                dropped += 1;
            }
        }
        if dropped > 0 {
            // The workers measure against the best they had, gone with it.
            self.forget_scores();
            self.note(
                "Finds that refunded a passive your off-hand needs were dropped, and are worked out again",
                now,
            );
        }
        dropped
    }

    /// Puts a find among those to try again: its combination, if it has one.
    fn try_again(&mut self, f: Find) {
        if !f.combo.is_empty() && self.retry.iter().all(|w| w.combo != f.combo) {
            self.retry.push(f);
        }
        // As many as are ever kept: a build changing every half hour
        // before any is tried mustn't pile them up. The newest builds'
        // finds are the better guess, so the oldest go.
        let over = self.retry.len().saturating_sub(TOP);
        self.retry.drain(..over);
    }

    /// Forgets every score the workers and the focuses measure against, for
    /// when what was scored no longer stands. Where they are in the stages
    /// stays.
    fn forget_scores(&mut self) {
        for note in self.foci.values_mut() {
            (note.from, note.best) = (None, None);
        }
        for w in self.workers.values_mut() {
            for c in w.cursors_mut().filter_map(|c| c.as_object_mut()) {
                c.remove("best");
                c.remove("best_combo");
                c.remove("plain");
                c.remove("seed_score");
                c.remove("start_score");
                if let Some(a) = c.get_mut("anneal").and_then(|a| a.as_object_mut()) {
                    a.remove("score");
                }
            }
        }
    }

    /// A line in the tally that isn't a new best.
    fn note(&mut self, text: &str, now: u64) {
        self.tally.push(TallyEntry {
            at: now,
            seconds: self.seconds,
            stage: String::new(),
            score: 0.0,
            items: Vec::new(),
            note: Some(text.into()),
            start: None,
        });
    }

    /// Keeps the search to one kind of change from now on (none: every
    /// kind). `over`: the one it was at ran out of things to try.
    pub fn refocus(&mut self, to: Option<&str>, over: bool) {
        if let Some(was) = self.focus.take() {
            if let Some(note) = self.foci.get_mut(&was) {
                note.over = over;
            }
            // Only a focus's own find: the whole search's own are
            // combinations it tries around its start, not a new start.
            let best = self
                .top
                .first()
                .filter(|f| self.foci.contains_key(&f.stage));
            if let Some(best) = best
                && self.start_from().is_none_or(|s| best.score > s.score)
            {
                self.base = Some(best.clone());
            }
        }
        if let Some(to) = to {
            self.focus = Some(to.to_owned());
            let from = self.start_from().map(|f| f.score).or_else(|| self.start());
            self.foci.insert(
                to.to_owned(),
                FocusNote {
                    from,
                    ..FocusNote::default()
                },
            );
        }
    }

    /// The build a worker starts from (none: the build as it is): the best
    /// found so far when kept to one kind of change; else the optimizer's
    /// own answer, or what a focus made better than that.
    pub fn start_from(&self) -> Option<&Find> {
        let best = self.top.first().filter(|_| self.focus.is_some());
        let mut from: Option<&Find> = None;
        for f in [self.seed.as_ref(), self.base.as_ref(), best]
            .into_iter()
            .flatten()
        {
            if from.is_none_or(|had| f.score > had.score) {
                from = Some(f);
            }
        }
        from
    }

    /// What a worker is asked, but for its share of the work (`worker`,
    /// `workers`, `rescore`, `tick_seconds`).
    pub fn ask_of(&self, worker: u32) -> LongAsk {
        let from = self.start_from();
        let is_seed = from.map(|f| f.stage == "seed");
        LongAsk {
            worker,
            resume: self
                .workers
                .get(&worker)
                .and_then(|w| w.resume(self.focus.as_deref())),
            seed: from.map(LongSeed::of),
            focus: self.focus.clone(),
            from_find: is_seed == Some(false),
            base_combo: from.map(|f| f.combo.clone()).unwrap_or_default(),
            greedy: self.focus.is_none() && self.seed.is_none() && from.is_some(),
            ..LongAsk::default()
        }
    }

    /// The step the search is on: of the worker furthest behind, as the
    /// others are past it.
    pub fn step(&self) -> Option<&str> {
        let steps = crate::steps::long_steps(&self.ask);
        self.workers
            .values()
            .filter(|w| w.focus == self.focus)
            .filter_map(WorkerState::step)
            .min_by_key(|s| steps.iter().position(|x| x == s))
    }

    /// The combinations waiting to be tried again.
    pub fn to_retry(&self) -> Vec<Combo> {
        self.retry.iter().map(|f| f.combo.clone()).collect()
    }

    /// A worker tried an old find again: it waits no longer (if it's still
    /// good, the worker reported it as a find of this build).
    pub fn tried_again(&mut self, combo: &Combo) {
        self.retry.retain(|f| f.combo != *combo);
    }

    /// The score of the build as it stands, nothing changed: what every
    /// gain is told against. None before a worker has told it.
    pub fn start(&self) -> Option<f64> {
        self.workers
            .values()
            .flat_map(|w| std::iter::once(&w.cursor).chain(w.focused.values()))
            .find_map(|c| c["start_score"].as_f64())
            .or_else(|| self.seed.as_ref().and_then(|f| f.start))
            .or_else(|| self.top.iter().find_map(|f| f.start))
    }

    /// The build's own numbers to hold `find` against. Searches started
    /// from the window kept none until 2026-12-24, so theirs are worked
    /// back from the score, which is made of them (driver.lua's `score`):
    /// start * (goal / start)^share * (EHP / EHP before)^(1 - share). Only
    /// the goal and EHP can be had that way; EHP not at full DPS, where the
    /// score says nothing of it. None: not to be told (both weapon sets are
    /// more than one goal, and a goal that started at nothing is no
    /// measure).
    pub fn before_of(&self, find: &Find) -> Option<Numbers> {
        if self.before.is_some() {
            return self.before.clone();
        }
        let start = find.start.or_else(|| self.start())?;
        let after = find.after.as_ref()?;
        let no_goal = matches!(self.ask.goal.as_str(), "defence" | "both");
        if self.ask.weapon_sets.is_some() || no_goal || start <= 1e-3 || after.score <= 0.0 {
            return None;
        }
        let share = self.ask.dps_share();
        // The hair the helper leaves the goal at full EHP.
        let share = match self.ask.balance {
            Some(_) => share.max(0.002),
            None => share,
        };
        // Nor with life recovery in EHP's side of the score: how much of it
        // was EHP can't be told. (Only a kept search that lost its
        // `before`: those that count recovery all keep it.)
        let told = share < 0.999 && self.ask.recovery_counted().is_none();
        let ehp = after.ehp.filter(|_| told).and_then(|ehp| {
            let goal_side = start * (after.score / start).powf(share);
            let gain = (find.score / goal_side).powf(1.0 / (1.0 - share));
            (gain.is_finite() && gain > 0.0).then_some(ehp / gain)
        });
        Some(Numbers {
            score: start,
            ehp,
            ..Numbers::default()
        })
    }

    /// A score's gain over the build as it stands ("+12.3%"). One measure
    /// for all a search shows, the optimizer's answer included: two of
    /// them (the build until that answer was in, then the answer) made the
    /// same find read as a gain and then as a loss.
    pub fn gain_text(&self, score: f64) -> Option<String> {
        percent_over(score, self.start()?)
    }

    /// A find's gain over the optimizer's own answer: what the days of
    /// searching added. None until that answer is in.
    pub fn gain_over_answer(&self, score: f64) -> Option<String> {
        percent_over(score, self.seed.as_ref()?.score)
    }
}

/// "+12.3%"; none over nothing.
fn percent_over(score: f64, base: f64) -> Option<String> {
    (base.abs() > 1e-12).then(|| format!("{:+.1}%", (score / base - 1.0) * 100.0))
}

/// What of a build's file says which build it is, for telling a changed
/// build: its text without what PoB or an import rewrites while the
/// character stays the same (PoB's sidebar numbers, `<PlayerStat>`, saved
/// with each save; the import's `<Import>` line; the notes). The app
/// imports the character every 15 minutes by default, and a search that
/// started over on every import would never get past its first stage.
pub fn build_fingerprint(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut in_notes = false;
    for line in xml.lines() {
        let t = line.trim_start();
        if in_notes {
            if t.contains("</Notes>") {
                in_notes = false;
            }
            continue;
        }
        if t.starts_with("<Notes") {
            in_notes = !t.contains("</Notes>") && !t.ends_with("/>");
            continue;
        }
        if t.starts_with("<PlayerStat") || t.starts_with("<Import") {
            continue;
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

/// A difference too small to call better (as driver.lua's `better`).
fn tie(score: f64) -> f64 {
    1e-9 * score.abs().max(1.0)
}

/// What's asked of a worker, sent as the request's `long` (driver.lua).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LongAsk {
    pub worker: u32,
    pub workers: u32,
    /// Its cursor from the last run (none: from the start).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume: Option<serde_json::Value>,
    /// Combinations to try first (the finds of a build that changed).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rescore: Vec<Combo>,
    /// CPU seconds between its ticks (none: the driver's 10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick_seconds: Option<f64>,
    /// The seed found already (by another worker, or a run before on the
    /// same build): put in as it is instead of the greedy search run again
    /// (an hour on Ches's full set-up, and every worker ran it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<LongSeed>,
    /// The one kind of change to keep to (steps.rs's groups).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<String>,
    /// `seed` is a find gone on from, not the optimizer's own answer; the
    /// uniques it's a combination of; and whether that answer is still to
    /// be worked out (from there).
    #[serde(default)]
    pub from_find: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub base_combo: Combo,
    #[serde(default)]
    pub greedy: bool,
}

/// A seed for a worker to put in (see [`LongAsk::seed`]): its edits, as
/// "Put in plan" makes them (the tree as one edit, then the rest), and
/// its moves, which the finds' plans start from.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LongSeed {
    pub changes: Vec<crate::pob::Change>,
    pub moves: Vec<Move>,
}

impl LongSeed {
    /// The seed found. One that changes nothing is a seed like any other:
    /// it says the greedy search found nothing better, so no worker need
    /// run it again. (None was made of it until 2026-12-24, and the
    /// workers waiting for the first one's seed never started.)
    pub fn of(seed: &Find) -> LongSeed {
        LongSeed {
            changes: seed.info().changes(),
            moves: seed.moves.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pob::Change;

    /// A find whose numbers PoB couldn't put a figure on: the helper's
    /// JSON writes an infinite or NaN number (a 0/0 in PoB's output) as
    /// null. Ches's overnight run (2026-12-20) lost finds to "invalid
    /// type: null, expected f64": the find is kept, its unknown numbers
    /// read as 0 (they're only shown).
    #[test]
    fn a_find_with_numbers_pob_couldnt_figure_still_reads() {
        let find: Find = serde_json::from_value(serde_json::json!({
            "combo": {"Belt": "Ryslatha's Coil, Ornate Belt"},
            "stage": "jewelry",
            "score": 1234.5,
            "after": {"score": null, "dps": null, "mana_seconds": null},
            "moves": [{
                "kind": "item", "text": "Ryslatha's Coil in Belt",
                "change": {"kind": "dealloc", "node": 1},
                "gain": "+1%", "score_after": null
            }],
        }))
        .unwrap();
        assert_eq!(find.score, 1234.5);
        assert_eq!(find.after.unwrap().score, 0.0);
        assert_eq!(find.moves[0].score_after, 0.0);
    }

    fn item_move(text: &str) -> Move {
        Move {
            kind: "item".into(),
            text: text.into(),
            change: Change::Dealloc { node: 1 },
            skill: None,
            gain: "+1%".into(),
            sides: None,
            score_after: 0.0,
            price: None,
            net: None,
            way: Vec::new(),
            wanted: false,
            switched: false,
            rare: None,
            trade_ref: None,
            listing: None,
            lines: Vec::new(),
            tip: Vec::new(),
            item_text: None,
        }
    }

    fn find(stage: &str, score: f64, items: &[&str]) -> Find {
        Find {
            before: None,
            combo: items
                .iter()
                .enumerate()
                .map(|(i, n)| (format!("Slot {i}"), (*n).to_owned()))
                .collect(),
            stage: stage.into(),
            score,
            worker: 0,
            after: None,
            moves: items.iter().map(|t| item_move(t)).collect(),
            tried: 0,
            tree_alloc: Vec::new(),
            tree_chosen: BTreeMap::new(),
            tree_weapon_sets: None,
            found_at: 0,
            start: None,
        }
    }

    fn state() -> LongState {
        LongState::new("b.xml".into(), "h".into(), OptimizeRequest::default(), 100)
    }

    /// A search kept from before the off-hand rule: what refunded Giant's
    /// Blood goes, from the list and from where the search starts, and so do
    /// the scores the workers would hold everything else to.
    #[test]
    fn finds_that_refunded_what_the_off_hand_needs_are_dropped() {
        const HELD: u32 = 7;
        let with = |mut f: Find, tree: &[u32]| {
            f.tree_alloc = tree.to_vec();
            f
        };
        let mut s = state();
        s.workers.entry(0).or_default().at(
            None,
            serde_json::json!({"stage": "trees", "best": 200.0, "seed_score": 180.0,
                "trees": {"round": 2}}),
        );
        s.add_find(with(find("seed", 180.0, &[]), &[1, 2]), 1);
        s.add_find(with(find("trees", 200.0, &[]), &[1, 3]), 2);
        s.add_find(with(find("pairs", 190.0, &["Ring A"]), &[1, 2]), 3);
        s.add_find(with(find("pairs", 185.0, &["Ring B"]), &[1, HELD]), 4);
        let before = s.clone();
        // A search of this version has nothing to drop.
        assert_eq!(s.drop_refunds_of(&[HELD], 5), 0);
        assert_eq!(s, before);
        // One of an older version: its file doesn't say.
        s.refunds_checked = false;
        assert_eq!(s.drop_refunds_of(&[HELD], 5), 3);
        assert_eq!(s.best(), Some(185.0));
        assert!(s.seed.is_none());
        assert_eq!(s.to_retry().len(), 1, "Ring A's combination again");
        let cursor = s.workers[&0].cursor.as_object().unwrap();
        assert!(!cursor.contains_key("best") && !cursor.contains_key("seed_score"));
        assert_eq!(cursor["trees"]["round"], 2);
        assert!(s.tally.last().unwrap().note.is_some());
        // Once: and a build that needs no such passive loses nothing.
        assert_eq!(s.drop_refunds_of(&[HELD], 6), 0);
        let mut s = before;
        s.refunds_checked = false;
        assert_eq!(s.drop_refunds_of(&[], 5), 0);
        assert_eq!(s.best(), Some(200.0));
        assert!(s.seed.is_some());
    }

    /// Kept to the passives, then to every kind again (Ches, 2026-12-24):
    /// each start is the best build so far, and what the passives gained
    /// is where the whole search goes on from, also once it has found
    /// better elsewhere.
    #[test]
    fn a_focus_goes_on_from_the_best_and_leaves_its_best_behind() {
        let mut s = state();
        s.workers.entry(0).or_default().at(
            None,
            serde_json::json!({"stage": "pairs", "step": "pairs", "start_score": 100.0,
                "trees": {"round": 2}}),
        );
        s.add_find(find("seed", 120.0, &[]), 1);
        s.add_find(find("pairs", 150.0, &["Ring A"]), 2);
        // The whole search starts from the optimizer's answer, as ever.
        let ask = s.ask_of(0);
        assert!(!ask.from_find && !ask.greedy && ask.focus.is_none());
        assert_eq!(s.start_from().unwrap().score, 120.0);
        assert_eq!(s.step(), Some("pairs"));

        s.refocus(Some("passives"), false);
        let ask = s.ask_of(0);
        assert_eq!(ask.focus.as_deref(), Some("passives"));
        assert!(ask.from_find && !ask.greedy);
        assert_eq!(ask.base_combo["Slot 0"], "Ring A");
        // Its first time: the trees found so far, not the pairs' place.
        assert_eq!(ask.resume, Some(serde_json::json!({"trees": {"round": 2}})));
        // The worker isn't heard from yet: no step of the search before.
        assert_eq!(s.step(), None);
        s.add_find(find("passives", 165.0, &["Ring A"]), 50);
        let note = &s.foci["passives"];
        assert!((note.gain().unwrap() - 0.1).abs() < 1e-9);
        assert_eq!(note.last, Some(50));
        s.workers.get_mut(&0).unwrap().at(
            Some("passives"),
            serde_json::json!({"step": "passives", "doing": "trees", "trees": {"weighed": 9.0}}),
        );
        assert_eq!(s.step(), Some("passives"));
        assert_eq!(s.workers[&0].trees(), Some((9, 0)));

        s.refocus(None, true);
        assert!(s.foci["passives"].over);
        s.add_find(find("triples", 200.0, &["Ring B"]), 60);
        assert_eq!(s.start_from().unwrap().score, 165.0);
        let ask = s.ask_of(0);
        assert!(ask.from_find && ask.focus.is_none() && !ask.greedy);
        // Back where the whole search was.
        assert_eq!(ask.resume.unwrap()["stage"], "pairs");

        // Read back as kept.
        let back: LongState = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);

        // Another build: nothing of the old one to start from.
        s.build_changed("h2".into(), 70);
        assert!(s.start_from().is_none());
        assert_eq!(s.foci["passives"].gain(), None);
    }

    /// Asked for before the optimizer's own answer was in: that answer is
    /// then worked out from what the focus found.
    #[test]
    fn a_focus_before_the_seed_starts_the_seed_from_its_best() {
        let mut s = state();
        s.refocus(Some("gear"), false);
        assert!(s.start_from().is_none());
        let mut first = find("gear", 130.0, &["Ring A"]);
        first.start = Some(100.0);
        s.add_find(first, 5);
        assert!((s.foci["gear"].gain().unwrap() - 0.3).abs() < 1e-9);
        s.refocus(None, false);
        let ask = s.ask_of(0);
        assert!(ask.greedy && ask.from_find && ask.seed.is_some());
        s.add_find(find("seed", 140.0, &["Ring A"]), 9);
        let ask = s.ask_of(1);
        assert!(!ask.greedy && !ask.from_find);
    }

    /// The build's own DPS and EHP: as the helper told them, or worked back
    /// from the score for a search that kept none (Ches's own, 2026-12-24:
    /// its finds showed the score alone).
    #[test]
    fn a_find_is_held_against_the_builds_own_numbers() {
        let ask = OptimizeRequest {
            goal: "PoisonDPS".into(),
            balance: Some(0.75),
            ..OptimizeRequest::default()
        };
        let mut s = LongState::new("b.xml".into(), "h".into(), ask, 1);
        let n = |score: f64, ehp: f64| Numbers {
            score,
            ehp: Some(ehp),
            ..Numbers::default()
        };
        // Up 40% in DPS, down 10% in EHP.
        let mut f = find(
            "pairs",
            1000.0 * 1.4_f64.powf(0.75) * 0.9_f64.powf(0.25),
            &["A"],
        );
        f.after = Some(n(1400.0, 18_000.0));
        f.start = Some(1000.0);
        let before = s.before_of(&f).unwrap();
        assert_eq!(before.score, 1000.0);
        assert!((before.ehp.unwrap() - 20_000.0).abs() < 1e-6, "{before:?}");
        // At full DPS the score can't say what EHP was.
        s.ask.balance = Some(1.0);
        assert_eq!(s.before_of(&f).unwrap().ehp, None);
        // Told with a find: kept once, for all of them.
        f.before = Some(n(1000.0, 20_500.0));
        s.add_find(f.clone(), 5);
        assert_eq!(s.top[0].before, None);
        assert_eq!(s.before_of(&s.top[0]).unwrap().ehp, Some(20_500.0));
        // Another build: not held against the last one's.
        s.build_changed("h2".into(), 6);
        assert_eq!(s.before, None);
    }

    /// The seed is kept apart, as the tally's first line; a find beating
    /// it is a new best, one that doesn't beat the best is kept in the top
    /// but not in the tally, and one below the seed isn't kept.
    #[test]
    fn the_seed_starts_the_tally_and_only_new_bests_join_it() {
        let mut s = state();
        assert!(!s.add_find(find("seed", 100.0, &["A in Ring 1"]), 1));
        assert_eq!(s.tally.len(), 1);
        assert!(s.top.is_empty());
        // Worse than the seed: not kept at all.
        assert!(!s.add_find(find("pairs", 90.0, &["B in Helmet"]), 2));
        assert_eq!(s.tally.len(), 1);
        assert!(s.top.is_empty());
        assert!(s.add_find(find("pairs", 120.0, &["C in Gloves"]), 3));
        assert!(!s.add_find(find("pairs", 110.0, &["D in Boots"]), 4));
        assert!(s.add_find(find("explore", 130.0, &["E in Belt"]), 5));
        let scores: Vec<f64> = s.tally.iter().map(|t| t.score).collect();
        assert_eq!(scores, vec![100.0, 120.0, 130.0]);
        assert_eq!(s.tally[2].items, vec!["E in Belt".to_owned()]);
        assert_eq!(s.best(), Some(130.0));
        assert_eq!(s.gain_over_answer(130.0).as_deref(), Some("+30.0%"));
        // Nobody told the build's own score: no gain over it.
        assert_eq!(s.gain_text(130.0), None);
        // A second run's seed (the same answer) adds no line.
        s.add_find(find("seed", 100.0, &["A in Ring 1"]), 6);
        assert_eq!(s.tally.len(), 3);
    }

    /// Trees found before the seed is in: the seed drops those it beats,
    /// and joins the tally only if it beats them all. Every gain is told
    /// against the build as it stood, so a line already in the tally reads
    /// the same whatever comes after it (Ches's card, 2026-12-24: "+57.8%"
    /// became "-78.6%").
    #[test]
    fn a_gain_told_once_stays_as_told() {
        let worker = |start: f64| WorkerState {
            cursor: serde_json::json!({ "doing": "trees", "start_score": start }),
            tried: 1,
            ..WorkerState::default()
        };
        let mut s = state();
        assert_eq!(s.start(), None);
        s.workers.insert(0, worker(100.0));
        assert!(s.add_find(find("trees", 150.0, &[]), 1));
        assert_eq!(s.gain_text(150.0).as_deref(), Some("+50.0%"));
        assert_eq!(s.gain_over_answer(150.0), None);
        // A seed below them: they stay, and it's no new best.
        let mut low = s.clone();
        low.add_find(find("seed", 120.0, &[]), 2);
        assert_eq!((low.top.len(), low.tally.len()), (1, 1));
        assert_eq!(low.gain_over_answer(150.0).as_deref(), Some("+25.0%"));
        // A seed above them: they go, and it is one.
        s.add_find(find("seed", 700.0, &[]), 2);
        assert_eq!((s.top.len(), s.tally.len()), (0, 2));
        let gains = |s: &LongState| {
            s.tally
                .iter()
                .map(TallyEntry::gain_text)
                .collect::<Vec<_>>()
        };
        let told = [Some("+50.0%".to_owned()), Some("+600.0%".to_owned())];
        assert_eq!(gains(&s), told);
        // The build changed: its start goes with the old numbers, the
        // tally's lines keep theirs.
        s.build_changed("h2".into(), 3);
        assert_eq!(s.start(), None);
        s.workers.insert(0, worker(200.0));
        assert_eq!(gains(&s)[..2], told);
        // A line kept from before the build's score was: no figure.
        s.tally[0].start = None;
        assert_eq!(s.tally[0].gain_text(), None);
    }

    /// Ten at most, best first, one per set of items (the better kept).
    #[test]
    fn the_top_keeps_ten_distinct_finds_best_first() {
        let mut s = state();
        for i in 0..15 {
            s.add_find(
                find("pairs", f64::from(i), &[&format!("U{i} in Helmet")]),
                1,
            );
        }
        assert_eq!(s.top.len(), TOP);
        assert_eq!(s.top[0].score, 14.0);
        assert_eq!(s.top[9].score, 5.0);
        // The same items again, worse: ignored; better: replaces.
        assert!(!s.add_find(find("explore", 13.5, &["U14 in Helmet"]), 2));
        assert_eq!(s.top[0].score, 14.0);
        s.add_find(find("explore", 20.0, &["U6 in Helmet"]), 2);
        assert_eq!(s.top[0].score, 20.0);
        assert_eq!(
            s.top.iter().filter(|f| f.key() == "U6 in Helmet").count(),
            1
        );
        assert_eq!(s.top.len(), TOP);
        // Below the tenth: not kept.
        assert!(!s.add_find(find("pairs", 1.0, &["Z in Boots"]), 3));
        assert!(s.top.iter().all(|f| f.key() != "Z in Boots"));
    }

    /// A changed build: the finds' combinations come back to be tried
    /// again, the tally keeps its history with a note, the workers keep
    /// their places.
    #[test]
    fn a_changed_build_sends_the_finds_back_to_be_tried() {
        let mut s = state();
        s.add_find(find("seed", 100.0, &[]), 1);
        s.add_find(find("pairs", 120.0, &["C in Gloves"]), 2);
        s.workers.insert(
            0,
            WorkerState {
                cursor: serde_json::json!({
                    "stage": "triples", "counter": 40, "best": 120.0,
                    "best_combo": {"Gloves": "C"}, "anneal": {"score": 3.0, "temp": 0.01},
                }),
                tried: 9,
                ..WorkerState::default()
            },
        );
        let combos = s.build_changed("h2".into(), 3);
        assert_eq!(combos.len(), 1);
        assert!(s.top.is_empty() && s.seed.is_none());
        // Its place kept, the old build's scores gone.
        let c = &s.workers[&0].cursor;
        assert_eq!(c["stage"], "triples");
        assert_eq!(c["counter"], 40);
        assert!(c.get("best").is_none() && c.get("best_combo").is_none());
        assert!(c["anneal"].get("score").is_none());
        assert_eq!(c["anneal"]["temp"], 0.01);
        assert_eq!(s.tally.len(), 3);
        assert!(s.tally[2].note.is_some());
        assert_eq!(s.build_hash, "h2");
    }

    /// The build changing again before the old finds were tried on it (a
    /// slow set-up, Ches's crash of 2026-12-24) loses none of them.
    #[test]
    fn finds_waiting_to_be_tried_again_survive_another_change() {
        let mut s = state();
        s.add_find(find("seed", 100.0, &[]), 1);
        s.add_find(find("pairs", 120.0, &["C in Gloves"]), 2);
        assert_eq!(s.build_changed("h2".into(), 3).len(), 1);
        assert_eq!(s.build_changed("h3".into(), 4).len(), 1);
        // The program ended there: they're in the file it left.
        let text = serde_json::to_string(&s).unwrap();
        let mut back: LongState = serde_json::from_str(&text).unwrap();
        let waiting = back.to_retry();
        assert_eq!(waiting.len(), 1);
        // Tried again: it waits no longer.
        back.tried_again(&waiting[0]);
        assert!(back.to_retry().is_empty());
    }

    /// The optimizer's answer on a build that changed is a line of the
    /// tally too: Ches's card went from "the build changed" to nothing.
    #[test]
    fn the_optimizers_answer_after_a_change_joins_the_tally() {
        let mut s = state();
        s.add_find(find("trees", 120.0, &[]), 1);
        s.build_changed("h2".into(), 2);
        s.add_find(find("seed", 200.0, &[]), 3);
        assert_eq!(s.tally.last().unwrap().stage, "seed");
    }

    /// A save that only rewrites PoB's sidebar numbers, the import's line
    /// or the notes is the same build; a level or a passive isn't.
    #[test]
    fn a_resave_is_the_same_build_a_level_up_isnt() {
        let xml = "<PathOfBuilding2>\n\t<Build level=\"45\">\n\t\t<PlayerStat stat=\"Life\" value=\"1\"/>\n\t</Build>\n\t<Import lastCharacterHash=\"a\"/>\n\t<Notes>\nhi\n\t</Notes>\n\t<Spec nodes=\"1,2\"/>\n</PathOfBuilding2>\n";
        let resaved = xml
            .replace("value=\"1\"", "value=\"2\"")
            .replace("lastCharacterHash=\"a\"", "lastCharacterHash=\"b\"")
            .replace("hi", "notes");
        assert_eq!(build_fingerprint(xml), build_fingerprint(&resaved));
        let levelled = xml.replace("level=\"45\"", "level=\"46\"");
        assert_ne!(build_fingerprint(xml), build_fingerprint(&levelled));
        let passive = xml.replace("1,2", "1,2,3");
        assert_ne!(build_fingerprint(xml), build_fingerprint(&passive));
    }

    /// Kept on disk and read back the same; a running search with an old
    /// heartbeat isn't alive.
    #[test]
    fn it_reads_back_as_written() {
        let mut s = state();
        s.add_find(find("seed", 100.0, &[]), 1);
        s.add_find(find("jewelry", 110.0, &["A in Ring 1", "B in Amulet"]), 2);
        s.workers.insert(
            1,
            WorkerState {
                cursor: serde_json::json!({ "doing": "pairs", "done": 7, "total": 70 }),
                tried: 5,
                ..WorkerState::default()
            },
        );
        let text = serde_json::to_string(&s).unwrap();
        let back: LongState = serde_json::from_str(&text).unwrap();
        assert_eq!(back, s);
        assert_eq!(back.workers[&1].doing(), "pairs");
        assert_eq!(back.workers[&1].progress(), Some((7, 70)));
        assert!(back.alive(100 + HEARTBEAT_STALE));
        assert!(!back.alive(101 + HEARTBEAT_STALE));
    }

    /// While whole passive trees are searched, the worker says how many,
    /// not the combinations' counts it will go on from.
    #[test]
    fn a_worker_on_passive_trees_says_how_many() {
        let w = WorkerState {
            cursor: serde_json::json!({
                "doing": "trees", "stage": "pairs", "done": 7, "total": 70,
                "trees": {"weighed": 12000, "worked": 40, "round": 2},
            }),
            tried: 5,
            ..WorkerState::default()
        };
        assert_eq!(w.trees(), Some((12000, 40)));
        assert_eq!(w.progress(), None);
        let w = WorkerState {
            cursor: serde_json::json!({"doing": "pairs", "done": 7, "total": 70}),
            tried: 5,
            ..WorkerState::default()
        };
        assert_eq!(w.trees(), None);
        assert_eq!(w.progress(), Some((7, 70)));
    }

    /// A find with passives of one weapon set goes in the plan with them:
    /// before, they went in as shared passives.
    #[test]
    fn a_finds_weapon_set_passives_reach_the_plan() {
        let mut f = find("trees", 1.0, &[]);
        f.moves = vec![item_move("Refund Hale")];
        f.tree_alloc = vec![2, 3];
        f.tree_weapon_sets = Some(BTreeMap::from([("3".to_owned(), 2)]));
        let Change::SetTree { weapon_sets, .. } = &f.info().changes()[0] else {
            panic!("the tree goes in first")
        };
        assert_eq!(weapon_sets.as_ref().unwrap()["3"], 2);
    }

    /// The helper's find, as driver.lua writes it, reads.
    #[test]
    fn a_find_from_the_helper_reads() {
        let line = r#"{"combo":{"Ring 1":"Andvarius, Gold Ring"},"stage":"jewelry","score":12.5,
            "worker":0,"after":{"score":12.5},"moves":[],"tried":40,"tree_alloc":[1,2],
            "tree_chosen":{}}"#;
        // tree_alloc_facts marks `chosen` an object, so an empty one comes
        // as {} (dkjson writes an unmarked empty table as []).
        let f: Find = serde_json::from_str(line).unwrap();
        assert_eq!(f.combo["Ring 1"], "Andvarius, Gold Ring");
        assert_eq!(f.tree_alloc, vec![1, 2]);
    }
}
