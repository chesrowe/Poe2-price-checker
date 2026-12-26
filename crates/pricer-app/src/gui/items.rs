//! The Items window: Path of Building's Items tab for the character being
//! played. PoB (in the `pob-calc` helper) lists what each slot wears and
//! every item the build has (`pricer_core::pob_items`); hovering an item
//! shows PoB's own tooltip for it (what wearing it changes, too). An item
//! worn, taken off, or copied from the game and put on is a change PoB
//! makes as its own tab does, kept as the build's plan until saved or
//! dropped, so every PoB number in the app shows it first. An item's text
//! can be edited as PoB's "Edit..." does (its tooltip on the edited text
//! shown before it's saved), or the item taken out of the build.
//!
//! The window asks; the app does: [`Items::take_asks`] are the helper's
//! jobs, [`Items::take_edits`] the plan's changes, and the answers come
//! back through [`Items::answered`] and [`Items::edit_answered`].

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::pob::{Change, NewItem};
use pricer_core::pob_items::{
    BuildItem, DbEntry, ItemAnoints, ItemDb, ItemMods, ItemRunes, ItemsInfo,
};
use serde_json::{Value, json};

use super::panel::{BAD, MUTED};
use crate::build_asks::{About, Came, Hovers, Queue, answer_of};
use crate::pob_calc::{TraderAnswer, TraderAsk};

pub const WINDOW_TITLE: &str = "Items";

/// The bit set in the id of this window's helper jobs (with
/// [`crate::pob_calc::TRADER`], so none replaces another's).
pub const ITEMS: u64 = 1 << 54;

/// An item's tooltip: its id and the slot it's shown for.
type TipKey = (u32, String);

/// What the item finder looks in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DbKind {
    Uniques,
    Bases,
}

impl DbKind {
    fn op(self) -> &'static str {
        match self {
            DbKind::Uniques => "unique",
            DbKind::Bases => "base",
        }
    }

    fn new_item(self, name: &str) -> NewItem {
        match self {
            DbKind::Uniques => NewItem::Unique { name: name.into() },
            DbKind::Bases => NewItem::Base { name: name.into() },
        }
    }
}

/// A search of the item finder: where, the words, the type.
type DbQuery = (DbKind, String, Option<String>);

/// An item of the build's being edited: its id, name, and its text as
/// edited so far.
#[derive(Debug, Clone)]
struct Editor {
    id: u32,
    name: String,
    text: String,
    /// Its sockets as the editor opened: which socket-bound runes an edit
    /// takes out (the game wouldn't let them) is told from these.
    sockets_had: Vec<String>,
    /// PoB's "Add modifier..." list for the item: asked once the section
    /// is opened; the source and words picked.
    mods: Option<Result<ItemMods, String>>,
    mods_shown: bool,
    source: String,
    find: String,
    /// What PoB lets go in its sockets (asked when the editor opens).
    runes: Option<Result<ItemRunes, String>>,
    /// What it can be anointed with (asked when the editor opens), and the
    /// words the list is narrowed by.
    anoints: Option<Result<ItemAnoints, String>>,
    anoint_find: String,
    /// The base line the anoints were asked for (asked again when the
    /// text is retyped as another base).
    anoints_base: String,
}

/// An item text's base line (PoB's third line: rarity, name, base), which
/// says whether it can be anointed.
fn base_line(text: &str) -> String {
    text.lines().nth(2).unwrap_or("").trim().to_owned()
}

/// The key of PoB's tooltip for an edited item's text (in `new_tips`).
fn text_key(text: &str) -> String {
    format!("text/{text}")
}

pub struct Items {
    pub open: bool,
    about: About<ItemsInfo>,
    queue: Queue,
    /// PoB's tooltips, by item and slot.
    tips: Hovers<TipKey, Vec<String>>,
    /// The plan's changes (and its Save, Drop, Undo, Redo), for the app to send.
    edits: Vec<TraderAsk>,
    /// Sent and not yet answered.
    pub editing: usize,
    /// The last change PoB refused.
    pub failed: Option<String>,
    pub problem: Option<String>,
    skill: Option<String>,
    /// The slot clicked on the inventory, whose row in the list is lit, and
    /// whether the list is still to be scrolled to it.
    slot_lit: Option<String>,
    slot_to_show: bool,
    pub picked_skill: Option<String>,
    pub whose: Option<String>,
    pub mismatch: Option<String>,
    /// An item's text pasted (as the game copies it), and the slot to
    /// put it on.
    pasted: String,
    paste_slot: Option<String>,
    /// The item finder (PoB's uniques and bases): shown, what's searched,
    /// the answer and the search it's for, the one being worked out.
    db_shown: bool,
    db_kind: DbKind,
    db_find: String,
    db_type: Option<String>,
    db: Option<(DbQuery, Result<ItemDb, String>)>,
    asking_db: Option<(u64, DbQuery)>,
    /// PoB's tooltips for found items (by unique or base), as `tips`.
    new_tips: Hovers<String, Vec<String>>,
    /// The found item hovered last, for its tooltip to be asked.
    hovered_new: Option<NewItem>,
    /// The item being edited, if one is; its mods' list and an added
    /// mod being worked out (by the job's id).
    editor: Option<Editor>,
    asking_mods: Option<(u64, u32)>,
    asking_add: Option<(u64, u32)>,
    asking_runes: Option<(u64, u32)>,
    asking_anoints: Option<(u64, u32)>,
}

impl Items {
    pub fn new() -> Items {
        Items {
            open: false,
            about: About::new(),
            queue: Queue::new(ITEMS),
            tips: Hovers::new(),
            edits: Vec::new(),
            editing: 0,
            failed: None,
            problem: None,
            skill: None,
            slot_lit: None,
            slot_to_show: false,
            picked_skill: None,
            whose: None,
            mismatch: None,
            pasted: String::new(),
            paste_slot: None,
            db_shown: false,
            db_kind: DbKind::Uniques,
            db_find: String::new(),
            db_type: None,
            db: None,
            asking_db: None,
            new_tips: Hovers::new(),
            hovered_new: None,
            editor: None,
            asking_mods: None,
            asking_add: None,
            asking_runes: None,
            asking_anoints: None,
        }
    }

    pub fn configure(&mut self, config: &pricer_core::Config) {
        let skill = config.pob_skill.trim().to_owned();
        if self.skill.as_ref().is_some_and(|s| *s != skill) {
            self.build_changed(false);
        }
        self.skill = Some(skill);
    }

