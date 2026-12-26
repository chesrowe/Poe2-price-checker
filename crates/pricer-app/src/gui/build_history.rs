//! The Build window's History tab: how strong the character was at each
//! import, by day and level, and what changed between any two of them
//! (Ches's pick from the ideas list, 2026-12-26: "Keeps every import and
//! charts boss damage and toughness by day and level. Click two dates to
//! see what changed").
//!
//! A tab and not a window of its own, as every new screen: Ches wants as
//! few windows as possible (2026-12-26). The files and the numbers are
//! [`crate::build_history`]'s, worked out on its own thread while the tab
//! is open; this only shows them.
//!
//! Damage and toughness are two charts over the same days, never one with
//! two scales: where two such lines cross would mean nothing.

use std::collections::BTreeMap;
use std::path::PathBuf;

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::build_compare::Row;
use pricer_core::build_history::{Change, Entry, Ruler, day_and_time};
use pricer_core::pob::dps_number;
use pricer_core::road::short;
use serde_json::{Value, json};

use super::gem_icons::skill_label;
use super::optimizer::compare::sides_table;
use super::panel::{BAD, MUTED, RISING};
use crate::build_history::{Ask, Compared, MAIN_SKILL, Shown, Worker, local};

/// Entries listed before "Show older ones": some days' worth.
const LISTED: usize = 30;

const DAMAGE: Color32 = Color32::from_rgb(217, 119, 60);
const TOUGHNESS: Color32 = Color32::from_rgb(76, 145, 214);
const GRID: Color32 = Color32::from_gray(60);

pub struct HistoryTab {
    cache_dir: PathBuf,
    /// Numbers worked out are written: not in a trial run on the player's
    /// own files.
    keep: bool,
    /// Started when the tab is first opened.
    worker: Option<Worker>,
    ask: Option<Ask>,
    /// Why there is nothing to show.
    nobody: bool,
    /// The dates clicked, two at most, in the order they were.
    picked: Vec<u64>,
    /// The older ones are listed too.
    all: bool,
    /// The entry under the mouse, marked on both charts.
    hovered: Option<u64>,
    /// Another rotation picked for the damage, for the app to keep.
    keep_damage: Option<String>,
}

impl HistoryTab {
    pub fn new(cache_dir: PathBuf, keep: bool) -> HistoryTab {
        HistoryTab {
            cache_dir,
            keep,
            worker: None,
            ask: None,
            nobody: false,
            picked: Vec::new(),
            all: false,
            hovered: None,
            keep_damage: None,
        }
    }

    /// The tab shows the character `whose` (PoB's hash, and the build file
    /// in use); `None`: a build of no character's.
    pub fn follow(
        &mut self,
        ctx: &egui::Context,
        whose: Option<(String, PathBuf)>,
        skill: &str,
        damage_of: &str,
    ) {
        self.nobody = whose.is_none();
        let ask = whose.map(|(character, build)| Ask {
            cache_dir: self.cache_dir.clone(),
            character,
            build,
            skill: skill.to_owned(),
            damage_of: (!damage_of.is_empty()).then(|| damage_of.to_owned()),
            keep: self.keep,
        });
        let who = |a: &Option<Ask>| a.as_ref().map(|a| a.character.clone());
        if who(&ask) != who(&self.ask) {
            // Another character's dates.
            self.picked.clear();
        }
        self.ask = ask;
        let compare = self.pair();
        self.worker
            .get_or_insert_with(|| {
                let ctx = ctx.clone();
                Worker::new(move || ctx.request_repaint())
            })
            .follow(self.ask.clone(), compare);
    }

    /// The tab isn't shown: its Path of Building is let go.
    pub fn rest(&mut self) {
        self.ask = None;
        if let Some(worker) = &self.worker {
            worker.follow(None, None);
        }
    }

    pub fn take_keep_damage(&mut self) -> Option<String> {
        self.keep_damage.take()
    }

    /// The two dates picked, the older first.
    fn pair(&self) -> Option<(u64, u64)> {
        match self.picked[..] {
            [a, b] => Some((a.min(b), a.max(b))),
            _ => None,
        }
    }

