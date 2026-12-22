//! Drop-down lists with a search box: every long list in the app (the
//! Market converter's currencies, PoB's option lists, the build's items,
//! skills, runes...) is shown through [`combo`], which puts a box at the
//! top of the open list once the list is long enough to scroll.
//!
//! Why one helper and not a search box written into each window: Ches
//! asked (2026-12-18) for "dropdown menus like this" to get a search
//! field, pointing at the converter's currency list; the same long lists
//! turn up in a dozen windows, and each copy of the Trader's hand-written
//! search box (`trader.rs`, "Add a mod") had to get the same details
//! right (focus on open, Enter takes the first match, a click in the box
//! mustn't close the list, the text cleared when the list closes).
//!
//! How a call site uses it: build the [`egui::ComboBox`] as before in the
//! `make` closure, and in the body draw each row through [`Search::row`]
//! or [`Search::value`], which hide the rows the search doesn't match and
//! say when a row was picked (clicked, or Enter on the first row shown).
//! Rows drawn another way (a custom row with its own widgets) can ask
//! [`Search::shows`] and [`Search::pick`] directly.

use std::cell::Cell;
use std::hash::Hash;

use eframe::egui::{self, InnerResponse, Response, Ui, WidgetText};

/// From how many rows a list gets its search box. Shorter lists fit on
/// screen without scrolling, and a box there would only be one more thing
/// to read; the converter's list (the one Ches pointed at) has dozens.
pub const SEARCH_FROM: usize = 12;

/// What was typed in an open list's search box, handed to the body so each
/// row can ask whether it's shown.
pub struct Search {
    /// The text typed (empty when the list has no box, or nothing is typed).
    text: String,
    /// Enter was pressed in the box this frame and no row has taken it
    /// yet: the first row shown takes it (as in the Trader's "Add a mod").
    enter: Cell<bool>,
    /// A row was picked this frame: the list is closed after the body,
    /// because a list with a box can't close on any click (see [`combo`]).
    picked: Cell<bool>,
}

/// One row drawn by [`Search::row`]: its response (for hover text) and
/// whether it was picked.
pub struct Row {
    pub response: Response,
    pub picked: bool,
}

impl Search {
    /// Whether a row with this text is shown (every word typed is in it).
    pub fn shows(&self, text: &str) -> bool {
        pricer_core::find::matches(&self.text, text)
    }

    /// Whether this row (already drawn, and shown) was picked: clicked, or
    /// the first shown row when Enter was pressed in the box. Call it once
    /// per shown row, in the order they're drawn, so "first" is right.
    pub fn pick(&self, response: &Response) -> bool {
        // `replace(false)` hands Enter to this row only: the rows after it
        // see false, so Enter picks exactly one.
        let picked = response.clicked() || self.enter.replace(false);
        if picked {
            self.picked.set(true);
        }
        picked
    }

    /// A selectable row (`selected` when it's the current choice), or
    /// `None` when the search hides it.
    pub fn row(&self, ui: &mut Ui, selected: bool, text: impl Into<WidgetText>) -> Option<Row> {
        let text = text.into();
        if !self.shows(text.text()) {
            return None;
        }
        let response = ui.selectable_label(selected, text);
        let picked = self.pick(&response);
        Some(Row { response, picked })
    }

