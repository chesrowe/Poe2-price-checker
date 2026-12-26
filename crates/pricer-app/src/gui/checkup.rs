//! The Check-up window: what is wrong with the character being played
//! right now, worst first, each with its fix and a button to the window it
//! is fixed in (`pricer_core::checkup` judges; PoB, in the `pob-calc`
//! helper, tells the facts).
//!
//! Every fact in it is in another window already. It exists because nobody
//! goes through all of those on a good day: Ches played 3 Dexterity short,
//! with a support switched off, until someone happened to look
//! (2026-12-25).
//!
//! The window asks; the app does: [`Checkup::take_asks`] are the helper's
//! jobs, and their answers come back through [`Checkup::answered`].

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText, Ui};
use pricer_core::checkup::{Facts, Finding, Missed, Place, Report, Weight, check};
use serde_json::{Value, json};

use super::panel::{BAD, MUTED, PRICE};
use crate::build_asks::{About, Came, Queue, answer_of};
use crate::pob_calc::{TraderAnswer, TraderAsk};

pub const WINDOW_TITLE: &str = "Check-up";

/// The bit set in the id of this window's helper jobs (with
/// [`crate::pob_calc::TRADER`], so none replaces another's).
pub const CHECKUP: u64 = 1 << 48;

/// The lines shown under one finding; the rest are in a hover. A character
/// just imported can have every gem behind, and the list is there to be
/// taken in at a glance.
const MOST_LINES: usize = 6;

pub struct Checkup {
    pub open: bool,
    /// PoB's facts; why not, if it couldn't.
    about: About<Box<Facts>>,
    queue: Queue,
    /// The plan's Save or Drop, for the app to ask.
    plan: Vec<TraderAsk>,
    /// Why the build can't be used (no build yet...), from the app.
    pub problem: Option<String>,
    /// Whose build it is (`Hero's build "Poison Shadow"`), from the app.
    pub whose: Option<String>,
    /// The character playing has no build of their own, from the app.
    pub mismatch: Option<String>,
    /// The skill PoB's numbers are for, as configured (`pob_skill`): it
    /// says which weapon set's gear and attributes are looked at.
    skill: Option<String>,
    /// The campaign's rewards that character went past, from the tracker.
    missed: Vec<Missed>,
    /// What the facts and the missed rewards come to, hidden ones too:
    /// worked out when either changes, not every frame.
    report: Report,
    /// The build shown, and the ids of the findings hidden for it.
    build: Option<PathBuf>,
    hidden: BTreeSet<String>,
    show_hidden: bool,
    cache_dir: PathBuf,
    /// What is hidden is written (not on a harness run on the player's own
    /// files, which leaves them as they are).
    keep: bool,
    /// A finding's button pressed: the window to open, for the app.
    go: Option<Place>,
}

impl Checkup {
    pub fn new(cache_dir: PathBuf, keep: bool) -> Checkup {
        Checkup {
            open: false,
            about: About::new(),
            queue: Queue::new(CHECKUP),
            plan: Vec::new(),
            problem: None,
            whose: None,
            mismatch: None,
            skill: None,
            missed: Vec::new(),
            report: Report::default(),
            build: None,
            hidden: BTreeSet::new(),
            show_hidden: false,
            cache_dir,
            keep,
            go: None,
        }
    }

    pub fn configure(&mut self, config: &pricer_core::Config) {
        // Another skill picked in one of the other windows: asked again.
        let skill = config.pob_skill.trim().to_owned();
        if self.skill.as_ref().is_some_and(|s| *s != skill) {
            self.build_changed();
        }
        self.skill = Some(skill);
    }

    /// The build's file, each frame: what's hidden is that build's.
    pub fn set_build(&mut self, path: &Path) {
        if self.build.as_deref() == Some(path) {
            return;
        }
        self.build = Some(path.to_owned());
        self.hidden = crate::checkup::hidden(&self.cache_dir, path);
        self.show_hidden = false;
    }

    /// The campaign's rewards the character went past, as the tracker has
    /// them now.
    pub fn set_missed(&mut self, missed: Vec<Missed>) {
        if self.missed != missed {
            self.missed = missed;
            self.judge();
        }
    }

