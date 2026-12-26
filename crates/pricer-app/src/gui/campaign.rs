//! The Campaign window: the permanent rewards a character can miss on the
//! way through the acts, and the quest items, ticked as the game's log
//! says each is had (`pricer_core::campaign`). The log is followed all the
//! time the overlay runs (a thread here), so nothing is missed while the
//! window is closed.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{self, Color32, RichText, Ui};
use pricer_core::campaign::{Bonus, Book, CampaignData, Character, QuestItem, Tracker};

use super::panel::{BAD, MUTED, PRICE};

pub const WINDOW_TITLE: &str = "Campaign";

/// How often the log is looked at for new lines.
const POLL: Duration = Duration::from_secs(1);

/// The row of the area the player is in.
const HERE: Color32 = Color32::from_rgb(120, 200, 120);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Rewards,
    Items,
}

/// What the follower knows, shared with the window.
#[derive(Default)]
struct Known {
    /// Why there is nothing to show yet (loading, no game files, no log).
    status: Option<String>,
    failed: bool,
    data: Option<Arc<CampaignData>>,
    tracker: Tracker,
    /// A tick by hand to keep.
    dirty: bool,
    /// The window opened: ask GGG for the character again.
    ask: bool,
}

pub struct Campaign {
    pub open: bool,
    pub tab: Tab,
    pub hide_done: bool,
    /// "Hide done" was changed: to keep in the config.
    keep_hide_done: bool,
    known: Arc<Mutex<Known>>,
    started: bool,
    /// Whether the window was open last frame.
    was_open: bool,
}

impl Campaign {
    /// `hide_done`: as the config keeps it.
    pub fn new(hide_done: bool) -> Campaign {
        Campaign {
            open: false,
            tab: Tab::Rewards,
            hide_done,
            keep_hide_done: false,
            known: Arc::new(Mutex::new(Known {
                status: Some("Reading the game's quest rewards...".into()),
                ..Known::default()
            })),
            started: false,
            was_open: false,
        }
    }

    /// Starts following the log (once): reads the game's tables and what
    /// was kept, then the log from where it stopped, and every second after.
    /// `save`: whether to keep it (not on a run on the user's own cache
    /// that must not write it). `contact`: the app's contact, to ask GGG
    /// for the character's passives when signed in (None: never).
    pub fn start(
        &mut self,
        ctx: &egui::Context,
        game_dir: String,
        cache_dir: PathBuf,
        save: bool,
        contact: Option<String>,
    ) {
        if std::mem::replace(&mut self.started, true) {
            return;
        }
        let known = Arc::clone(&self.known);
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("campaign".into())
            .spawn(move || follow(&known, &ctx, &game_dir, &cache_dir, save, contact));
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "the campaign tracker didn't start");
        }
    }

    /// Called every frame: the window just opened asks GGG for the
    /// character again, so a bonus just used shows.
    pub fn notice_open(&mut self) {
        if self.open && !self.was_open {
            self.known.lock().unwrap().ask = true;
        }
        self.was_open = self.open;
    }

    /// GGG is asked for the character again soon, as when the window opens
    /// (for the Road to 100: the same answer has the experience).
    pub fn ask_again(&self) {
        self.known.lock().unwrap().ask = true;
    }

    /// "Hide done" as changed in the window, to keep in the config.
    pub fn take_hide_done(&mut self) -> Option<bool> {
        std::mem::take(&mut self.keep_hide_done).then_some(self.hide_done)
    }

    /// Nothing more to wait for: the data and the log are read (or can't be).
    pub fn settled(&self) -> bool {
        let k = self.known.lock().unwrap();
        k.failed || k.status.is_none()
    }

    pub fn state(&self) -> serde_json::Value {
        let k = self.known.lock().unwrap();
        let load = if k.failed {
            format!("failed: {}", k.status.clone().unwrap_or_default())
        } else if k.status.is_some() {
            "loading".to_owned()
        } else {
            "ready".to_owned()
        };
        let shown = self.shown(&k.tracker).cloned();
        let done: Vec<String> = match (&k.data, &shown) {
            (Some(data), Some(c)) => data
                .bonuses
                .iter()
                .map(|b| &b.id)
                .chain(data.books.iter().map(|b| &b.id))
                .filter(|id| c.done(id))
                .cloned()
                .collect(),
            _ => Vec::new(),
        };
        let items_done: Vec<String> = match (&k.data, &shown) {
            (Some(data), Some(c)) => data
                .items
                .iter()
                .filter(|i| c.item_done(i))
                .map(|i| i.id.clone())
                .collect(),
            _ => Vec::new(),
        };
        serde_json::json!({
            "load": load,
            "open": self.open,
            "hide_done": self.hide_done,
            "tab": match self.tab { Tab::Rewards => "rewards", Tab::Items => "items" },
            "character": shown.as_ref().map(|c| c.name.clone()),
            "class": shown.as_ref().map(|c| c.class.clone()),
            "level": shown.as_ref().map(|c| c.level),
            "playing": k.tracker.current,
            "area": k.tracker.area,
            "characters": k.tracker.characters.iter().map(|c| c.name.clone()).collect::<Vec<_>>(),
            "done": done,
            "choices": shown.as_ref().map(|c| c.had.iter()
                .filter_map(|(id, h)| Some((id.clone(), serde_json::json!(h.choice.clone()?))))
                .collect::<serde_json::Map<_, _>>()),
            "ticks": shown.as_ref().map(|c| c.ticks.clone()),
            "items_done": items_done,
            "rewards": k.data.as_ref().map_or(0, |d| d.bonuses.len() + d.books.len()),
            "items": k.data.as_ref().map_or(0, |d| d.items.len()),
        })
    }

    /// The name of the character playing (the one played last, between
    /// sessions), as the game's log tells.
    pub fn playing(&self) -> Option<String> {
        let k = self.known.lock().unwrap();
        self.shown(&k.tracker).map(|c| c.name.clone())
    }

    /// The player's characters the log knows, by name.
    pub fn characters(&self) -> Vec<String> {
        let k = self.known.lock().unwrap();
        k.tracker
            .characters
            .iter()
            .map(|c| c.name.clone())
            .collect()
    }

    /// The rewards the character of a build went past, for the Check-up
    /// (`hash`: whose build it is).
    pub fn missed(&self, hash: Option<&str>) -> Vec<pricer_core::checkup::Missed> {
        let k = self.known.lock().unwrap();
        match &k.data {
            Some(data) => crate::checkup::missed_for(data, &k.tracker, hash),
            None => Vec::new(),
        }
    }

    /// The character playing (the one played last, between sessions).
    fn shown<'a>(&self, tracker: &'a Tracker) -> Option<&'a Character> {
        tracker
            .current
            .as_deref()
            .and_then(|n| tracker.character(n))
            .or_else(|| tracker.characters.first())
    }
}