    pub fn refresh(&mut self) {
        self.about.ask(&mut self.queue, TraderAsk::Items);
    }

    pub fn wants_info(&self) -> bool {
        self.about.missing() && self.problem.is_none()
    }

    /// The build was saved, switched, or its plan changed: the slots are
    /// asked again (the old ones shown meanwhile), the tooltips forgotten.
    /// For another build (`other_build`), the editor closes: items are
    /// numbered alike in every build, so its Save would write the old
    /// build's item over the new one's of that number. What was asked for
    /// it isn't waited for either, or it would land in the next editor
    /// opened on an item of that number. (Found 2026-12-24, moving the
    /// windows onto `build_asks`.)
    pub fn build_changed(&mut self, other_build: bool) {
        if other_build {
            self.editor = None;
            self.asking_mods = None;
            self.asking_add = None;
            self.asking_runes = None;
            self.asking_anoints = None;
        }
        self.tips.forget();
        self.new_tips.forget();
        if self.about.build_changed(self.open) {
            self.refresh();
        }
    }

    pub fn take_asks(&mut self) -> Vec<(u64, TraderAsk)> {
        self.ask_tip();
        self.queue.take()
    }

    pub fn take_edits(&mut self) -> Vec<TraderAsk> {
        std::mem::take(&mut self.edits)
    }

    /// The tooltip last hovered is asked for, if it isn't known or being
    /// worked out (one at a time).
    fn ask_tip(&mut self) {
        self.ask_db();
        if !self.about.asking() {
            self.tips
                .ask(&mut self.queue, |(id, slot)| TraderAsk::ItemTooltip {
                    id: *id,
                    slot: Some(slot.clone()),
                });
        }
    }

    /// The finder's search, when it's shown and its answer isn't for the
    /// search as it is now; and a found item's tooltip last hovered.
    fn ask_db(&mut self) {
        if self.about.asking() {
            return;
        }
        if let Some(ed) = &self.editor
            && ed.mods_shown
            && ed.mods.is_none()
            && self.asking_mods.is_none()
        {
            let id = self.queue.ask(TraderAsk::ItemMods {
                item: ed.text.trim().to_owned(),
            });
            self.asking_mods = Some((id, ed.id));
        }
        if let Some(ed) = &self.editor
            && ed.runes.is_none()
            && self.asking_runes.is_none()
        {
            let id = self.queue.ask(TraderAsk::ItemRunes {
                item: ed.text.trim().to_owned(),
                id: Some(ed.id),
            });
            self.asking_runes = Some((id, ed.id));
        }
        if let Some(ed) = self.editor.as_mut()
            && ed.anoints.is_some()
            && self.asking_anoints.is_none()
            && ed.anoints_base != base_line(&ed.text)
        {
            ed.anoints = None;
        }
        if let Some(ed) = self.editor.as_mut()
            && ed.anoints.is_none()
            && self.asking_anoints.is_none()
        {
            ed.anoints_base = base_line(&ed.text);
            let id = self.queue.ask(TraderAsk::ItemAnoints {
                item: ed.text.trim().to_owned(),
            });
            self.asking_anoints = Some((id, ed.id));
        }
        let query: DbQuery = (
            self.db_kind,
            self.db_find.trim().to_owned(),
            self.db_type.clone(),
        );
        let answered = self.db.as_ref().is_some_and(|(q, _)| *q == query);
        if self.db_shown && !answered && self.asking_db.is_none() {
            let id = self.queue.ask(TraderAsk::ItemDb {
                kind: query.0.op().to_owned(),
                find: query.1.clone(),
                kind_of: query.2.clone(),
            });
            self.asking_db = Some((id, query));
        }
        if let Some(item) = &self.hovered_new {
            self.new_tips
                .ask(&mut self.queue, |_| TraderAsk::NewItemTooltip(item.clone()));
        }
    }

    /// A change to the plan was made (or refused).
    pub fn edit_answered(&mut self, answer: &Result<TraderAnswer, String>) {
        self.editing = self.editing.saturating_sub(1);
        self.failed = answer.as_ref().err().cloned();
    }

    /// The edited item's text written again by PoB (after a socket changed,
    /// so the runes' lines match).
    fn rewrite(&mut self) {
        let Some(ed) = &self.editor else { return };
        let id = self.queue.ask(TraderAsk::RewriteItem {
            item: ed.text.trim().to_owned(),
        });
        self.asking_add = Some((id, ed.id));
    }

    /// The edited item anointed with a notable (`None`: the anoint off),
    /// written by PoB.
    fn anoint(&mut self, notable: Option<String>) {
        if self.asking_add.is_some() {
            return;
        }
        let Some(ed) = &self.editor else { return };
        let id = self.queue.ask(TraderAsk::AnointItem {
            item: ed.text.trim().to_owned(),
            notable,
        });
        self.asking_add = Some((id, ed.id));
    }

    /// A mod to add to the edited item, worked out by PoB. One at a time:
    /// PoB adds it to the text it's sent, so another before that text is
    /// back would be added to one without the first.
    fn add_mod(&mut self, source: &str, mod_id: &str) {
        if self.asking_add.is_some() {
            return;
        }
        let Some(ed) = &self.editor else { return };
        let id = self.queue.ask(TraderAsk::AddItemMod {
            item: ed.text.trim().to_owned(),
            source: source.to_owned(),
            id: mod_id.to_owned(),
        });
        self.asking_add = Some((id, ed.id));
    }

