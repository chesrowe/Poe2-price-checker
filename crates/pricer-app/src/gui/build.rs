//! The Build window: Path of Building's Notes tab and the sharing part of
//! its Import/Export tab, for the character being played. The notes are
//! the build's, kept at once (or with the open plan), as Configuration
//! is. "Build code" is PoB's own code for the build as the app has it
//! (plan included); "Share" sends that code to pobb.in or poe.ninja, as
//! PoB's own "Share" does, and gives the link. Nothing leaves the PC
//! until Share is pressed. "Send to in-game planner" writes the build
//! (plan included) as a PoE2 Build Planner file in the game's Documents
//! folder (`crate::planner`), where the passive tree's "Build Planner"
//! lists it: a file on the PC, sent nowhere. The History tab is
//! [`super::build_history`]'s.
//!
//! The window asks; the app does: [`BuildWindow::take_asks`] are the
//! helper's jobs, [`BuildWindow::take_sets`] the notes saved,
//! [`BuildWindow::take_share`] a code to share and
//! [`BuildWindow::take_open`] a link to open; the answers come back
//! through [`BuildWindow::answered`], [`BuildWindow::set_answered`] and
//! [`BuildWindow::shared`].

use eframe::egui::{self, RichText, Ui};
use pricer_core::pob::{Change, NotesInfo};
use pricer_net::pob_share::ShareSite;
use serde_json::{Value, json};

use super::build_history::HistoryTab;
use super::panel::{BAD, MUTED};
use crate::build_asks::{About, Came, Queue, answer_of};
use crate::pob_calc::{TraderAnswer, TraderAsk};

pub const WINDOW_TITLE: &str = "Build";

/// The bit set in the id of this window's helper jobs (with
/// [`crate::pob_calc::TRADER`], so none replaces another's).
pub const BUILD: u64 = 1 << 52;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Share,
    History,
}

pub struct BuildWindow {
    pub open: bool,
    pub tab: Tab,
    pub history: HistoryTab,
    about: About<NotesInfo>,
    asking_code: Option<u64>,
    /// The in-game planner's file being written, and what came of it (the
    /// line to show: where it went, or why it didn't).
    asking_planner: Option<u64>,
    planner: Option<Result<String, String>>,
    queue: Queue,
    /// The notes as typed, and as the build had them when typing began.
    draft: String,
    held: String,
    sets: Vec<Change>,
    /// Notes saves sent and not yet answered.
    pub setting: usize,
    pub failed: Option<String>,
    pub problem: Option<String>,
    pub whose: Option<String>,
    pub mismatch: Option<String>,
    /// PoB's build code, once made, and the site to share it on.
    code: Option<Result<String, String>>,
    site: ShareSite,
    share: Option<(ShareSite, String)>,
    pub sharing: bool,
    /// The build changed since that share was sent.
    old_share: bool,
    link: Option<Result<String, String>>,
    open_link: Option<String>,
    /// A text box has the keyboard (the window takes it from the game
    /// while one is typed in), and whether it was given it.
    pub typing: bool,
    pub keyboard: bool,
}

impl BuildWindow {
    pub fn new(history: HistoryTab) -> BuildWindow {
        BuildWindow {
            open: false,
            tab: Tab::Share,
            history,
            about: About::new(),
            asking_code: None,
            asking_planner: None,
            planner: None,
            queue: Queue::new(BUILD),
            draft: String::new(),
            held: String::new(),
            sets: Vec::new(),
            setting: 0,
            failed: None,
            problem: None,
            whose: None,
            mismatch: None,
            code: None,
            site: ShareSite::PobbIn,
            share: None,
            sharing: false,
            old_share: false,
            link: None,
            open_link: None,
            typing: false,
            keyboard: false,
        }
    }

    pub fn refresh(&mut self) {
        self.about.ask(&mut self.queue, TraderAsk::Notes);
    }

    pub fn wants_info(&self) -> bool {
        self.about.missing() && self.problem.is_none()
    }

