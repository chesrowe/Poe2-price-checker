//! The passive tree window: Path of Building's tree for the character
//! being played. PoB (in the `pob-calc` helper) lays the tree out (every
//! passive and link, `pricer_core::pob_tree`) and says what the build
//! allocates; the window draws it, pans (drag) and zooms (wheel), finds
//! passives by name or line, and shows PoB's own tooltip for the passive
//! under the pointer (what taking it, and the passives on the way, would
//! change), with that path lit. A click allocates (or takes back) a
//! passive as PoB's tree does, kept as the build's plan until saved or
//! dropped, so every PoB number in the app shows it first. "Send to
//! in-game planner" writes the build with that plan for the game's own
//! Build Planner, as the Build window's button does: here too because
//! this is where the plan is made (Ches, 2026-12-23, looked for it here).
//!
//! Beside the tree, Next passives: PoB's gain for each passive within a
//! few points, best per point first (`pricer_core::passives`), the same
//! numbers node power colours the tree by; a row shows its passive on the
//! tree, or plans it.
//!
//! The window asks; the app does: [`Tree::take_asks`] are the helper's
//! jobs, [`Tree::take_edits`] the plan's changes, and the answers come
//! back through [`Tree::answered`] and [`Tree::edit_answered`].

use std::collections::{BTreeMap, HashMap, HashSet};

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use pricer_core::passives::{self, OwnGain, PassivesInfo, RankBy, SmallRotation};
use pricer_core::pob::Change;
use pricer_core::pob_tree::{NodeTip, Sprite, TreeAlloc, TreeLayout, TreeNode, arc_points};
use serde_json::{Value, json};

use super::panel::{BAD, MUTED, RISING};
use crate::build_asks::{About, Came, Hovers, Queue, answer_of};
use crate::pob_calc::{TraderAnswer, TraderAsk};

pub const WINDOW_TITLE: &str = "Passive tree";

/// The bit set in the id of this window's helper jobs (with
/// [`crate::pob_calc::TRADER`], so none replaces another's).
pub const TREE: u64 = 1 << 53;

/// What attribute passives give, as PoB's hotkeys pick it.
const ATTRIBUTES: [&str; 3] = ["Strength", "Dexterity", "Intelligence"];

/// PoB's node power on the tree: each passive within a few points
/// coloured by what it adds itself, so the glow is on the passives that
/// give it, small ones too. (The Next passives list ranks what a point
/// buys, the way to a passive counted.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Power {
    Off,
    Dps,
    Ehp,
    /// The build's kept skill rotation's DPS (Ches, 2026-12-20): what the
    /// rotation plays out (Ambushing, crit recently, Necrotic...) that
    /// PoB's own DPS only has ticks for.
    Rotation,
}

impl Power {
    fn label(self) -> &'static str {
        match self {
            Power::Off => "Off",
            Power::Dps => "DPS",
            Power::Ehp => "Effective HP",
            Power::Rotation => "Rotation DPS",
        }
    }
}

/// A notable's name, a keystone's, in the Next passives list.
const NOTABLE: Color32 = Color32::from_rgb(232, 220, 120);
const KEYSTONE: Color32 = Color32::from_rgb(200, 120, 60);

/// The most passives the Next passives list shows.
const LISTED: usize = 60;

/// The Next passives list's width beside the tree.
const LIST_WIDTH: f32 = 300.0;

/// The Next passives list's choices.
struct Next {
    /// Shown beside the tree.
    shown: bool,
    by: RankBy,
    /// Small passives listed too.
    small: bool,
    /// How many points away to look.
    depth: u32,
    /// The config's choice taken in, once.
    configured: bool,
    /// A new choice of what to rank by, for the app to keep
    /// (`passives_rank`).
    keep_rank: Option<String>,
    /// Which of the build's skill rotations ranks them (and colours the
    /// tree by Power "Rotation DPS"), by name; empty: the Skill rotation
    /// window's picked one. Ches (2026-12-21) found no way to choose it
    /// here: the list silently followed that window's pick, so a renamed
    /// or newly added rotation there changed what this ranked by. He
    /// chose a picker beside Rank by over folding rotations into "PoB's
    /// numbers for" (that one is the app-wide main skill, which a
    /// rotation doesn't use: each step has its own skill).
    rotation: String,
    /// A new rotation picked, for the app to keep (`passives_rotation`).
    keep_rotation: Option<String>,
}

/// What a click in the Next passives list asks.
enum Pick {
    Show(u32),
    Plan(u32),
}

/// Where the tree is looked at: the tree point at the canvas's middle,
/// and screen points per tree unit.
#[derive(Debug, Clone, Copy, PartialEq)]
struct View {
    centre: [f32; 2],
    zoom: f32,
}

/// Another tree shown in place of the build's (the build optimizer's
/// result): nothing in it is planned or saved.
pub struct Preview {
    /// The passives it has allocated.
    pub alloc: HashSet<u32>,
    /// What it is, for the line above the tree.
    pub what: String,
    /// The view was brought to its changes (done once, when first shown).
    pub fitted: bool,
    /// The whole result, for "Send to in-game planner" (or why it can't
    /// be): the button sends what's on screen, never the build's own tree
    /// from under it.
    pub send: Result<crate::pob_calc::PlannerBuild, String>,
}

/// The character's import, as the window shows it (filled in by the app
/// before each frame: the importer is shared with the panel and Settings).
#[derive(Default)]
pub struct Import {
    /// Signed in to GGG: the button imports; else it opens the Settings,
    /// where the sign-in is.
    pub signed_in: bool,
    /// An import (or a sign-in) is running, asked here or not.
    pub busy: bool,
    /// The importer's last word: what was imported and when, or why not.
    pub status: String,
}

/// The re-import button's words. Each says what the press will do, so
/// neither a needed sign-in nor a lost plan comes as a surprise.
fn import_label(signed_in: bool, planned: bool) -> &'static str {
    match (signed_in, planned) {
        (false, _) => "Sign in to re-import",
        // The plan was made on the passives the build's file had. Kept, it
        // would go on hiding the ones just imported, and saving it is
        // refused once the file has changed: so it goes first.
        (true, true) => "Drop plan and re-import",
        (true, false) => "Re-import character",
    }
}

/// The re-import button (Ches, 2026-12-22: four points spent in game
/// weren't on the tree). The import that runs by itself only looks at the
/// clock when an item is priced, and waits while there's a plan, so the
/// tree can be behind with nothing here to say so or put it right.
/// True when pressed.
fn import_button(ui: &mut Ui, import: &Import, planned: bool) -> bool {
    if import.busy {
        ui.spinner();
        ui.label(RichText::new("Importing...").small().color(MUTED));
        return false;
    }
    ui.small_button(import_label(import.signed_in, planned))
        .on_hover_text(if import.signed_in {
            "Bring in the passives you've spent in game, with your items and skills, from \
             your GGG account"
        } else {
            "Opens the Settings: sign in to GGG there (Character import) first"
        })
        .clicked()
}

/// How the re-import asked for here went, under the button.
fn import_result(ui: &mut Ui, import: &Import) {
    if import.busy || import.status.is_empty() {
        return;
    }
    if import.status.starts_with("Imported") {
        ui.label(RichText::new(&import.status).small().color(MUTED));
        // GGG's account API gives the character as last saved, which lags
        // the game (seen 2026-12-16 with a gem just put on). Without this
        // a second press looks like a broken button.
        ui.label(
            RichText::new(
                "Points still missing? GGG's copy can lag behind the game: change zone, then \
                 re-import.",
            )
            .small()
            .color(MUTED),
        );
    } else {
        ui.colored_label(BAD, &import.status);
    }
}

pub struct Tree {
    pub open: bool,
    /// The character's import: what the button shows.
    pub import: Import,
    /// Re-import was pressed, for the app to do.
    want_import: bool,
    /// Pressed with a plan on the build: the import goes once PoB says the
    /// plan is dropped (before that it would still cover the new points).
    import_after_drop: bool,
    /// Pressed since the window opened: only then is the outcome shown,
    /// so the imports that run by themselves add no lines here.
    import_asked: bool,
    /// The tree shown instead of the build's, if any.
    pub preview: Option<Preview>,
    layout: Option<Result<TreeLayout, String>>,
    about: About<TreeAlloc>,
    /// The layout and the allocation being worked out.
    asking_layout: Option<u64>,
    queue: Queue,
    /// PoB's tooltips by passive.
    tips: Hovers<u32, NodeTip>,
    /// What the tooltips known were worked out for: the skill rotation's
    /// name when the tree is ranked by one ([`Tree::tip_rotation`]).
    tips_for: Option<String>,
    /// The rotations kept so far (`RotationWindow::kept_times`), and
    /// whether one was kept since the numbers here were asked.
    rotations_kept: u64,
    rotations_stale: bool,
    /// The plan's changes (and its Save, Drop, Undo, Redo), for the app to send.
    edits: Vec<TraderAsk>,
    /// Sent and not yet answered.
    pub editing: usize,
    /// The last change PoB refused.
    pub failed: Option<String>,
    /// The in-game planner's file being written, and what came of it (the
    /// line to show: where it went, or why it didn't).
    asking_planner: Option<u64>,
    planner: Option<Result<String, String>>,
    pub problem: Option<String>,
    skill: Option<String>,
    pub picked_skill: Option<String>,
    pub whose: Option<String>,
    pub mismatch: Option<String>,
    /// The find box, and what attribute passives allocated give.
    find: String,
    attribute: usize,
    view: Option<View>,
    /// Node power: shown for what, PoB's numbers, being worked out.
    power: Power,
    power_info: Option<Result<PassivesInfo, String>>,
    asking_power: Option<u64>,
    /// When it was asked: how long PoB has been at it, shown.
    asked_power: Option<std::time::Instant>,
    /// The window was closed with Next passives not worked out yet: they
    /// are worked out all the same, for when it is opened again (Ches,
    /// 2026-12-23: by a skill rotation it takes a while, and he plays on
    /// meanwhile). Kept up while the window is open ([`Tree::note_open`]),
    /// so that it is right however the window is closed (its x, the menu,
    /// its hotkey, the tray).
    finishing: bool,
    /// That was done, and the window not opened since: the menu says so.
    finished: bool,
    /// The passive found that "Show" centres on next.
    shown: usize,
    /// Next passives, beside the tree.
    next_list: Next,
    /// The passive under the pointer.
    hovered: Option<u32>,
    /// PoB's art for the tree: its sheets, decoded in the background.
    art: Option<Art>,
    /// A text box has the keyboard (the window takes it from the game
    /// while one is typed in), and whether it was given it.
    pub typing: bool,
    pub keyboard: bool,
}

impl Tree {
    pub fn new() -> Tree {
        Tree {
            open: false,
            import: Import::default(),
            want_import: false,
            import_after_drop: false,
            import_asked: false,
            preview: None,
            layout: None,
            about: About::new(),
            asking_layout: None,
            queue: Queue::new(TREE),
            tips: Hovers::new(),
            tips_for: None,
            rotations_kept: 0,
            rotations_stale: false,
            edits: Vec::new(),
            editing: 0,
            failed: None,
            asking_planner: None,
            planner: None,
            problem: None,
            skill: None,
            picked_skill: None,
            whose: None,
            mismatch: None,
            find: String::new(),
            attribute: 0,
            view: None,
            shown: 0,
            next_list: Next {
                shown: true,
                by: RankBy::Both,
                small: false,
                depth: passives::DEFAULT_DEPTH,
                configured: false,
                keep_rank: None,
                rotation: String::new(),
                keep_rotation: None,
            },
            power: Power::Off,
            power_info: None,
            asking_power: None,
            asked_power: None,
            finishing: false,
            finished: false,
            hovered: None,
            art: None,
            typing: false,
            keyboard: false,
        }
    }

    pub fn configure(&mut self, config: &pricer_core::Config) {
        let skill = config.pob_skill.trim().to_owned();
        if self.skill.as_ref().is_some_and(|s| *s != skill) {
            self.build_changed();
        }
        self.skill = Some(skill);
        if !std::mem::replace(&mut self.next_list.configured, true) {
            self.next_list.by = RankBy::parse(&config.passives_rank);
            self.next_list.rotation = config.passives_rotation.trim().to_owned();
        }
    }

