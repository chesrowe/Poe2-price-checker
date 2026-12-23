//! The Calcs window: Path of Building's Calcs tab for the character being
//! played (their build, plan included), for the skill PoB's numbers are
//! for. PoB (in the `pob-calc` helper) lays out each box (Skill Hit
//! Damage, Life, Resists...) and formats its cells as its tab does; a cell
//! hovered shows PoB's breakdown of it. Nothing is changed from here.
//!
//! The window asks; the app does: [`Calcs::take_asks`] are the helper's
//! jobs, and their answers come back through [`Calcs::answered`].

use std::collections::HashMap;

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::sheet::{Breakdown, CalcSection, CalcsInfo, plain, spans};
use serde_json::{Value, json};

use super::panel::{BAD, MUTED};
use super::sheet::{breakdown_tip, coloured};
use crate::pob_calc::{TraderAnswer, TraderAsk};

pub const WINDOW_TITLE: &str = "Calcs";

/// The bit set in the id of this window's helper jobs (with
/// [`crate::pob_calc::TRADER`], so none replaces another's).
pub const CALCS: u64 = 1 << 57;

/// PoB's three columns of boxes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Offence,
    Pools,
    Defence,
}

impl Column {
    const ALL: [Column; 3] = [Column::Offence, Column::Pools, Column::Defence];

    fn group(self) -> u32 {
        match self {
            Column::Offence => 1,
            Column::Pools => 2,
            Column::Defence => 3,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Column::Offence => "Offence",
            Column::Pools => "Attributes and pools",
            Column::Defence => "Defences",
        }
    }

    fn word(self) -> &'static str {
        match self {
            Column::Offence => "offence",
            Column::Pools => "pools",
            Column::Defence => "defence",
        }
    }
}

pub struct Calcs {
    pub open: bool,
    info: Option<Result<CalcsInfo, String>>,
    asking: Option<u64>,
    next: u64,
    asks: Vec<(u64, TraderAsk)>,
    pub problem: Option<String>,
    stale: bool,
    skill: Option<String>,
    pub picked_skill: Option<String>,
    pub whose: Option<String>,
    pub mismatch: Option<String>,
    pub column: Column,
    /// PoB's breakdowns of the cells hovered; dropped when the build
    /// changes.
    breakdowns: HashMap<[u32; 4], Result<Breakdown, String>>,
    asking_breakdown: Option<(u64, [u32; 4])>,
    wanted: Option<[u32; 4]>,
    /// Save plan / Drop plan pressed, for the app to send.
    edits: Vec<TraderAsk>,
}

impl Calcs {
    /// Save plan / Drop plan pressed since the last call.
    pub fn take_edits(&mut self) -> Vec<TraderAsk> {
        std::mem::take(&mut self.edits)
    }

    pub fn new() -> Calcs {
        Calcs {
            open: false,
            info: None,
            asking: None,
            next: 0,
            asks: Vec::new(),
            edits: Vec::new(),
            problem: None,
            stale: false,
            skill: None,
            picked_skill: None,
            whose: None,
            mismatch: None,
            column: Column::Offence,
            breakdowns: HashMap::new(),
            asking_breakdown: None,
            wanted: None,
        }
    }

    pub fn configure(&mut self, config: &pricer_core::Config) {
        let skill = config.pob_skill.trim().to_owned();
        if self.skill.as_ref().is_some_and(|s| *s != skill) {
            self.build_changed();
        }
        self.skill = Some(skill);
    }

    pub fn refresh(&mut self) {
        if self.asking.is_some() {
            return;
        }
        self.next += 1;
        let id = crate::pob_calc::TRADER | CALCS | self.next;
        self.asking = Some(id);
        self.asks.push((id, TraderAsk::Calcs));
    }

    pub fn wants_info(&self) -> bool {
        self.info.is_none() && self.asking.is_none() && self.problem.is_none()
    }

    /// The build was saved, switched, or its plan changed. The old
    /// numbers stay shown until the new ones come.
    pub fn build_changed(&mut self) {
        self.breakdowns.clear();
        self.asking_breakdown = None;
        self.stale = self.asking.is_some();
        if self.open {
            self.refresh();
        } else {
            self.info = None;
        }
    }