    /// The build was saved, switched, or its plan changed: the notes are
    /// asked again; a code made before is the old build's. For another
    /// build (`other_build`), notes typed and not saved go too: they were
    /// the old build's. (Audit: they stayed in the box, and "Save notes"
    /// then wrote them into the build switched to.)
    pub fn build_changed(&mut self, other_build: bool) {
        if other_build {
            self.draft.clear();
            self.held.clear();
            self.sets.clear();
        }
        self.code = None;
        self.link = None;
        // The same for one still on its way: its answer isn't waited for.
        self.asking_code = None;
        self.share = None;
        self.old_share = self.sharing;
        // "Sent" was the old build's (or the old plan's): sending again is
        // up to the player.
        self.planner = None;
        if self.about.build_changed(self.open) {
            self.refresh();
        }
    }

    pub fn take_asks(&mut self) -> Vec<(u64, TraderAsk)> {
        self.queue.take()
    }

    pub fn take_sets(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.sets)
    }

    pub fn take_share(&mut self) -> Option<(ShareSite, String)> {
        self.share.take()
    }

    pub fn take_open(&mut self) -> Option<String> {
        self.open_link.take()
    }

    /// The notes were saved (or weren't).
    pub fn set_answered(&mut self, answer: &Result<TraderAnswer, String>) {
        self.setting = self.setting.saturating_sub(1);
        self.failed = answer.as_ref().err().cloned();
    }

    /// The share's link, or why there's none.
    pub fn shared(&mut self, link: Result<String, String>) {
        self.sharing = false;
        // Of the build before a change: under this one's name it would be
        // the wrong build handed out.
        if !std::mem::take(&mut self.old_share) {
            self.link = Some(link);
        }
    }

    pub fn answered(&mut self, id: u64, answer: Result<TraderAnswer, String>) {
        if self.asking_planner == Some(id) {
            self.asking_planner = None;
            self.planner = Some(planner_line(answer));
            return;
        }
        if self.asking_code == Some(id) {
            self.asking_code = None;
            self.code = Some(answer_of!(answer, BuildCode));
            return;
        }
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
        self.about.info = Some(match answer {
            Ok(TraderAnswer::Notes(info)) => {
                // What's typed and not saved stays; else the build's own.
                if self.draft == self.held {
                    self.draft.clone_from(&info.text);
                }
                self.held.clone_from(&info.text);
                Ok(info)
            }
            Ok(other) => Err(format!("unexpected answer {other:?}")),
            Err(e) => Err(e),
        });
    }

    pub fn settled(&self) -> bool {
        !(self.open && self.tab == Tab::History && !self.history.settled())
            && !self.about.asking()
            && self.asking_code.is_none()
            && self.asking_planner.is_none()
            && self.queue.is_empty()
            && self.sets.is_empty()
            && self.setting == 0
            && !self.sharing
            && self.share.is_none()
            && !(self.open && self.about.info.is_none() && self.problem.is_none())
    }

    /// The window's state, for the harness.
    pub fn state(&self) -> Value {
        let mut v = json!({
            "open": self.open,
            "asking": self.about.asking(),
            "setting": self.setting,
            "failed": self.failed,
            "problem": self.problem,
            "whose": self.whose,
            "draft": self.draft,
            "site": self.site.label(),
            "sharing": self.sharing,
            "history": self.history.state(),
        });
        match &self.about.info {
            Some(Ok(n)) => {
                v["notes"] = json!(n.text);
                v["planned"] = json!(n.edits.unsaved);
            }
            Some(Err(e)) => v["error"] = json!(e),
            None => {}
        }
        match &self.code {
            Some(Ok(code)) => v["code"] = json!(code),
            Some(Err(e)) => v["code_error"] = json!(e),
            None => {}
        }
        match &self.planner {
            Some(Ok(line)) => v["planner"] = json!(line),
            Some(Err(e)) => v["planner_error"] = json!(e),
            None => {}
        }
        match &self.link {
            Some(Ok(link)) => v["link"] = json!(link),
            Some(Err(e)) => v["link_error"] = json!(e),
            None => {}
        }
        v
    }
}