    /// A rotation was changed (or picked, renamed, removed) in the Skill
    /// rotation window: the numbers here are asked again once the pointer
    /// is back on this window ([`contents`]). Not at once: each number
    /// typed there keeps the rotation, and ranking every passive by it
    /// takes PoB many seconds, which would hold up that window's answers.
    pub fn rotations_kept(&mut self, times: u64) {
        if std::mem::replace(&mut self.rotations_kept, times) != times {
            self.rotations_stale = true;
        }
    }

    /// The rotation the tooltips are to tell: the one the tree is ranked
    /// (or coloured) by, so that a passive's tooltip and its place in the
    /// list agree (Ches, 2026-12-22). "" is the Skill rotation window's.
    fn tip_rotation(&self) -> Option<String> {
        self.wants_rotation()
            .then(|| self.next_list.rotation.clone())
    }

    /// The skill rotation picked beside Rank by, when it was changed: for
    /// the config.
    pub fn take_keep_rotation(&mut self) -> Option<String> {
        self.next_list.keep_rotation.take()
    }

    /// What Next passives ranks by, when it was changed: for the config.
    pub fn take_keep_rank(&mut self) -> Option<String> {
        self.next_list.keep_rank.take()
    }

    /// PoB's gain for each passive within reach is wanted: for node power
    /// or the Next passives list.
    fn wants_power(&self) -> bool {
        self.power != Power::Off || self.next_list.shown
    }

    /// Each passive's skill rotation DPS is wanted (node power by it, or
    /// the list ranked by it): a slower ask, so only then.
    fn wants_rotation(&self) -> bool {
        wants_rotation(self.power, &self.next_list)
    }

    fn power_lacks(&self) -> bool {
        power_lacks(self.power_info.as_ref(), self.power, &self.next_list)
    }

    /// What the build allocates is asked (and the layout, until known;
    /// node power, while shown).
    pub fn refresh(&mut self) {
        if self.wants_power() && self.power_info.is_none() && self.asking_power.is_none() {
            self.asking_power = Some(self.queue.ask(TraderAsk::Passives {
                depth: self.next_list.depth,
                rotation: self.wants_rotation(),
                rotation_name: Some(self.next_list.rotation.clone()).filter(|n| !n.is_empty()),
                small: small_rotation(self.power, &self.next_list),
            }));
            self.asked_power = Some(std::time::Instant::now());
        }
        if self.layout.is_none() && self.asking_layout.is_none() {
            self.asking_layout = Some(self.queue.ask(TraderAsk::Tree));
        }
        self.about.ask(&mut self.queue, TraderAsk::TreeAlloc);
    }

    pub fn wants_info(&self) -> bool {
        self.problem.is_none()
            && (self.about.missing()
                || self.finishing && self.power_info.is_none() && self.asking_power.is_none())
    }

    /// Whether PoB is asked for this window's numbers: it is open, or was
    /// closed before Next passives were done.
    fn active(&self) -> bool {
        self.open || self.finishing
    }

    /// Whether the build is watched for changes: also with numbers done
    /// and not yet looked at, which a changed build makes old. (They are
    /// then worked out when the window opens, not again in the background:
    /// each time would hold up a price check's "vs your gear" numbers.)
    pub fn watching(&self) -> bool {
        self.active() || self.finished
    }

    /// Each frame, before the window is drawn: whether closing it now
    /// would leave Next passives unfinished.
    pub fn note_open(&mut self) {
        if self.open {
            self.finishing = self.wants_power() && self.power_info.is_none();
            self.finished = false;
        }
    }

    /// Next passives are being worked out with the window closed: an
    /// update waits for them.
    pub fn finishing(&self) -> bool {
        !self.open && self.finishing && self.problem.is_none()
    }

    /// What the menu's row says while the window is closed.
    pub fn menu_note(&self) -> Option<&'static str> {
        if self.open {
            None
        } else if self.finishing() {
            Some("working")
        } else {
            self.finished.then_some("ready")
        }
    }

    /// The bar's words: folded, whether Next passives are done.
    fn bar_title(&self, folded: bool) -> String {
        if !folded {
            WINDOW_TITLE.to_owned()
        } else if let Some(since) = self.asked_power.filter(|_| self.asking_power.is_some()) {
            format!("{WINDOW_TITLE}: working, {}", took(since.elapsed()))
        } else if matches!(self.power_info, Some(Err(_))) || self.problem.is_some() {
            // Said in the window: a bar has no room for why.
            format!("{WINDOW_TITLE}: failed")
        } else if self.power_info.is_some() {
            format!("{WINDOW_TITLE}: ready")
        } else {
            WINDOW_TITLE.to_owned()
        }
    }

    /// The build was saved, switched, or its plan changed: what it
    /// allocates is asked again (the old shown meanwhile), the tooltips
    /// forgotten.
    pub fn build_changed(&mut self) {
        self.tips.forget();
        // Node power is the old build's; an ask under way is dropped.
        self.power_info = None;
        self.asking_power = None;
        self.finished = false;
        // "Sent" was the plan before this change: the game's list has that
        // one until the player sends again.
        self.planner = None;
        if self.about.build_changed(self.active()) {
            self.refresh();
        }
    }

    pub fn take_asks(&mut self) -> Vec<(u64, TraderAsk)> {
        self.ask_tip();
        self.queue.take()
    }

    /// Re-import was pressed (and the plan, if any, is dropped).
    pub fn take_import(&mut self) -> bool {
        std::mem::take(&mut self.want_import)
    }

    /// The re-import button pressed: at once, or after the plan's drop.
    fn press_import(&mut self, planned: bool) {
        // Signed out, the press only opens the Settings: the plan stays.
        if self.import.signed_in {
            self.import_asked = true;
            if planned {
                self.import_after_drop = true;
                self.edits.push(TraderAsk::DropPlan);
                return;
            }
        }
        self.want_import = true;
    }

    /// "Send to in-game planner" pressed: the build, plan included. A
    /// question to PoB, not one of the plan's edits: an edit's answer makes
    /// every window ask again, and the Next passives can take PoB a minute
    /// that sending, which changes nothing, shouldn't cost. The edits made
    /// before the press reach PoB first (the app sends them first, down the
    /// same queue), so the passive just clicked is in what's sent.
    fn send_to_planner(&mut self) {
        self.planner = None;
        let ask = match self.preview.as_ref().map(|p| p.send.clone()) {
            None => TraderAsk::Planner { name: None },
            Some(Ok(result)) => TraderAsk::PlannerBuild(Box::new(result)),
            Some(Err(e)) => {
                self.planner = Some(Err(e));
                return;
            }
        };
        self.asking_planner = Some(self.queue.ask(ask));
    }

    /// Shows another tree in place of the build's, or (none) the build's
    /// again. A "Sent" line is of the tree shown before, so it goes.
    pub fn show(&mut self, preview: Option<Preview>) {
        self.preview = preview;
        self.planner = None;
    }

    pub fn take_edits(&mut self) -> Vec<TraderAsk> {
        std::mem::take(&mut self.edits)
    }

    /// The tooltip last hovered is asked for, if it isn't known or being
    /// worked out (one at a time).
    fn ask_tip(&mut self) {
        // Ranked by something else since: the tooltips told are of the
        // old choice. One still being worked out is dropped with them.
        let rotation = self.tip_rotation();
        if self.tips_for != rotation {
            self.tips.forget();
            self.tips_for = rotation.clone();
        }
        if !self.about.asking() && self.editing == 0 {
            self.tips
                .ask(&mut self.queue, |node| TraderAsk::NodeTooltip {
                    id: *node,
                    rotation,
                });
        }
    }

    /// A change to the plan was made (or refused).
    pub fn edit_answered(&mut self, answer: &Result<TraderAnswer, String>) {
        self.editing = self.editing.saturating_sub(1);
        self.failed = answer.as_ref().err().cloned();
        // An edit still under way when the button was pressed answers
        // first; only the drop itself lets the import go. A refusal ends
        // it: the plan is still there.
        match answer {
            Ok(TraderAnswer::Dropped(_)) if std::mem::take(&mut self.import_after_drop) => {
                self.want_import = true;
            }
            Err(_) => self.import_after_drop = false,
            Ok(_) => {}
        }
    }

    pub fn answered(&mut self, id: u64, answer: Result<TraderAnswer, String>) {
        if self.tips.waits_for(id) {
            self.tips.came(answer_of!(answer, NodeTooltip));
            return;
        }
        if self.asking_planner == Some(id) {
            self.asking_planner = None;
            self.planner = Some(super::build::planner_line(answer));
            return;
        }
        if self.asking_power == Some(id) {
            self.asking_power = None;
            self.power_info = Some(answer_of!(answer, Passives));
            // The depth was changed while PoB worked: asked again for it.
            // So was the rotation's wanted meanwhile (Rank by or Power
            // changed to it).
            if let Some(Ok(info)) = &self.power_info
                && (info.depth.is_some_and(|d| d != self.next_list.depth) || self.power_lacks())
            {
                self.power_info = None;
                if self.active() {
                    self.refresh();
                }
            } else if !self.open && std::mem::take(&mut self.finishing) {
                // One PoB couldn't do isn't "ready": the window says why.
                self.finished = matches!(self.power_info, Some(Ok(_)));
            }
            return;
        }
        if self.asking_layout == Some(id) {
            self.asking_layout = None;
            self.layout = Some(match answer {
                Ok(TraderAnswer::Tree(layout)) => {
                    if self.art.is_none() {
                        self.art = Art::start(&layout);
                    }
                    Ok(*layout)
                }
                Ok(other) => Err(format!("unexpected answer {other:?}")),
                Err(e) => Err(e),
            });
            self.view = None;
            return;
        }
        match self.about.came(id) {
            Came::Another => return,
            Came::Old => {
                if self.active() {
                    self.refresh();
                }
                return;
            }
            Came::Now => {}
        }
        let alloc = match answer {
            Ok(TraderAnswer::TreeAlloc(alloc)) => Ok(*alloc),
            Ok(other) => Err(format!("unexpected answer {other:?}")),
            Err(e) => Err(e),
        };
        // Another class, ascendancy or tree version: its own layout.
        if let (Ok(a), Some(Ok(layout))) = (&alloc, &self.layout)
            && !layout.fits(a)
        {
            self.layout = None;
            self.view = None;
            if self.asking_layout.is_none() {
                self.asking_layout = Some(self.queue.ask(TraderAsk::Tree));
            }
        }
        self.about.info = Some(alloc);
    }

    pub fn settled(&self) -> bool {
        !self.about.asking()
            && self.asking_layout.is_none()
            && self.asking_power.is_none()
            && self.tips.settled()
            && self.asking_planner.is_none()
            && self.queue.is_empty()
            && self.edits.is_empty()
            && self.editing == 0
            && self.art.as_ref().is_none_or(Art::ready)
            && !(self.open
                && (self.about.info.is_none() || self.layout.is_none())
                && self.problem.is_none())
    }

    /// The window's state, for the harness: the layout's size, what's
    /// allocated, the passives found, the tooltips known (plain text).
    pub fn state(&self) -> Value {
        let mut v = json!({
            "open": self.open,
            // Closed: Next passives still being worked out, or done since.
            "finishing": self.finishing(),
            "finished": self.finished,
            "asking": self.about.asking() || self.asking_layout.is_some(),
            "editing": self.editing,
            "failed": self.failed,
            "problem": self.problem,
            "whose": self.whose,
            "mismatch": self.mismatch,
            "find": self.find,
            "attribute": ATTRIBUTES[self.attribute],
            "hovered": self.hovered,
            "power": self.power.label(),
            // The rotation every number here is for, if any.
            "numbers_for_rotation": self.tip_rotation(),
        });
        if let Some(p) = &self.preview {
            v["preview"] = json!(p.alloc.len());
        }
        match &self.planner {
            Some(Ok(line)) => v["planner"] = json!(line),
            Some(Err(e)) => v["planner_error"] = json!(e),
            None => {}
        }
        // PoB's art: sheets in (of those wanted), and why one didn't load.
        if let Some(art) = &self.art {
            v["art"] = json!({
                "sheets": art.sheets.len(),
                "wanted": art.wanted,
                "ready": art.ready(),
            });
            if let Some(e) = &art.failed {
                v["art"]["failed"] = json!(e);
            }
        }
        let nx = &self.next_list;
        v["next"] = json!({
            "shown": nx.shown,
            "by": nx.by.word(),
            "depth": nx.depth,
            "small": nx.small,
        });
        match &self.power_info {
            Some(Ok(info)) => {
                let lit = power_of(info, self.power);
                v["power_nodes"] = json!(lit.len());
                // Lit passives' own gains by id, for a script to check one.
                v["power_gains"] = json!(
                    lit.iter()
                        .map(|(id, g)| (id.to_string(), g.gain))
                        .collect::<BTreeMap<_, _>>()
                );
                let listed: Vec<Value> = passives::ranked(info, &nx.by, nx.small)
                    .iter()
                    .take(LISTED)
                    .map(|n| {
                        json!({
                            "id": n.id,
                            "name": n.name,
                            "kind": n.kind,
                            "points": n.points,
                            "rank": info.rank(n, &nx.by),
                            "changes": info.changes(n, &nx.by).into_iter().map(|c| c.0).collect::<Vec<_>>(),
                        })
                    })
                    .collect();
                v["next"]["considered"] = json!(info.nodes.len());
                // The skill rotation's numbers, when asked (Rank by or Power
                // by it): its DPS now, or why it couldn't be worked out.
                v["next"]["rotation_base"] = json!(info.rotation_base);
                v["next"]["rotation_problem"] = json!(info.rotation_problem);
                // The rotations to pick from beside Rank by, and the one
                // these numbers are for.
                v["next"]["rotations"] = json!(info.rotations);
                v["next"]["rotation_name"] = json!(info.rotation_name);
                v["next"]["rotation_nodes"] = json!(
                    info.nodes
                        .iter()
                        .filter(|n| n.rotation_after.is_some())
                        .count()
                );
                v["next"]["listed"] = json!(listed);
            }
            Some(Err(e)) => v["power_error"] = json!(e),
            None => {}
        }
        match &self.layout {
            Some(Ok(layout)) => {
                v["nodes"] = json!(layout.nodes.len());
                v["links"] = json!(layout.links.len());
                v["class"] = json!(layout.class.as_deref().unwrap_or(""));
                v["found"] = json!(layout.find(&self.find));
            }
            Some(Err(e)) => v["layout_error"] = json!(e),
            None => {}
        }
        match &self.about.info {
            Some(Ok(a)) => {
                v["skill"] = json!(a.build.main_name());
                v["life"] = json!(a.build.life);
                v["planned"] = json!(a.edits.unsaved);
                v["alloc"] = json!(a.alloc.len());
                v["used"] = json!(a.used);
                v["asc_used"] = json!(a.asc_used);
                v["points"] = json!(
                    a.points
                        .as_deref()
                        .map(|p| pricer_core::sheet::plain(p).trim().to_owned())
                        .unwrap_or_default()
                );
                let chosen: serde_json::Map<String, Value> = a
                    .chosen
                    .iter()
                    .map(|(id, c)| (id.to_string(), json!(c)))
                    .collect();
                v["chosen"] = Value::Object(chosen);
                // Each allocated socket, in order: its jewel's name ("" empty).
                let sockets: Vec<String> = a
                    .sockets
                    .values()
                    .map(|s| match s.jewel {
                        Some(id) => a
                            .jewels
                            .iter()
                            .find(|j| j.id == id)
                            .map_or_else(|| id.to_string(), |j| j.name.clone()),
                        None => String::new(),
                    })
                    .collect();
                v["sockets"] = json!(sockets);
                // How many passives each socketed radius jewel reaches.
                if let Some(Ok(layout)) = &self.layout {
                    let reach: Vec<usize> = layout.in_radius(a).values().map(Vec::len).collect();
                    v["in_radius"] = json!(reach);
                }
                v["jewels"] = json!(a.jewels.iter().map(|j| &j.name).collect::<Vec<_>>());
            }
            Some(Err(e)) => v["error"] = json!(e),
            None => {}
        }
        let tips: serde_json::Map<String, Value> = self
            .tips
            .known()
            .iter()
            .map(|(id, tip)| {
                let tip = match tip {
                    Ok(tip) => json!({
                        "lines": tip
                            .lines
                            .iter()
                            .map(|l| pricer_core::sheet::plain(l))
                            .collect::<Vec<_>>(),
                        "path": tip.path.len(),
                        "rotation": tip.rotation,
                        // The rotation's part as the tooltip words it.
                        "rotation_lines": tip.rotation.as_ref().map(|r| {
                            r.lines().into_iter().map(|l| l.0).collect::<Vec<_>>()
                        }),
                    }),
                    Err(e) => json!({ "error": e }),
                };
                (id.to_string(), tip)
            })
            .collect();
        v["tips"] = Value::Object(tips);
        v
    }
}

