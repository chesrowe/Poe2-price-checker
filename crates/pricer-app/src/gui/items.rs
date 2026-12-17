//! The Items window: Path of Building's Items tab for the character being
//! played. PoB (in the `pob-calc` helper) lists what each slot wears and
//! every item the build has (`pricer_core::pob_items`); hovering an item
//! shows PoB's own tooltip for it (what wearing it changes, too). An item
//! worn, taken off, or copied from the game and put on is a change PoB
//! makes as its own tab does, kept as the build's plan until saved or
//! dropped, so every PoB number in the app shows it first.
//!
//! The window asks; the app does: [`Items::take_asks`] are the helper's
//! jobs, [`Items::take_edits`] the plan's changes, and the answers come
//! back through [`Items::answered`] and [`Items::edit_answered`].

use std::collections::HashMap;

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::pob::Change;
use pricer_core::pob_items::{BuildItem, ItemsInfo};
use serde_json::{Value, json};

use super::panel::{BAD, MUTED};
use crate::pob_calc::{TraderAnswer, TraderAsk};

pub const WINDOW_TITLE: &str = "Items";

/// The bit set in the id of this window's helper jobs (with
/// [`crate::pob_calc::TRADER`], so none replaces another's).
pub const ITEMS: u64 = 1 << 54;

/// An item's tooltip: its id and the slot it's shown for.
type TipKey = (u32, String);

pub struct Items {
    pub open: bool,
    info: Option<Result<ItemsInfo, String>>,
    asking: Option<u64>,
    next: u64,
    asks: Vec<(u64, TraderAsk)>,
    /// PoB's tooltips, by item and slot; the one being worked out, and the
    /// last one hovered (asked next).
    tips: HashMap<TipKey, Result<Vec<String>, String>>,
    asking_tip: Option<(u64, TipKey)>,
    wanted: Option<TipKey>,
    /// The plan's changes (and its Save, Drop, Undo, Redo), for the app to send.
    edits: Vec<TraderAsk>,
    /// Sent and not yet answered.
    pub editing: usize,
    /// The last change PoB refused.
    pub failed: Option<String>,
    pub problem: Option<String>,
    stale: bool,
    skill: Option<String>,
    pub picked_skill: Option<String>,
    pub whose: Option<String>,
    pub mismatch: Option<String>,
    /// An item's text pasted (as the game copies it), and the slot to
    /// put it on.
    pasted: String,
    paste_slot: Option<String>,
    /// A text box has the keyboard (the window takes it from the game
    /// while one is typed in), and whether it was given it.
    pub typing: bool,
    pub keyboard: bool,
}