    /// A date was clicked: a third one starts over, a picked one is let go.
    fn click(&mut self, at: u64) {
        if let Some(i) = self.picked.iter().position(|p| *p == at) {
            self.picked.remove(i);
            return;
        }
        if self.picked.len() == 2 {
            self.picked.clear();
        }
        self.picked.push(at);
    }

    /// What there is to show, if it is of what is asked for.
    fn shown(&self) -> Option<Shown> {
        let shown = self.worker.as_ref()?.shown();
        // Another rotation picked: the list stays, its numbers come.
        let same =
            shown.of.as_ref().map(|a| &a.character) == self.ask.as_ref().map(|a| &a.character);
        (self.ask.is_some() && same).then_some(shown)
    }

    pub fn settled(&self) -> bool {
        self.nobody || self.ask.is_some() && self.worker.as_ref().is_some_and(Worker::settled)
    }

    /// The tab's state, for the harness.
    pub fn state(&self) -> Value {
        let mut v = json!({ "nobody": self.nobody, "picked": self.picked });
        let Some(shown) = self.shown() else { return v };
        v["damage_of"] = json!(shown.ruler.damage_of);
        v["left"] = json!(shown.left);
        v["waiting"] = json!(shown.waiting);
        let entries: Vec<_> = shown
            .history
            .entries
            .iter()
            .map(|e| {
                let n = Numbers::of(e, &shown.ruler);
                json!({ "at": e.at, "level": e.level, "changed": e.changed,
                    "damage": n.damage, "toughness": n.toughness, "todays": n.todays })
            })
            .collect();
        v["entries"] = json!(entries);
        match &shown.compared {
            Some(Ok(c)) if Some((c.from, c.to)) == self.pair() => {
                v["compared"] = json!({ "changes": c.changes });
                match &c.stats {
                    Some(Ok(s)) => {
                        v["compared"]["stats"] =
                            json!(s.rows.iter().map(|r| &r.label).collect::<Vec<_>>());
                    }
                    Some(Err(e)) => v["compared"]["error"] = json!(e),
                    None => {}
                }
            }
            Some(Err(e)) if self.pair().is_some() => v["compared_error"] = json!(e),
            _ => {}
        }
        v
    }
}

/// An entry's numbers, as shown.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Numbers<'a> {
    damage: Option<f64>,
    toughness: Option<f64>,
    /// By today's rules; else from before, or as it was imported.
    todays: bool,
    problem: Option<&'a str>,
}

impl Numbers<'_> {
    fn of<'a>(e: &'a Entry, ruler: &Ruler) -> Numbers<'a> {
        let m = e.measures.get(&ruler.damage_of);
        Numbers {
            damage: m.and_then(|m| m.damage),
            toughness: m.and_then(|m| m.toughness).or(e.toughness),
            todays: ruler.fits(e),
            problem: m.and_then(|m| m.problem.as_deref()),
        }
    }
}

/// `26 Dec 14:05`, by the player's clock.
fn when(at: u64) -> String {
    let (_, date, time) = day_and_time(local(at));
    format!("{date} {time}")
}

fn damage_name(of: &str) -> &str {
    if of == MAIN_SKILL {
        "Main skill alone"
    } else {
        of
    }
}