pub const MIN_SIZE: [f32; 2] = [520.0, 420.0];

/// How long PoB has been at it: "35 s", "2 min 5 s".
fn took(time: std::time::Duration) -> String {
    match (time.as_secs() / 60, time.as_secs() % 60) {
        (0, s) => format!("{s} s"),
        (m, s) => format!("{m} min {s} s"),
    }
}

pub fn window(
    ctx: &egui::Context,
    t: &mut Tree,
    fold: &mut super::title_bar::Fold,
) -> Option<super::title_bar::Hold> {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        // The game keeps the keyboard (but while a box is typed in).
        .with_active(false)
        .with_inner_size([900.0, 800.0])
        .with_min_inner_size(fold.least(MIN_SIZE));
    let ((), hold) = super::title_bar::app_moved(ctx, || {
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("pob_tree"),
            builder,
            |ui, _class| {
                let bar = super::title_bar::show(ui, &t.bar_title(fold.folded()), fold);
                if bar.closed {
                    t.open = false;
                    return;
                }
                if bar.folded {
                    // No box to type in: the game gets the keyboard back.
                    t.typing = false;
                    if t.asking_power.is_some() {
                        // The seconds count on.
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_secs(1));
                    }
                    return;
                }
                egui::CentralPanel::default().show(ui, |ui| {
                    super::look::across(ui, |ui| contents(ui, t, f32::INFINITY))
                });
                super::title_bar::resize_edges(ui);
                t.typing = ui.ctx().text_edit_focused();
            },
        )
    });
    hold
}

/// PoB's tooltip for a passive, or its name and lines while PoB works
/// the rest out.
fn tip(ui: &mut Ui, node: &TreeNode, tip: Option<&Result<NodeTip, String>>, chosen: Option<&str>) {
    ui.set_max_width(380.0);
    let pobs = |ui: &mut Ui, lines: &[String]| {
        for line in lines {
            if line.is_empty() {
                ui.separator();
            } else {
                for part in line.split('\n') {
                    ui.label(super::sheet::coloured(ui, part));
                }
            }
        }
    };
    match tip {
        // Ranked by a skill rotation: its DPS where PoB tells one skill's.
        Some(Ok(tip)) if tip.rotation.is_some() => {
            let change = tip.rotation.clone().unwrap_or_default();
            let (head, rest) = tip.around_rotation();
            pobs(ui, &head);
            ui.separator();
            ui.label(RichText::new(change.heading()).color(MUTED));
            if let Some(problem) = &change.problem {
                ui.colored_label(BAD, format!("Can't be worked out: {problem}"));
            }
            for (text, gain) in change.lines() {
                let colour = match gain {
                    Some(true) => RISING,
                    Some(false) => BAD,
                    None => MUTED,
                };
                ui.label(RichText::new(text).color(colour));
            }
            if !rest.is_empty() {
                ui.separator();
                pobs(ui, &rest);
            }
        }
        Some(Ok(tip)) => pobs(ui, &tip.lines),
        other => {
            ui.label(RichText::new(&node.name).strong());
            if let Some(chosen) = chosen {
                ui.label(format!("Gives {chosen}"));
            } else {
                for line in &node.stats {
                    ui.label(line);
                }
            }
            match other {
                Some(Err(e)) => {
                    ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
                }
                _ => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Path of Building is working it out...").small());
                    });
                }
            }
        }
    }
    if node.attribute == Some(true) {
        ui.label(
            RichText::new("Right-click an allocated attribute passive to switch what it gives.")
                .small()
                .color(MUTED),
        );
    }
}

/// A passive's radius, in tree units.
fn radius(node: &TreeNode) -> f32 {
    match node.kind.as_str() {
        "Keystone" => 70.0,
        "Notable" => 48.0,
        "Socket" => 48.0,
        "ClassStart" => 90.0,
        "AscendClassStart" => 40.0,
        _ if node.asc == Some(true) => 34.0,
        _ => 30.0,
    }
}

/// The zoom "Show" goes to at least: a passive's name readable.
const SHOW_ZOOM: f32 = 0.2;

const ALLOCATED: Color32 = Color32::from_rgb(222, 178, 82);
const PATH: Color32 = Color32::from_rgb(120, 205, 120);
const DROPPED: Color32 = Color32::from_rgb(220, 90, 80);
const FOUND: Color32 = Color32::from_rgb(90, 210, 235);

/// A passive's fill when not allocated.
fn fill(node: &TreeNode) -> Color32 {
    match node.kind.as_str() {
        "Keystone" => Color32::from_rgb(120, 80, 150),
        "Notable" => Color32::from_rgb(130, 105, 60),
        "Socket" => Color32::from_rgb(60, 100, 140),
        "ClassStart" | "AscendClassStart" => Color32::from_rgb(70, 70, 70),
        _ if node.asc == Some(true) => Color32::from_rgb(110, 60, 60),
        _ => Color32::from_rgb(85, 85, 85),
    }
}