    fn judge(&mut self) {
        self.report = match &self.about.info {
            Some(Ok(facts)) => check(facts, &self.missed),
            _ => Report::default(),
        };
    }

    /// PoB is asked again: once at a time.
    pub fn refresh(&mut self) {
        self.about.ask(&mut self.queue, TraderAsk::Checkup);
    }

    /// Whether PoB's answer is wanted and not yet asked for.
    pub fn wants_info(&self) -> bool {
        self.about.missing() && self.problem.is_none()
    }

    /// The build was saved, switched, or its plan changed. The old list
    /// stays shown until the new one comes.
    pub fn build_changed(&mut self) {
        if self.about.build_changed(self.open) {
            self.refresh();
        }
    }

    pub fn take_asks(&mut self) -> Vec<(u64, TraderAsk)> {
        self.queue.take()
    }

    /// The plan's Save or Drop, when one was clicked.
    pub fn take_plan(&mut self) -> Vec<TraderAsk> {
        std::mem::take(&mut self.plan)
    }

    /// The window a finding's button asks for.
    pub fn take_go(&mut self) -> Option<Place> {
        self.go.take()
    }

    /// PoB answered (or didn't).
    pub fn answered(&mut self, id: u64, answer: Result<TraderAnswer, String>) {
        match self.about.came(id) {
            Came::Another => return,
            Came::Old => {
                if self.open {
                    self.refresh();
                }
                return;
            }
            Came::Now => {}
        }
        self.about.info = Some(answer_of!(answer, Checkup));
        self.judge();
    }

    /// Hides a finding on this build, or shows it again.
    fn hide(&mut self, id: &str, hide: bool) {
        if hide {
            self.hidden.insert(id.to_owned());
        } else {
            self.hidden.remove(id);
        }
        if let Some(build) = self.build.as_ref().filter(|_| self.keep)
            && let Err(e) = crate::checkup::hide(&self.cache_dir, build, self.hidden.clone())
        {
            tracing::warn!(error = format!("{e:#}"), "what's hidden wasn't kept");
        }
    }

    /// The findings, the hidden ones or the others.
    fn findings(&self, hidden: bool) -> impl Iterator<Item = &Finding> {
        self.report
            .findings
            .iter()
            .filter(move |f| self.hidden.contains(&f.id) == hidden)
    }

    /// Whether nothing is being worked out (a harness's "ready").
    pub fn settled(&self) -> bool {
        !self.about.asking()
            && self.queue.is_empty()
            && !(self.open && self.about.info.is_none() && self.problem.is_none())
    }

    /// The window's state, for the harness.
    pub fn state(&self) -> Value {
        json!({
            "open": self.open,
            "asking": self.about.asking(),
            "problem": self.problem,
            "whose": self.whose,
            "mismatch": self.mismatch,
            "error": self.about.info.as_ref().and_then(|i| i.as_ref().err()),
            "planned": matches!(&self.about.info, Some(Ok(f)) if f.edits.unsaved),
            "findings": self.findings(false).collect::<Vec<_>>(),
            "hidden": self.findings(true).map(|f| &f.id).collect::<Vec<_>>(),
            "fine": self.report.fine,
        })
    }
}

/// The window's least size, in points.
pub const MIN_SIZE: [f32; 2] = [320.0, 240.0];

/// Draws the window; a drag begun on its bar or an edge, for the app to
/// follow (it never takes the keyboard, so Windows won't move it).
pub fn window(
    ctx: &egui::Context,
    c: &mut Checkup,
    fold: &mut super::title_bar::Fold,
) -> Option<super::title_bar::Hold> {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        // The game keeps the keyboard.
        .with_active(false)
        .with_inner_size([440.0, 640.0])
        .with_min_inner_size(fold.least(MIN_SIZE));
    let ((), hold) = super::title_bar::app_moved(ctx, || {
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("checkup"),
            builder,
            |ui, _class| {
                let bar = super::title_bar::show(ui, WINDOW_TITLE, fold);
                if bar.closed {
                    c.open = false;
                    return;
                }
                if bar.folded {
                    return;
                }
                egui::CentralPanel::default().show(ui, |ui| {
                    super::look::across(ui, |ui| contents(ui, c, f32::INFINITY))
                });
                super::title_bar::resize_edges(ui);
            },
        )
    });
    hold
}

