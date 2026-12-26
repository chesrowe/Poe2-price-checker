//! "Compare with my build" in the optimizer window: a search's result (the
//! quick answer, or a long search's find) beside the build it was
//! found on, every stat now, after and the change, and each of the build's
//! skill rotations (`pricer_core::build_compare`).
//!
//! Ches (2026-12-24) couldn't tell what a find's "+57.8%" was made of
//! ("idk if that's EHP vs DPS or what") and asked for "all the differences
//! between what you currently have and the optimizers recommendation". The
//! short version, from the numbers a search keeps, is on the gain's hover;
//! this is all of it, opened in place under the result it's of.
//!
//! It's worked out when opened (a PoB of its own, some seconds), so finds
//! from before it existed have it too.

use eframe::egui::{self, RichText, Ui};
use pricer_core::build_compare::{BuildCompare, RotationRow, Row};
use pricer_core::pob::thousands;

use super::long::FindId;
use super::{BAD, MUTED, Optimizer, RISING, card, edge, heading};
use crate::pob_calc::{CompareAsk, TraderAnswer, TraderAsk};

/// The result a comparison is of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Of {
    /// The quick search's.
    Search,
    Find(FindId),
}

/// The one comparison open. One at a time: each is a screen tall, and
/// working one out loads another PoB.
#[derive(Default)]
pub struct Comparison {
    open: Option<(Of, Result<CompareAsk, String>)>,
    /// The ask being worked out, and the job's id.
    asking: Option<(u64, CompareAsk)>,
    done: Option<(CompareAsk, Result<BuildCompare, String>)>,
    /// The rotations each result compared so far lowers ("Bossing
    /// -42.1%"), for its row once the comparison is closed: a find that
    /// adds DPS can still cost a rotation nearly half of its own (Ches's
    /// find, 2026-12-24). Only what a comparison worked out: doing it for
    /// every row would keep another PoB busy beside the search and the
    /// game.
    lowered: Vec<(Of, Vec<String>)>,
}

/// The rotations the change lowers by half a percent or more (less is the
/// rotation's own rounding, not worth a warning).
fn lowered(c: &BuildCompare) -> Vec<String> {
    c.rotations
        .iter()
        .filter_map(|r| match (&r.before, &r.after) {
            (Ok(b), Ok(a)) if *b > 0.0 => {
                let change = (a / b - 1.0) * 100.0;
                (change <= -0.5).then(|| format!("{} {change:.1}%", r.name))
            }
            _ => None,
        })
        .collect()
}

impl Comparison {
    pub fn is_open(&self, of: &Of) -> bool {
        self.open.as_ref().is_some_and(|(o, _)| o == of)
    }

    pub fn working(&self) -> bool {
        self.asking.is_some() || self.wanted().is_some()
    }

    /// Opens the comparison of `of`, or closes it when it's the one open.
    /// Opened again it's worked out again: a rotation may have been edited
    /// since, which the ask doesn't tell.
    pub fn toggle(&mut self, of: Of, ask: Result<CompareAsk, String>) {
        self.done = None;
        self.open = (!self.is_open(&of)).then_some((of, ask));
    }

    /// The open one's result as it is now: with a tick changed in the
    /// quick answer it's worked out again.
    pub fn follow(&mut self, of: &Of, ask: Result<CompareAsk, String>) {
        if let Some((o, now)) = &mut self.open
            && o == of
        {
            if *now != ask {
                self.lowered.retain(|(o, _)| o != of);
            }
            *now = ask;
        }
    }

    /// What's open and neither known nor being worked out. Not while
    /// another is: its answer is dropped when it comes, and this one goes.
    fn wanted(&self) -> Option<&CompareAsk> {
        let (_, Ok(ask)) = self.open.as_ref()? else {
            return None;
        };
        let known = self.done.as_ref().is_some_and(|(a, _)| a == ask);
        (!known && self.asking.is_none()).then_some(ask)
    }

    /// The next to ask, with the id `id` gives it.
    pub fn next_ask(&mut self, id: impl FnOnce(TraderAsk) -> u64) {
        if let Some(ask) = self.wanted().cloned() {
            let job = id(TraderAsk::Compare(Box::new(ask.clone())));
            self.asking = Some((job, ask));
        }
    }

    /// Takes the answer, if `id` is this one's.
    pub fn answered(&mut self, id: u64, answer: &Result<TraderAnswer, String>) -> bool {
        if self.asking.as_ref().is_none_or(|(asked, _)| *asked != id) {
            return false;
        }
        if let Some((_, ask)) = self.asking.take() {
            let result = match answer {
                Ok(TraderAnswer::Compared(c)) => Ok((**c).clone()),
                Ok(other) => Err(format!("unexpected answer {other:?}")),
                Err(e) => Err(e.clone()),
            };
            // Only the open one's: an answer to another ask is of a result
            // that has changed or been closed since.
            if let (Some((of, Ok(open))), Ok(c)) = (&self.open, &result)
                && *open == ask
            {
                self.lowered.retain(|(o, _)| o != of);
                self.lowered.push((of.clone(), lowered(c)));
            }
            self.done = Some((ask, result));
        }
        true
    }