    /// A selectable row drawn from atoms (a picture and text: a skill's
    /// icon beside its name), searched by `words` (atoms have no one text
    /// to search). `None` when the search hides it.
    pub fn row_atoms<'a>(
        &self,
        ui: &mut Ui,
        selected: bool,
        words: &str,
        atoms: impl egui::IntoAtoms<'a>,
    ) -> Option<Row> {
        if !self.shows(words) {
            return None;
        }
        let response = ui.add(egui::Button::selectable(selected, atoms));
        let picked = self.pick(&response);
        Some(Row { response, picked })
    }

    /// A skill's row: its icon, then `text` (the skill's name, or words
    /// around it), searched by that text. The icon is sized for body text;
    /// [`Search::skill_row_small`] for a list of small text.
    pub fn skill_row(
        &self,
        ui: &mut Ui,
        selected: bool,
        skill: &str,
        text: impl Into<WidgetText>,
    ) -> Option<Row> {
        let size = super::gem_icons::size_for(ui, egui::TextStyle::Body);
        self.skill_row_sized(ui, selected, skill, text, size)
    }

    /// [`Search::skill_row`] in a list of small text.
    pub fn skill_row_small(
        &self,
        ui: &mut Ui,
        selected: bool,
        skill: &str,
        text: impl Into<WidgetText>,
    ) -> Option<Row> {
        let size = super::gem_icons::size_for(ui, egui::TextStyle::Small);
        self.skill_row_sized(ui, selected, skill, text, size)
    }

    fn skill_row_sized(
        &self,
        ui: &mut Ui,
        selected: bool,
        skill: &str,
        text: impl Into<WidgetText>,
        size: f32,
    ) -> Option<Row> {
        let text = text.into();
        let words = text.text().to_owned();
        self.row_atoms(
            ui,
            selected,
            &words,
            (super::gem_icons::skill_atom(skill, size), text),
        )
    }

    /// A row that may be greyed out: `why_not` is the reason it can't be
    /// picked (shown on hover), or `None` when it can. A greyed row is
    /// never picked, by a click or by Enter (Enter goes on to the next row
    /// that can be): a limited jewel or socketable past its limit
    /// (Ches, 2026-12-19) mustn't be picked by pressing Enter in the box.
    pub fn row_unless(
        &self,
        ui: &mut Ui,
        selected: bool,
        text: impl Into<WidgetText>,
        why_not: Option<&str>,
    ) -> Option<Row> {
        let text = text.into();
        if !self.shows(text.text()) {
            return None;
        }
        let response = ui.add_enabled(why_not.is_none(), egui::Button::selectable(selected, text));
        let Some(why) = why_not else {
            let picked = self.pick(&response);
            return Some(Row { response, picked });
        };
        let response = response.on_disabled_hover_text(why);
        Some(Row {
            response,
            picked: false,
        })
    }

    /// As [`Ui::selectable_value`]: a row that sets `current` to `value`
    /// when picked. Hidden rows return `None`.
    pub fn value<V: PartialEq>(
        &self,
        ui: &mut Ui,
        current: &mut V,
        value: V,
        text: impl Into<WidgetText>,
    ) -> Option<Response> {
        let row = self.row(ui, *current == value, text)?;
        let mut response = row.response;
        if row.picked && *current != value {
            *current = value;
            response.mark_changed();
        }
        Some(response)
    }
}

/// A drop-down list (`make` sets its look: selected text, width, height)
/// with `rows` rows, drawn by `body`. Lists of [`SEARCH_FROM`] rows or more
/// get a search box at the top; shorter ones draw every row, as before.
///
/// The box's text is kept in egui's memory under the list's own id, so two
/// lists never share it, and is cleared when the list closes: a list opens
/// showing everything, every time.
pub fn combo<R>(
    ui: &mut Ui,
    id_salt: impl Hash + std::fmt::Debug,
    rows: usize,
    make: impl FnOnce(egui::ComboBox) -> egui::ComboBox,
    body: impl FnOnce(&mut Ui, &Search) -> R,
) -> InnerResponse<Option<R>> {
    let searching = rows >= SEARCH_FROM;
    // The id the text is kept under: the combo's own (the id egui makes
    // from the salt in this Ui), with a suffix of ours.
    let text_id = ui.make_persistent_id(&id_salt).with("dropdown-search");
    let mut combo = make(egui::ComboBox::from_id_salt(id_salt));
    if searching {
        // A click in the search box is a click inside the list: with egui's
        // default (close on any click) the list would close as soon as the
        // box is clicked. Rows picked close it by hand instead (`picked`).
        combo = combo.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    }
    let shown = combo.show_ui(ui, |ui| {
        let mut text: String = ui.data_mut(|d| d.get_temp(text_id)).unwrap_or_default();
        let mut enter = false;
        if searching {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut text)
                    .hint_text("Type to search")
                    .desired_width(f32::INFINITY),
            );
            // Enter in the box takes the first match. Read before focusing
            // the box again: once it has focus back, `lost_focus` says no.
            enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            // Typing goes straight into the box when the list opens (nothing
            // else has focus then), so the list is searched without a click.
            if !enter && ui.memory(|m| m.focused().is_none()) {
                edit.request_focus();
            }
            ui.separator();
        }
        let search = Search {
            text: text.clone(),
            enter: Cell::new(enter),
            picked: Cell::new(false),
        };
        let inner = body(ui, &search);
        ui.data_mut(|d| d.insert_temp(text_id, text));
        if searching && search.picked.get() {
            ui.close();
        }
        inner
    });
    // Closed (or never opened): forget what was typed, so it opens fresh.
    if shown.inner.is_none() {
        ui.data_mut(|d| d.remove::<String>(text_id));
    }
    shown
}