/// Ticks by hand from the window's copy, for the characters still kept.
fn share_ticks(from: &Tracker, to: &mut Tracker) {
    for c in &from.characters {
        if let Some(t) = to.characters.iter_mut().find(|t| t.name == c.name) {
            t.ticks.clone_from(&c.ticks);
        }
    }
}

/// The follower thread.
fn follow(
    known: &Mutex<Known>,
    ctx: &egui::Context,
    game_dir: &str,
    cache_dir: &std::path::Path,
    save: bool,
    contact: Option<String>,
) {
    let set_status = |text: Option<String>, failed: bool| {
        let mut k = known.lock().unwrap();
        k.status = text;
        k.failed = failed;
        ctx.request_repaint();
    };
    let data = match crate::campaign::load_data(game_dir, cache_dir) {
        Ok(d) => Arc::new(d),
        Err(e) => {
            tracing::warn!(error = format!("{e:#}"), "no campaign tracker");
            set_status(
                Some(format!("Can't read the game's quest rewards: {e:#}")),
                true,
            );
            return;
        }
    };
    let mut tracker = crate::campaign::load_state(cache_dir);
    // The account's characters (GGG's sign-in, by the PoB import): read
    // again whenever the import lists them anew.
    let account_file = crate::campaign::account_file(cache_dir);
    let mut account_seen = None;
    // The passives used: kept by the PoB import and by the asks below, read
    // again when the file changes.
    let quests_file = crate::campaign::passives_file(cache_dir);
    let mut quests_seen = None;
    // GGG is asked for the character playing as it starts, then after
    // each change of area, a while in one, or the window opening
    // (`campaign::Asks`).
    let mut asks = crate::campaign::Asks::default();
    // The log never names the character at a login (only at its next
    // level-up): GGG's list of the account's characters says which was
    // played last. Asked at start, and after a login once an area is
    // entered, until the log or the list names who is playing.
    let mut listed: Option<std::time::Instant> = None;
    {
        let mut k = known.lock().unwrap();
        k.data = Some(Arc::clone(&data));
        k.tracker = tracker.clone();
        k.status = Some("Reading the game's log...".into());
    }
    ctx.request_repaint();
    let mut said_missing = false;
    loop {
        let Some(log) = crate::campaign::find_log(game_dir) else {
            if !std::mem::replace(&mut said_missing, true) {
                set_status(
                    Some("No Path of Exile 2 log found: set the game folder in Settings.".into()),
                    true,
                );
            }
            std::thread::sleep(POLL * 10);
            continue;
        };
        // Ticks by hand made meanwhile are in the shared copy.
        {
            let k = known.lock().unwrap();
            share_ticks(&k.tracker, &mut tracker);
        }
        let modified = std::fs::metadata(&account_file)
            .and_then(|m| m.modified())
            .ok();
        let mut changed = false;
        if modified.is_some() && modified != account_seen {
            account_seen = modified;
            if let Some(list) = crate::campaign::load_account(cache_dir) {
                crate::campaign::apply_account(&mut tracker, &list);
                changed = true;
            }
        }
        let result = crate::campaign::catch_up(&mut tracker, &data, &log);
        changed |= match &result {
            Ok(changes) => !changes.is_empty(),
            Err(_) => false,
        };
        if let Some(contact) = &contact
            && (listed.is_none() || (tracker.logged_in && tracker.entered))
            && listed.is_none_or(|t| t.elapsed() >= crate::campaign::ASK_EVERY)
            && crate::pob_import::signed_in(cache_dir)
        {
            listed = Some(std::time::Instant::now());
            match crate::pob_import::fetch_characters(contact, cache_dir) {
                Ok(list) => {
                    crate::campaign::apply_account(&mut tracker, &list);
                    if let Some(last) = list.iter().find(|c| c.current)
                        && !tracker.account_playing(&data, &last.name).is_empty()
                    {
                        changed = true;
                        // What that character has done: asked at once.
                        asks.want();
                    }
                }
                Err(e) => tracing::info!(
                    error = format!("{e:#}"),
                    "asking GGG for the account's characters"
                ),
            }
        }
        // Not while a login hasn't said who is playing.
        if let (Some(contact), Some(name), false) =
            (&contact, tracker.current.clone(), tracker.logged_in)
        {
            if std::mem::take(&mut known.lock().unwrap().ask) {
                asks.want();
            }
            if crate::pob_import::signed_in(cache_dir)
                && asks.due(std::time::Instant::now(), tracker.area.as_deref())
            {
                match crate::pob_import::fetch_character(contact, cache_dir, &name) {
                    Ok(character) => {
                        if let Err(e) = crate::campaign::save_character(cache_dir, &character) {
                            tracing::warn!(
                                error = format!("{e:#}"),
                                "keeping the character's passives and experience"
                            );
                        }
                    }
                    Err(e) => tracing::info!(
                        error = format!("{e:#}"),
                        "asking GGG for the character's passives"
                    ),
                }
            }
        }
        let modified = std::fs::metadata(&quests_file)
            .and_then(|m| m.modified())
            .ok();
        if modified.is_some() && modified != quests_seen {
            quests_seen = modified;
            let all = crate::campaign::load_passives(cache_dir);
            changed |= crate::campaign::apply_passives(&mut tracker, &data, &all);
        }
        let keep = {
            let mut k = known.lock().unwrap();
            let dirty = std::mem::take(&mut k.dirty);
            if changed || dirty || k.status.is_some() {
                // A tick by hand since the copy above stays.
                share_ticks(&k.tracker, &mut tracker);
                k.tracker = tracker.clone();
                k.status = None;
                k.failed = false;
                ctx.request_repaint();
            }
            match &result {
                Err(e) => {
                    k.status = Some(format!("{e:#}"));
                    k.failed = true;
                }
                Ok(_) => said_missing = false,
            }
            changed || dirty
        };
        if keep
            && save
            && let Err(e) = crate::campaign::save_state(cache_dir, &tracker)
        {
            tracing::warn!(
                error = format!("{e:#}"),
                "the campaign tracker couldn't be kept"
            );
        }
        std::thread::sleep(POLL);
    }
}

