//! The Market's Stash search tab: tick what you want, press Copy, paste it
//! into the search box of a stash tab or a vendor, and those items light up
//! (`pricer_core::stash_search` writes the text).
//!
//! A tab here and not a window: Ches wants as few windows as possible
//! (2026-12-26), and this is about the stash and vendors as the Market is
//! about prices. The app never types it into the game for the player: one
//! keypress, one game action (the spec's first rule).

use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText, Ui};
use pricer_core::stash_search::{
    self, Bonus, GEAR, Gear, GearMod, LIMIT, MODS, TOP_TIER, Waystones,
};
use pricer_core::waystone::Mark;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::market::MarketUse;
use super::panel::{BAD, MUTED, RISING};

/// What was ticked, as kept between runs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// The gear page is shown, not the waystones'.
    gear_shown: bool,
    waystones: Waystones,
    gear: Gear,
}

pub struct StashTab {
    kept: Kept,
    /// The file it is kept in; none on a harness run on the player's own
    /// files, which leaves them as they are.
    file: Option<PathBuf>,
    /// Ticks not yet written.
    unsaved: bool,
    /// The waystone check's lists, from the config.
    avoid: Vec<String>,
    want: Vec<String>,
    /// The search for what is ticked: worked out when that changes, not
    /// every frame.
    text: String,
    /// How the last Copy went, until the search changes.
    copied: Option<Result<(), String>>,
}

impl StashTab {
    pub fn new(cache_dir: &Path, keep: bool) -> Self {
        let file = cache_dir.join("stash-search.json");
        let kept = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let mut tab = Self {
            kept,
            file: keep.then_some(file),
            unsaved: false,
            avoid: Vec::new(),
            want: Vec::new(),
            text: String::new(),
            copied: None,
        };
        tab.work_out();
        tab
    }

    /// The config, each frame: a mod marked in the price panel counts here
    /// at once.
    pub fn configure(&mut self, config: &pricer_core::Config) {
        if self.avoid != config.waystone_avoid || self.want != config.waystone_want {
            self.avoid.clone_from(&config.waystone_avoid);
            self.want.clone_from(&config.waystone_want);
            self.work_out();
        }
    }

    /// The waystones' page, for the waystone check's button.
    pub fn show_waystones(&mut self) {
        if self.kept.gear_shown {
            self.kept.gear_shown = false;
            self.changed();
        }
    }

    /// How putting the search on the clipboard went.
    pub fn copied(&mut self, done: Result<(), String>) {
        self.copied = Some(done);
    }

    fn changed(&mut self) {
        self.unsaved = true;
        self.work_out();
    }

    fn work_out(&mut self) {
        let text = if self.kept.gear_shown {
            stash_search::gear_search(&self.kept.gear)
        } else {
            stash_search::waystones(&self.kept.waystones, &self.avoid, &self.want)
        };
        if text != self.text {
            self.text = text;
            self.copied = None;
        }
    }

    fn save(&mut self) {
        self.unsaved = false;
        let Some(file) = &self.file else { return };
        let write = || -> anyhow::Result<()> {
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            crate::icons::write_atomically(file, &serde_json::to_vec_pretty(&self.kept)?)
        };
        if let Err(e) = write() {
            tracing::warn!(error = format!("{e:#}"), "the stash search wasn't kept");
        }
    }

    /// For the harness.
    pub fn state(&self) -> Value {
        json!({
            "gear_shown": self.kept.gear_shown,
            "waystones": self.kept.waystones,
            "gear": self.kept.gear,
            "text": self.text,
            "length": stash_search::length(&self.text),
            "copied": self.copied.as_ref().map(Result::is_ok),
        })
    }
}

/// The tab's contents, its choices at most `height` tall.
pub fn contents(ui: &mut Ui, s: &mut StashTab, height: f32) -> Option<MarketUse> {
    let before = s.kept.clone();
    ui.horizontal(|ui| {
        ui.selectable_value(&mut s.kept.gear_shown, false, "Waystones");
        ui.selectable_value(&mut s.kept.gear_shown, true, "Gear and vendors");
    });
    let mut used = result(ui, s);
    super::look::separator(ui);
    egui::ScrollArea::vertical()
        // The two pages scroll apart.
        .id_salt(("stash search", s.kept.gear_shown))
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            if s.kept.gear_shown {
                gear(ui, &mut s.kept.gear);
            } else {
                waystones(ui, s, &mut used);
            }
        });
    if s.kept != before {
        s.changed();
    }
    // Once a drag ends, not at each number it passes.
    if s.unsaved && !ui.input(|i| i.pointer.any_down()) {
        s.save();
    }
    used
}

/// The search, its length and Copy: above the choices, so it stays in view.
fn result(ui: &mut Ui, s: &StashTab) -> Option<MarketUse> {
    let mut used = None;
    if s.text.is_empty() {
        ui.label(RichText::new("Pick something to look for below.").color(MUTED));
        return None;
    }
    let length = stash_search::length(&s.text);
    let fits = length <= LIMIT;
    ui.horizontal(|ui| {
        let button = egui::Button::new(RichText::new("Copy").strong());
        // The game would cut a longer one off and search for something else.
        if ui.add_enabled(fits, button).clicked() {
            used = Some(MarketUse::CopySearch(s.text.clone()));
        }
        match &s.copied {
            Some(Ok(())) => {
                ui.label(
                    RichText::new("Copied. In game, click the search box and press Ctrl+V.")
                        .color(RISING),
                );
            }
            Some(Err(e)) => {
                ui.colored_label(BAD, format!("Couldn't copy it: {e}"));
            }
            None if fits => {
                ui.label(
                    RichText::new(format!("{length} of the {LIMIT} characters the game takes"))
                        .small()
                        .color(MUTED),
                );
            }
            None => {
                ui.colored_label(
                    BAD,
                    format!(
                        "{} characters too long for the game: take something off",
                        length - LIMIT
                    ),
                );
            }
        }
    });
    ui.add(egui::Label::new(RichText::new(&s.text).monospace().small().color(MUTED)).wrap());
    used
}