/// What a finding's buttons were pressed for.
enum Press {
    Go(Place),
    Hide(String, bool),
}

/// The window's contents: in its window, or in the panel for a harness
/// run. The list is at most `height` tall.
pub fn contents(ui: &mut Ui, c: &mut Checkup, height: f32) {
    if let Some(problem) = &c.problem {
        super::no_build::show(ui, problem);
        return;
    }
    let working = c.about.asking();
    let facts = match &c.about.info {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Looking your character over...");
            });
            return;
        }
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
            if ui.button("Try again").clicked() {
                c.about.info = None;
                c.refresh();
            }
            return;
        }
        Some(Ok(facts)) => facts,
    };
    if let Some(whose) = &c.whose {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("Level {}, {whose}.", facts.level)).color(MUTED))
                .on_hover_text(
                    "As last imported: something changed in game shows here after the next import",
                );
            if working {
                ui.spinner();
            }
        });
    }
    if let Some(m) = &c.mismatch {
        ui.colored_label(BAD, m);
    }
    if facts.edits.unsaved {
        super::sheet::plan_buttons(
            ui,
            "Planned changes not saved; this list is with them.",
            &mut c.plan,
        );
    }
    let mut press = None;
    let mut toggle = false;
    egui::ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            if c.findings(false).next().is_none() {
                ui.add_space(6.0);
                ui.label(RichText::new("Nothing wrong found.").strong().size(16.0));
            }
            for weight in Weight::ALL {
                let mut of = c.findings(false).filter(|f| f.weight == weight).peekable();
                if of.peek().is_none() {
                    continue;
                }
                ui.add_space(4.0);
                super::look::separator(ui);
                let heading = RichText::new(weight.label()).strong().size(16.0);
                ui.label(match weight {
                    Weight::Broken => heading.color(BAD),
                    Weight::Missing => heading.color(PRICE),
                    Weight::Polish => heading.color(MUTED),
                });
                for f in of {
                    finding(ui, f, false, &mut press);
                }
            }
            if !c.report.fine.is_empty() {
                ui.add_space(4.0);
                super::look::separator(ui);
                // Said, so that a short list reads as "looked at and fine"
                // and not as "not looked at".
                let fine = format!("Fine: {}.", c.report.fine.join(", "));
                ui.label(RichText::new(fine).small().color(MUTED));
            }
            let hidden = c.findings(true).count();
            if hidden > 0 {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{hidden} hidden"))
                            .small()
                            .color(MUTED),
                    );
                    let label = if c.show_hidden { "Put away" } else { "Show" };
                    toggle = ui.small_button(label).clicked();
                });
                if c.show_hidden {
                    for f in c.findings(true) {
                        finding(ui, f, true, &mut press);
                    }
                }
            }
        });
    if toggle {
        c.show_hidden = !c.show_hidden;
    }
    match press {
        Some(Press::Go(place)) => c.go = Some(place),
        Some(Press::Hide(id, hide)) => c.hide(&id, hide),
        None => {}
    }
}