pub fn contents(ui: &mut Ui, h: &mut HistoryTab, height: f32) {
    if h.nobody {
        ui.label("The history starts with your next import: this build isn't from a character.");
        return;
    }
    let Some(shown) = h.shown() else {
        ui.spinner();
        return;
    };
    let entries = &shown.history.entries;
    if entries.is_empty() {
        ui.label("Nothing kept yet.");
        ui.label(
            RichText::new(
                "From now on, every import that finds something new on your character is \
                 kept here.",
            )
            .color(MUTED),
        );
        return;
    }
    egui::ScrollArea::vertical()
        .id_salt("build-history")
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            top(ui, h, &shown);
            let was = h.hovered.take();
            let points = |of: fn(&Numbers) -> Option<f64>| -> Vec<Point> {
                entries
                    .iter()
                    .filter_map(|e| {
                        let n = Numbers::of(e, &shown.ruler);
                        Some(Point {
                            at: e.at,
                            value: of(&n)?,
                            todays: n.todays,
                        })
                    })
                    .collect()
            };
            let of = damage_name(&shown.ruler.damage_of);
            chart(
                ui,
                h,
                &shown,
                was,
                &format!("Damage per second ({of})"),
                DAMAGE,
                &points(|n| n.damage),
            );
            chart(
                ui,
                h,
                &shown,
                was,
                "Toughness (effective hit pool)",
                TOUGHNESS,
                &points(|n| n.toughness),
            );
            super::look::separator(ui);
            match h.pair() {
                Some(pair) => compared(ui, h, &shown, pair),
                None if entries.len() < 2 => {
                    ui.label(
                        RichText::new("Once a second date is here, click two to see what changed.")
                            .color(MUTED),
                    );
                }
                None if h.picked.is_empty() => {
                    ui.label(RichText::new("Click two dates to see what changed.").color(MUTED));
                }
                None => {
                    ui.label(
                        RichText::new(format!(
                            "{} picked: click another date to see what changed.",
                            when(h.picked[0])
                        ))
                        .color(MUTED),
                    );
                }
            }
            super::look::separator(ui);
            list(ui, h, &shown);
        });
}

/// What the damage is of, and how far the numbers are.
fn top(ui: &mut Ui, h: &mut HistoryTab, shown: &Shown) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Damage by");
        let of = &shown.ruler.damage_of;
        egui::ComboBox::from_id_salt("build-history-damage")
            .selected_text(damage_name(of))
            .show_ui(ui, |ui| {
                let all = shown.rotations.iter().map(String::as_str);
                for name in all.chain([MAIN_SKILL]) {
                    if ui.selectable_label(of == name, damage_name(name)).clicked() && of != name {
                        h.keep_damage = Some(name.to_owned());
                    }
                }
            })
            .response
            .on_hover_text(
                "Your skill rotations (the Skill rotation window), or the main skill alone",
            );
    });
    if shown.left == 0 {
        return;
    }
    if let Some(why) = &shown.waiting {
        ui.label(RichText::new(why).small().color(BAD));
        return;
    }
    let total = shown.history.entries.len();
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(
            RichText::new(format!("Working out {} of {total}", total - shown.left + 1))
                .small()
                .color(MUTED),
        )
        .on_hover_text(
            "Every build is counted by today's rules, so that only your character \
             changes the lines. It goes on while this tab is open.",
        );
    });
}

struct Point {
    at: u64,
    value: f64,
    todays: bool,
}