/// A number box where 0 reads "any".
fn least(ui: &mut Ui, value: &mut u32, most: u32, unit: &'static str) {
    ui.add(
        egui::DragValue::new(value)
            .range(0..=most)
            .speed(0.3)
            .custom_formatter(move |n, _| match n as u32 {
                0 => "any".to_owned(),
                n => format!("{n}{unit}"),
            })
            .custom_parser(|typed| match typed.trim() {
                "" | "any" => Some(0.0),
                n => n.trim_end_matches('%').trim().parse().ok(),
            }),
    )
    .on_hover_text("Drag it, or click and type");
}

fn waystones(ui: &mut Ui, s: &mut StashTab, used: &mut Option<MarketUse>) {
    let ask = &mut s.kept.waystones;
    ui.label(RichText::new("At least").strong());
    egui::Grid::new("waystone least")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Tier");
            least(ui, &mut ask.tier, TOP_TIER, "");
            ui.end_row();
            for bonus in Bonus::ALL {
                ui.label(bonus.label());
                least(ui, ask.least.entry(bonus).or_default(), 999, "%");
                ui.end_row();
            }
        });
    super::look::separator(ui);
    ui.checkbox(
        &mut ask.leave_out,
        "Leave out the ones with a mod you avoid",
    );
    marked(ui, &s.avoid, Mark::Avoid, used);
    super::look::separator(ui);
    ui.checkbox(
        &mut ask.must_have,
        "Only the ones with at least one mod you want",
    );
    marked(ui, &s.want, Mark::Want, used);
}

/// One of the waystone check's lists, to add to and take from.
fn marked(ui: &mut Ui, mods: &[String], mark: Mark, used: &mut Option<MarketUse>) {
    let word = match mark {
        Mark::Avoid => "avoid",
        Mark::Want => "want",
    };
    ui.indent(word, |ui| {
        for m in mods {
            ui.horizontal(|ui| {
                if ui
                    .small_button("x")
                    .on_hover_text(format!("Off the mods you {word}, in the price panel too"))
                    .clicked()
                {
                    *used = Some(MarketUse::MarkWaystone(m.clone(), None));
                }
                ui.add(egui::Label::new(RichText::new(m).small()).wrap());
            });
        }
        let left: Vec<&str> = MODS
            .iter()
            .copied()
            .filter(|m| !mods.iter().any(|have| have == m))
            .collect();
        super::dropdown::combo(
            ui,
            ("add a waystone mod", word),
            left.len(),
            |c| {
                c.selected_text(format!("Add a mod you {word}..."))
                    .width(260.0)
            },
            |ui, search| {
                for m in left {
                    if search.row(ui, false, m).is_some_and(|r| r.picked) {
                        *used = Some(MarketUse::MarkWaystone(m.to_owned(), Some(mark)));
                    }
                }
            },
        );
    });
}

fn gear(ui: &mut Ui, ask: &mut Gear) {
    ui.horizontal(|ui| {
        ui.label("Light up items with");
        ui.radio_value(&mut ask.all, false, "any of these");
        ui.radio_value(&mut ask.all, true, "all of these");
    });
    for group in GEAR.chunk_by(|a, b| a.group == b.group) {
        let Some(first) = group.first() else { continue };
        ui.add_space(4.0);
        ui.label(RichText::new(first.group).strong());
        egui::Grid::new(first.group).num_columns(2).show(ui, |ui| {
            for m in group {
                gear_row(ui, ask, m);
                ui.end_row();
            }
        });
    }
}

fn gear_row(ui: &mut Ui, ask: &mut Gear, m: &GearMod) {
    let mut on = ask.least.contains_key(m.id);
    if ui.checkbox(&mut on, m.label).changed() {
        if on {
            ask.least.insert(m.id.to_owned(), m.usual);
        } else {
            ask.least.remove(m.id);
        }
    }
    if let Some(value) = ask.least.get_mut(m.id) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("at least").small().color(MUTED));
            let unit = if m.percent { "%" } else { "" };
            ui.add(
                egui::DragValue::new(value)
                    .range(1..=999)
                    .speed(0.3)
                    .suffix(unit),
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_ticked_is_there_the_next_time() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = StashTab::new(dir.path(), true);
        assert!(s.text.contains("item rarity"), "{}", s.text);
        s.kept.gear_shown = true;
        s.kept.gear.least.insert("life".into(), 70);
        s.changed();
        s.save();
        let text = s.text.clone();
        assert!(text.contains("maximum life"), "{text}");
        let mut again = StashTab::new(dir.path(), false);
        assert_eq!(again.text, text);
        // Nothing written on the player's own files by a trial run.
        again.show_waystones();
        again.save();
        assert_eq!(StashTab::new(dir.path(), true).text, text);
    }

    /// A mod marked in the price panel is in the search at once, and a
    /// "Copied" said of the search before goes.
    #[test]
    fn a_new_mark_changes_the_search() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = StashTab::new(dir.path(), true);
        let mut config = pricer_core::Config::default();
        s.configure(&config);
        s.copied(Ok(()));
        s.configure(&config);
        assert!(s.copied.is_some());
        config.waystone_avoid.push("Monsters are Armoured".into());
        s.configure(&config);
        assert!(s.text.contains("are armoured"), "{}", s.text);
        assert!(s.copied.is_none());
    }
}