pub fn contents(ui: &mut Ui, t: &mut Tree, height: f32) {
    if let Some(problem) = &t.problem {
        super::no_build::show(ui, problem);
        // No build yet: the import makes the character one.
        let pressed = ui
            .horizontal(|ui| import_button(ui, &t.import, false))
            .inner;
        if t.import_asked {
            import_result(ui, &t.import);
        }
        if pressed {
            t.press_import(false);
        }
        return;
    }
    // A rotation was changed meanwhile, and this window is used again.
    if t.rotations_stale && ui.rect_contains_pointer(ui.max_rect()) {
        t.rotations_stale = false;
        t.build_changed();
    }
    let working = t.about.asking() || t.editing > 0;
    let (layout, alloc) = match (&t.layout, &t.about.info) {
        (Some(Err(e)), _) | (_, Some(Err(e))) => {
            ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
            if ui.button("Try again").clicked() {
                t.layout = None;
                t.about.info = None;
                t.refresh();
            }
            return;
        }
        (Some(Ok(layout)), Some(Ok(alloc))) => (layout, alloc),
        _ => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Path of Building is laying out your passive tree...");
            });
            return;
        }
    };
    let mut edits: Vec<TraderAsk> = Vec::new();
    let planned = alloc.edits.unsaved;
    let mut reimport = false;
    let mut send = false;
    ui.horizontal_wrapped(|ui| {
        if let Some(whose) = &t.whose {
            ui.label(RichText::new(format!("Path of Building's tree for {whose}.")).color(MUTED));
        }
        if let Some(points) = &alloc.points {
            // One piece: PoB's figures read wrong split across lines.
            let r = ui.add(
                egui::Label::new(super::sheet::coloured(ui, points.trim()))
                    .wrap_mode(egui::TextWrapMode::Extend),
            );
            r.on_hover_text(format!(
                "Passives used of those you have, each weapon set's, the ascendancy's.\n{}",
                alloc.required.as_deref().unwrap_or("")
            ));
        }
        // The DPS everything below is measured against: the rotation's
        // when ranked by one (none said until it is worked out, rather
        // than one skill's in its place).
        let dps = if t.wants_rotation() {
            let info = t.power_info.as_ref().and_then(|i| i.as_ref().ok());
            info.and_then(|i| i.rotation_base)
                .map(|d| format!("Rotation DPS {d:.1}  "))
        } else {
            alloc.build.dps.map(|d| format!("DPS {d:.1}  "))
        };
        if let Some(life) = alloc.build.life {
            let dps = dps.unwrap_or_default();
            ui.label(RichText::new(format!("{dps}Life {life:.0}")).color(MUTED));
        }
        reimport = import_button(ui, &t.import, planned);
        if working {
            ui.spinner();
        }
    });
    if t.import_asked {
        import_result(ui, &t.import);
    }
    if let Some(m) = &t.mismatch {
        ui.colored_label(BAD, m);
    }
    ui.horizontal_wrapped(|ui| {
        if alloc.edits.unsaved {
            ui.colored_label(BAD, "Planned changes not saved; the numbers include them.");
            if ui
                .small_button("Save plan")
                .on_hover_text("Write the plan into the build's file")
                .clicked()
            {
                edits.push(TraderAsk::Save { anyway: false });
            }
            if ui
                .small_button("Drop plan")
                .on_hover_text("Back to the build as its file has it")
                .clicked()
            {
                edits.push(TraderAsk::DropPlan);
            }
        } else {
            ui.label(
                RichText::new(
                    "Click a passive to plan it (and the way to it), again to take it back. \
                     Every Path of Building number in the app shows the plan until you save \
                     or drop it.",
                )
                .small()
                .color(MUTED),
            );
        }
        if alloc.edits.undo > 0 && ui.small_button("Undo").clicked() {
            edits.push(TraderAsk::Undo);
        }
        if alloc.edits.redo > 0 && ui.small_button("Redo").clicked() {
            edits.push(TraderAsk::Redo);
        }
        // With no plan too: the build as it is can be sent. While another
        // tree is shown (a search's result), that result is what goes.
        send = ui
            .add_enabled(
                t.asking_planner.is_none(),
                egui::Button::new("Send to in-game planner").small(),
            )
            .on_hover_text(if t.preview.is_some() {
                "Put what's shown here, its gear and skills too, on the game's own Build \
                 Planner list as \"<build> (optimizer)\". Your build and its plan stay as \
                 they are. Sending again replaces it; the Build window can clear it."
            } else if planned {
                "Put the build with these planned passives on the game's own Build \
                 Planner list, which highlights the passives to take. Sending again \
                 replaces it; the Build window can clear it."
            } else {
                "Put the build on the game's own Build Planner list, which highlights \
                 its passives. Sending again replaces it; the Build window can clear it."
            })
            .on_disabled_hover_text(
                "Being sent, once Path of Building is done with what it's working on",
            )
            .clicked();
        if t.asking_planner.is_some() {
            ui.spinner();
        }
    });
    match &t.planner {
        // Where to find it in game is said here: the game's button is easy
        // to miss, and nothing in the game says a build arrived.
        Some(Ok(line)) => {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(line).color(RISING));
                ui.label(
                    RichText::new(
                        "In game, open your passive tree and pick it under Build Planner \
                         (top left).",
                    )
                    .color(MUTED),
                );
            });
        }
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Not sent to the in-game planner: {e}"));
        }
        None => {}
    }
    if let Some(e) = &t.failed {
        ui.colored_label(BAD, format!("Not done: {e}"));
    }
    // Another tree in place of the build's: what it takes and refunds.
    let build_alloc: HashSet<u32> = alloc.alloc.iter().copied().collect();
    let mut back = false;
    if let Some(pv) = &t.preview {
        let name = |id: &u32| {
            layout
                .nodes
                .iter()
                .find(|n| n.id == *id)
                .map(|n| (n.name.clone(), n.kind.clone()))
        };
        let listed = |ids: Vec<&u32>| {
            let mut big: Vec<String> = Vec::new();
            let mut small = 0;
            for id in ids {
                match name(id) {
                    Some((n, k)) if k == "Notable" || k == "Keystone" => big.push(n),
                    Some(_) => small += 1,
                    None => {}
                }
            }
            big.sort();
            if small > 0 {
                big.push(format!("{small} small"));
            }
            big
        };
        let added = listed(pv.alloc.difference(&build_alloc).collect());
        let removed = listed(build_alloc.difference(&pv.alloc).collect());
        super::look::separator(ui);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!("Showing {}.", pv.what))
                    .strong()
                    .color(PATH),
            );
            ui.label(
                RichText::new(
                    "Green: passives to take; red: to refund. Nothing changes in your \
                     build. \"Send to in-game planner\" sends this one.",
                )
                .color(MUTED),
            );
            back = ui
                .button("Back to your build")
                .on_hover_text("Show your build's own tree again")
                .clicked();
        });
        if !added.is_empty() {
            ui.label(RichText::new(format!("Take: {}", added.join(", "))).color(PATH));
        }
        if !removed.is_empty() {
            ui.label(RichText::new(format!("Refund: {}", removed.join(", "))).color(DROPPED));
        }
        super::look::separator(ui);
    }
    // As `Tree::show(None)`, field by field: the layout is borrowed here.
    if back {
        t.preview = None;
        t.planner = None;
    }
    let preview_alloc = t.preview.as_ref().map(|p| p.alloc.clone());
    let found = layout.find(&t.find);
    let mut want_power = false;
    ui.horizontal(|ui| {
        ui.label("Find");
        if ui
            .add(
                egui::TextEdit::singleline(&mut t.find)
                    .hint_text("a passive's name or line")
                    .desired_width(180.0),
            )
            .changed()
        {
            t.shown = 0;
        }
        if !t.find.trim().is_empty() {
            ui.label(RichText::new(format!("{} found", found.len())).color(MUTED));
        }
        if !found.is_empty()
            && ui
                .small_button("Show")
                .on_hover_text("Centre the tree on a passive found (again: the next)")
                .clicked()
        {
            let id = found[t.shown % found.len()];
            t.shown += 1;
            if let Some(n) = layout.nodes.iter().find(|n| n.id == id) {
                let zoom = t.view.map_or(SHOW_ZOOM, |v| v.zoom.max(SHOW_ZOOM));
                t.view = Some(View {
                    centre: [n.x, n.y],
                    zoom,
                });
            }
        }
        ui.label("Attributes give");
        egui::ComboBox::from_id_salt("pob-tree-attribute")
            .selected_text(ATTRIBUTES[t.attribute])
            .show_ui(ui, |ui| {
                for (i, a) in ATTRIBUTES.iter().enumerate() {
                    ui.selectable_value(&mut t.attribute, i, *a);
                }
            })
            .response
            .on_hover_text("What attribute passives you plan (and those on the way) give");
        ui.label("Power");
        let before = t.power;
        egui::ComboBox::from_id_salt("pob-tree-power")
            .selected_text(t.power.label())
            .show_ui(ui, |ui| {
                for p in [Power::Off, Power::Dps, Power::Ehp, Power::Rotation] {
                    ui.selectable_value(&mut t.power, p, p.label());
                }
            })
            .response
            .on_hover_text(
                "Colours each passive within a few points by what it adds itself, \
                 by Path of Building's numbers: the brighter, the more. \
                 Rotation DPS: by your skill rotation's DPS (the Skill rotation \
                 window's), slower to work out",
            );
        want_power = t.power != before && t.power != Power::Off;
        // Rotation DPS wanted and not in the numbers yet: asked again.
        if want_power
            && power_lacks(t.power_info.as_ref(), t.power, &t.next_list)
            && t.asking_power.is_none()
        {
            t.power_info = None;
        }
        if t.asking_power.is_some() {
            ui.spinner();
        }
        if ui
            .small_button("Fit")
            .on_hover_text("The whole tree in view")
            .clicked()
        {
            t.view = None;
        }
        let mine = t.preview.is_none();
        if ui
            .add_enabled(
                mine,
                egui::Checkbox::new(&mut t.next_list.shown, "Next passives"),
            )
            .on_hover_text(
                "Beside the tree: the passives within a few points, best per point \
                 first, by Path of Building's numbers",
            )
            .changed()
            && t.next_list.shown
        {
            want_power = true;
        }
    });
    match numbers_picker(ui, alloc, t.power, &t.next_list) {
        Some(NumbersFor::Skill(skill)) => {
            // Off the rotation, or the skill picked would change nothing.
            if t.power == Power::Rotation {
                t.power = Power::Dps;
            }
            if t.next_list.by == RankBy::Rotation {
                t.next_list.by = RankBy::Damage;
                t.next_list.keep_rank = Some(RankBy::Damage.word().to_owned());
            }
            if alloc.build.main_name() != Some(skill.as_str()) {
                t.picked_skill = Some(skill);
            }
        }
        Some(NumbersFor::Rotation(name)) => {
            t.next_list.keep_rotation = Some(name.clone());
            t.next_list.rotation = name;
            // The list ranked by it, or with no list the tree coloured by
            // it. A tree coloured by one skill's DPS follows too.
            if t.next_list.shown {
                t.next_list.by = RankBy::Rotation;
                t.next_list.keep_rank = Some(RankBy::Rotation.word().to_owned());
            }
            if !t.next_list.shown || t.power == Power::Dps {
                t.power = Power::Rotation;
            }
            want_power = true;
            if power_lacks(t.power_info.as_ref(), t.power, &t.next_list) && t.asking_power.is_none()
            {
                t.power_info = None;
            }
        }
        None => {}
    }
    // The allocated jewel sockets: what's in each, picked from the build's
    // jewels (PoB's Items tab's socket slots).
    if !alloc.sockets.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label("Jewels").on_hover_text(
                "The jewel in each socket you've allocated (from the build's jewels); \
                 a change is part of the plan",
            );
            for (number, (node, socket)) in alloc.sockets.iter().enumerate() {
                let name_of = |id: u32| {
                    alloc
                        .jewels
                        .iter()
                        .find(|j| j.id == id)
                        .map_or_else(|| format!("item {id}"), |j| j.name.clone())
                };
                let worn = socket.jewel.map_or_else(|| "Empty".to_owned(), name_of);
                let label = format!("Socket {}", number + 1);
                let r = ui.small_button(&label).on_hover_text("Show it on the tree");
                if r.clicked()
                    && let Some(n) = layout.nodes.iter().find(|n| n.id == *node)
                {
                    let zoom = t.view.map_or(SHOW_ZOOM, |v| v.zoom.max(SHOW_ZOOM));
                    t.view = Some(View {
                        centre: [n.x, n.y],
                        zoom,
                    });
                }
                super::dropdown::combo(
                    ui,
                    ("pob-tree-socket", *node),
                    socket.fits.len() + 1,
                    |c| c.selected_text(worn),
                    |ui, search| {
                        if search
                            .row(ui, socket.jewel.is_none(), "Empty")
                            .is_some_and(|r| r.picked)
                            && socket.jewel.is_some()
                        {
                            edits.push(TraderAsk::Edit(Change::Unequip {
                                slot: socket.slot.clone(),
                            }));
                        }
                        for id in &socket.fits {
                            let on = socket.jewel == Some(*id);
                            // A jewel past its "Limited to" (another socket
                            // holds as many already) is greyed out, its
                            // reason on hover: PoB would switch it off.
                            let why_not = if on {
                                None
                            } else {
                                alloc.jewel_refused(*node, *id)
                            };
                            if search
                                .row_unless(ui, on, name_of(*id), why_not.as_deref())
                                .is_some_and(|r| r.picked)
                                && !on
                            {
                                edits.push(TraderAsk::Edit(Change::Wear {
                                    slot: socket.slot.clone(),
                                    id: *id,
                                }));
                            }
                        }
                    },
                )
                .response
                .widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::ComboBox,
                        true,
                        format!("Jewel in socket {}", number + 1),
                    )
                });
            }
        });
    }

    // The canvas, and Next passives beside it (below it when narrow, as in
    // the panel).
    // Next passives rank against the build's own tree: not beside another.
    let listed = t.next_list.shown && t.preview.is_none();
    let beside = listed && ui.available_width() >= 2.0 * LIST_WIDTH + 100.0;
    let size = Vec2::new(
        ui.available_width() - if beside { LIST_WIDTH + 8.0 } else { 0.0 },
        ui.available_height()
            .min(height)
            .min(ui.available_width() * 1.1)
            .max(200.0),
    );
    let (response, painter) = ui.allocate_painter(size, Sense::click_and_drag());
    let rect = response.rect;
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "The passive tree"));
    painter.rect_filled(rect, 0.0, Color32::from_rgb(14, 14, 16));
    let mut view = t.view.unwrap_or_else(|| fit(layout, rect));
    // Another tree, first shown: brought to what it changes.
    if let Some(pv) = t.preview.as_mut()
        && !pv.fitted
    {
        pv.fitted = true;
        let changed: Vec<&TreeNode> = layout
            .nodes
            .iter()
            .filter(|n| pv.alloc.contains(&n.id) != build_alloc.contains(&n.id))
            .collect();
        if !changed.is_empty() {
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for n in &changed {
                x0 = x0.min(n.x);
                y0 = y0.min(n.y);
                x1 = x1.max(n.x);
                y1 = y1.max(n.y);
            }
            let margin = 600.0;
            let zoom = (rect.width() / (x1 - x0 + margin))
                .min(rect.height() / (y1 - y0 + margin))
                .clamp(fit(layout, rect).zoom, SHOW_ZOOM * 2.0);
            view = View {
                centre: [(x0 + x1) / 2.0, (y0 + y1) / 2.0],
                zoom,
            };
        }
    }
    if response.dragged() {
        let d = response.drag_delta() / view.zoom;
        view.centre[0] -= d.x;
        view.centre[1] -= d.y;
    }
    if response.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0
            && let Some(at) = response.hover_pos()
        {
            ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
            let before = to_tree(view, rect, at);
            let fitted = fit(layout, rect).zoom;
            view.zoom = (view.zoom * (scroll * 0.002).exp()).clamp(fitted * 0.5, 1.5);
            let after = to_tree(view, rect, at);
            view.centre[0] += before[0] - after[0];
            view.centre[1] += before[1] - after[1];
        }
    }
    t.view = Some(view);
    let screen = |x: f32, y: f32| to_screen(view, rect, [x, y]);

    let allocated: HashSet<u32> = preview_alloc.clone().unwrap_or_else(|| build_alloc.clone());
    // Against the build's own: taken (green) and refunded (red).
    let changed = |id: u32| match &preview_alloc {
        Some(p) if p.contains(&id) && !build_alloc.contains(&id) => Some(PATH),
        Some(p) if !p.contains(&id) && build_alloc.contains(&id) => Some(DROPPED),
        _ => None,
    };
    let by_id: HashMap<u32, &TreeNode> = layout.nodes.iter().map(|n| (n.id, n)).collect();
    let is_alloc = |n: &TreeNode| allocated.contains(&n.id) || n.start == Some(true);
    // The passive under the pointer: the nearest within its circle (a
    // few points more when small).
    let pointer = response.hover_pos();
    let hovered = pointer.and_then(|p| {
        layout
            .nodes
            .iter()
            .filter(|n| n.kind != "ClassStart" && n.kind != "AscendClassStart")
            .map(|n| (n, screen(n.x, n.y).distance(p)))
            .filter(|(n, d)| *d <= (radius(n) * view.zoom).max(5.0) + 2.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(n, _)| n)
    });
    t.hovered = hovered.map(|n| n.id);
    let hover_tip = hovered.and_then(|n| t.tips.get(&n.id));
    let lit: HashSet<u32> = match hover_tip {
        Some(Ok(tip)) => tip.path.iter().copied().collect(),
        _ => HashSet::new(),
    };
    let dropping = hovered.is_some_and(|n| allocated.contains(&n.id));
    let lit_colour = if dropping { DROPPED } else { PATH };
    let found_set: HashSet<u32> = found.iter().copied().collect();

    let visible = rect.expand(40.0);
    let link_width = (view.zoom * 10.0).clamp(1.0, 4.0);
    for link in &layout.links {
        let (Some(a), Some(b)) = (by_id.get(&link.from), by_id.get(&link.to)) else {
            continue;
        };
        let (pa, pb) = (screen(a.x, a.y), screen(b.x, b.y));
        if !visible.contains(pa) && !visible.contains(pb) {
            continue;
        }
        let colour =
            if is_alloc(a) && is_alloc(b) && (changed(a.id).is_some() || changed(b.id).is_some()) {
                PATH
            } else if lit.contains(&a.id) && lit.contains(&b.id)
                || (lit.contains(&a.id) && is_alloc(b))
                || (lit.contains(&b.id) && is_alloc(a))
            {
                lit_colour
            } else if is_alloc(a) && is_alloc(b) {
                ALLOCATED
            } else {
                Color32::from_rgb(52, 52, 56)
            };
        let stroke = Stroke::new(link_width, colour);
        match link.arc {
            Some(arc) => {
                let span = pa.distance(pb);
                let steps = ((span / 6.0) as usize).clamp(2, 24);
                let points: Vec<Pos2> = arc_points([a.x, a.y], [b.x, b.y], arc, steps)
                    .into_iter()
                    .map(|[x, y]| screen(x, y))
                    .collect();
                painter.add(egui::Shape::line(points, stroke));
            }
            None => {
                painter.line_segment([pa, pb], stroke);
            }
        }
    }
    let power = match &t.power_info {
        Some(Ok(info)) => power_of(info, t.power),
        _ => BTreeMap::new(),
    };
    let most = power.values().map(|p| p.gain).fold(0.0_f64, f64::max);
    let labels = view.zoom > 0.12;
    let mut named: Vec<(&TreeNode, Pos2, f32)> = Vec::new();
    // PoB's art once its sheets are in, where a node is big enough to see.
    let art = t.art.as_mut().map(|a| {
        a.poll(ui.ctx());
        &*a
    });
    let art = art.filter(|a| a.ready());
    let pictures = art.is_some() && view.zoom * 37.0 >= 3.0;
    if let Some(art) = art.filter(|_| pictures) {
        // The glow behind notables and keystones first, under every node.
        for n in &layout.nodes {
            let p = screen(n.x, n.y);
            if !visible.contains(p) {
                continue;
            }
            let Some(a) = &n.art else { continue };
            let (Some(effect), Some(size)) = (&a.effect, a.effect_size) else {
                continue;
            };
            let tint = if is_alloc(n) || lit.contains(&n.id) {
                Color32::WHITE
            } else {
                Color32::from_white_alpha(38)
            };
            art.draw(&painter, &layout.sprites, effect, p, size * view.zoom, tint);
        }
    }
    // The passives in a socketed radius jewel's reach, in its colour.
    let reach: HashMap<u32, Color32> = layout
        .in_radius(alloc)
        .into_iter()
        .flat_map(|(socket, nodes)| {
            let rarity = alloc.sockets[&socket]
                .jewel
                .and_then(|id| alloc.jewels.iter().find(|j| j.id == id))
                .and_then(|j| j.rarity.as_deref());
            let colour = super::items::rarity_colour(rarity).gamma_multiply(0.8);
            nodes.into_iter().map(move |n| (n, colour))
        })
        .collect();
    for n in &layout.nodes {
        let p = screen(n.x, n.y);
        if !visible.contains(p) {
            continue;
        }
        let r = (radius(n) * view.zoom).max(1.5);
        let on = is_alloc(n);
        let gain = power.get(&n.id).filter(|_| !on && most > 0.0);
        let colour = match gain {
            Some(pw) => heat(pw.gain / most, t.power),
            _ if on => ALLOCATED,
            _ => fill(n),
        };
        let drawn = match (art.filter(|_| pictures), &n.art) {
            (Some(art), Some(a)) => {
                let state = if on {
                    a.frames.alloc.as_ref()
                } else if lit.contains(&n.id) {
                    a.frames.path.as_ref()
                } else {
                    a.frames.unalloc.as_ref()
                };
                // The icon greyed until allocated (as PoB), in the power's
                // colour where it has some.
                let icon_tint = if on || hovered.is_some_and(|h| h.id == n.id) {
                    Color32::WHITE
                } else {
                    Color32::from_gray(95)
                };
                let mut drawn = false;
                if let (Some(icon), Some(size)) = (&a.icon, a.size) {
                    drawn |= art.draw(
                        &painter,
                        &layout.sprites,
                        icon,
                        p,
                        size * view.zoom,
                        icon_tint,
                    );
                }
                if let (Some(frame), Some(size)) = (state, a.frame_size.or(a.size)) {
                    let tint = if dropping && lit.contains(&n.id) {
                        DROPPED
                    } else {
                        Color32::WHITE
                    };
                    drawn |= art.draw(&painter, &layout.sprites, frame, p, size * view.zoom, tint);
                }
                // Node power over the art: a ring in its heat's colour,
                // thicker the more it adds.
                if let Some(pw) = gain {
                    let share = (pw.gain / most) as f32;
                    let half = a.frame_size.or(a.size).unwrap_or(30.0) * view.zoom;
                    painter.circle_stroke(p, half * 0.9, Stroke::new(2.0 + 3.0 * share, colour));
                }
                drawn
            }
            _ => false,
        };
        if !drawn {
            painter.circle_filled(p, r, colour);
        }
        if let Some(socket) = alloc.sockets.get(&n.id)
            && let Some(id) = socket.jewel
        {
            let rarity = alloc.jewels.iter().find(|j| j.id == id);
            let gem = super::items::rarity_colour(rarity.and_then(|j| j.rarity.as_deref()));
            // A dark ring around it: a rare's yellow on the gold of an
            // allocated socket reads as one otherwise.
            painter.circle_filled(p, r * 0.7, Color32::from_rgb(20, 20, 24));
            painter.circle_filled(p, r * 0.5, gem);
            if let Some([inner, outer]) = socket.ring {
                let ring = Stroke::new(1.5, gem.gamma_multiply(0.6));
                painter.circle_stroke(p, outer * view.zoom, ring);
                if inner > 0.0 {
                    painter.circle_stroke(p, inner * view.zoom, ring);
                }
            }
        }
        if let Some(&c) = reach.get(&n.id) {
            painter.circle_stroke(p, r + 1.0, Stroke::new(1.5, c));
        }
        if lit.contains(&n.id) && !on || dropping && lit.contains(&n.id) {
            painter.circle_stroke(p, r + 1.5, Stroke::new(2.0, lit_colour));
        }
        if let Some(c) = changed(n.id) {
            let half = n
                .art
                .as_ref()
                .and_then(|a| a.frame_size.or(a.size))
                .filter(|_| pictures)
                .map_or(r, |s| s * view.zoom * 0.5);
            painter.circle_stroke(p, half.max(r) + 2.0, Stroke::new(3.0, c));
        }
        if found_set.contains(&n.id) {
            painter.circle_stroke(p, r + 3.0, Stroke::new(2.0, FOUND));
        }
        if let Some(c) = alloc.chosen.get(&n.id)
            && r >= 6.0
        {
            painter.text(
                p,
                egui::Align2::CENTER_CENTER,
                c.get(..1).unwrap_or_default(),
                egui::FontId::proportional(r.min(14.0)),
                Color32::BLACK,
            );
        }
        if labels && matches!(n.kind.as_str(), "Notable" | "Keystone") && !n.name.is_empty() {
            named.push((n, p, r));
        }
    }
    // Names under notables and keystones (keystones first), each only
    // where it overlaps none drawn before.
    named.sort_by_key(|(n, _, _)| n.kind != "Keystone");
    let mut taken: Vec<Rect> = Vec::new();
    for (n, p, r) in named {
        let galley = painter.layout_no_wrap(
            n.name.clone(),
            egui::FontId::proportional(11.0),
            Color32::from_gray(190),
        );
        let at = p + Vec2::new(-galley.size().x / 2.0, r + 2.0);
        let rect = Rect::from_min_size(at, galley.size());
        if taken.iter().any(|t| t.intersects(rect)) {
            continue;
        }
        taken.push(rect);
        painter.galley(at, galley, Color32::from_gray(190));
    }
    if let Some(n) = hovered {
        let p = screen(n.x, n.y);
        let r = (radius(n) * view.zoom).max(5.0);
        painter.circle_stroke(p, r + 2.0, Stroke::new(1.5, Color32::WHITE));
        let chosen = alloc.chosen.get(&n.id).map(String::as_str);
        let tip_now = t.tips.get(&n.id);
        let clicked = response.clicked();
        let right = response.secondary_clicked();
        // Coloured by the rotation: the tooltip below says it already.
        let gain = power
            .get(&n.id)
            .copied()
            .filter(|_| t.power != Power::Rotation);
        let what = t.power;
        response.on_hover_ui_at_pointer(|ui| {
            if let Some(g) = gain {
                ui.label(
                    RichText::new(format!("Power: {:+.1} {}", g.gain, what.label())).color(PATH),
                );
                if let Some((total, points)) = g.with_way {
                    ui.label(
                        RichText::new(format!(
                            "{total:+.1} with the passives on the way ({points} points)"
                        ))
                        .color(MUTED),
                    );
                }
            }
            tip(ui, n, tip_now, chosen)
        });
        if clicked && t.preview.is_none() {
            let attribute = Some(ATTRIBUTES[t.attribute].to_owned());
            edits.push(TraderAsk::Edit(if allocated.contains(&n.id) {
                Change::Dealloc { node: n.id }
            } else {
                Change::Alloc {
                    node: n.id,
                    attribute,
                    weapon_set: None,
                }
            }));
        } else if right
            && t.preview.is_none()
            && allocated.contains(&n.id)
            && n.attribute == Some(true)
        {
            // The next attribute after what it gives now.
            let now = chosen
                .and_then(|c| ATTRIBUTES.iter().position(|a| *a == c))
                .unwrap_or(0);
            edits.push(TraderAsk::Edit(Change::Alloc {
                node: n.id,
                attribute: Some(ATTRIBUTES[(now + 1) % 3].to_owned()),
                weapon_set: None,
            }));
        }
        if t.tips.get(&n.id).is_none() {
            t.tips.hovered(n.id);
            ui.ctx().request_repaint();
        }
    }
    if !edits.is_empty() {
        t.failed = None;
        t.edits.extend(edits);
    }
    if listed {
        let (nx, info, working) = (
            &mut t.next_list,
            t.power_info.as_ref(),
            t.asking_power.is_some(),
        );
        let (pick, again) = if beside {
            let at = Rect::from_min_size(
                rect.right_top() + Vec2::new(8.0, 0.0),
                Vec2::new(LIST_WIDTH, rect.height()),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
                next_list(ui, nx, info, working)
            })
            .inner
        } else {
            next_list(ui, nx, info, working)
        };
        // Ranked by the rotation (or small passives shown with it) and
        // its numbers aren't in yet: asked again, as for a new depth.
        let again = again || power_lacks(t.power_info.as_ref(), t.power, &t.next_list);
        if again {
            // The depth changed: PoB is asked again (if it's working, its
            // answer for the old depth is asked again when it comes).
            if t.asking_power.is_none() {
                t.power_info = None;
            }
            want_power = true;
        }
        match pick {
            Some(Pick::Show(id)) => {
                if let Some(n) = layout.nodes.iter().find(|n| n.id == id) {
                    let zoom = t.view.map_or(SHOW_ZOOM, |v| v.zoom.max(SHOW_ZOOM));
                    t.view = Some(View {
                        centre: [n.x, n.y],
                        zoom,
                    });
                }
            }
            Some(Pick::Plan(_)) if t.preview.is_some() => {
                t.failed = Some("Back to your build to plan a passive".into());
            }
            Some(Pick::Plan(id)) => {
                t.failed = None;
                t.edits.push(TraderAsk::Edit(Change::Alloc {
                    node: id,
                    attribute: Some(ATTRIBUTES[t.attribute].to_owned()),
                    weapon_set: None,
                }));
            }
            None => {}
        }
    }
    if send {
        t.send_to_planner();
    }
    if reimport {
        t.press_import(planned);
    }
    if want_power {
        t.refresh();
    }
}