/// One line over the days, from nothing up, so that twice as high is twice
/// as much. A hollow point's number is from before, or isn't there yet.
fn chart(
    ui: &mut Ui,
    h: &mut HistoryTab,
    shown: &Shown,
    was: Option<u64>,
    title: &str,
    colour: Color32,
    points: &[Point],
) {
    const HEIGHT: f32 = 96.0;
    const LEFT: f32 = 46.0;
    const BELOW: f32 = 28.0;
    ui.add_space(4.0);
    ui.label(RichText::new(title).strong());
    let size = egui::vec2(ui.available_width(), HEIGHT + BELOW);
    let (whole, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, title));
    let plot = egui::Rect::from_min_max(
        whole.min + egui::vec2(LEFT, 6.0),
        whole.max - egui::vec2(8.0, BELOW),
    );
    let entries = &shown.history.entries;
    let (Some(first), Some(last)) = (entries.first(), entries.last()) else {
        return;
    };
    let span = (last.at - first.at) as f32;
    // By the clock, and one entry alone in the middle.
    let x = |at: u64| match span {
        s if s > 0.0 => plot.left() + plot.width() * (at.saturating_sub(first.at)) as f32 / s,
        _ => plot.center().x,
    };
    let top = points.iter().map(|p| p.value).fold(0.0, f64::max) * 1.05;
    let y = |v: f64| match top {
        t if t > 0.0 => plot.bottom() - plot.height() * (v / t) as f32,
        _ => plot.bottom(),
    };
    let painter = ui.painter_at(whole);
    let font = egui::TextStyle::Small.resolve(ui.style());
    for part in [0.0, 0.5, 1.0] {
        let line = plot.bottom() - plot.height() * part;
        painter.hline(plot.x_range(), line, egui::Stroke::new(1.0, GRID));
        if top > 0.0 {
            painter.text(
                egui::pos2(plot.left() - 6.0, line),
                egui::Align2::RIGHT_CENTER,
                short(top * f64::from(part)),
                font.clone(),
                MUTED,
            );
        }
    }
    // Days in the first line below and levels in the second, each where it
    // begins and where there is room for it.
    let mut free = [f32::MIN; 2];
    let mut told: [Option<String>; 2] = [None, None];
    for e in entries {
        let words = [day_and_time(local(e.at)).1, format!("Lv {}", e.level)];
        for (row, text) in words.into_iter().enumerate() {
            if told[row].as_ref() == Some(&text) {
                continue;
            }
            let galley = painter.layout_no_wrap(text.clone(), font.clone(), MUTED);
            let width = galley.size().x;
            // Inside the chart at both ends.
            let left = (x(e.at) - width / 2.0).clamp(whole.left(), whole.right() - width);
            if left < free[row] {
                continue;
            }
            free[row] = left + width + 10.0;
            told[row] = Some(text);
            let line = plot.bottom() + 3.0 + row as f32 * 12.0;
            painter.galley(egui::pos2(left, line), galley, MUTED);
        }
    }
    let nearest = response.hover_pos().and_then(|p| {
        let far = |e: &&Entry| (x(e.at) - p.x).abs();
        entries.iter().min_by(|a, b| far(a).total_cmp(&far(b)))
    });
    if let Some(e) = nearest {
        h.hovered = Some(e.at);
        if response.clicked() {
            h.click(e.at);
        }
    }
    // Both charts mark the one under the mouse; the one drawn before it
    // knows from the last frame.
    let upright = |at, c| painter.vline(x(at), plot.y_range(), egui::Stroke::new(1.0, c));
    if let Some(at) = h.hovered.or(was) {
        upright(at, MUTED);
    }
    for at in &h.picked {
        upright(*at, Color32::WHITE);
    }
    let line: Vec<egui::Pos2> = points
        .iter()
        .map(|p| egui::pos2(x(p.at), y(p.value)))
        .collect();
    painter.add(egui::Shape::line(
        line.clone(),
        egui::Stroke::new(2.0, colour),
    ));
    let ground = ui.visuals().panel_fill;
    for (p, at) in points.iter().zip(line) {
        let picked = h.picked.contains(&p.at);
        let r = if picked || h.hovered == Some(p.at) {
            5.0
        } else {
            3.5
        };
        painter.circle(
            at,
            r,
            if p.todays { colour } else { ground },
            egui::Stroke::new(1.5, if picked { Color32::WHITE } else { colour }),
        );
    }
    if let Some(e) = nearest {
        response.on_hover_ui_at_pointer(|ui| hover(ui, e, &shown.ruler));
    }
}

/// An entry whole, over a chart.
fn hover(ui: &mut Ui, e: &Entry, ruler: &Ruler) {
    let n = Numbers::of(e, ruler);
    ui.label(RichText::new(format!("{}, level {}", when(e.at), e.level)).strong());
    let number = |v: Option<f64>| v.map_or("not worked out yet".to_owned(), dps_number);
    match n.problem {
        // `none: the build has no skill "Ethereal Knives"`: a rotation of
        // today's over a build from before its skill.
        Some(why) if n.damage.is_none() => ui.label(format!("Damage none: {why}")),
        _ => ui.label(format!("Damage {}", number(n.damage))),
    };
    ui.label(format!("Toughness {}", number(n.toughness)));
    if !e.changed.is_empty() {
        ui.label(RichText::new(&e.changed).color(MUTED));
    }
}

