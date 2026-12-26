//! The map tracker, a tab of the Progress window (`shell.rs` draws the
//! window): which maps and which waystone mods suit the character, by the
//! time they take, the deaths in them and the experience they give
//! (`pricer_core::maps` does the sums and says where each comes from).
//!
//! The runs come from the log's one reader, the Road to 100's ([`Teller`]).
//! The waystone's mods come from the player's own price checks: the last
//! waystone checked in the hideout goes with the next map
//! ([`MapTracker::checked`]). Only in the hideout, because a waystone checked
//! inside a map is one that just dropped, not the one about to be run. The
//! tab says which waystone it holds, so a wrong one is seen and taken off.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText, Ui};
use pricer_core::item::ParsedItem;
use pricer_core::maps::{self, Group, Journal, Key, Run, Sort, Waystone, clock};
use pricer_core::road;

use super::panel::{BAD, MUTED, PRICE};

/// Runs listed until "Show older" is pressed.
const LISTED: usize = 50;

/// What the number columns take beside a group's name, in points.
const NUMBERS: f32 = 290.0;

/// What the log's reader and the tab share.
#[derive(Default)]
struct Known {
    journal: Journal,
    /// The log's history is in the journal.
    ready: bool,
    no_log: bool,
    /// The map the player is in, if in one.
    current: Option<Key>,
    /// Whether the player is in a town or hideout.
    resting: bool,
    /// The last waystone price checked there: the next map's.
    checked: Option<Waystone>,
    /// Counts up with every change, so the averages are worked out once a
    /// change and not once a frame.
    version: u64,
    unsaved: bool,
}

/// The log reader's end.
#[derive(Clone)]
pub struct Teller {
    known: Arc<Mutex<Known>>,
    ctx: egui::Context,
    /// None on a run that must leave the user's files alone.
    cache_dir: Option<PathBuf>,
}

impl Teller {
    /// Whether the log's older maps are still to be read into it.
    pub fn wants_history(&self) -> bool {
        !self.known.lock().unwrap().ready
    }

    pub fn log_found(&self, found: bool) {
        self.known.lock().unwrap().no_log = !found;
    }

    /// Maps from before the app was looking: no waystone of now is theirs.
    pub fn history(&self, runs: Vec<Run>) {
        let mut k = self.known.lock().unwrap();
        for run in runs {
            k.journal.put(run);
        }
        k.ready = true;
        k.changed();
        self.ctx.request_repaint();
    }

    /// What the log told just now: the maps with anything new, the one the
    /// player is in, and whether they are in a town or hideout.
    pub fn tell(&self, runs: Vec<Run>, current: Option<Key>, resting: Option<bool>) {
        let mut k = self.known.lock().unwrap();
        k.resting = resting == Some(true);
        if runs.is_empty() && k.current == current {
            return;
        }
        k.current = current;
        let k = &mut *k;
        k.journal.told(runs, &mut k.checked);
        k.changed();
        self.ctx.request_repaint();
    }

    /// Writes the runs down if there is anything new: with the log's own
    /// place, about once a minute, since a map has a line every few seconds.
    pub fn keep(&self) {
        let mut k = self.known.lock().unwrap();
        if !std::mem::take(&mut k.unsaved) {
            return;
        }
        if let Some(dir) = &self.cache_dir
            && let Err(e) = crate::maps::save(dir, &k.journal)
        {
            tracing::warn!(error = format!("{e:#}"), "the maps couldn't be kept");
        }
    }
}

impl Known {
    fn changed(&mut self) {
        self.version += 1;
        self.unsaved = true;
    }
}

/// How the tab lists the maps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum View {
    #[default]
    ByMap,
    ByMod,
    Latest,
}

/// The averages as last worked out, and what for.
#[derive(Default)]
struct Worked {
    of: Option<(u64, String, View, Sort)>,
    whole: Group,
    groups: Vec<Group>,
}

pub struct MapTracker {
    tell: Teller,
    /// The character picked in the tab; none: who ran a map last.
    character: Option<String>,
    view: View,
    sort: Sort,
    older: bool,
    worked: Worked,
}