    pub fn answered(&mut self, id: u64, answer: Result<TraderAnswer, String>) {
        if let Some((asked, item)) = self.asking_mods
            && asked == id
        {
            self.asking_mods = None;
            if let Some(ed) = self.editor.as_mut().filter(|e| e.id == item) {
                ed.mods = Some(answer_of!(answer, ItemMods));
            }
            return;
        }
        if let Some((asked, item)) = self.asking_runes
            && asked == id
        {
            self.asking_runes = None;
            if let Some(ed) = self.editor.as_mut().filter(|e| e.id == item) {
                ed.runes = Some(answer_of!(answer, ItemRunes));
            }
            return;
        }
        if let Some((asked, item)) = self.asking_anoints
            && asked == id
        {
            self.asking_anoints = None;
            if let Some(ed) = self.editor.as_mut().filter(|e| e.id == item) {
                ed.anoints = Some(answer_of!(answer, ItemAnoints));
            }
            return;
        }
        if let Some((asked, item)) = self.asking_add
            && asked == id
        {
            self.asking_add = None;
            match answer {
                Ok(TraderAnswer::ItemText(text)) => {
                    if let Some(ed) = self.editor.as_mut().filter(|e| e.id == item) {
                        ed.text = text.trim_end().to_owned();
                    }
                }
                Ok(other) => self.failed = Some(format!("unexpected answer {other:?}")),
                Err(e) => self.failed = Some(e),
            }
            return;
        }
        if let Some((asked, query)) = self.asking_db.take() {
            if asked == id {
                let db = answer_of!(answer, ItemDb);
                self.db = Some((query, db));
                return;
            }
            self.asking_db = Some((asked, query));
        }
        if self.new_tips.waits_for(id) {
            self.new_tips.came(answer_of!(answer, NewItemTooltip));
            return;
        }
        if self.tips.waits_for(id) {
            self.tips.came(answer_of!(answer, ItemTooltip));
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
        self.about.info = Some(answer_of!(answer, Items));
    }

    pub fn settled(&self) -> bool {
        let query: DbQuery = (
            self.db_kind,
            self.db_find.trim().to_owned(),
            self.db_type.clone(),
        );
        !self.about.asking()
            && self.asking_mods.is_none()
            && self.asking_add.is_none()
            && self.asking_runes.is_none()
            && self.asking_anoints.is_none()
            && !self.editor.as_ref().is_some_and(|e| e.runes.is_none())
            && !self.editor.as_ref().is_some_and(|e| e.anoints.is_none())
            && !self
                .editor
                .as_ref()
                .is_some_and(|e| e.mods_shown && e.mods.is_none())
            && self.tips.settled()
            && self.asking_db.is_none()
            && self.new_tips.settled()
            && !(self.db_shown && self.db.as_ref().is_none_or(|(q, _)| *q != query))
            && self.queue.is_empty()
            && self.edits.is_empty()
            && self.editing == 0
            && !(self.open && self.about.info.is_none() && self.problem.is_none())
    }

    /// The window's state, for the harness: each slot's item ("": none),
    /// the build's items, and the tooltips known (plain text).
    pub fn state(&self) -> Value {
        let mut v = json!({
            "open": self.open,
            "asking": self.about.asking(),
            "editing": self.editing,
            "failed": self.failed,
            "problem": self.problem,
            "whose": self.whose,
            "mismatch": self.mismatch,
        });
        match &self.about.info {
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
            .known()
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
        // The finder: what it found (names), how many matched, its tooltips.
        v["finder"] = match &self.db {
            Some((_, Ok(db))) => json!({
                "kind": db.kind,
                "count": db.count,
                "found": db.items.iter().map(|e| &e.name).collect::<Vec<_>>(),
            }),
            Some((_, Err(e))) => json!({ "error": e }),
            None => json!(null),
        };
        let new_tips: serde_json::Map<String, Value> = self
            .new_tips
            .known()
            .iter()
            .map(|(key, tip)| {
                let lines = match tip {
                    Ok(lines) => json!(
                        lines
                            .iter()
                            .map(|l| pricer_core::sheet::plain(l))
                            .collect::<Vec<_>>()
                    ),
                    Err(e) => json!({ "error": e }),
                };
                (key.clone(), lines)
            })
            .collect();
        v["new_tips"] = Value::Object(new_tips);
        v["editor"] = match &self.editor {
            Some(e) => json!({
                "id": e.id,
                "name": e.name,
                "text": e.text,
                "sockets": pricer_core::pob_items::sockets(&e.text),
                "variant": pricer_core::pob_items::variant_choices(&e.text)
                    .first()
                    .map(|c| c.picked_name().to_owned()),
                "variants": pricer_core::pob_items::variant_choices(&e.text)
                    .iter()
                    .map(|c| json!({ "label": c.label, "picked": c.picked_name() }))
                    .collect::<Vec<_>>(),
                "runes": match &e.runes {
                    Some(Ok(r)) => json!({
                        "count": r.runes.len(),
                        "socket_limit": r.socket_limit,
                        // Socket-bound runes this edit takes out, told in red.
                        "bound_out": r.bound_taken_out(
                            &e.sockets_had,
                            &pricer_core::pob_items::sockets(&e.text),
                        ),
                    }),
                    Some(Err(err)) => json!({ "error": err }),
                    None => json!(null),
                },
                "anointed": pricer_core::pob_items::anointed_with(&e.text),
                "anoints": match &e.anoints {
                    Some(Ok(a)) => json!({
                        "anointable": a.anointable,
                        "recipes": a.recipes,
                        "count": a.notables.len(),
                    }),
                    Some(Err(err)) => json!({ "error": err }),
                    None => json!(null),
                },
                "rolls": pricer_core::pob_items::ranged_lines(&e.text)
                    .iter()
                    .map(|r| json!({ "text": r.text, "range": r.range }))
                    .collect::<Vec<_>>(),
                "mods": match &e.mods {
                    Some(Ok(m)) => json!(m.sources.iter().map(|s| json!({
                        "id": s.id,
                        "count": s.mods.len(),
                    })).collect::<Vec<_>>()),
                    Some(Err(err)) => json!({ "error": err }),
                    None => json!(null),
                },
            }),
            None => json!(null),
        };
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

/// The least room the inventory and, beside it, the list of slots need, in
/// points. In less (the tab lifted into a small window) only the list is
/// shown, which says the same in words.
const INVENTORY_LEAST: f32 = 330.0;
const LIST_LEAST: f32 = 550.0;
/// What a row of the list takes beside the item's name, in the game's font:
/// the slot, "Wear...", "Take off" and "Edit", the gaps and the scroll bar.
const ROW_BESIDE_NAME: f32 = 415.0;

/// The inventory as the game shows it, left of the list of slots: hover for
/// PoB's tooltip, click to light the slot's row and bring it into view.
/// Returns the item hovered, whose tooltip is wanted.
fn inventory(ui: &mut Ui, it: &mut Items, info: &ItemsInfo, width: f32) -> Option<TipKey> {
    let key_of = |slot: &str| {
        let s = info.slots.iter().find(|s| s.slot == slot)?;
        Some((s.item.as_ref()?.id, s.slot.clone()))
    };
    let slots = pricer_core::inventory::slots(Some(info), &[]);
    let (hovered, clicked) = ui
        .allocate_ui_with_layout(
            egui::vec2(width, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                super::inventory::worn(ui, &slots, it.slot_lit.as_deref(), |ui, slot| {
                    if let Some(key) = key_of(slot) {
                        tip(ui, it.tips.get(&key));
                    }
                })
            },
        )
        .inner;
    if let Some(slot) = clicked {
        it.slot_lit = Some(slot.to_owned());
        it.slot_to_show = true;
    }
    hovered.and_then(key_of)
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
        super::no_build::show(ui, problem);
        return;
    }
    let working = it.about.asking() || it.editing > 0;
    let info = match &it.about.info {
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
                it.about.info = None;
                it.refresh();
            }
            return;
        }
        Some(Ok(info)) => info.clone(),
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
    let room = ui.available_width();
    if room >= INVENTORY_LEAST + LIST_LEAST {
        let width = room - LIST_LEAST;
        ui.horizontal_top(|ui| {
            let most = pricer_core::inventory::size().0 * super::inventory::SCALE;
            hovered = inventory(ui, it, &info, width.min(most));
            ui.vertical(|ui| list(ui, it, &info, height, &mut hovered, &mut edits));
        });
    } else {
        list(ui, it, &info, height, &mut hovered, &mut edits);
    }
    if let Some(key) = hovered
        && it.tips.get(&key).is_none()
    {
        it.tips.hovered(key);
        ui.ctx().request_repaint();
    }
    if !edits.is_empty() {
        it.failed = None;
        it.edits.extend(edits);
    }
}

/// The slots in words, each with what can be done there, and the item
/// editor, pasting and PoB's uniques and bases under them.
fn list(
    ui: &mut Ui,
    it: &mut Items,
    info: &ItemsInfo,
    height: f32,
    hovered: &mut Option<TipKey>,
    edits: &mut Vec<TraderAsk>,
) {
    let width = ui.available_width();
    egui::ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            egui::Grid::new("pob-items-slots")
                .num_columns(4)
                .spacing([10.0, 4.0])
                .striped(true)
                .show(ui, |ui| {
                    let name_most = (width - ROW_BESIDE_NAME).max(120.0);
                    for s in &info.slots {
                        let lit = it.slot_lit.as_deref() == Some(s.slot.as_str());
                        let name = RichText::new(&s.slot);
                        let r = ui.label(if lit {
                            name.strong().color(super::look::TITLE)
                        } else {
                            name.color(MUTED)
                        });
                        // Once, as it is picked: else the list couldn't be
                        // scrolled away from it.
                        if lit && std::mem::take(&mut it.slot_to_show) {
                            r.scroll_to_me(Some(egui::Align::Center));
                        }
                        match &s.item {
                            Some(item) => {
                                // A long name is cut, not the buttons after
                                // it: PoB's tooltip has it whole.
                                let r = ui
                                    .vertical(|ui| {
                                        ui.set_max_width(name_most);
                                        let name = RichText::new(&item.name)
                                            .color(rarity_colour(item.rarity.as_deref()));
                                        ui.add(
                                            egui::Label::new(name)
                                                .truncate()
                                                .show_tooltip_when_elided(false),
                                        )
                                    })
                                    .inner;
                                let key = (item.id, s.slot.clone());
                                if r.hovered() {
                                    *hovered = Some(key.clone());
                                }
                                r.on_hover_ui(|ui| tip(ui, it.tips.get(&key)));
                            }
                            None => {
                                ui.label(RichText::new("(empty)").color(MUTED));
                            }
                        }
                        let others = info.for_slot(&s.slot);
                        ui.add_enabled_ui(!others.is_empty(), |ui| {
                            super::dropdown::combo(
                                ui,
                                ("pob-items-wear", &s.slot),
                                others.len(),
                                |c| c.selected_text("Wear...").width(90.0),
                                |ui, search| {
                                    for other in others {
                                        let key = (other.id, s.slot.clone());
                                        let Some(row) =
                                            wear_row(ui, search, other, &s.slot, info, |ui| {
                                                tip(ui, it.tips.get(&key))
                                            })
                                        else {
                                            continue;
                                        };
                                        if row.hovered {
                                            *hovered = Some(key);
                                        }
                                        if let Some(change) = row.change {
                                            edits.push(TraderAsk::Edit(change));
                                        }
                                    }
                                },
                            )
                            .response
                            .on_hover_text("Wear another of the build's items here");
                        });
                        match &s.item {
                            Some(item) => {
                                ui.horizontal(|ui| {
                                    if ui
                                        .small_button("Take off")
                                        .on_hover_text("Nothing worn here")
                                        .clicked()
                                    {
                                        edits.push(TraderAsk::Edit(Change::Unequip {
                                            slot: s.slot.clone(),
                                        }));
                                    }
                                    if ui
                                        .small_button("Edit")
                                        .on_hover_text("Change the item's text")
                                        .clicked()
                                    {
                                        it.editor = editor_for(info, item.id);
                                    }
                                });
                            }
                            None => {
                                ui.label("");
                            }
                        }
                        ui.end_row();
                    }
                });
            super::look::separator(ui);
            editor(ui, it, info, edits);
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
                super::dropdown::combo(
                    ui,
                    "pob-items-paste-slot",
                    info.slots.len(),
                    |c| c.selected_text(&slot),
                    |ui, search| {
                        for s in &info.slots {
                            if search
                                .row(ui, s.slot == slot, &s.slot)
                                .is_some_and(|r| r.picked)
                            {
                                it.paste_slot = Some(s.slot.clone());
                            }
                        }
                    },
                );
                // A jewel or a waystone goes in none of these slots: said
                // below, rather than offered a weapon's and refused by PoB.
                let nowhere = pricer_core::pob_items::worn_nowhere(&it.pasted);
                if ui
                    .add_enabled(
                        !it.pasted.trim().is_empty() && !nowhere,
                        egui::Button::new("Put on"),
                    )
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
            if pricer_core::pob_items::worn_nowhere(&it.pasted) {
                ui.colored_label(BAD, "This kind of item isn't worn in any of these slots.");
            }
            super::look::separator(ui);
            let header = egui::CollapsingHeader::new(
                RichText::new("Add a unique or a base from Path of Building").strong(),
            )
            .id_salt("pob-items-finder")
            .show(ui, |ui| finder(ui, it, info, edits));
            it.db_shown = header.body_returned.is_some();
        });
}