/// Next passives: what ranks them, then the passives within reach, best
/// first. A row's name shows it on the tree; Plan allocates it (and the
/// way to it). Whether PoB is to be asked again (the depth changed).
fn next_list(
    ui: &mut Ui,
    nx: &mut Next,
    info: Option<&Result<PassivesInfo, String>>,
    working: bool,
) -> (Option<Pick>, bool) {
    let mut pick = None;
    let mut again = false;
    ui.label(RichText::new("Next passives").strong());
    let info = match info {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Path of Building is working out each passive within reach...");
            });
            ui.label(
                RichText::new(
                    "This can take a minute or more. You can fold or close the window: it goes on, \
                     and the menu says when it's ready.",
                )
                .small()
                .color(MUTED),
            );
            return (None, false);
        }
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
            return (None, false);
        }
        Some(Ok(info)) => info,
    };
    ui.horizontal_wrapped(|ui| {
        ui.label("Rank by");
        let before = nx.by.clone();
        let shown = match &nx.by {
            RankBy::Stat(stat) => info.stat_label(stat).to_owned(),
            other => other.label().to_owned(),
        };
        egui::ComboBox::from_id_salt("pob-tree-next-rank")
            .selected_text(shown)
            .height(400.0)
            .show_ui(ui, |ui| {
                for by in RankBy::MAIN {
                    let label = by.label().to_owned();
                    ui.selectable_value(&mut nx.by, by, label);
                }
                ui.separator();
                // PoB's own stats: Poison DPS, Bleed DPS, Armour...
                for s in &info.stat_list {
                    ui.selectable_value(&mut nx.by, RankBy::Stat(s.stat.clone()), &s.label);
                }
            })
            .response
            .on_hover_text(format!(
                "Damage and defence: your skill's DPS and your effective hit pool. \
                 Below the line, any stat Path of Building counts that some passive \
                 changes, such as Poison DPS or Bleed DPS.{}",
                info.missing_ailments_note()
                    .map_or_else(String::new, |n| format!("\n\n{n}"))
            ));
        if nx.by != before {
            nx.keep_rank = Some(nx.by.word().to_owned());
        }
        // Ranked by a rotation: which one, right beside it (the numbers
        // are asked again for it: power_lacks sees the other name).
        if nx.by == RankBy::Rotation {
            rotation_picker(ui, nx, info, "pob-tree-next-rotation");
        }
        ui.label("within");
        let before = nx.depth;
        egui::ComboBox::from_id_salt("pob-tree-next-depth")
            .selected_text(format!("{} points", nx.depth))
            .show_ui(ui, |ui| {
                for d in 1..=passives::MAX_DEPTH {
                    ui.selectable_value(&mut nx.depth, d, format!("{d} points"));
                }
            });
        again = nx.depth != before;
        ui.checkbox(&mut nx.small, "Small passives");
        if working {
            ui.spinner();
        }
    });
    // Said outright when the list was worked out as having crit recently
    // (PoB's own sidebar has the tick off): Moment of Truth and the like
    // then rank low, which would look wrong without the reason beside it.
    // Not by the rotation, which decides it use by use.
    if nx.by != RankBy::Rotation
        && let Some(note) = info.crit_recently.as_ref().and_then(|c| c.note())
    {
        ui.label(RichText::new(note).small().weak()).on_hover_text(
            "\"Have you Crit Recently?\" only counts when it's ticked in the Configuration \
             window. Your skill crits often enough to have nearly always \
             crit in the last 4 seconds, so passives are worked out that way here, as \
             the skill rotation does.",
        );
    }
    // Ranked by the rotation: why it can't be, or that it's on its way.
    if nx.by == RankBy::Rotation && !info.has_rotation() {
        match &info.rotation_problem {
            Some(p) => {
                ui.colored_label(BAD, format!("The skill rotation can't be worked out: {p}"));
            }
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        "Path of Building is working out your skill rotation for each passive...",
                    );
                });
            }
        }
    }
    super::look::separator(ui);
    let list = passives::ranked(info, &nx.by, nx.small);
    if list.is_empty() {
        ui.label(format!(
            "No passive within {} points changes what you rank by{}.",
            info.depth.unwrap_or(nx.depth),
            if nx.small {
                ""
            } else {
                " (small passives aside)"
            }
        ));
    }
    egui::ScrollArea::vertical()
        .id_salt("pob-tree-next")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (i, n) in list.iter().take(LISTED).enumerate() {
                let Some(id) = n.id.and_then(|id| u32::try_from(id).ok()) else {
                    continue;
                };
                let colour = match n.kind.as_str() {
                    "Keystone" => KEYSTONE,
                    "Notable" => NOTABLE,
                    _ => ui.visuals().text_color(),
                };
                let row = ui.horizontal_wrapped(|ui| {
                    let r = super::craft::stable(ui, ("pob-tree-next-plan", id), |ui| {
                        ui.add_enabled(!working, egui::Button::new("Plan").small())
                    });
                    r.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            !working,
                            format!("Plan {}", n.name),
                        )
                    });
                    if r.on_hover_text("Plan it, and the passives on the way")
                        .clicked()
                    {
                        pick = Some(Pick::Plan(id));
                    }
                    ui.label(RichText::new(format!("{}.", i + 1)).color(MUTED));
                    let r = super::craft::stable(ui, ("pob-tree-next-show", id), |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(&n.name).color(colour).strong())
                                .sense(Sense::click()),
                        )
                    });
                    if r.on_hover_text("Show it on the tree").clicked() {
                        pick = Some(Pick::Show(id));
                    }
                    ui.label(RichText::new(n.cost_text()).color(MUTED));
                    for (text, good) in info.changes(n, &nx.by) {
                        ui.label(RichText::new(text).color(if good { RISING } else { BAD }));
                    }
                });
                row.response.on_hover_ui(|ui| {
                    ui.label(RichText::new(&n.name).color(colour).strong());
                    for s in &n.stats {
                        ui.label(s);
                    }
                    if !n.via.is_empty() {
                        super::look::separator(ui);
                        // How much of the row's numbers is the passive's
                        // own, the rest being the way's.
                        if let Some(alone) = n.alone() {
                            let own: Vec<String> = info
                                .changes(&alone, &nx.by)
                                .into_iter()
                                .map(|c| c.0)
                                .collect();
                            if !own.is_empty() {
                                ui.label(format!("By itself: {}", own.join(", ")));
                            }
                        }
                        ui.label(RichText::new("On the way:").color(MUTED));
                        for v in n.via.iter().rev() {
                            ui.label(format!("  {}", v.name));
                        }
                    }
                    // Ranked by the rotation: its DPS, not one skill's, as
                    // the tree's own tooltips.
                    let by_rotation = nx.by == RankBy::Rotation && info.has_rotation();
                    let before_after = if by_rotation {
                        info.rotation_before_after(n)
                    } else {
                        n.dps_before_after(&info.build)
                    };
                    if let Some(text) = before_after {
                        super::look::separator(ui);
                        ui.label(text);
                    }
                    let lines: Vec<_> = n
                        .useful_lines()
                        .filter(|l| {
                            !(by_rotation && pricer_core::pob_tree::is_skill_damage(&l.text))
                        })
                        .collect();
                    if !lines.is_empty() {
                        super::look::separator(ui);
                        for line in lines {
                            ui.label(RichText::new(&line.text).color(if line.good {
                                RISING
                            } else {
                                BAD
                            }));
                        }
                    }
                });
            }
        });
    (pick, again)
}