    pub fn take_asks(&mut self) -> Vec<(u64, TraderAsk)> {
        std::mem::take(&mut self.asks)
    }

    fn ask_breakdown(&mut self) {
        if self.asking_breakdown.is_some() || self.asking.is_some() {
            return;
        }
        let Some(at) = self.wanted.take() else {
            return;
        };
        if self.breakdowns.contains_key(&at) {
            return;
        }
        self.next += 1;
        let id = crate::pob_calc::TRADER | CALCS | self.next;
        self.asks.push((id, TraderAsk::CalcBreakdown { at }));
        self.asking_breakdown = Some((id, at));
    }

    pub fn answered(&mut self, id: u64, answer: Result<TraderAnswer, String>) {
        if let Some((asked, at)) = self.asking_breakdown.take() {
            if asked == id {
                let b = match answer {
                    Ok(TraderAnswer::Breakdown(b)) => Ok(b),
                    Ok(other) => Err(format!("unexpected answer {other:?}")),
                    Err(e) => Err(e),
                };
                self.breakdowns.insert(at, b);
                self.ask_breakdown();
                return;
            }
            self.asking_breakdown = Some((asked, at));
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
        self.info = Some(match answer {
            Ok(TraderAnswer::Calcs(info)) => Ok(info),
            Ok(other) => Err(format!("unexpected answer {other:?}")),
            Err(e) => Err(e),
        });
    }

    pub fn settled(&self) -> bool {
        self.asking.is_none()
            && self.asking_breakdown.is_none()
            && self.asks.is_empty()
            && !(self.open && self.info.is_none() && self.problem.is_none())
    }

    /// The window's state, for the harness: each box by its id, each row
    /// by its label with its cells' text (no colours); the breakdowns
    /// worked out, by "section/sub/row/cell".
    pub fn state(&self) -> Value {
        let mut v = json!({
            "open": self.open,
            "asking": self.asking.is_some(),
            "problem": self.problem,
            "whose": self.whose,
            "mismatch": self.mismatch,
            "column": self.column.word(),
        });
        match &self.info {
            Some(Ok(info)) => {
                let mut boxes = serde_json::Map::new();
                for s in &info.sections {
                    let mut rows = serde_json::Map::new();
                    for sub in &s.subsections {
                        for r in &sub.rows {
                            let Some(label) = &r.label else { continue };
                            let cells: Vec<String> =
                                r.cells.iter().map(|c| plain(&c.text)).collect();
                            rows.insert(plain(label), json!(cells));
                        }
                    }
                    boxes.insert(
                        s.id.clone(),
                        json!({ "group": s.group, "title": s.title(), "rows": rows }),
                    );
                }
                v["skill"] = json!(info.build.main_name());
                v["planned"] = json!(info.edits.unsaved);
                v["boxes"] = Value::Object(boxes);
                let breakdowns: serde_json::Map<String, Value> = self
                    .breakdowns
                    .iter()
                    .map(|(at, b)| {
                        let key = at.iter().map(u32::to_string).collect::<Vec<_>>().join("/");
                        let v = match b {
                            Ok(b) => json!(b.plain_lines()),
                            Err(e) => json!({ "error": e }),
                        };
                        (key, v)
                    })
                    .collect();
                v["breakdowns"] = Value::Object(breakdowns);
            }
            Some(Err(e)) => v["error"] = json!(e),
            None => {}
        }
        v
    }
}

pub const MIN_SIZE: [f32; 2] = [420.0, 300.0];

pub fn window(
    ctx: &egui::Context,
    c: &mut Calcs,
    fold: &mut super::title_bar::Fold,
) -> Option<super::title_bar::Hold> {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        // The game keeps the keyboard.
        .with_active(false)
        .with_inner_size([560.0, 820.0])
        .with_min_inner_size(fold.least(MIN_SIZE));
    let ((), hold) = super::title_bar::app_moved(ctx, || {
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("calcs"),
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

/// A PoB colour code as a colour (its first run's).
fn colour_of(code: Option<&str>) -> Option<Color32> {
    let code = code?;
    spans(&format!("{code}x"))
        .first()
        .and_then(|s| s.colour)
        .map(|[r, g, b]| Color32::from_rgb(r, g, b))
}

/// One box of the tab: a header in its colour, then each subsection's
/// rows (label, then its cells), a cell hovered asking for its breakdown.
fn section(
    ui: &mut Ui,
    s: &CalcSection,
    breakdowns: &HashMap<[u32; 4], Result<Breakdown, String>>,
    wanted: &mut Option<[u32; 4]>,
) {
    let colour = colour_of(s.colour.as_deref()).unwrap_or(MUTED);
    egui::Frame::group(ui.style())
        .stroke(egui::Stroke::new(1.0, colour))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for sub in &s.subsections {
                let id = ui.make_persistent_id(("calcs", &s.id, &sub.label));
                egui::collapsing_header::CollapsingState::load_with_default_open(
                    ui.ctx(),
                    id,
                    !sub.collapsed,
                )
                .show_header(ui, |ui| {
                    // A debuff's box ("Poison", "Bleed", "Shock") gets its
                    // symbol; the rows inside don't, so the box isn't a
                    // column of the same picture.
                    super::gem_icons::debuff_label(
                        ui,
                        RichText::new(format!("{}:", sub.label)).strong(),
                        egui::TextStyle::Body,
                    );
                    if let Some(extra) = &sub.extra {
                        ui.label(coloured(ui, extra));
                    }
                })
                .body(|ui| {
                    egui::Grid::new(("calcs-grid", &s.id, &sub.label))
                        .num_columns(1 + sub.rows.iter().map(|r| r.cells.len()).max().unwrap_or(1))
                        .spacing([10.0, 1.0])
                        .striped(true)
                        .show(ui, |ui| {
                            for row in &sub.rows {
                                let label = row.label.as_deref().unwrap_or("");
                                let text = match &row.colour {
                                    Some(c) => format!("{c}{label}"),
                                    None => label.to_owned(),
                                };
                                ui.label(coloured(ui, &text));
                                for cell in &row.cells {
                                    let r = ui.label(coloured(ui, &cell.text));
                                    if let (true, Some(at)) = (cell.breakdown, cell.at) {
                                        if r.hovered() && !breakdowns.contains_key(&at) {
                                            *wanted = Some(at);
                                        }
                                        r.on_hover_ui(|ui| breakdown_tip(ui, breakdowns.get(&at)));
                                    }
                                }
                                ui.end_row();
                            }
                        });
                });
            }
        });
}

pub fn contents(ui: &mut Ui, c: &mut Calcs, height: f32) {
    if let Some(problem) = &c.problem {
        super::no_build::show(ui, problem);
        return;
    }
    let working = c.asking.is_some();
    let info = match &c.info {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Path of Building is working your character out...");
            });
            return;
        }
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
            if ui.button("Try again").clicked() {
                c.info = None;
                c.refresh();
            }
            return;
        }
        Some(Ok(info)) => info,
    };
    if let Some(whose) = &c.whose {
        ui.label(RichText::new(format!("Path of Building's Calcs for {whose}.")).color(MUTED));
    }
    if let Some(m) = &c.mismatch {
        ui.colored_label(BAD, m);
    }
    if info.edits.unsaved {
        let edits = &mut c.edits;
        super::sheet::plan_buttons(
            ui,
            "Planned changes not saved; the numbers include them.",
            edits,
        );
    }
    if let Some(skill) = super::panel::skill_picker(ui, &info.build) {
        c.picked_skill = Some(skill);
    }
    ui.horizontal(|ui| {
        for column in Column::ALL {
            ui.selectable_value(&mut c.column, column, column.label());
        }
        if working {
            ui.spinner();
        }
    });
    ui.label(
        RichText::new("Hover a number for Path of Building's breakdown of it.")
            .small()
            .color(MUTED),
    );
    super::look::separator(ui);
    let mut wanted = None;
    let group = c.column.group();
    let breakdowns = &c.breakdowns;
    egui::ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for s in info.sections.iter().filter(|s| s.group == group) {
                section(ui, s, breakdowns, &mut wanted);
                ui.add_space(4.0);
            }
        });
    if wanted.is_some() {
        c.wanted = wanted;
        c.ask_breakdown();
    }
}