/// Every import kept, the newest first.
fn list(ui: &mut Ui, h: &mut HistoryTab, shown: &Shown) {
    let entries = &shown.history.entries;
    let rows = if h.all { entries.len() } else { LISTED };
    egui::Grid::new("build-history-list")
        .num_columns(5)
        .spacing([12.0, 4.0])
        .striped(true)
        .show(ui, |ui| {
            for head in ["Date", "Level", "Damage", "Toughness", "What changed"] {
                ui.label(RichText::new(head).small().color(MUTED));
            }
            ui.end_row();
            for e in entries.iter().rev().take(rows) {
                let n = Numbers::of(e, &shown.ruler);
                if ui
                    .selectable_label(h.picked.contains(&e.at), when(e.at))
                    .clicked()
                {
                    h.click(e.at);
                }
                ui.label(e.level.to_string());
                let number = |ui: &mut Ui, v: Option<f64>| {
                    // Greyed until it is by today's rules, as the points
                    // are hollow.
                    let text = RichText::new(v.map_or("...".to_owned(), short));
                    ui.label(if n.todays { text } else { text.color(MUTED) })
                };
                match n.problem {
                    Some(why) if n.damage.is_none() => {
                        ui.label(RichText::new("none").color(MUTED))
                            .on_hover_text(why);
                    }
                    _ => {
                        number(ui, n.damage);
                    }
                }
                number(ui, n.toughness);
                let changed = if e.changed.is_empty() {
                    "The first one kept"
                } else {
                    &e.changed
                };
                ui.vertical(|ui| {
                    // The small text's first line beside the others'.
                    ui.add_space(3.0);
                    ui.set_width(ui.available_width().max(140.0));
                    ui.add(egui::Label::new(RichText::new(changed).small()).wrap());
                });
                ui.end_row();
            }
        });
    if entries.len() > rows && ui.button("Show older ones").clicked() {
        h.all = true;
    }
}

/// What changed between the two dates picked.
fn compared(ui: &mut Ui, h: &mut HistoryTab, shown: &Shown, (from, to): (u64, u64)) {
    let entry = |at| shown.history.entries.iter().find(|e| e.at == at);
    let (Some(a), Some(b)) = (entry(from), entry(to)) else {
        h.picked.clear();
        return;
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("{} to {}", when(from), when(to))).strong());
        if ui.small_button("Close comparison").clicked() {
            h.picked.clear();
        }
    });
    let c = match &shown.compared {
        Some(Ok(c)) if (c.from, c.to) == (from, to) => c,
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Couldn't compare them: {e}"));
            return;
        }
        _ => {
            ui.spinner();
            return;
        }
    };
    for change in &c.changes {
        tell(ui, change, c.names.as_ref());
    }
    if c.changes.is_empty() {
        ui.label("Nothing changed on the character.");
    }
    ui.add_space(6.0);
    stats(ui, shown, c, [a, b]);
}

/// The stats that differ, the damage by the rotation before them.
fn stats(ui: &mut Ui, shown: &Shown, c: &Compared, sides: [&Entry; 2]) {
    let [a, b] = sides.map(|e| Numbers::of(e, &shown.ruler));
    let mut rows = Vec::new();
    if let (Some(before), Some(after)) = (a.damage, b.damage) {
        rows.push(Row {
            label: format!("Damage ({})", damage_name(&shown.ruler.damage_of)),
            before: Some(dps_number(before)),
            after: Some(dps_number(after)),
            change: if before > 0.0 {
                format!("{:+.1}%", (after / before - 1.0) * 100.0)
            } else {
                String::new()
            },
            good: after >= before,
            // Its own group, apart from PoB's (-100 and up).
            group: i32::MIN,
        });
    }
    let found = match &c.stats {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Path of Building is comparing them...").color(MUTED));
            });
            None
        }
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Path of Building couldn't compare them: {e}"));
            None
        }
        Some(Ok(s)) => {
            rows.extend(s.rows.iter().cloned());
            Some(s)
        }
    };
    if !rows.is_empty() {
        sides_table(
            ui,
            "build-history-stats",
            [&when(sides[0].at), &when(sides[1].at)],
            &rows,
        );
    }
    let Some(s) = found else { return };
    // The table's damage lines are the main skill's, and another skill's
    // on the other side is no gain or loss.
    if let [Some(before), Some(after)] = &s.skills
        && before != after
    {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("The other damage lines are of")
                    .small()
                    .color(MUTED),
            );
            skill_label(ui, before, RichText::new(before).small());
            ui.label(RichText::new("before and").small().color(MUTED));
            skill_label(ui, after, RichText::new(after).small());
            ui.label(RichText::new("after.").small().color(MUTED));
        });
    }
    if s.unchanged > 0 {
        ui.label(
            RichText::new(format!("{} other stats are the same.", s.unchanged))
                .small()
                .color(MUTED),
        );
    }
}