/// What the tree's numbers are for.
enum NumbersFor {
    /// One of the build's skills (empty: its own main skill).
    Skill(String),
    /// One of its skill rotations, by name.
    Rotation(String),
}

/// "Numbers for [skill or skill rotation]": one place that says what every
/// number in this window is for, and changes it. Ches (2026-12-22): "Allow
/// me to select a rotation here or make it automatically switch if I
/// select a skill rotation for next passives"; it does both. Before, this
/// picked a skill only, dimmed with a note while a rotation ranked the
/// passives, and the tooltips went on telling the skill's DPS.
fn numbers_picker(ui: &mut Ui, alloc: &TreeAlloc, power: Power, nx: &Next) -> Option<NumbersFor> {
    let build = &alloc.build;
    if build.skills.len() < 2 && alloc.rotations.is_empty() {
        return None;
    }
    // The rotation in use: the one picked, or the Skill rotation window's
    // (first in the list) when none was or it is gone.
    let rotation = wants_rotation(power, nx).then(|| {
        let picked = alloc.rotations.iter().find(|r| **r == nx.rotation);
        picked.or(alloc.rotations.first())
    });
    let words = |name: &str| RichText::new(format!("Skill rotation: {name}")).small();
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(RichText::new("Numbers for").small().color(MUTED));
        let icon = super::gem_icons::size_for(ui, egui::TextStyle::Small);
        super::dropdown::combo(
            ui,
            "pob-tree-numbers-for",
            build.skills.len() + 1 + alloc.rotations.len(),
            |c| match (&rotation, build.main_name()) {
                (Some(Some(name)), _) => c.selected_text(words(name)),
                (Some(None), _) => c.selected_text(RichText::new("Skill rotation").small()),
                (None, Some(name)) => c.selected_text((
                    super::gem_icons::skill_atom(name, icon),
                    RichText::new(name).small(),
                )),
                (None, None) => {
                    c.selected_text(RichText::new(super::panel::BUILDS_OWN_SKILL).small())
                }
            },
            |ui, search| {
                for name in &alloc.rotations {
                    let on = rotation == Some(Some(name));
                    if search.row(ui, on, words(name)).is_some_and(|r| r.picked) && !on {
                        picked = Some(NumbersFor::Rotation(name.clone()));
                    }
                }
                if !alloc.rotations.is_empty() {
                    ui.separator();
                }
                if let Some(skill) = super::panel::skill_rows(ui, search, build, rotation.is_none())
                {
                    picked = Some(NumbersFor::Skill(skill));
                }
            },
        )
        .response
        .on_hover_text(
            "What the DPS here is for: in the tooltips, Next passives and Power. A skill \
             rotation (made in the Skill rotation window) plays your skills in order; a \
             skill is Path of Building's DPS for that skill alone, and is used by the rest \
             of the app too.",
        );
    });
    picked
}