impl MapTracker {
    /// `save`: whether to keep the runs (not on a run on the user's own
    /// cache that must not write it).
    pub fn new(ctx: &egui::Context, cache_dir: &Path, save: bool) -> MapTracker {
        let journal = crate::maps::load(cache_dir);
        MapTracker {
            tell: Teller {
                known: Arc::new(Mutex::new(Known {
                    ready: journal.is_some(),
                    journal: journal.unwrap_or_default(),
                    ..Known::default()
                })),
                ctx: ctx.clone(),
                cache_dir: save.then(|| cache_dir.to_owned()),
            },
            character: None,
            view: View::default(),
            sort: Sort::default(),
            older: false,
            worked: Worked::default(),
        }
    }

    pub fn teller(&self) -> Teller {
        self.tell.clone()
    }

    /// An item was price checked: a waystone, in the hideout, is the next
    /// map's until another one is.
    pub fn checked(&mut self, item: &ParsedItem) {
        // An unidentified one's mods can't be seen, and would be taken for
        // none. (Which mods to avoid doesn't matter here: no lists.)
        let Some(check) =
            pricer_core::waystone::check(item, &[], &[]).filter(|_| !item.flags.unidentified)
        else {
            return;
        };
        let mut k = self.tell.known.lock().unwrap();
        if k.resting {
            k.checked = Some(Waystone::new(item, &check));
        }
    }

    /// The log is read (or can't be).
    pub fn settled(&self) -> bool {
        let k = self.tell.known.lock().unwrap();
        k.ready || k.no_log
    }

    pub fn state(&self) -> serde_json::Value {
        let k = self.tell.known.lock().unwrap();
        let name = self.showing(&k.journal);
        serde_json::json!({
            "ready": k.ready,
            "character": name,
            "view": self.view,
            "sort": self.sort,
            "resting": k.resting,
            "checked": k.checked,
            "current": k.current.as_ref().map(|key| &key.1),
            "whole": self.worked.whole,
            "groups": self.worked.groups,
            "runs": name.as_deref().map(|n| k.journal.of(n).take(LISTED).collect::<Vec<_>>()),
        })
    }

    fn showing(&self, journal: &Journal) -> Option<String> {
        self.character
            .clone()
            .or_else(|| journal.characters().first().map(|n| (*n).to_owned()))
    }

    /// Works the averages out again when anything they hang on changed.
    fn work_out(&mut self, k: &Known, name: &str) {
        let of = (k.version, name.to_owned(), self.view, self.sort);
        if self.worked.of.as_ref() == Some(&of) {
            return;
        }
        let playing = k.current.as_ref();
        let mut groups = match self.view {
            View::ByMap => k.journal.by_map(name, playing),
            View::ByMod => k.journal.by_mod(name, playing),
            View::Latest => Vec::new(),
        };
        maps::sort(&mut groups, self.sort);
        self.worked = Worked {
            of: Some(of),
            whole: k.journal.whole(name, playing),
            groups,
        };
    }
}

/// What the player changed by hand.
enum Change {
    /// That waystone wasn't this run's.
    NoWaystone(Key),
    /// Whether the run counts.
    Skip(Key, bool),
    /// The waystone held for the next map isn't.
    Forget,
}

/// The tab's contents, the list at most `height` tall.
pub fn contents(ui: &mut Ui, m: &mut MapTracker, height: f32) {
    let known = Arc::clone(&m.tell.known);
    let mut k = known.lock().unwrap();
    if k.no_log {
        let text = "No Path of Exile 2 log found: set the game folder in Settings.";
        ui.add(egui::Label::new(RichText::new(text).color(BAD)).wrap());
    } else if !k.ready {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Reading the game's log...");
        });
        return;
    }
    let Some(name) = m.showing(&k.journal) else {
        if !k.no_log {
            ui.label("No maps in the game's log yet. They show here as you run them.");
        }
        return;
    };
    whose(ui, m, &k.journal, &name);
    m.work_out(&k, &name);
    total(ui, &m.worked.whole);
    let mut change = now(ui, &mut k);
    super::look::separator(ui);
    ui.horizontal(|ui| {
        ui.selectable_value(&mut m.view, View::ByMap, "By map");
        ui.selectable_value(&mut m.view, View::ByMod, "By waystone mod");
        ui.selectable_value(&mut m.view, View::Latest, "Latest");
    });
    egui::ScrollArea::vertical()
        // Each view keeps its own place.
        .id_salt(("maps", m.view as u8))
        .max_height(height)
        .show(ui, |ui| match m.view {
            View::Latest => change = latest(ui, &k.journal, &name, &mut m.older).or(change.take()),
            view => groups(ui, &m.worked.groups, view, &mut m.sort),
        });
    if let Some(change) = change {
        apply(&mut k, change);
        drop(k);
        // By hand, so kept at once: nothing could give it back.
        m.tell.keep();
        ui.ctx().request_repaint();
    }
}