    /// The rotations `of` is known to lower.
    pub fn lowers(&self, of: &Of) -> Vec<String> {
        self.lowered
            .iter()
            .find(|(o, _)| o == of)
            .map(|(_, l)| l.clone())
            .unwrap_or_default()
    }

    /// A new quick search: what was known of the last one's result isn't
    /// about this one's.
    pub fn forget_search(&mut self) {
        self.lowered.retain(|(o, _)| *o != Of::Search);
    }

    fn result(&self) -> Option<&Result<BuildCompare, String>> {
        let (_, Ok(ask)) = self.open.as_ref()? else {
            return None;
        };
        self.done.as_ref().filter(|(a, _)| a == ask).map(|(_, r)| r)
    }

    /// For the harness.
    pub fn state(&self) -> serde_json::Value {
        let row = |r: &Row| {
            serde_json::json!({
                "stat": r.label, "before": r.before, "after": r.after,
                "change": r.change, "good": r.good,
            })
        };
        let error = match (&self.open, self.result()) {
            (Some((_, Err(e))), _) | (_, Some(Err(e))) => Some(e.clone()),
            _ => None,
        };
        let c = self.result().and_then(|r| r.as_ref().ok());
        serde_json::json!({
            "open": self.open.is_some(),
            "working": self.working(),
            "error": error,
            "skill": c.and_then(|c| c.skill.clone()),
            "rows": c.map(|c| c.rows.iter().map(row).collect::<Vec<_>>()),
            "unchanged": c.map(|c| c.unchanged),
            "rotations": c.map(|c| c.rotations.iter().map(|r| r.name.clone()).collect::<Vec<_>>()),
        })
    }
}

/// The button that opens and closes `of`'s comparison; true when pressed.
pub fn button(ui: &mut Ui, o: &Optimizer, of: &Of, can: bool) -> bool {
    let open = o.compare.is_open(of);
    ui.add_enabled(
        can,
        egui::Button::new(if open {
            "Hide the comparison"
        } else {
            "Compare with my build"
        }),
    )
    .on_hover_text(
        "Every stat that changes: what it is now, what it would be, and the difference, with \
         your skill rotations' DPS",
    )
    .on_disabled_hover_text("Once the search stops")
    .clicked()
}

/// The comparison, when `of`'s is the one open. `score`: what the search's
/// score is, in words.
pub fn show(ui: &mut Ui, o: &Optimizer, of: &Of, score: Option<&str>) {
    let Some((_, ask)) = o.compare.open.as_ref().filter(|(open, _)| open == of) else {
        return;
    };
    let fill = egui::Color32::from_rgb(18, 19, 24);
    card(ui, fill, edge(ui), |ui| {
        heading(ui, "Your build against this one");
        if let Some(score) = score {
            ui.label(RichText::new(score).color(MUTED));
        }
        let ask = match ask {
            Ok(ask) => ask,
            Err(e) => {
                ui.colored_label(BAD, format!("Can't compare it: {e}"));
                return;
            }
        };
        if let Some(note) = &ask.result.note {
            ui.label(RichText::new(note).color(super::PRICE));
        }
        match o.compare.result() {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Working out both builds. This can take half a minute.");
                });
            }
            Some(Err(e)) => {
                ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
            }
            Some(Ok(c)) => whole(ui, c),
        }
    });
}

fn whole(ui: &mut Ui, c: &BuildCompare) {
    if !c.rotations.is_empty() {
        ui.add_space(4.0);
        heading(ui, "Your skill rotations");
        table(ui, "rotations", ["Rotation (DPS)", NOW, WITH], |ui| {
            for r in &c.rotations {
                rotation_row(ui, r);
            }
        });
        for r in &c.rotations {
            if let Some(e) = r.before.as_ref().err().or(r.after.as_ref().err()) {
                ui.label(
                    RichText::new(format!("{} couldn't be worked out: {e}", r.name))
                        .small()
                        .color(MUTED),
                );
            }
        }
    }
    ui.add_space(4.0);
    heading(ui, "Every stat that changes");
    if let Some(skill) = &c.skill {
        super::super::gem_icons::skill_label(
            ui,
            skill,
            RichText::new(format!("Damage is from {skill}.")).color(MUTED),
        );
    }
    if c.rows.is_empty() {
        ui.label("None: every stat stays the same.");
    } else {
        rows_table(ui, "stats", &c.rows);
    }
    if c.unchanged > 0 {
        ui.label(
            RichText::new(match c.unchanged {
                1 => "1 other stat stays the same.".to_owned(),
                n => format!("{n} other stats stay the same."),
            })
            .small()
            .color(MUTED),
        );
    }
    if let Some((skill, rows)) = &c.second
        && !rows.is_empty()
    {
        ui.add_space(4.0);
        heading(ui, "Weapon set 2");
        super::super::gem_icons::skill_label(
            ui,
            skill,
            RichText::new(format!("Damage is from {skill}.")).color(MUTED),
        );
        rows_table(ui, "second", rows);
    }
}