struct WearRow {
    hovered: bool,
    change: Option<Change>,
}

/// One of the build's items in a slot's "Wear..." list (italic when worn
/// elsewhere), PoB's tooltip for it in that slot on hover. The change,
/// when picked.
/// `None` when the list's search hides the item.
fn wear_row(
    ui: &mut Ui,
    search: &super::dropdown::Search,
    item: &BuildItem,
    slot: &str,
    info: &ItemsInfo,
    tooltip: impl FnOnce(&mut Ui),
) -> Option<WearRow> {
    if !search.shows(&item.name) {
        return None;
    }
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
    Some(WearRow {
        hovered,
        change: search.pick(&r).then(|| Change::Wear {
            slot: slot.to_owned(),
            id: item.id,
        }),
    })
}

/// The item finder: PoB's uniques or bases, found by name, base or line
/// and type; each with PoB's tooltip (what wearing it would change), "Add"
/// (into the build) and "Wear" (in its slot) as plan changes.
fn finder(ui: &mut Ui, it: &mut Items, info: &ItemsInfo, edits: &mut Vec<TraderAsk>) {
    ui.horizontal_wrapped(|ui| {
        let before = it.db_kind;
        ui.selectable_value(&mut it.db_kind, DbKind::Uniques, "Uniques");
        ui.selectable_value(&mut it.db_kind, DbKind::Bases, "Bases");
        if it.db_kind != before {
            it.db_type = None;
        }
        ui.add(
            egui::TextEdit::singleline(&mut it.db_find)
                .hint_text("Find: a name, base or line")
                .desired_width(180.0),
        );
        let types = match &it.db {
            Some((q, Ok(db))) if q.0 == it.db_kind => db.types.clone(),
            _ => Vec::new(),
        };
        let shown = it.db_type.clone().unwrap_or_else(|| "Any type".to_owned());
        super::dropdown::combo(
            ui,
            "pob-items-finder-type",
            types.len() + 1,
            |c| c.selected_text(shown).height(320.0),
            |ui, search| {
                search.value(ui, &mut it.db_type, None, "Any type");
                for t in types {
                    let on = it.db_type.as_deref() == Some(t.as_str());
                    if search.row(ui, on, &t).is_some_and(|r| r.picked) {
                        it.db_type = Some(t);
                    }
                }
            },
        );
        if it.asking_db.is_some() {
            ui.spinner();
        }
    });
    // What's listed is of the kind it was asked for: just after a switch
    // it's still the other kind's, and "Add" must add that.
    let (kind, db) = match &it.db {
        None => return,
        Some((_, Err(e))) => {
            ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
            return;
        }
        Some((q, Ok(db))) => (q.0, db.clone()),
    };
    let shown = db.items.len();
    ui.label(
        RichText::new(if db.count > shown {
            format!("{} found; the first {shown} shown", db.count)
        } else {
            format!("{} found", db.count)
        })
        .small()
        .color(MUTED),
    );
    let mut hovered: Option<(String, NewItem)> = None;
    egui::Grid::new("pob-items-finder-found")
        .num_columns(4)
        .spacing([8.0, 2.0])
        .striped(true)
        .show(ui, |ui| {
            for e in &db.items {
                let key = format!("{}/{}", kind.op(), e.name);
                let colour = match kind {
                    DbKind::Uniques => rarity_colour(Some("UNIQUE")),
                    DbKind::Bases => rarity_colour(None),
                };
                let r = ui.label(RichText::new(entry_name(e)).color(colour));
                if r.hovered() {
                    hovered = Some((key.clone(), kind.new_item(&e.name)));
                }
                r.on_hover_ui(|ui| tip(ui, it.new_tips.get(&key)));
                ui.label(
                    RichText::new(match (&e.kind, e.level) {
                        (Some(t), Some(l)) if l > 0 => format!("{t}, level {l}"),
                        (Some(t), _) => t.clone(),
                        _ => String::new(),
                    })
                    .small()
                    .color(MUTED),
                );
                // A stable id per entry: rows above change as the search does.
                ui.push_id(("pob-items-finder-row", &key), |ui| {
                    if ui
                        .small_button("Add")
                        .on_hover_text("Into the build's items, not worn")
                        .clicked()
                    {
                        edits.push(TraderAsk::Edit(Change::AddItem {
                            item: kind.new_item(&e.name),
                            wear: false,
                            slot: None,
                            active: false,
                        }));
                    }
                });
                let slot = e
                    .slot
                    .as_deref()
                    .filter(|s| info.slots.iter().any(|x| x.slot == *s));
                ui.push_id(("pob-items-finder-wear", &key), |ui| {
                    if ui
                        .add_enabled(slot.is_some(), egui::Button::new("Wear").small())
                        .on_hover_text(match slot {
                            Some(s) => format!("Into the build's items and worn in {s}"),
                            None => "No slot of the build's for it".to_owned(),
                        })
                        .clicked()
                    {
                        edits.push(TraderAsk::Edit(Change::AddItem {
                            item: kind.new_item(&e.name),
                            wear: true,
                            slot: None,
                            active: false,
                        }));
                    }
                });
                ui.end_row();
            }
        });
    if let Some((key, item)) = hovered
        && it.new_tips.get(&key).is_none()
    {
        it.new_tips.hovered(key);
        it.hovered_new = Some(item);
        ui.ctx().request_repaint();
    }
}