fn apply(k: &mut Known, change: Change) {
    match change {
        Change::NoWaystone(key) => {
            if let Some(run) = k.journal.find(&key) {
                run.waystone = None;
            }
        }
        Change::Skip(key, skipped) => {
            if let Some(run) = k.journal.find(&key) {
                run.skipped = skipped;
            }
        }
        Change::Forget => k.checked = None,
    }
    k.changed();
}

/// Whose maps: a choice when more than one character has any.
fn whose(ui: &mut Ui, m: &mut MapTracker, journal: &Journal, name: &str) {
    let characters = journal.characters();
    if characters.len() < 2 {
        ui.label(RichText::new(name).strong());
        return;
    }
    egui::ComboBox::from_id_salt("whose maps")
        .selected_text(name)
        .show_ui(ui, |ui| {
            for c in characters {
                if ui.selectable_label(c == name, c).clicked() {
                    m.character = Some(c.to_owned());
                    m.older = false;
                }
            }
        });
}

fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// Deaths a map from which they are told as a number and not as `1 in 2`.
const OFTEN: f64 = 0.66;

/// Deaths a map, as a player would say it: `none`, `1 in 8`, `1.5 a map`.
fn deaths(a_map: f64) -> String {
    match a_map {
        0.0 => "none".to_owned(),
        // From two in three on, `1 in 1` would be the nearest, and wrong.
        n if n > OFTEN => format!("{n:.1} a map"),
        n => format!("1 in {}", (1.0 / n).round()),
    }
}

/// All the maps as one: what the lists below are to be held against.
fn total(ui: &mut Ui, whole: &Group) {
    ui.label(
        RichText::new(count(whole.runs, "map"))
            .size(20.0)
            .color(PRICE),
    )
    .on_hover_text(
        "As far back as the game's log goes. The map you're in counts once you leave it for the next. Not counted: a map left within a minute, a pinnacle boss's arena, and any you take out under Latest.",
    );
    if whole.runs == 0 {
        return;
    }
    let mut text = format!("{} a map on average", clock(whole.secs));
    match whole.deaths {
        0.0 => text.push_str(", no deaths"),
        n if n > OFTEN => text.push_str(&format!(", {}", deaths(n).replace(" a", " deaths a"))),
        n => text.push_str(&format!(", a death in {} maps", deaths(n))),
    }
    if let Some(xp) = whole.per_hour {
        text.push_str(&format!(", {} XP an hour", road::short(xp)));
    }
    ui.add(egui::Label::new(text).wrap());
}

/// The map being played and the waystone it goes with, or the waystone held
/// for the next: a wrong one is seen here before it counts for anything.
fn now(ui: &mut Ui, k: &mut Known) -> Option<Change> {
    let words = |w: &Waystone| {
        let tier = w.tier.map_or(String::new(), |t| format!("Tier {t} "));
        format!("your {tier}waystone, {}", count(w.mods.len(), "mod"))
    };
    let mods = |w: &Waystone| w.mods.join("\n");
    let current = k.current.clone();
    let run = current.and_then(|key| k.journal.find(&key).cloned());
    let mut change = None;
    ui.horizontal_wrapped(|ui| match (&run, &k.checked) {
        (Some(run), _) => {
            let mut text = format!("Now: {}", run.place());
            if let Some(w) = &run.waystone {
                text.push_str(&format!(" with {}", words(w)));
                ui.label(text).on_hover_text(mods(w));
                if ui
                    .small_button("Not this waystone")
                    .on_hover_text("You checked that one, but ran another")
                    .clicked()
                {
                    change = Some(Change::NoWaystone(run.key()));
                }
            } else {
                ui.label(text);
            }
        }
        (None, Some(w)) => {
            ui.label(format!("Next map: {}", words(w)))
                .on_hover_text(mods(w));
            if ui
                .small_button("Not this one")
                .on_hover_text("Forget it; the next waystone you check takes its place too")
                .clicked()
            {
                change = Some(Change::Forget);
            }
        }
        (None, None) => {
            ui.label(
                RichText::new(
                    "Price check a waystone in your hideout, and its mods go with your next map.",
                )
                .color(MUTED),
            );
        }
    });
    change
}