impl Items {
    pub fn new() -> Items {
        Items {
            open: false,
            info: None,
            asking: None,
            next: 0,
            asks: Vec::new(),
            tips: HashMap::new(),
            asking_tip: None,
            wanted: None,
            edits: Vec::new(),
            editing: 0,
            failed: None,
            problem: None,
            stale: false,
            skill: None,
            picked_skill: None,
            whose: None,
            mismatch: None,
            pasted: String::new(),
            paste_slot: None,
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
    }

    pub fn refresh(&mut self) {
        if self.asking.is_some() {
            return;
        }
        self.next += 1;
        let id = crate::pob_calc::TRADER | ITEMS | self.next;
        self.asking = Some(id);
        self.asks.push((id, TraderAsk::Items));
    }

    pub fn wants_info(&self) -> bool {
        self.info.is_none() && self.asking.is_none() && self.problem.is_none()
    }

    /// The build was saved, switched, or its plan changed: the slots are
    /// asked again (the old ones shown meanwhile), the tooltips forgotten.
    pub fn build_changed(&mut self) {
        self.stale = self.asking.is_some();
        self.tips.clear();
        if self.open {
            self.refresh();
        } else {
            self.info = None;
        }
    }

    pub fn take_asks(&mut self) -> Vec<(u64, TraderAsk)> {
        self.ask_tip();
        std::mem::take(&mut self.asks)
    }

    pub fn take_edits(&mut self) -> Vec<TraderAsk> {
        std::mem::take(&mut self.edits)
    }

    /// The tooltip last hovered is asked for, if it isn't known or being
    /// worked out (one at a time).
    fn ask_tip(&mut self) {
        if self.asking_tip.is_some() || self.asking.is_some() {
            return;
        }
        let Some(key) = self.wanted.take() else {
            return;
        };
        if self.tips.contains_key(&key) {
            return;
        }
        self.next += 1;
        let id = crate::pob_calc::TRADER | ITEMS | self.next;
        self.asks.push((
            id,
            TraderAsk::ItemTooltip {
                id: key.0,
                slot: Some(key.1.clone()),
            },
        ));
        self.asking_tip = Some((id, key));
    }

    /// A change to the plan was made (or refused).
    pub fn edit_answered(&mut self, answer: &Result<TraderAnswer, String>) {
        self.editing = self.editing.saturating_sub(1);
        self.failed = answer.as_ref().err().cloned();
    }

    pub fn answered(&mut self, id: u64, answer: Result<TraderAnswer, String>) {
        if let Some((asked, key)) = self.asking_tip.take() {
            if asked == id {
                let tip = match answer {
                    Ok(TraderAnswer::ItemTooltip(lines)) => Ok(lines),
                    Ok(other) => Err(format!("unexpected answer {other:?}")),
                    Err(e) => Err(e),
                };
                self.tips.insert(key, tip);
                return;
            }
            self.asking_tip = Some((asked, key));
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
            Ok(TraderAnswer::Items(info)) => Ok(info),
            Ok(other) => Err(format!("unexpected answer {other:?}")),
            Err(e) => Err(e),
        });
    }

    pub fn settled(&self) -> bool {
        self.asking.is_none()
            && self.asking_tip.is_none()
            && self
                .wanted
                .as_ref()
                .is_none_or(|k| self.tips.contains_key(k))
            && self.asks.is_empty()
            && self.edits.is_empty()
            && self.editing == 0
            && !(self.open && self.info.is_none() && self.problem.is_none())
    }

    /// The window's state, for the harness: each slot's item ("": none),
    /// the build's items, and the tooltips known (plain text).
    pub fn state(&self) -> Value {
        let mut v = json!({
            "open": self.open,
            "asking": self.asking.is_some(),
            "editing": self.editing,
            "failed": self.failed,
            "problem": self.problem,
            "whose": self.whose,
            "mismatch": self.mismatch,
        });
        match &self.info {
            Some(Ok(info)) => {
                let slots: serde_json::Map<String, Value> = info
                    .slots
                    .iter()
                    .map(|s| {
                        let name = s.item.as_ref().map_or("", |i| i.name.as_str());
                        (s.slot.clone(), json!(name))
                    })
                    .collect();
                v["skill"] = json!(info.build.main_name());
                v["life"] = json!(info.build.life);
                v["planned"] = json!(info.edits.unsaved);
                v["slots"] = Value::Object(slots);
                v["items"] = json!(info.items.len());
            }
            Some(Err(e)) => v["error"] = json!(e),
            None => {}
        }
        let tips: serde_json::Map<String, Value> = self
            .tips
            .iter()
            .map(|((id, slot), tip)| {
                let lines = match tip {
                    Ok(lines) => json!(
                        lines
                            .iter()
                            .map(|l| pricer_core::sheet::plain(l))
                            .collect::<Vec<_>>()
                    ),
                    Err(e) => json!({ "error": e }),
                };
                (format!("{id}/{slot}"), lines)
            })
            .collect();
        v["tips"] = Value::Object(tips);
        v
    }
}

/// An item's name in its rarity's colour, as PoB writes it.
pub(super) fn rarity_colour(rarity: Option<&str>) -> Color32 {
    match rarity {
        Some("MAGIC") => Color32::from_rgb(136, 136, 255),
        Some("RARE") => Color32::from_rgb(255, 255, 119),
        Some("UNIQUE") => Color32::from_rgb(175, 96, 37),
        Some("RELIC") => Color32::from_rgb(96, 192, 96),
        _ => Color32::from_rgb(200, 200, 200),
    }
}

pub const MIN_SIZE: [f32; 2] = [440.0, 320.0];