/// The window, while open. Closing it sets `c.open` false.
pub fn window(ctx: &egui::Context, c: &mut Campaign, fold: &mut super::title_bar::Fold) {
    let builder = super::title_bar::undecorated(egui::ViewportBuilder::default())
        .with_title(WINDOW_TITLE)
        .with_always_on_top()
        .with_inner_size([520.0, 700.0])
        .with_min_inner_size(fold.least([360.0, 300.0]));
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("campaign"),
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
    );
}

/// The tracker: in its window, or in the panel for a harness run. The list
/// is at most `height` tall.
pub fn contents(ui: &mut Ui, c: &mut Campaign, height: f32) {
    let known = Arc::clone(&c.known);
    let mut k = known.lock().unwrap();
    if let Some(status) = &k.status {
        if k.failed {
            ui.colored_label(BAD, status);
        } else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(status);
            });
        }
        if k.data.is_none() || k.tracker.characters.is_empty() {
            return;
        }
    }
    let Some(data) = k.data.clone() else { return };
    if k.tracker.characters.is_empty() {
        ui.label("The game's log names no character yet: play a little, and the rewards you get are ticked here.");
        return;
    }
    // The character playing: no one else's.
    let Some(shown_name) = c.shown(&k.tracker).map(|ch| ch.name.clone()) else {
        return;
    };
    let playing = k.tracker.current.clone();
    let area = k.tracker.area.clone();
    ui.horizontal(|ui| {
        ui.label(RichText::new(shown_name.as_str()).strong());
        if let Some(ch) = k.tracker.character(&shown_name) {
            let mut what = Vec::new();
            if ch.level > 0 {
                what.push(format!("level {} {}", ch.level, ch.class));
            }
            if ch.act > 0 {
                what.push(format!("act {}", ch.act));
            }
            ui.label(RichText::new(what.join(", ")).color(MUTED));
        }
    });
    let ch = k
        .tracker
        .character(&shown_name)
        .cloned()
        .unwrap_or_default();
    // What is had, in numbers.
    let rewards = data.bonuses.len() + data.books.len();
    let had = data.bonuses.iter().filter(|b| ch.done(&b.id)).count()
        + data.books.iter().filter(|b| ch.done(&b.id)).count();
    let points: u32 = data.books.iter().map(|b| b.points).sum();
    let got: u32 = data
        .books
        .iter()
        .filter(|b| ch.done(&b.id))
        .map(|b| b.points)
        .sum();
    ui.label(format!(
        "{had} of {rewards} rewards, {got} of {points} weapon set passive skill points"
    ));
    ui.horizontal(|ui| {
        if ui
            .selectable_label(c.tab == Tab::Rewards, "Rewards")
            .clicked()
        {
            c.tab = Tab::Rewards;
        }
        if ui
            .selectable_label(c.tab == Tab::Items, "Quest items")
            .clicked()
        {
            c.tab = Tab::Items;
        }
        if ui.checkbox(&mut c.hide_done, "Hide done").changed() {
            c.keep_hide_done = true;
        }
    });
    super::look::separator(ui);
    // The player's own area, shown only for the character playing.
    let here = area.filter(|_| playing.as_deref() == Some(shown_name.as_str()));
    let mut ticked: Option<(String, bool, bool)> = None;
    egui::ScrollArea::vertical()
        .id_salt("campaign list")
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for act in (1..=6).chain([0]) {
                let title = if act == 0 {
                    "After the campaign".to_owned()
                } else {
                    format!("Act {act}")
                };
                let (rows, open) = match c.tab {
                    Tab::Rewards => {
                        let bonuses: Vec<&Bonus> =
                            data.bonuses.iter().filter(|b| b.act == act).collect();
                        let books: Vec<&Book> = data.books.iter().filter(|b| b.act == act).collect();
                        let left = bonuses.iter().filter(|b| !ch.done(&b.id)).count()
                            + books.iter().filter(|b| !ch.done(&b.id)).count();
                        (bonuses.len() + books.len(), left)
                    }
                    Tab::Items => {
                        let items: Vec<&QuestItem> =
                            data.items.iter().filter(|i| i.act == act).collect();
                        let left = items.iter().filter(|i| !ch.item_done(i)).count();
                        (items.len(), left)
                    }
                };
                if rows == 0 || (c.hide_done && open == 0) {
                    continue;
                }
                let header = if open == 0 {
                    format!("{title}: all done")
                } else {
                    format!("{title}: {open} to do")
                };
                // The act the character is in (and those after) open.
                let default_open = act == 0 || ch.act == 0 || act >= ch.act;
                egui::CollapsingHeader::new(header)
                    .id_salt(("campaign act", act, c.tab == Tab::Rewards))
                    .default_open(default_open)
                    .show(ui, |ui| match c.tab {
                        Tab::Rewards => {
                            for b in data.bonuses.iter().filter(|b| b.act == act) {
                                if let Some(t) = bonus_row(ui, b, &ch, here.as_deref(), c.hide_done) {
                                    ticked = Some((b.id.clone(), t, false));
                                }
                            }
                            for b in data.books.iter().filter(|b| b.act == act) {
                                if let Some(t) = book_row(ui, b, &ch, here.as_deref(), c.hide_done) {
                                    ticked = Some((b.id.clone(), t, false));
                                }
                            }
                        }
                        Tab::Items => {
                            for i in data.items.iter().filter(|i| i.act == act) {
                                if let Some(t) = item_row(ui, i, &data, &ch, here.as_deref(), c.hide_done) {
                                    ticked = Some((i.id.clone(), t, true));
                                }
                            }
                        }
                    });
            }
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "Ticked from the game's log (Client.txt) as you get each reward; click a box to tick or untick it yourself.",
                )
                .small()
                .color(MUTED),
            );
        });
    if let Some((id, done, is_item)) = ticked {
        let c = k.tracker.character_mut(&shown_name);
        if is_item {
            if let Some(item) = data.items.iter().find(|i| i.id == id) {
                c.tick_item(item, done);
            }
        } else {
            c.tick(&id, done);
        }
        k.dirty = true;
    }
}