/// [`Tree::wants_rotation`], from the fields alone (the canvas holds
/// a borrow of the layout while its controls are drawn).
fn wants_rotation(power: Power, nx: &Next) -> bool {
    power == Power::Rotation || (nx.shown && nx.by == RankBy::Rotation)
}

/// The numbers in lack what is wanted now: the rotation's (and, with it,
/// the small passives' when the list shows them or the tree glows by
/// it). Not when the rotation
/// couldn't be worked out: asking again wouldn't help.
fn power_lacks(info: Option<&Result<PassivesInfo, String>>, power: Power, nx: &Next) -> bool {
    let Some(Ok(info)) = info else {
        return false;
    };
    if !wants_rotation(power, nx) {
        return false;
    }
    // Another of the build's rotations was picked than the numbers are
    // for: asked again, even when this one couldn't be worked out (the
    // other may well be). Only a name the build has: one it doesn't is
    // answered with the Skill rotation window's pick, so asking again
    // would never end.
    let other = !nx.rotation.is_empty()
        && info.rotations.contains(&nx.rotation)
        && info.rotation_name.as_deref() != Some(nx.rotation.as_str());
    other
        || (info.rotation_problem.is_none()
            && (!info.has_rotation()
                || match small_rotation(power, nx) {
                    SmallRotation::No => false,
                    SmallRotation::Own => !info.rotation_small_own,
                    SmallRotation::WithWay => !info.rotation_small,
                }))
}

/// The build's skill rotations to rank by, picked by name, when it has
/// more than nothing kept (`info.rotations`, filled in only when the
/// rotation was asked). Shows the one the numbers are for when none was
/// picked here (the Skill rotation window's), or the picked one's name
/// is gone. True when another was picked.
fn rotation_picker(ui: &mut Ui, nx: &mut Next, info: &PassivesInfo, salt: &str) -> bool {
    if info.rotations.is_empty() {
        return false;
    }
    let shown = if info.rotations.contains(&nx.rotation) {
        nx.rotation.clone()
    } else {
        info.rotation_name
            .clone()
            .unwrap_or_else(|| info.rotations[0].clone())
    };
    let before = nx.rotation.clone();
    egui::ComboBox::from_id_salt(salt)
        .selected_text(&shown)
        .show_ui(ui, |ui| {
            for name in &info.rotations {
                if ui.selectable_label(*name == shown, name).clicked() {
                    nx.rotation = name.clone();
                }
            }
        })
        .response
        .on_hover_text(
            "Which of your skill rotations (made in the Skill rotation window) the \
             passives are ranked by, here and in the tooltips.",
        );
    if nx.rotation != before {
        nx.keep_rotation = Some(nx.rotation.clone());
        return true;
    }
    false
}

/// What each passive adds itself in what `power` shows, those that add
/// something. Each on its own, not with the way to it: a useless notable
/// behind good small passives lit up before (Ches, 2026-12-22), and the
/// small ones giving the damage didn't stand out.
fn power_of(info: &PassivesInfo, power: Power) -> BTreeMap<u32, OwnGain> {
    let by = match power {
        Power::Off => return BTreeMap::new(),
        Power::Dps => RankBy::Damage,
        Power::Ehp => RankBy::Defence,
        Power::Rotation => RankBy::Rotation,
    };
    info.own_gains(&by)
}

/// Which small passives' rotation DPS what's shown needs.
fn small_rotation(power: Power, nx: &Next) -> SmallRotation {
    if nx.small {
        SmallRotation::WithWay
    } else if power == Power::Rotation {
        SmallRotation::Own
    } else {
        SmallRotation::No
    }
}

/// A passive's colour by its share of the best gain (0 to 1).
fn heat(share: f64, power: Power) -> Color32 {
    let k = share.clamp(0.0, 1.0) as f32;
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * k) as u8;
    match power {
        Power::Ehp => Color32::from_rgb(mix(40, 90), mix(60, 170), mix(90, 255)),
        _ => Color32::from_rgb(mix(90, 255), mix(50, 90), mix(30, 40)),
    }
}

/// The view with the whole tree in `rect`.
fn fit(layout: &TreeLayout, rect: Rect) -> View {
    let Some([x0, y0, x1, y1]) = layout.bounds() else {
        return View {
            centre: [0.0, 0.0],
            zoom: 0.02,
        };
    };
    let w = (x1 - x0).max(1.0);
    let h = (y1 - y0).max(1.0);
    View {
        centre: [(x0 + x1) / 2.0, (y0 + y1) / 2.0],
        zoom: (rect.width() / w).min(rect.height() / h) * 0.95,
    }
}

fn to_screen(view: View, rect: Rect, at: [f32; 2]) -> Pos2 {
    rect.center()
        + Vec2::new(
            (at[0] - view.centre[0]) * view.zoom,
            (at[1] - view.centre[1]) * view.zoom,
        )
}

fn to_tree(view: View, rect: Rect, at: Pos2) -> [f32; 2] {
    let d = (at - rect.center()) / view.zoom;
    [view.centre[0] + d.x, view.centre[1] + d.y]
}

/// Passives outside the tree (the optimizer's rows): each one's icon and
/// what it gives, from the tree's layout. Nothing here is asked of PoB
/// while the pointer is over a row: the layout has every passive's lines.
pub struct Icons {
    layout: TreeLayout,
    by_node: HashMap<u32, usize>,
    art: Option<Art>,
}

/// The passives a change is about, for [`Icons::tip`].
#[derive(Default)]
pub struct Row<'a> {
    /// Those it names.
    pub nodes: Vec<u32>,
    /// Those it takes on the way to them.
    pub way: Vec<u32>,
    /// How many more it says it takes than `way` could name.
    pub untold: usize,
    /// The jewel that goes in the socket it names.
    pub jewel: Option<pricer_core::inventory::Shown>,
    /// What attribute passives will give, by id.
    pub chosen: Option<&'a BTreeMap<String, String>>,
}

impl Icons {
    pub fn new(layout: TreeLayout) -> Icons {
        Icons {
            by_node: Icons::places(&layout),
            art: Art::start(&layout),
            layout,
        }
    }

    fn places(layout: &TreeLayout) -> HashMap<u32, usize> {
        let nodes = layout.nodes.iter().enumerate();
        nodes.map(|(at, n)| (n.id, at)).collect()
    }

    /// The layout asked for again after the build changed (another
    /// character has another ascendancy and other passives). The sheets
    /// already loaded stay when they're the same ones: decoding them takes
    /// a while, and the icons would blink off at every import.
    pub fn update(&mut self, layout: TreeLayout) {
        if layout.art_dir != self.layout.art_dir || layout.sprites != self.layout.sprites {
            self.art = Art::start(&layout);
        }
        self.by_node = Icons::places(&layout);
        self.layout = layout;
    }

    fn node(&self, id: u32) -> Option<&TreeNode> {
        self.layout.nodes.get(*self.by_node.get(&id)?)
    }

    /// The notable called `name` (an anoint names its passive only).
    pub fn notable(&self, name: &str) -> Option<u32> {
        let mut nodes = self.layout.nodes.iter();
        Some(nodes.find(|n| n.kind == "Notable" && n.name == name)?.id)
    }

    /// The passives each of a search's moves took on the way
    /// ([`pricer_core::pob_tree::ways`]).
    pub fn ways(&self, tree: &[u32], moves: &[pricer_core::optimize::Move]) -> Vec<Vec<u32>> {
        pricer_core::pob_tree::ways(&self.layout.links, &self.layout.alloc, tree, moves)
    }

    /// Passives with an icon.
    pub fn len(&self) -> usize {
        let nodes = self.layout.nodes.iter();
        nodes
            .filter(|n| n.art.as_ref().is_some_and(|a| a.icon.is_some()))
            .count()
    }

    /// Passive `node`'s icon in a `size` square (left empty while its
    /// sheet loads, or for a passive without one).
    pub fn show(&mut self, ui: &mut Ui, node: u32, size: f32) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
        if let Some(art) = self.art.as_mut() {
            art.poll(ui.ctx());
        }
        let icon = self
            .node(node)
            .and_then(|n| n.art.as_ref()?.icon.as_deref());
        if let (Some(art), Some(icon)) = (&self.art, icon) {
            art.draw(
                ui.painter(),
                &self.layout.sprites,
                icon,
                rect.center(),
                size / 2.0,
                Color32::WHITE,
            );
        }
        response
    }

    /// What a row's passives do: those it names, then those on the way.
    pub fn tip(&mut self, ui: &mut Ui, about: &Row) {
        ui.set_max_width(380.0);
        let none = BTreeMap::new();
        let chosen = about.chosen.unwrap_or(&none);
        let tell = |ids: &[u32]| pricer_core::pob_tree::told(ids, |id| self.node(id), chosen);
        let (named, way) = (tell(&about.nodes), tell(&about.way));
        if named.is_empty() {
            ui.label(RichText::new("Not on your character's passive tree.").color(MUTED));
        }
        for (at, t) in named.iter().enumerate() {
            if at > 0 {
                ui.separator();
            }
            self.told(ui, t, 34.0);
        }
        if let Some(jewel) = &about.jewel {
            ui.separator();
            ui.label(RichText::new("The jewel to put in it:").color(MUTED));
            super::inventory::describe(ui, jewel, None);
        }
        if about.way.is_empty() && about.untold == 0 {
            return;
        }
        ui.separator();
        ui.label(RichText::new("Also takes, on the way:").color(MUTED));
        for t in &way {
            self.told(ui, t, 24.0);
        }
        if about.untold > 0 {
            ui.label(
                RichText::new(format!(
                    "{} {}passive{} (\"Show on tree\" shows which)",
                    about.untold,
                    if way.is_empty() { "" } else { "more " },
                    if about.untold == 1 { "" } else { "s" },
                ))
                .color(MUTED),
            );
        }
    }

    /// One passive (or several alike): its icon, name, kind and lines.
    fn told(&mut self, ui: &mut Ui, t: &pricer_core::pob_tree::Told, size: f32) {
        ui.horizontal_top(|ui| {
            self.show(ui, t.id, size);
            ui.vertical(|ui| {
                let times = if t.count > 1 {
                    format!(" ×{}", t.count)
                } else {
                    String::new()
                };
                ui.label(RichText::new(format!("{}{times}", t.name)).strong());
                ui.label(RichText::new(t.kind).small().color(MUTED));
                for line in &t.lines {
                    ui.label(line);
                }
                // Each one's lines are what one gives: said, or "×3" could
                // be read as already added up.
                if t.count > 1 {
                    ui.label(RichText::new("(each)").small().color(MUTED));
                }
            });
        });
    }
}