/// The four columns, headed.
/// The sides of a comparison with a result.
const NOW: &str = "Now";
const WITH: &str = "With this";

fn table(ui: &mut Ui, id: &str, heads: [&str; 3], add: impl FnOnce(&mut Ui)) {
    egui::Grid::new(("build-compare", id))
        .num_columns(4)
        .spacing([24.0, 3.0])
        .striped(true)
        .show(ui, |ui| {
            for name in heads.into_iter().chain(["Change"]) {
                ui.label(RichText::new(name).small().color(MUTED));
            }
            ui.end_row();
            add(ui);
        });
}

fn cell(ui: &mut Ui, text: &str) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.label(text);
    });
}

fn change_cell(ui: &mut Ui, text: &str, good: bool) {
    ui.label(RichText::new(text).color(match (text, good) {
        ("the same", _) => MUTED,
        (_, true) => RISING,
        (_, false) => BAD,
    }));
}

pub fn rows_table(ui: &mut Ui, id: &str, rows: &[Row]) {
    sides_table(ui, id, [NOW, WITH], rows);
}

/// [`rows_table`] with its two sides named: two dates of the build history.
pub fn sides_table(ui: &mut Ui, id: &str, [before, after]: [&str; 2], rows: &[Row]) {
    table(ui, id, ["Stat", before, after], |ui| {
        let mut group = rows.first().map(|r| r.group);
        for r in rows {
            // The sidebar's own groups, told apart by a gap.
            if group != Some(r.group) {
                group = Some(r.group);
                ui.add_space(4.0);
                ui.end_row();
            }
            ui.label(&r.label);
            cell(ui, r.before.as_deref().unwrap_or("none"));
            cell(ui, r.after.as_deref().unwrap_or("none"));
            let gone = if r.good { "better" } else { "worse" };
            let change = if r.change.is_empty() { gone } else { &r.change };
            change_cell(ui, change, r.good);
            ui.end_row();
        }
    });
}

fn rotation_row(ui: &mut Ui, r: &RotationRow) {
    ui.label(&r.name);
    for side in [&r.before, &r.after] {
        cell(ui, &side.as_ref().map_or("?".to_owned(), |v| thousands(*v)));
    }
    match r.change() {
        Some((text, good)) => change_cell(ui, &text, good),
        None => {
            ui.label("");
        }
    }
    ui.end_row();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pob_calc::PlannerBuild;

    fn ask(name: &str) -> CompareAsk {
        CompareAsk {
            result: PlannerBuild {
                name: name.into(),
                xml: String::new(),
                changes: Vec::new(),
                note: None,
            },
            skill: None,
            second: None,
        }
    }

    /// A result's row goes on saying which rotations it lowers once its
    /// comparison is closed, until the result is another.
    #[test]
    fn a_lowered_rotation_is_remembered() {
        let row = |name: &str, b, a| RotationRow {
            name: name.into(),
            before: Ok(b),
            after: Ok(a),
        };
        let compared = BuildCompare {
            rotations: vec![
                row("Mapping", 100.0, 120.0),
                row("Bossing", 1000.0, 579.0),
                row("Knives", 1000.0, 999.0),
            ],
            ..Default::default()
        };
        let mut c = Comparison::default();
        c.toggle(Of::Search, Ok(ask("a")));
        c.next_ask(|_| 1);
        assert!(c.lowers(&Of::Search).is_empty(), "not known yet");
        c.answered(1, &Ok(TraderAnswer::Compared(Box::new(compared))));
        c.toggle(Of::Search, Ok(ask("a")));
        assert_eq!(c.lowers(&Of::Search), ["Bossing -42.1%"]);
        c.toggle(Of::Search, Ok(ask("a")));
        c.follow(&Of::Search, Ok(ask("a")));
        assert_eq!(c.lowers(&Of::Search).len(), 1, "the same result still");
        c.follow(&Of::Search, Ok(ask("b")));
        assert!(c.lowers(&Of::Search).is_empty(), "other ticks");
    }

    /// One is worked out at a time, and an answer for one closed or
    /// changed meanwhile isn't shown as the open one's.
    #[test]
    fn an_answer_is_only_shown_for_what_it_was_asked_of() {
        let mut c = Comparison::default();
        c.toggle(Of::Search, Ok(ask("a")));
        c.next_ask(|_| 1);
        // A tick changed while PoB works: nothing more is asked yet.
        c.follow(&Of::Search, Ok(ask("b")));
        c.next_ask(|_| panic!("one at a time"));
        assert!(c.answered(1, &Ok(TraderAnswer::Compared(Box::default()))));
        assert!(c.result().is_none(), "that was the old ticks'");
        c.next_ask(|_| 2);
        assert!(!c.answered(1, &Err("late".into())));
        assert!(c.answered(2, &Ok(TraderAnswer::Compared(Box::default()))));
        assert!(matches!(c.result(), Some(Ok(_))));
        assert!(!c.working());
        // Pressed again: closed.
        c.toggle(Of::Search, Ok(ask("b")));
        assert!(!c.is_open(&Of::Search));
        assert!(!c.working());
    }
}