/// A found entry's name as shown: a unique's title and base, a base's label.
fn entry_name(e: &DbEntry) -> String {
    match (&e.title, &e.base) {
        (Some(title), Some(base)) => format!("{title} ({base})"),
        _ => e.name.clone(),
    }
}

/// The editor opened on one of the build's items, with its text as PoB
/// writes it.
fn editor_for(info: &ItemsInfo, id: u32) -> Option<Editor> {
    let item = info.items.iter().find(|i| i.id == id)?;
    Some(Editor {
        id,
        name: item.name.clone(),
        text: item.raw.trim_end().to_owned(),
        sockets_had: pricer_core::pob_items::sockets(&item.raw),
        mods: None,
        mods_shown: false,
        source: String::new(),
        find: String::new(),
        runes: None,
        anoints: None,
        anoint_find: String::new(),
        anoints_base: String::new(),
    })
}

/// "Edit an item": pick one of the build's items, change its text (PoB's
/// tooltip for the edited text on Save's hover), save it in the plan, or
/// take it out of the build.
fn editor(ui: &mut Ui, it: &mut Items, info: &ItemsInfo, edits: &mut Vec<TraderAsk>) {
    // While PoB writes the text again (a mod, an anoint or a rune just put
    // in), its answer takes the text's place: what was typed or picked
    // meanwhile would go, and Save would keep the text from before.
    let writing = it.asking_add.is_some();
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Edit an item").strong());
        let picked = it.editor.as_ref().map(|e| e.id);
        let shown = it
            .editor
            .as_ref()
            .map_or("Pick one of the build's items", |e| e.name.as_str())
            .to_owned();
        super::dropdown::combo(
            ui,
            "pob-items-edit-pick",
            info.items.len(),
            |c| c.selected_text(shown).height(320.0),
            |ui, search| {
                for item in &info.items {
                    let text =
                        RichText::new(&item.name).color(rarity_colour(item.rarity.as_deref()));
                    if search
                        .row(ui, picked == Some(item.id), text)
                        .is_some_and(|r| r.picked)
                    {
                        it.editor = editor_for(info, item.id);
                    }
                }
            },
        );
        if writing {
            ui.spinner();
        }
    });
    // The item may be gone (undone, dropped, removed).
    if it
        .editor
        .as_ref()
        .is_some_and(|e| !info.items.iter().any(|i| i.id == e.id))
    {
        it.editor = None;
    }
    if it.editor.is_none() {
        ui.label(
            RichText::new("Or press Edit beside a worn item.")
                .small()
                .color(MUTED),
        );
        return;
    }
    ui.add_enabled_ui(!writing, |ui| editor_open(ui, it, edits));
}