/// One finding: what's wrong, which items or skills, the fix, and its
/// buttons.
fn finding(ui: &mut Ui, f: &Finding, hidden: bool, press: &mut Option<Press>) {
    ui.add_space(4.0);
    ui.push_id(&f.id, |ui| {
        ui.label(RichText::new(&f.title).strong());
        ui.indent("more", |ui| {
            for d in f.details.iter().take(MOST_LINES) {
                match &d.skill {
                    Some(skill) => super::gem_icons::skill_label_small(
                        ui,
                        skill,
                        RichText::new(&d.text).small(),
                    ),
                    None => ui.label(RichText::new(&d.text).small()),
                };
            }
            if let Some(rest) = f.details.get(MOST_LINES..).filter(|r| !r.is_empty()) {
                ui.label(
                    RichText::new(format!("and {} more", rest.len()))
                        .small()
                        .color(MUTED),
                )
                .on_hover_ui(|ui| {
                    for d in rest {
                        match &d.skill {
                            Some(skill) => super::gem_icons::skill_label(ui, skill, &d.text),
                            None => ui.label(&d.text),
                        };
                    }
                });
            }
            ui.label(RichText::new(&f.fix).color(MUTED));
            ui.horizontal(|ui| {
                if let Some(place) = f.place
                    && ui.small_button(place.label()).clicked()
                {
                    *press = Some(Press::Go(place));
                }
                let (label, tip) = if hidden {
                    ("Show again", "Back in the list above")
                } else {
                    (
                        "Hide",
                        "It's meant to be so: leave it out of this build's list",
                    )
                };
                if ui.small_button(label).on_hover_text(tip).clicked() {
                    *press = Some(Press::Hide(f.id.clone(), !hidden));
                }
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pob_calc::TRADER;

    fn facts(spare: u32) -> Result<TraderAnswer, String> {
        Ok(TraderAnswer::Checkup(Box::new(Facts {
            level: 90,
            ascendancy: Some("Assassin".into()),
            ascendancy_used: 8,
            spare_points: spare,
            ..Facts::default()
        })))
    }

    fn asked(c: &mut Checkup) -> u64 {
        let asks = c.take_asks();
        assert_eq!(asks.len(), 1);
        assert_ne!(asks[0].0 & CHECKUP, 0);
        assert_ne!(asks[0].0 & TRADER, 0);
        asks[0].0
    }

    /// Hidden on one build it stays hidden there, also the next time the
    /// app runs, and shows on every other.
    #[test]
    fn a_finding_hidden_stays_hidden_for_its_build() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = Checkup::new(dir.path().to_owned(), true);
        c.open = true;
        c.set_build(Path::new("a.xml"));
        c.refresh();
        let id = asked(&mut c);
        c.answered(id, facts(3));
        assert_eq!(c.findings(false).count(), 1);
        c.hide("spare-points", true);
        assert_eq!(c.findings(false).count(), 0);
        assert_eq!(c.findings(true).count(), 1);
        c.set_build(Path::new("b.xml"));
        assert_eq!(c.findings(false).count(), 1);
        let mut again = Checkup::new(dir.path().to_owned(), true);
        again.set_build(Path::new("a.xml"));
        assert!(again.hidden.contains("spare-points"));
        // Nothing written on the player's own files by a trial run.
        let mut trial = Checkup::new(dir.path().to_owned(), false);
        trial.set_build(Path::new("a.xml"));
        trial.hide("spare-points", false);
        assert!(crate::checkup::hidden(dir.path(), Path::new("a.xml")).contains("spare-points"));
    }

    /// Points in a campaign book not picked up aren't there to spend: the
    /// tracker's word arrives after PoB's, and the list follows.
    #[test]
    fn the_trackers_missed_rewards_change_the_list() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = Checkup::new(dir.path().to_owned(), true);
        c.open = true;
        c.refresh();
        let id = asked(&mut c);
        c.answered(id, facts(2));
        assert_eq!(c.findings(false).next().unwrap().id, "spare-points");
        c.set_missed(vec![Missed {
            id: "book".into(),
            name: "Book".into(),
            act: 5,
            gives: "2 weapon set passive points".into(),
            points: 2,
            hint: String::new(),
        }]);
        let ids: Vec<_> = c.findings(false).map(|f| f.id.as_str()).collect();
        assert_eq!(ids, ["campaign"]);
    }

    /// An answer about the build as it was before a change isn't shown.
    #[test]
    fn an_answer_from_before_a_change_is_asked_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = Checkup::new(dir.path().to_owned(), true);
        c.open = true;
        c.refresh();
        let id = asked(&mut c);
        c.build_changed();
        c.answered(id, facts(3));
        assert!(c.report.findings.is_empty());
        assert!(!c.settled());
        let id = asked(&mut c);
        c.answered(id, facts(0));
        assert!(c.settled());
    }
}