pub fn window(ctx: &egui::Context, it: &mut Items) -> Option<super::title_bar::Hold> {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        // The game keeps the keyboard (but while a box is typed in).
        .with_active(false)
        .with_inner_size([560.0, 720.0])
        .with_min_inner_size(MIN_SIZE);
    let ((), hold) = super::title_bar::app_moved(ctx, || {
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("pob_items"),
            builder,
            |ui, _class| {
                if super::title_bar::show(ui, WINDOW_TITLE)
                    || ui.ctx().input(|i| i.viewport().close_requested())
                {
                    it.open = false;
                    return;
                }
                egui::CentralPanel::default().show(ui, |ui| {
                    super::look::across(ui, |ui| contents(ui, it, f32::INFINITY))
                });
                super::title_bar::resize_edges(ui);
                it.typing = ui.ctx().text_edit_focused();
            },
        )
    });
    hold
}

/// PoB's tooltip for an item, or a word while it's worked out.
fn tip(ui: &mut Ui, tip: Option<&Result<Vec<String>, String>>) {
    match tip {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Path of Building is looking at it...");
            });
        }
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
        }
        Some(Ok(lines)) => {
            ui.set_max_width(420.0);
            for line in lines {
                if line.is_empty() {
                    ui.separator();
                } else {
                    for part in line.split('\n') {
                        ui.label(super::sheet::coloured(ui, part));
                    }
                }
            }
        }
    }
}