/// PoB's sprite sheets for the tree, decoded on a thread of their own and
/// then made textures, by file.
struct Art {
    coming: Option<std::sync::mpsc::Receiver<(String, Result<crate::tree_art::Sheet, String>)>>,
    sheets: HashMap<String, (egui::TextureHandle, [f32; 2])>,
    wanted: usize,
    failed: Option<String>,
}

impl Art {
    /// Starts decoding each sheet `layout`'s sprites are in.
    fn start(layout: &TreeLayout) -> Option<Art> {
        let dir = std::path::PathBuf::from(layout.art_dir.as_ref()?);
        let files: HashSet<String> = layout.sprites.values().map(|s| s.0.clone()).collect();
        if files.is_empty() {
            return None;
        }
        let wanted = files.len();
        let (tx, rx) = std::sync::mpsc::channel();
        // In order, so the layers of one texture array (PoB 0.27) come one
        // after another and the loader unpacks each file once.
        let mut files: Vec<String> = files.into_iter().collect();
        files.sort();
        std::thread::spawn(move || {
            let mut loader = crate::tree_art::Loader::default();
            for file in files {
                let sheet = loader.load(&dir.join(&file)).map_err(|e| format!("{e:#}"));
                if tx.send((file, sheet)).is_err() {
                    break;
                }
            }
        });
        Some(Art {
            coming: Some(rx),
            sheets: HashMap::new(),
            wanted,
            failed: None,
        })
    }

    /// Takes in the sheets decoded since.
    fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.coming else { return };
        loop {
            match rx.try_recv() {
                Ok((file, Ok(sheet))) => {
                    let size = [sheet.width as usize, sheet.height as usize];
                    let image = egui::ColorImage::from_rgba_unmultiplied(size, &sheet.rgba);
                    let texture = ctx.load_texture(
                        format!("pob-tree/{file}"),
                        image,
                        egui::TextureOptions::LINEAR,
                    );
                    self.sheets
                        .insert(file, (texture, [sheet.width as f32, sheet.height as f32]));
                }
                Ok((file, Err(e))) => {
                    tracing::warn!(%file, error = %e, "a passive tree sheet didn't load");
                    self.failed = Some(e);
                    self.wanted = self.wanted.saturating_sub(1);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.coming = None;
                    return;
                }
            }
        }
    }

    /// Every sheet is in (those that loaded).
    fn ready(&self) -> bool {
        self.coming.is_none() || self.sheets.len() >= self.wanted
    }

    /// Draws sprite `name` centred on `at`, `half` points each way; false
    /// when its sheet isn't there.
    fn draw(
        &self,
        painter: &egui::Painter,
        sprites: &std::collections::BTreeMap<String, Sprite>,
        name: &str,
        at: Pos2,
        half: f32,
        tint: Color32,
    ) -> bool {
        let Some((file, x, y, w, h)) = sprites.get(name) else {
            return false;
        };
        let Some((texture, [sw, sh])) = self.sheets.get(file) else {
            return false;
        };
        let uv = Rect::from_min_max(
            Pos2::new(*x as f32 / sw, *y as f32 / sh),
            Pos2::new((x + w) as f32 / sw, (y + h) as f32 / sh),
        );
        // PoB's sizes are for square art; a wider sprite keeps its shape.
        let aspect = *h as f32 / (*w).max(1) as f32;
        let rect = Rect::from_center_size(at, Vec2::new(half * 2.0, half * 2.0 * aspect));
        painter.image(texture.id(), rect, uv, tint);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signed_in() -> Tree {
        let mut t = Tree::new();
        t.import.signed_in = true;
        t
    }

    #[test]
    fn re_import_goes_at_once_without_a_plan() {
        let mut t = signed_in();
        t.press_import(false);
        assert!(t.take_edits().is_empty());
        assert!(t.take_import());
        // Once a press, never again by itself.
        assert!(!t.take_import());
    }

    #[test]
    fn re_import_with_a_plan_waits_for_its_drop() {
        let mut t = signed_in();
        t.press_import(true);
        assert!(matches!(t.take_edits()[..], [TraderAsk::DropPlan]));
        assert!(!t.take_import());
        t.edit_answered(&Ok(TraderAnswer::Dropped(Default::default())));
        assert!(t.take_import());
        // A later drop by its own button imports nothing.
        t.edit_answered(&Ok(TraderAnswer::Dropped(Default::default())));
        assert!(!t.take_import());
    }

    #[test]
    fn a_plan_that_could_not_be_dropped_stops_the_re_import() {
        let mut t = signed_in();
        t.press_import(true);
        t.edit_answered(&Err("PoB stopped".into()));
        t.edit_answered(&Ok(TraderAnswer::Dropped(Default::default())));
        assert!(!t.take_import());
    }

    #[test]
    fn signed_out_the_press_opens_the_settings_and_keeps_the_plan() {
        let mut t = Tree::new();
        t.press_import(true);
        assert!(t.take_edits().is_empty());
        assert!(t.take_import());
        assert_eq!(import_label(false, true), "Sign in to re-import");
    }

    /// A tooltip still being worked out when the build changes is of the
    /// build before: it isn't kept as the new one's.
    #[test]
    fn a_tooltip_asked_before_a_change_is_not_shown_after_it() {
        let mut t = Tree::new();
        t.tips.hovered(7);
        let (id, _) = t.take_asks().pop().expect("the tooltip asked for");
        t.build_changed();
        t.answered(id, Ok(TraderAnswer::NodeTooltip(NodeTip::default())));
        assert!(t.tips.known().is_empty());
        // Hovered still, it is asked for again.
        t.tips.hovered(7);
        assert_eq!(t.take_asks().len(), 1);
    }

    /// The send is a question, not an edit (whose answer would have every
    /// window ask PoB again); its line goes once the plan changes, since
    /// the game's list then has the plan before.
    #[test]
    fn a_plan_sent_to_the_planner_is_shown_until_the_plan_changes() {
        let mut t = Tree::new();
        t.send_to_planner();
        assert!(!t.settled());
        assert!(t.take_edits().is_empty());
        let asks = t.take_asks();
        let [(id, TraderAsk::Planner { name: None })] = asks[..] else {
            panic!("one send asked for: {asks:?}");
        };
        t.answered(
            id,
            Ok(TraderAnswer::Planner(crate::planner::Sent {
                path: "BuildPlanner/A.build".into(),
                summary: "3 passives, 1 skill, 0 gear slots".into(),
                missing: 0,
                note: None,
            })),
        );
        assert_eq!(
            t.state()["planner"],
            "Sent to the in-game planner as A.build (3 passives, 1 skill, 0 gear slots)"
        );
        t.build_changed();
        assert!(t.state().get("planner").is_none());
        // One that couldn't be written says why.
        t.send_to_planner();
        let (id, _) = t.take_asks().pop().expect("a send asked for");
        t.answered(id, Err("no Documents folder".into()));
        assert_eq!(t.state()["planner_error"], "no Documents folder");
    }

    /// Ches (2026-12-24): "the send to in-game planner never un-greys
    /// out" with a long search's find shown. What's shown is what goes.
    #[test]
    fn a_tree_shown_is_what_is_sent() {
        let find = crate::pob_calc::PlannerBuild {
            name: "A (optimizer)".into(),
            xml: "<PathOfBuilding2/>".into(),
            changes: Vec::new(),
            note: None,
        };
        let shown = |send| {
            Some(Preview {
                alloc: HashSet::from([1]),
                what: "long search find 1".into(),
                fitted: false,
                send,
            })
        };
        let mut t = Tree::new();
        t.show(shown(Ok(find.clone())));
        t.send_to_planner();
        let asks = t.take_asks();
        let [(_, TraderAsk::PlannerBuild(sent))] = &asks[..] else {
            panic!("the find asked for: {asks:?}");
        };
        assert_eq!(**sent, find);
        // One that can't be sent says why; back on the build, its own goes.
        t.show(shown(Err("no file".into())));
        t.send_to_planner();
        assert!(t.take_asks().is_empty());
        assert_eq!(t.state()["planner_error"], "no file");
        t.show(None);
        assert!(t.state().get("planner_error").is_none());
        t.send_to_planner();
        assert!(matches!(
            t.take_asks()[..],
            [(_, TraderAsk::Planner { name: None })]
        ));
    }

    /// The window open and PoB asked, as its first frames do.
    fn opened() -> Tree {
        let mut t = Tree::new();
        t.open = true;
        t.refresh();
        t.note_open();
        t
    }

    fn worked_out() -> Result<TraderAnswer, String> {
        Ok(TraderAnswer::Passives(PassivesInfo::default()))
    }

    /// The Next passives asks made since last looked.
    fn passives_asked(t: &mut Tree) -> usize {
        let asks = t.take_asks();
        asks.iter()
            .filter(|(_, a)| matches!(a, TraderAsk::Passives { .. }))
            .count()
    }

    /// Ches (2026-12-23): "Can the next passives window keep building your
    /// tree even when you close the window?" An import while it was closed
    /// dropped the work, and nothing asked again.
    #[test]
    fn closed_unfinished_the_passives_are_worked_out_all_the_same() {
        let mut t = opened();
        assert_eq!(passives_asked(&mut t), 1);
        t.open = false;
        t.note_open();
        assert_eq!(t.menu_note(), Some("working"));
        // The character changed meanwhile: asked again, though closed.
        t.build_changed();
        assert_eq!(passives_asked(&mut t), 1);
        assert!(t.finishing());
        t.answered(t.asking_power.unwrap(), worked_out());
        assert_eq!(t.menu_note(), Some("ready"));
        // Opened: there at once, nothing asked again.
        t.open = true;
        t.note_open();
        assert_eq!(t.menu_note(), None);
        assert!(matches!(t.power_info, Some(Ok(_))));
        t.refresh();
        assert_eq!(passives_asked(&mut t), 0);
    }

    #[test]
    fn closed_and_done_a_changed_build_waits_for_the_window() {
        let mut t = opened();
        t.open = false;
        t.answered(t.asking_power.unwrap(), worked_out());
        t.take_asks();
        assert!(t.watching());
        t.build_changed();
        assert_eq!(t.menu_note(), None, "no longer what the build is");
        assert_eq!(passives_asked(&mut t), 0);
        assert!(!t.watching());
    }

    #[test]
    fn closed_with_nothing_under_way_nothing_goes_on() {
        let mut t = opened();
        t.answered(t.asking_power.unwrap(), worked_out());
        t.note_open();
        t.open = false;
        t.note_open();
        assert_eq!(t.menu_note(), None);
        assert!(!t.finishing() && !t.watching());
    }

    #[test]
    fn closed_and_failed_is_not_ready() {
        let mut t = opened();
        t.open = false;
        t.answered(t.asking_power.unwrap(), Err("PoB stopped".into()));
        assert_eq!(t.menu_note(), None);
        assert!(!t.finishing());
    }

    #[test]
    fn a_folded_window_says_how_far_it_is() {
        let mut t = opened();
        assert_eq!(t.bar_title(false), "Passive tree");
        assert_eq!(t.bar_title(true), "Passive tree: working, 0 s");
        t.answered(t.asking_power.unwrap(), worked_out());
        assert_eq!(t.bar_title(true), "Passive tree: ready");
        assert_eq!(t.bar_title(false), "Passive tree");
        assert_eq!(took(std::time::Duration::from_secs(125)), "2 min 5 s");
    }

    #[test]
    fn screen_and_tree_points_go_both_ways() {
        let rect = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(400.0, 300.0));
        let view = View {
            centre: [1000.0, -500.0],
            zoom: 0.05,
        };
        let p = to_screen(view, rect, [1200.0, -300.0]);
        assert_eq!(p, Pos2::new(220.0, 180.0));
        let back = to_tree(view, rect, p);
        assert!((back[0] - 1200.0).abs() < 0.01 && (back[1] + 300.0).abs() < 0.01);
    }
}