/// Lines gone in red and new ones in green, each with its sign so that
/// nobody has to tell the colours apart.
fn lines(ui: &mut Ui, gone: &[String], new: &[String]) {
    ui.indent("build-history-lines", |ui| {
        for l in gone {
            ui.label(RichText::new(format!("- {l}")).small().color(BAD));
        }
        for l in new {
            ui.label(RichText::new(format!("+ {l}")).small().color(RISING));
        }
    });
}

/// One change, whole.
fn tell(ui: &mut Ui, change: &Change, names: Option<&BTreeMap<u32, String>>) {
    match change {
        Change::Level { from, to } => {
            ui.label(format!("Level {from} to {to}"));
        }
        Change::Ascendancy { to } => {
            ui.label(format!("Became {to}"));
        }
        Change::Item { slot, was, now } => {
            let text = match (was, now) {
                (Some(was), Some(now)) => format!("{slot}: {was} replaced by {now}"),
                (None, Some(now)) => format!("{slot}: {now} put on"),
                (Some(was), None) => format!("{slot}: {was} taken off"),
                (None, None) => slot.clone(),
            };
            ui.label(text);
        }
        Change::Reworked {
            slot,
            item,
            gone,
            new,
        } => {
            ui.label(format!("{slot}: {item} improved or changed"));
            lines(ui, gone, new);
        }
        Change::SkillNew { skill } => {
            skill_label(ui, skill, format!("{skill} added"));
        }
        Change::SkillGone { skill } => {
            skill_label(ui, skill, format!("{skill} removed"));
        }
        Change::Skill {
            skill,
            level,
            quality,
            gone,
            new,
        } => {
            let mut text = skill.clone();
            if let Some((from, to)) = level {
                text += &format!(", level {from} to {to}");
            }
            if let Some((from, to)) = quality {
                text += &format!(", quality {from}% to {to}%");
            }
            skill_label(ui, skill, text);
            lines(ui, gone, new);
        }
        Change::Passives { taken, refunded } => {
            for (what, ids) in [("taken", taken), ("refunded", refunded)] {
                if ids.is_empty() {
                    continue;
                }
                let points = if ids.len() == 1 {
                    "passive"
                } else {
                    "passives"
                };
                let mut text = format!("{} {points} {what}", ids.len());
                if let Some(names) = names {
                    text += &format!(": {}", named(ids, names));
                }
                ui.label(text);
            }
        }
    }
}

/// The passives by name, the small ones of one name said once: `Heartstopper,
/// Attribute x4`.
fn named(ids: &[u32], names: &BTreeMap<u32, String>) -> String {
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    for id in ids {
        // One a newer tree no longer has.
        let name = names
            .get(id)
            .map_or("one no longer in the tree", String::as_str);
        *count.entry(name).or_default() += 1;
    }
    let mut all: Vec<_> = count.into_iter().collect();
    // Those there is one of are the ones worth knowing: notables, mostly.
    all.sort_by_key(|(_, n)| *n);
    all.iter()
        .map(|(name, n)| match n {
            1 => (*name).to_owned(),
            n => format!("{name} x{n}"),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_third_date_starts_over_and_a_picked_one_is_let_go() {
        let mut h = HistoryTab::new(PathBuf::new(), false);
        h.click(20);
        h.click(10);
        assert_eq!(h.pair(), Some((10, 20)), "the older first");
        h.click(30);
        assert_eq!(h.picked, [30]);
        h.click(30);
        assert!(h.picked.is_empty());
    }

    #[test]
    fn passives_of_one_name_are_said_once() {
        let names = [(1, "Attribute"), (2, "Attribute"), (3, "Heartstopper")]
            .map(|(id, n)| (id, n.to_owned()))
            .into();
        assert_eq!(named(&[1, 2, 3], &names), "Heartstopper, Attribute x2");
        assert_eq!(named(&[9], &names), "one no longer in the tree");
    }
}