/// [`editor`], with an item picked: its text and what can be done to it.
fn editor_open(ui: &mut Ui, it: &mut Items, edits: &mut Vec<TraderAsk>) {
    let Some(ed) = it.editor.as_mut() else {
        return;
    };
    ui.label(
        RichText::new(
            "One line each: rarity, name, base, then its mods, as Path of Building writes them. \
             Lines PoB can't read show red in the tooltip on Save.",
        )
        .small()
        .color(MUTED),
    );
    ui.add(
        egui::TextEdit::multiline(&mut ed.text)
            .font(egui::TextStyle::Monospace)
            .desired_rows(12)
            .desired_width(f32::INFINITY),
    );
    variant(ui, ed);
    let socketed = sockets(ui, ed);
    let anoint_to = anoint_picker(ui, ed);
    rolls(ui, ed);
    let header = egui::CollapsingHeader::new("Add a modifier from Path of Building's list")
        .id_salt("pob-items-edit-mods")
        .show(ui, |ui| mod_picker(ui, ed));
    ed.mods_shown = header.body_returned.is_some();
    let picked = header.body_returned.flatten();
    let ed = it.editor.as_mut().expect("still editing");
    let key = text_key(ed.text.trim());
    let mut close = false;
    let mut hovered = false;
    ui.horizontal(|ui| {
        let save = ui.add_enabled(!ed.text.trim().is_empty(), egui::Button::new("Save"));
        hovered = save.hovered();
        if save
            .on_hover_ui(|ui| tip(ui, it.new_tips.get(&key)))
            .clicked()
        {
            edits.push(TraderAsk::Edit(Change::EditItem {
                id: ed.id,
                item: ed.text.trim().to_owned(),
                slot: None,
            }));
            close = true;
        }
        if ui.button("Cancel").clicked() {
            close = true;
        }
        if ui
            .button("Remove from build")
            .on_hover_text("Take it out of the build's items, and off wherever it's worn")
            .clicked()
        {
            edits.push(TraderAsk::Edit(Change::RemoveItem { id: ed.id }));
            close = true;
        }
    });
    if hovered && it.new_tips.get(&key).is_none() {
        it.new_tips.hovered(key);
        it.hovered_new = Some(NewItem::Text {
            item: ed.text.trim().to_owned(),
        });
        ui.ctx().request_repaint();
    }
    if close {
        it.editor = None;
    }
    if socketed {
        it.rewrite();
        ui.ctx().request_repaint();
    }
    if let Some((source, id)) = picked {
        it.failed = None;
        it.add_mod(&source, &id);
        ui.ctx().request_repaint();
    }
    if let Some(notable) = anoint_to {
        it.failed = None;
        it.anoint(notable);
        ui.ctx().request_repaint();
    }
}

/// The anoint on an amulet (or a base that can be anointed): what it has,
/// and the notables the game's recipes give, each with its three emotions.
/// A pick (`Some(None)`: the anoint taken off), for PoB to write in.
fn anoint_picker(ui: &mut Ui, ed: &mut Editor) -> Option<Option<String>> {
    let anoints = match &ed.anoints {
        Some(Ok(a)) if a.anointable => a,
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Path of Building couldn't list anoints: {e}"));
            return None;
        }
        _ => return None,
    };
    let current = pricer_core::pob_items::anointed_with(&ed.text);
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.label("Anoint:");
        if current.is_empty() {
            ui.label(RichText::new("none").color(MUTED));
        } else {
            ui.label(RichText::new(current.join(", ")).strong());
            if ui
                .button("Remove anoint")
                .on_hover_text("Take the anoint off")
                .clicked()
            {
                picked = Some(None);
            }
        }
    });
    if !anoints.recipes {
        ui.label(
            RichText::new(
                "The game's anoint recipes weren't found: they're read from the game's files, \
                 so the game must be installed (Settings, game folder).",
            )
            .small()
            .color(MUTED),
        );
        return picked;
    }
    egui::CollapsingHeader::new(format!(
        "Anoint with a notable ({} from the game's recipes)",
        anoints.notables.len()
    ))
    .id_salt("pob-items-edit-anoint")
    .show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label("Find");
            ui.add(
                egui::TextEdit::singleline(&mut ed.anoint_find)
                    .hint_text("name, a word of its lines, or an emotion")
                    .desired_width(240.0),
            );
        });
        egui::ScrollArea::vertical()
            .id_salt("pob-items-edit-anoint-list")
            .max_height(260.0)
            .show(ui, |ui| {
                for n in anoints
                    .notables
                    .iter()
                    .filter(|n| n.matches(&ed.anoint_find))
                {
                    ui.horizontal(|ui| {
                        let mut name = RichText::new(&n.name);
                        if n.allocated {
                            name = name.color(MUTED);
                        }
                        let row = ui
                            .add(egui::Button::new(name).small())
                            .on_hover_ui(|ui| {
                                ui.label(RichText::new(&n.name).strong());
                                for line in &n.lines {
                                    ui.label(line);
                                }
                                if n.allocated {
                                    ui.label(
                                        RichText::new("Already allocated on the tree: anointing it changes nothing.")
                                            .color(MUTED),
                                    );
                                }
                            });
                        if row.clicked() && !current.contains(&n.name) {
                            picked = Some(Some(n.name.clone()));
                        }
                        ui.label(RichText::new(n.emotions.join(" + ")).small().color(MUTED));
                    });
                }
            });
    });
    picked
}