/// The averages by map or by mod, a click on a heading putting its best
/// first.
fn groups(ui: &mut Ui, groups: &[Group], view: View, sort: &mut Sort) {
    if groups.is_empty() {
        let text = match view {
            View::ByMod => {
                "Nothing yet: the game's log doesn't say a waystone's mods. Price check each waystone in your hideout before you put it in, and this fills up."
            }
            _ => "Your averages show here after your first whole map.",
        };
        ui.add(egui::Label::new(RichText::new(text).color(MUTED)).wrap());
        return;
    }
    let name_width = (ui.available_width() - NUMBERS).clamp(90.0, 320.0);
    egui::Grid::new(("map groups", view as u8))
        .num_columns(5)
        .striped(true)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            let what = if view == View::ByMod { "Mod" } else { "Map" };
            ui.label(RichText::new(what).color(MUTED));
            for (by, text, tip) in [
                (Sort::Runs, "Maps", "How many you ran. Click: most first"),
                (Sort::Time, "Time", "The average time in one. Click: fastest first"),
                (
                    Sort::Deaths,
                    "Deaths",
                    "How often you died. Click: safest first",
                ),
                (
                    Sort::Experience,
                    "XP an hour",
                    "About: GGG's number comes now and then, and is shared over the maps since. Deaths aren't taken off. Click: most first",
                ),
            ] {
                ui.selectable_value(sort, by, text).on_hover_text(tip);
            }
            ui.end_row();
            for g in groups {
                // Too few to say anything of the map: there, but grey.
                let colour = if g.enough() {
                    ui.visuals().text_color()
                } else {
                    MUTED
                };
                let text = |s: String| RichText::new(s).color(colour);
                ui.scope(|ui| {
                    ui.set_max_width(name_width);
                    ui.add(egui::Label::new(text(g.name.clone())).wrap());
                });
                ui.label(text(g.runs.to_string()));
                ui.label(text(clock(g.secs)));
                ui.label(text(deaths(g.deaths)));
                ui.label(text(g.per_hour.map_or("-".to_owned(), road::short)));
                ui.end_row();
            }
        });
    if groups.iter().any(|g| !g.enough()) {
        let text = format!(
            "Grey: fewer than {} maps, so it may be chance.",
            maps::ENOUGH
        );
        ui.label(RichText::new(text).small().color(MUTED));
    }
}

/// Every map, newest first.
fn latest(ui: &mut Ui, journal: &Journal, name: &str, older: &mut bool) -> Option<Change> {
    let mut change = None;
    let all = journal.of(name).count();
    let listed = if *older { all } else { LISTED };
    for run in journal.of(name).take(listed) {
        change = row(ui, run).or(change);
    }
    if all > listed && ui.button(format!("Show {} older", all - listed)).clicked() {
        *older = true;
    }
    change
}