/// A checkbox and its row's text; the new state when clicked.
fn tick_box(ui: &mut Ui, done: bool, name: &str, here: bool) -> Option<bool> {
    let mut value = done;
    let mut text = RichText::new(name).strong();
    if here {
        text = text.color(HERE);
    }
    let response = ui.checkbox(&mut value, text);
    response.clicked().then_some(value)
}

fn hint(ui: &mut Ui, text: &str, here: bool) {
    if text.is_empty() {
        return;
    }
    let shown = if here {
        format!("{text} (you are here)")
    } else {
        text.to_owned()
    };
    ui.label(RichText::new(shown).color(if here { HERE } else { MUTED }));
}

fn is_here(areas: &[String], here: Option<&str>) -> bool {
    here.is_some_and(|h| areas.iter().any(|a| a == h))
}

fn bonus_row(
    ui: &mut Ui,
    b: &Bonus,
    ch: &Character,
    here: Option<&str>,
    hide_done: bool,
) -> Option<bool> {
    let done = ch.done(&b.id);
    if hide_done && done {
        return None;
    }
    let at = is_here(&b.areas, here);
    let mut clicked = None;
    ui.horizontal_top(|ui| {
        clicked = tick_box(ui, done, &b.name, at);
    });
    ui.indent(("bonus", &b.id), |ui| {
        let choice = ch.had.get(&b.id).and_then(|h| h.choice.as_deref());
        if b.is_choice() {
            for o in &b.options {
                let chosen = choice == Some(o.id.as_str());
                let text = format!("{}: {}", o.name, o.lines.join(", "));
                let rich = if chosen {
                    RichText::new(format!("{text} (chosen)")).color(PRICE)
                } else {
                    RichText::new(format!("or {text}"))
                };
                ui.label(rich);
            }
        } else if let Some(o) = b.options.first() {
            ui.label(RichText::new(o.lines.join(", ")).color(PRICE));
        }
        hint(ui, &b.hint, at);
    });
    clicked
}