pub fn contents(ui: &mut Ui, it: &mut Items, height: f32) {
    if let Some(problem) = &it.problem {
        ui.colored_label(BAD, problem);
        return;
    }
    let working = it.asking.is_some() || it.editing > 0;
    let info = match &it.info {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Path of Building is reading your build's items...");
            });
            return;
        }
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
            if ui.button("Try again").clicked() {
                it.info = None;
                it.refresh();
            }
            return;
        }
        Some(Ok(info)) => info,
    };
    let mut edits: Vec<TraderAsk> = Vec::new();
    ui.horizontal_wrapped(|ui| {
        if let Some(whose) = &it.whose {
            ui.label(RichText::new(format!("Path of Building's items for {whose}.")).color(MUTED));
        }
        if working {
            ui.spinner();
        }
    });
    if let Some(m) = &it.mismatch {
        ui.colored_label(BAD, m);
    }
    ui.horizontal_wrapped(|ui| {
        if info.edits.unsaved {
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
                    "Changes here are a plan: every Path of Building number in the app \
                     shows them until you save or drop it. Hover an item for PoB's tooltip.",
                )
                .small()
                .color(MUTED),
            );
        }
        if info.edits.undo > 0 && ui.small_button("Undo").clicked() {
            edits.push(TraderAsk::Undo);
        }
        if info.edits.redo > 0 && ui.small_button("Redo").clicked() {
            edits.push(TraderAsk::Redo);
        }
    });
    if let Some(e) = &it.failed {
        ui.colored_label(BAD, format!("Not done: {e}"));
    }
    if let Some(skill) = super::panel::skill_picker(ui, &info.build) {
        it.picked_skill = Some(skill);
    }
    super::look::separator(ui);
    let mut hovered: Option<TipKey> = None;
    egui::ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            egui::Grid::new("pob-items-slots")
                .num_columns(4)
                .spacing([10.0, 4.0])
                .striped(true)
                .show(ui, |ui| {
                    for s in &info.slots {
                        ui.label(RichText::new(&s.slot).color(MUTED));
                        match &s.item {
                            Some(item) => {
                                let r = ui.label(
                                    RichText::new(&item.name)
                                        .color(rarity_colour(item.rarity.as_deref())),
                                );
                                let key = (item.id, s.slot.clone());
                                if r.hovered() {
                                    hovered = Some(key.clone());
                                }
                                r.on_hover_ui(|ui| tip(ui, it.tips.get(&key)));
                            }
                            None => {
                                ui.label(RichText::new("(empty)").color(MUTED));
                            }
                        }
                        let others = info.for_slot(&s.slot);
                        ui.add_enabled_ui(!others.is_empty(), |ui| {
                            egui::ComboBox::from_id_salt(("pob-items-wear", &s.slot))
                                .selected_text("Wear...")
                                .width(90.0)
                                .show_ui(ui, |ui| {
                                    for other in others {
                                        let key = (other.id, s.slot.clone());
                                        let row = wear_row(ui, other, &s.slot, info, |ui| {
                                            tip(ui, it.tips.get(&key))
                                        });
                                        if row.hovered {
                                            hovered = Some(key);
                                        }
                                        if let Some(change) = row.change {
                                            edits.push(TraderAsk::Edit(change));
                                        }
                                    }
                                })
                                .response
                                .on_hover_text("Wear another of the build's items here");
                        });
                        if s.item.is_some()
                            && ui
                                .small_button("Take off")
                                .on_hover_text("Nothing worn here")
                                .clicked()
                        {
                            edits.push(TraderAsk::Edit(Change::Unequip {
                                slot: s.slot.clone(),
                            }));
                        } else if s.item.is_none() {
                            ui.label("");
                        }
                        ui.end_row();
                    }
                });
            super::look::separator(ui);
            ui.label(RichText::new("Put on an item copied from the game").strong());
            ui.label(
                RichText::new(
                    "Copy it in the game (Ctrl+Alt+C), paste it here (Ctrl+V), pick a slot.",
                )
                .small()
                .color(MUTED),
            );
            ui.add(
                egui::TextEdit::multiline(&mut it.pasted)
                    .hint_text("Item Class: Rings\nRarity: Rare\n...")
                    .desired_rows(4)
                    .desired_width(f32::INFINITY),
            );
            // The slot picked, else one the pasted item's class goes in.
            let slot = it
                .paste_slot
                .clone()
                .filter(|s| info.slots.iter().any(|x| x.slot == *s))
                .or_else(|| info.slot_for_text(&it.pasted).map(str::to_owned))
                .unwrap_or_else(|| {
                    info.slots
                        .first()
                        .map(|s| s.slot.clone())
                        .unwrap_or_default()
                });
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("pob-items-paste-slot")
                    .selected_text(&slot)
                    .show_ui(ui, |ui| {
                        for s in &info.slots {
                            if ui.selectable_label(s.slot == slot, &s.slot).clicked() {
                                it.paste_slot = Some(s.slot.clone());
                            }
                        }
                    });
                if ui
                    .add_enabled(!it.pasted.trim().is_empty(), egui::Button::new("Put on"))
                    .on_hover_text("Path of Building reads the item and wears it there")
                    .clicked()
                {
                    edits.push(TraderAsk::Edit(Change::Equip {
                        slot: slot.clone(),
                        item: it.pasted.trim().to_owned(),
                    }));
                    it.pasted.clear();
                    it.paste_slot = None;
                }
            });
        });
    if let Some(key) = hovered
        && !it.tips.contains_key(&key)
    {
        it.wanted = Some(key);
        ui.ctx().request_repaint();
    }
    if !edits.is_empty() {
        it.failed = None;
        it.edits.extend(edits);
    }
}

struct WearRow {
    hovered: bool,
    change: Option<Change>,
}

/// One of the build's items in a slot's "Wear..." list (italic when worn
/// elsewhere), PoB's tooltip for it in that slot on hover. The change,
/// when picked.
fn wear_row(
    ui: &mut Ui,
    item: &BuildItem,
    slot: &str,
    info: &ItemsInfo,
    tooltip: impl FnOnce(&mut Ui),
) -> WearRow {
    let mut text = RichText::new(&item.name).color(rarity_colour(item.rarity.as_deref()));
    let worn = info.worn_in(item.id);
    if worn.is_some() {
        text = text.italics();
    }
    let r = ui.selectable_label(false, text);
    let hovered = r.hovered();
    let r = r.on_hover_ui(|ui| {
        if let Some(worn) = worn {
            ui.label(RichText::new(format!("Worn in {worn} now")).color(MUTED));
        }
        tooltip(ui);
    });
    WearRow {
        hovered,
        change: r.clicked().then(|| Change::Wear {
            slot: slot.to_owned(),
            id: item.id,
        }),
    }
}