/// One map: a line, and all that is known of it when opened.
fn row(ui: &mut Ui, run: &Run) -> Option<Change> {
    let mut change = None;
    let mut title = format!(
        "{}  {} ({})  {}",
        super::deaths::when(&run.when),
        run.place(),
        run.area_level,
        clock(run.secs as f64)
    );
    if run.deaths > 0 {
        title.push_str(&format!("  {}", count(run.deaths as usize, "death")));
    }
    let title = RichText::new(title);
    let title = if run.counts() {
        title
    } else {
        title.color(MUTED)
    };
    egui::CollapsingHeader::new(title)
        .id_salt(run.key())
        .show(ui, |ui| {
            if let Some(xp) = run.per_hour() {
                ui.label(format!("About {} XP an hour", road::short(xp)));
            }
            match &run.waystone {
                Some(w) => {
                    if let Some(tier) = w.tier {
                        ui.label(RichText::new(format!("Tier {tier} waystone")).strong());
                    }
                    if w.mods.is_empty() {
                        ui.label("No mods");
                    }
                    for line in &w.mods {
                        ui.add(egui::Label::new(line).wrap());
                    }
                    if ui
                        .small_button("Not this waystone")
                        .on_hover_text("Take these mods off: you ran another one")
                        .clicked()
                    {
                        change = Some(Change::NoWaystone(run.key()));
                    }
                }
                None => {
                    ui.label(RichText::new("Its waystone wasn't price checked.").color(MUTED));
                }
            }
            let mut counted = !run.skipped;
            if ui
                .checkbox(&mut counted, "Count this map")
                .on_hover_text("Untick one that says nothing, such as a map you stood in talking")
                .changed()
            {
                change = Some(Change::Skip(run.key(), !counted));
            }
        });
    change
}

#[cfg(test)]
mod tests {
    use super::*;
    use pricer_core::client_log::LogTime;

    fn run(minute: u8) -> Run {
        Run {
            when: LogTime {
                year: 2026,
                month: 12,
                day: 26,
                hour: 10,
                minute,
                second: 0,
            },
            area: "MapOasis".into(),
            seed: Some(u64::from(minute)),
            area_name: Some("Oasis".into()),
            area_level: 79,
            character: "Hero".into(),
            secs: 300,
            deaths: 0,
            gained: 0.0,
            measured: 0,
            waystone: None,
            skipped: false,
        }
    }

    fn item(file: &str) -> ParsedItem {
        let path = format!("{}/../../fixtures/items/{file}", env!("CARGO_MANIFEST_DIR"));
        pricer_core::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn only_a_waystone_checked_in_the_hideout_goes_with_the_next_map() {
        let dir = tempfile::tempdir().unwrap();
        let mut m = MapTracker::new(&egui::Context::default(), dir.path(), true);
        let t = m.teller();
        assert!(t.wants_history());
        t.history(vec![run(1)]);
        let waystone = item("waystone_dangerous.txt");
        // One that dropped in the map.
        t.tell(Vec::new(), Some(run(1).key()), Some(false));
        m.checked(&waystone);
        t.tell(vec![run(2)], Some(run(2).key()), Some(false));
        t.tell(Vec::new(), None, Some(true));
        m.checked(&waystone);
        // Anything else checked after it changes nothing.
        m.checked(&item("ee2_rare_item.txt"));
        t.tell(vec![run(3)], Some(run(3).key()), Some(false));
        t.keep();
        let kept = crate::maps::load(dir.path()).unwrap();
        let known: Vec<bool> = kept.runs.iter().map(|r| r.waystone.is_some()).collect();
        assert_eq!(known, [false, false, true]);
        let w = kept.runs[2].waystone.as_ref().unwrap();
        assert_eq!((w.tier, w.mods.len()), (Some(15), 8));
    }

    #[test]
    fn a_change_by_hand_stays_when_the_log_tells_more() {
        let dir = tempfile::tempdir().unwrap();
        let m = MapTracker::new(&egui::Context::default(), dir.path(), true);
        let t = m.teller();
        t.history(vec![run(1), run(2)]);
        apply(
            &mut t.known.lock().unwrap(),
            Change::Skip(run(2).key(), true),
        );
        t.tell(vec![run(2)], None, None);
        let k = t.known.lock().unwrap();
        assert!(k.journal.runs[1].skipped);
        assert_eq!(k.journal.whole("Hero", None).runs, 1);
    }

    #[test]
    fn deaths_read_as_a_player_says_them() {
        assert_eq!(deaths(0.0), "none");
        assert_eq!(deaths(0.125), "1 in 8");
        assert_eq!(deaths(0.9), "0.9 a map");
        assert_eq!(deaths(1.0), "1.0 a map");
        assert_eq!(deaths(1.5), "1.5 a map");
    }
}