/// A unique's variants (and versions), each picked as PoB's lists do:
/// one list per pick PoB keeps (a group's, a second variant's...).
fn variant(ui: &mut Ui, ed: &mut Editor) {
    for choice in pricer_core::pob_items::variant_choices(&ed.text) {
        ui.horizontal(|ui| {
            ui.label(&choice.label);
            super::dropdown::combo(
                ui,
                ("pob-items-edit-variant", format!("{:?}", choice.key)),
                choice.options.len(),
                |c| c.selected_text(choice.picked_name()),
                |ui, search| {
                    for (n, name) in &choice.options {
                        if search
                            .row(ui, *n == choice.picked, name)
                            .is_some_and(|r| r.picked)
                            && *n != choice.picked
                        {
                            ed.text = pricer_core::pob_items::set_variant_choice(
                                &ed.text, choice.key, *n,
                            );
                        }
                    }
                },
            );
        });
    }
}

/// The item's sockets (as many as its base can have) and what's in each,
/// from PoB's lists of runes, soul cores and idols for it.
/// Whether they changed (PoB then writes the text again).
fn sockets(ui: &mut Ui, ed: &mut Editor) -> bool {
    let Some(Ok(runes)) = &ed.runes else {
        if let Some(Err(e)) = &ed.runes {
            ui.colored_label(BAD, format!("Path of Building couldn't list runes: {e}"));
        }
        return false;
    };
    let mut current = pricer_core::pob_items::sockets(&ed.text);
    let limit = runes.socket_limit.max(current.len());
    if limit == 0 {
        return false;
    }
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(format!("Sockets: {} of {limit}", current.len()));
        if ui
            .add_enabled(current.len() < limit, egui::Button::new("+").small())
            .on_hover_text("One more socket")
            .clicked()
        {
            current.push("None".to_owned());
            changed = true;
        }
        if ui
            .add_enabled(!current.is_empty(), egui::Button::new("-").small())
            .on_hover_text("One socket fewer (the last)")
            .clicked()
        {
            current.pop();
            changed = true;
        }
    });
    for (i, name) in current.clone().iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Socket {}", i + 1)).color(MUTED));
            let shown = runes
                .runes
                .iter()
                .find(|r| r.name == *name)
                .map_or(name.as_str(), |r| r.label.as_str());
            super::dropdown::combo(
                ui,
                ("pob-items-edit-socket", i),
                runes.runes.len() + 1,
                |c| c.selected_text(shown).width(260.0).height(320.0),
                |ui, search| {
                    if search
                        .row(ui, name == "None", "None")
                        .is_some_and(|r| r.picked)
                        && name != "None"
                    {
                        current[i] = "None".to_owned();
                        changed = true;
                    }
                    for r in &runes.runes {
                        // Searched by its effect lines too: a player looks
                        // for "lightning" or "life", not a rune's name.
                        let words = format!("{} {} {}", r.label, r.name, r.lines.join(" "));
                        if !search.shows(&words) {
                            continue;
                        }
                        let full = limit_reached(runes, &current, i, r);
                        let enabled = r.name == *name || !full;
                        let row = ui
                            .add_enabled(
                                enabled,
                                egui::Button::selectable(r.name == *name, &r.label),
                            )
                            .on_hover_ui(|ui| {
                                ui.label(RichText::new(&r.name).strong());
                                if r.bound {
                                    ui.label(RichText::new(BOUND_TEXT).color(MUTED));
                                }
                                if r.limit.is_some() {
                                    ui.label(RichText::new(limit_text(r)).color(MUTED));
                                }
                                for line in &r.lines {
                                    ui.label(line);
                                }
                            })
                            .on_disabled_hover_text(limit_text(r));
                        // A greyed row isn't offered to Enter either
                        // (`pick` is what hands it the first Enter).
                        if enabled && search.pick(&row) && r.name != *name {
                            current[i] = r.name.clone();
                            changed = true;
                        }
                    }
                },
            );
        });
    }
    // Said, not refused: a plan may well try the item without it (another
    // copy of it, bought or made), but the one worn can't be changed so.
    for name in runes.bound_taken_out(&ed.sockets_had, &current) {
        ui.colored_label(
            BAD,
            format!("{name} is socket-bound: in the game it can't be taken out or replaced."),
        );
    }
    if changed {
        ed.text = pricer_core::pob_items::set_sockets(&ed.text, &current);
    }
    changed
}

/// What the game's "Socket-bound" means, in a rune's tooltip.
const BOUND_TEXT: &str = "Socket-bound: can't be taken out or replaced once socketed";

/// A limited socketable's limit as the game words it ("Limited to 1 per
/// character", "Limited to 1 Ancient Augment per character"): PoB's count
/// (`r.limit`) with the wording pricer-core gives its own copy of the
/// same data, or plainly when that copy doesn't know it (a newer PoB).
fn limit_text(r: &pricer_core::pob_items::Rune) -> String {
    match pricer_core::socketables::limit(&r.name) {
        Some(l) if Some(l.most) == r.limit => l.text(),
        _ => format!("Limited to {} per character", r.limit.unwrap_or(1)),
    }
}

/// Whether socketable `r` can't go in socket `at` of the item being edited
/// because its limit is reached: the game's "Limited to: 1" counts
/// across everything the character wears (not per item), so it's what the
/// build's other worn items hold (`elsewhere`, from PoB) plus the item's
/// own other sockets as edited so far. The one in `at` itself doesn't
/// count: it would be replaced. Socketables sharing a limit (PoB's
/// `limitId`, e.g. every Ancient Augment) count together.
fn limit_reached(
    runes: &ItemRunes,
    current: &[String],
    at: usize,
    r: &pricer_core::pob_items::Rune,
) -> bool {
    let (Some(key), Some(limit)) = (&r.limit_key, r.limit) else {
        return false;
    };
    let key_of = |name: &str| {
        runes
            .runes
            .iter()
            .find(|o| o.name == name)
            .and_then(|o| o.limit_key.as_ref())
    };
    let here = current
        .iter()
        .enumerate()
        .filter(|(j, n)| *j != at && key_of(n) == Some(key))
        .count() as u32;
    r.elsewhere.unwrap_or(0) + here >= limit
}