pub const MIN_SIZE: [f32; 2] = [420.0, 360.0];

pub fn window(
    ctx: &egui::Context,
    b: &mut BuildWindow,
    fold: &mut super::title_bar::Fold,
) -> Option<super::title_bar::Hold> {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        // The game keeps the keyboard (but while a box is typed in).
        .with_active(false)
        .with_inner_size([520.0, 560.0])
        .with_min_inner_size(fold.least(MIN_SIZE));
    let ((), hold) = super::title_bar::app_moved(ctx, || {
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("pob_build"),
            builder,
            |ui, _class| {
                let bar = super::title_bar::show(ui, WINDOW_TITLE, fold);
                if bar.closed {
                    b.open = false;
                    return;
                }
                if bar.folded {
                    // No box to type in: the game gets the keyboard back.
                    b.typing = false;
                    return;
                }
                egui::CentralPanel::default().show(ui, |ui| {
                    super::look::across(ui, |ui| contents(ui, b, f32::INFINITY))
                });
                super::title_bar::resize_edges(ui);
                b.typing = ui.ctx().text_edit_focused();
            },
        )
    });
    hold
}

pub fn contents(ui: &mut Ui, b: &mut BuildWindow, height: f32) {
    if let Some(problem) = &b.problem {
        super::no_build::show(ui, problem);
        return;
    }
    ui.horizontal(|ui| {
        ui.selectable_value(&mut b.tab, Tab::Share, "Notes and share")
            .on_hover_text("Your notes, a code or link to share, the in-game planner");
        ui.selectable_value(&mut b.tab, Tab::History, "History")
            .on_hover_text("How your damage and toughness grew, and what changed when");
    });
    super::look::separator(ui);
    if b.tab == Tab::History {
        super::build_history::contents(ui, &mut b.history, height);
        return;
    }
    let notes = match &b.about.info {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Path of Building is reading your build...");
            });
            return;
        }
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
            if ui.button("Try again").clicked() {
                b.about.info = None;
                b.refresh();
            }
            return;
        }
        Some(Ok(notes)) => notes.clone(),
    };
    ui.horizontal_wrapped(|ui| {
        if let Some(whose) = &b.whose {
            ui.label(RichText::new(format!("Path of Building's build for {whose}.")).color(MUTED));
        }
        if b.about.asking() || b.setting > 0 {
            ui.spinner();
        }
    });
    if let Some(m) = &b.mismatch {
        ui.colored_label(BAD, m);
    }
    if let Some(e) = &b.failed {
        ui.colored_label(BAD, format!("Not done: {e}"));
    }
    egui::ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.label(RichText::new("Share the build").strong());
            ui.label(
                RichText::new(if notes.edits.unsaved {
                    "As the app has it, planned changes included."
                } else {
                    "A code others can import the build from, or a link to it."
                })
                .small()
                .color(MUTED),
            );
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(b.asking_code.is_none(), egui::Button::new("Build code"))
                    .on_hover_text(
                        "Makes the code (the kind Path of Building and build sites read)",
                    )
                    .clicked()
                {
                    b.link = None;
                    b.asking_code = Some(b.queue.ask(TraderAsk::BuildCode));
                }
                if b.asking_code.is_some() {
                    ui.spinner();
                }
            });
            let mut copy: Option<String> = None;
            match &b.code {
                Some(Ok(code)) => {
                    let mut shown = code.as_str();
                    ui.horizontal(|ui| {
                        ui.add(
                            // Monospace: the game's small caps hide the code's case.
                            egui::TextEdit::singleline(&mut shown)
                                .font(egui::TextStyle::Monospace)
                                .desired_width(ui.available_width() - 60.0),
                        );
                        if ui.small_button("Copy").clicked() {
                            copy = Some(code.clone());
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Share on");
                        egui::ComboBox::from_id_salt("pob-build-site")
                            .selected_text(b.site.label())
                            .show_ui(ui, |ui| {
                                for site in ShareSite::ALL {
                                    ui.selectable_value(&mut b.site, site, site.label());
                                }
                            });
                        if ui
                            .add_enabled(!b.sharing, egui::Button::new("Share"))
                            .on_hover_text(
                                "Send the code to the site for a link anyone can open \
                                 (the build is public there)",
                            )
                            .clicked()
                        {
                            b.sharing = true;
                            b.link = None;
                            b.share = Some((b.site, code.clone()));
                        }
                        if b.sharing {
                            ui.spinner();
                        }
                    });
                }
                Some(Err(e)) => {
                    ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
                }
                None => {}
            }
            match &b.link {
                Some(Ok(link)) => {
                    ui.horizontal_wrapped(|ui| {
                        if ui.link(link).clicked() {
                            b.open_link = Some(link.clone());
                        }
                        if ui.small_button("Copy link").clicked() {
                            copy = Some(link.clone());
                        }
                    });
                }
                Some(Err(e)) => {
                    ui.colored_label(BAD, format!("Not shared: {e}"));
                }
                None => {}
            }
            if let Some(text) = copy {
                ui.ctx().copy_text(text);
            }
            super::look::separator(ui);
            planner_section(ui, b, notes.edits.unsaved);
            super::look::separator(ui);
            ui.label(RichText::new("Notes").strong());
            ui.label(
                RichText::new(
                    "Your notes on the build \
                     (^xRRGGBB colours a line from there on). Saved with the build.",
                )
                .small()
                .color(MUTED),
            );
            ui.add(
                egui::TextEdit::multiline(&mut b.draft)
                    .desired_rows(10)
                    .desired_width(f32::INFINITY),
            );
            let changed = b.draft != b.held;
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(changed && b.setting == 0, egui::Button::new("Save notes"))
                    .clicked()
                {
                    b.failed = None;
                    b.sets.push(Change::Notes {
                        text: b.draft.clone(),
                    });
                }
                if changed && ui.small_button("Back to the build's").clicked() {
                    b.draft.clone_from(&b.held);
                }
            });
            if !b.held.trim().is_empty() {
                ui.collapsing("As they show, with colours", |ui| {
                    for line in b.held.lines() {
                        ui.label(super::sheet::coloured(ui, line));
                    }
                });
            }
        });
}