fn book_row(
    ui: &mut Ui,
    b: &Book,
    ch: &Character,
    here: Option<&str>,
    hide_done: bool,
) -> Option<bool> {
    let done = ch.done(&b.id);
    if hide_done && done {
        return None;
    }
    let at = is_here(&b.areas, here);
    let mut clicked = None;
    ui.horizontal_top(|ui| {
        clicked = tick_box(ui, done, &b.item, at);
    });
    ui.indent(("book", &b.id), |ui| {
        let points = if b.points == 1 {
            "1 Weapon Set Passive Skill Point".to_owned()
        } else {
            format!("{} Weapon Set Passive Skill Points", b.points)
        };
        ui.label(RichText::new(points).color(PRICE));
        hint(ui, &b.hint, at);
    });
    clicked
}

fn item_row(
    ui: &mut Ui,
    i: &QuestItem,
    data: &CampaignData,
    ch: &Character,
    here: Option<&str>,
    hide_done: bool,
) -> Option<bool> {
    let done = ch.item_done(i);
    if hide_done && done {
        return None;
    }
    let at = is_here(&i.areas, here);
    let mut clicked = None;
    ui.horizontal_top(|ui| {
        clicked = tick_box(ui, done, &i.name, at);
        if !i.quest.is_empty() {
            ui.label(RichText::new(i.quest.as_str()).color(MUTED));
        }
    });
    ui.indent(("item", &i.id), |ui| {
        hint(ui, &i.find, at);
        if !i.then.is_empty() {
            ui.label(format!("Then: {}", i.then));
        }
        if let Some(name) = i.reward.as_deref().and_then(|r| data.reward_name(r)) {
            ui.label(RichText::new(format!("For: {name}")).color(PRICE));
        }
    });
    clicked
}