/// A slider per line with a roll range (PoB's range sliders): where in its
/// range it rolled, written into the text as PoB does.
fn rolls(ui: &mut Ui, ed: &mut Editor) {
    let ranged = pricer_core::pob_items::ranged_lines(&ed.text);
    if ranged.is_empty() {
        return;
    }
    ui.label(
        RichText::new(
            "Rolls (where in its range each line rolled; Save's tooltip has the numbers)",
        )
        .small()
        .color(MUTED),
    );
    egui::Grid::new("pob-items-edit-rolls")
        .num_columns(2)
        .spacing([8.0, 2.0])
        .show(ui, |ui| {
            for r in ranged {
                let mut range = r.range;
                ui.label(RichText::new(&r.text).small());
                let slider = egui::Slider::new(&mut range, 0.0..=1.0)
                    .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
                    .custom_parser(|t| {
                        t.trim()
                            .trim_end_matches('%')
                            .trim()
                            .parse::<f64>()
                            .ok()
                            .map(|v| v / 100.0)
                    });
                if super::craft::stable(ui, ("pob-items-roll", r.line), |ui| ui.add(slider))
                    .changed()
                {
                    ed.text = pricer_core::pob_items::set_range(&ed.text, r.line, range);
                }
                ui.end_row();
            }
        });
}

/// PoB's "Add modifier...": its sources (Prefix, Suffix, Essence...), found
/// by words; the mod picked (source and id), for PoB to add.
fn mod_picker(ui: &mut Ui, ed: &mut Editor) -> Option<(String, String)> {
    let mods = match &ed.mods {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Path of Building is listing the mods...");
            });
            return None;
        }
        Some(Err(e)) => {
            ui.colored_label(BAD, format!("Path of Building couldn't: {e}"));
            return None;
        }
        Some(Ok(m)) => m.clone(),
    };
    if !mods.sources.iter().any(|s| s.id == ed.source) {
        ed.source = mods
            .sources
            .first()
            .map(|s| s.id.clone())
            .unwrap_or_default();
    }
    ui.horizontal_wrapped(|ui| {
        for s in &mods.sources {
            ui.selectable_value(&mut ed.source, s.id.clone(), &s.label);
        }
        ui.add(
            egui::TextEdit::singleline(&mut ed.find)
                .hint_text("Find: words in a mod")
                .desired_width(160.0),
        );
    });
    let source = mods.sources.iter().find(|s| s.id == ed.source)?;
    let found: Vec<_> = source.mods.iter().filter(|m| m.matches(&ed.find)).collect();
    const SHOWN: usize = 150;
    ui.label(
        RichText::new(if found.len() > SHOWN {
            format!("{} found; the first {SHOWN} shown", found.len())
        } else {
            format!("{} found", found.len())
        })
        .small()
        .color(MUTED),
    );
    let mut picked = None;
    egui::ScrollArea::vertical()
        .id_salt("pob-items-edit-mods-list")
        .max_height(240.0)
        .show(ui, |ui| {
            egui::Grid::new("pob-items-edit-mods-grid")
                .num_columns(2)
                .spacing([8.0, 2.0])
                .striped(true)
                .show(ui, |ui| {
                    for m in found.into_iter().take(SHOWN) {
                        let level = m.level.map(|l| format!(" (level {l})")).unwrap_or_default();
                        ui.label(format!("{}{level}", m.label)).on_hover_ui(|ui| {
                            for line in &m.lines {
                                ui.label(line);
                            }
                        });
                        let key = ("pob-items-edit-mod", &source.id, &m.id);
                        if super::craft::stable(ui, key, |ui| {
                            ui.small_button("Add")
                                .on_hover_text("Add its lines to the item's text")
                                .clicked()
                        }) {
                            picked = Some((source.id.clone(), m.id.clone()));
                        }
                        ui.end_row();
                    }
                });
        });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tooltip still being worked out when the build changes is of the
    /// build before. Another build's items have the same numbers, so it
    /// would be shown for whatever item that build has in the slot.
    #[test]
    fn a_tooltip_asked_before_a_change_is_not_shown_after_it() {
        let mut w = Items::new();
        w.tips.hovered((3, "Helmet".into()));
        let (id, _) = w.take_asks().pop().expect("the tooltip asked for");
        w.build_changed(false);
        w.answered(id, Ok(TraderAnswer::ItemTooltip(vec!["Old helmet".into()])));
        assert!(w.tips.known().is_empty());
        w.tips.hovered((3, "Helmet".into()));
        assert_eq!(w.take_asks().len(), 1, "asked again for the new build");
    }

    /// Audit (2026-12-26): each mod is added by PoB to the text it was sent,
    /// so a second one pressed before the first came back was added to the
    /// text without it, and the first was lost.
    #[test]
    fn a_mod_added_before_another_came_back_is_not_lost() {
        let mut w = Items::new();
        w.editor = Some(editing(3, "Rarity: RARE\nHelmet\nHood"));
        w.add_mod("Prefix", "life");
        w.add_mod("Prefix", "mana");
        // PoB answers what it was asked, in turn.
        while let Some((id, TraderAsk::AddItemMod { item, id: m, .. })) = w
            .queue
            .take()
            .into_iter()
            .find(|(_, a)| matches!(a, TraderAsk::AddItemMod { .. }))
        {
            w.answered(id, Ok(TraderAnswer::ItemText(format!("{item}\n{m}"))));
        }
        let text = w.editor.unwrap().text;
        assert!(text.contains("life"), "{text}");
    }

    /// An item open in the editor, its text as `text`.
    fn editing(id: u32, text: &str) -> Editor {
        Editor {
            id,
            name: "Helmet".into(),
            text: text.into(),
            sockets_had: Vec::new(),
            mods: None,
            mods_shown: false,
            source: String::new(),
            find: String::new(),
            runes: None,
            anoints: None,
            anoint_find: String::new(),
            anoints_base: String::new(),
        }
    }

    /// Items are numbered alike in every build, and the editor stays open
    /// for as long as the build has an item of its number. Left open on
    /// another build, Save wrote the old build's item over whatever has
    /// that number there. The same build saved again (the import does so
    /// every few minutes) keeps what is being edited.
    #[test]
    fn the_editor_closes_with_its_build() {
        let mut w = Items::new();
        w.editor = Some(editing(3, "Rarity: RARE\nOld Helmet"));
        w.build_changed(false);
        assert!(w.editor.is_some(), "the same build: still being edited");
        w.build_changed(true);
        assert!(w.editor.is_none(), "an item of another build");
    }
}