/// What a send to the in-game planner came to, in one line. The passive
/// tree window's button says it too, so both read the same.
pub fn planner_line(answer: Result<TraderAnswer, String>) -> Result<String, String> {
    match answer {
        Ok(TraderAnswer::Planner(sent)) => Ok(sent.line()),
        Ok(other) => Err(format!("unexpected answer {other:?}")),
        Err(e) => Err(e),
    }
}

/// "In-game planner": the build sent to PoE2's Build Planner (the passive
/// tree's button, top left), which highlights its passives in game.
fn planner_section(ui: &mut Ui, b: &mut BuildWindow, planned: bool) {
    ui.label(RichText::new("In-game planner").strong());
    ui.label(
        RichText::new(if planned {
            "The build with its planned changes, for the game's Build Planner \
             (passive tree, top left): it highlights the passives to take."
        } else {
            "The build for the game's Build Planner (passive tree, top left): \
             it highlights the passives to take."
        })
        .small()
        .color(MUTED),
    );
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(
                b.asking_planner.is_none(),
                egui::Button::new("Send to in-game planner"),
            )
            .on_hover_text(
                "Write it to Documents\\My Games\\Path of Exile 2\\BuildPlanner, where \
                 the game lists planner builds (sending it again replaces it)",
            )
            .clicked()
        {
            b.planner = None;
            b.asking_planner = Some(b.queue.ask(TraderAsk::Planner { name: None }));
        }
        if b.asking_planner.is_some() {
            ui.spinner();
        }
        // Clearable at any time (Ches, 2026-12-19): every build the app
        // sent comes off the game's list, the optimizer's too; files the
        // app didn't write (poe.ninja's) stay. Plain file deletes, done
        // here: no Path of Building needed, so it works even while the
        // build can't be read.
        if ui
            .button("Clear from in-game planner")
            .on_hover_text(
                "Take every build this app sent off the game's Build Planner list \
                 (builds from elsewhere, like poe.ninja's, stay)",
            )
            .clicked()
        {
            b.planner = Some(match crate::planner::remove_all(None) {
                Ok(gone) if gone.is_empty() => {
                    Ok("Nothing of this app's was in the in-game planner.".to_owned())
                }
                Ok(gone) => Ok(format!(
                    "Cleared from the in-game planner: {}",
                    gone.iter()
                        .filter_map(|p| p.file_stem())
                        .map(|n| n.to_string_lossy())
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
                Err(e) => Err(format!("{e:#}")),
            });
        }
    });
    match &b.planner {
        Some(Ok(line)) => {
            ui.label(RichText::new(line).color(super::panel::RISING));
        }
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Not sent: {e}"));
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pricer_core::pob::NotesInfo;

    fn notes(text: &str) -> Result<TraderAnswer, String> {
        Ok(TraderAnswer::Notes(NotesInfo {
            text: text.into(),
            edits: Default::default(),
        }))
    }

    /// Answers the notes asked for last.
    fn answer(b: &mut BuildWindow, text: &str) {
        let (id, _) = b.take_asks().pop().expect("the notes asked for");
        b.answered(id, notes(text));
    }

    // Audit: notes typed for one build stayed in the box after switching
    // builds, and saving them wrote them into the other build.
    #[test]
    fn notes_typed_for_one_build_dont_follow_to_another() {
        let mut b = BuildWindow::new(HistoryTab::new(std::path::PathBuf::new(), false));
        b.open = true;
        b.refresh();
        answer(&mut b, "build A's notes");
        b.draft = "typed for A".into();
        // The same build saved: what's typed stays.
        b.build_changed(false);
        answer(&mut b, "build A's notes, saved");
        assert_eq!(b.draft, "typed for A");
        // Another build: its own notes.
        b.build_changed(true);
        answer(&mut b, "build B's notes");
        assert_eq!(b.draft, "build B's notes");
    }

    /// "Sent to the in-game planner" says where it went, and goes once the
    /// build (or its plan) changes: what was sent is no longer the build.
    #[test]
    fn a_send_to_the_planner_is_shown_until_the_build_changes() {
        let mut b = BuildWindow::new(HistoryTab::new(std::path::PathBuf::new(), false));
        let id = b.queue.ask(TraderAsk::Planner { name: None });
        b.asking_planner = Some(id);
        assert!(!b.settled());
        b.answered(
            id,
            Ok(TraderAnswer::Planner(crate::planner::Sent {
                path: "BuildPlanner/A.build".into(),
                summary: "3 passives, 1 skill, 0 gear slots".into(),
                missing: 0,
                note: None,
            })),
        );
        assert_eq!(
            b.state()["planner"],
            "Sent to the in-game planner as A.build (3 passives, 1 skill, 0 gear slots)"
        );
        b.build_changed(false);
        assert!(b.state().get("planner").is_none());
    }

    /// A code (or a share's link) still on its way when the build changes
    /// is the old build's: shown under the new one's name, the wrong build
    /// would be handed out.
    #[test]
    fn a_code_or_link_on_its_way_goes_with_the_build() {
        let mut b = BuildWindow::new(HistoryTab::new(std::path::PathBuf::new(), false));
        let id = b.queue.ask(TraderAsk::BuildCode);
        b.asking_code = Some(id);
        b.sharing = true;
        b.build_changed(true);
        b.answered(id, Ok(TraderAnswer::BuildCode("the old build".into())));
        assert!(b.state().get("code").is_none());
        b.shared(Ok("https://pobb.in/old".into()));
        assert!(b.state().get("link").is_none());
        assert!(!b.sharing);
        // The next one is this build's.
        b.sharing = true;
        b.shared(Ok("https://pobb.in/new".into()));
        assert_eq!(b.state()["link"], "https://pobb.in/new");
    }
}
