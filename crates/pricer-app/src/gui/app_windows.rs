//! The app's windows, one `show_...` each, called every frame: a window's
//! build kept up to date while it's open, what it asks PoB, the network or
//! the config for done, and the window drawn where it was left. What a
//! window looks like is in its own module; this is what ties it to [`App`].
//! (Out of `mod.rs`, which had grown past 6,000 lines, on 2026-12-24.)

use super::*;
use crate::build_asks::{Changed, Reply, Seen};

/// What tells that the build's file changed.
#[derive(PartialEq)]
pub(super) enum Mark {
    /// When it was saved.
    Saved(Option<std::time::SystemTime>),
    /// What it says (its fingerprint).
    Says(Option<u64>),
}

/// A window about the build, and the build it last saw.
type Part<W> = fn(&mut App) -> (&mut W, &mut Seen<Mark>);

/// What such a window says of the build, set by the app.
struct AboutBuild<'a> {
    problem: &'a mut Option<String>,
    whose: &'a mut Option<String>,
    mismatch: &'a mut Option<String>,
}

/// A window about the build in use, asking PoB on it: what
/// [`App::follow_build`] and [`App::send_asks`] need of one.
trait BuildPane {
    fn about_build(&mut self) -> AboutBuild<'_>;
    /// The build's file, each frame, before a change of it is told.
    fn build_is(&mut self, _path: &std::path::Path) {}
    /// `other`: another build, not the same one saved again.
    fn build_changed(&mut self, other: bool);
    fn wants_info(&self) -> bool;
    fn refresh(&mut self);
    fn take_asks(&mut self) -> Vec<(u64, crate::pob_calc::TraderAsk)>;
    fn answered(&mut self, id: u64, answer: Reply);
}

/// [`BuildPane`] by the window's own methods of the same names. How it is
/// told of a change is given for each, as only those with something typed
/// in them care whether it's another build.
macro_rules! build_pane {
    ($window:ty, $changed:expr $(, $build_is:ident)?) => {
        impl BuildPane for $window {
            fn about_build(&mut self) -> AboutBuild<'_> {
                AboutBuild {
                    problem: &mut self.problem,
                    whose: &mut self.whose,
                    mismatch: &mut self.mismatch,
                }
            }
            $(fn build_is(&mut self, path: &std::path::Path) {
                self.$build_is(path);
            })?
            fn build_changed(&mut self, other: bool) {
                let changed: fn(&mut $window, bool) = $changed;
                changed(self, other);
            }
            fn wants_info(&self) -> bool {
                self.wants_info()
            }
            fn refresh(&mut self) {
                self.refresh();
            }
            fn take_asks(&mut self) -> Vec<(u64, crate::pob_calc::TraderAsk)> {
                self.take_asks()
            }
            fn answered(&mut self, id: u64, answer: Reply) {
                self.answered(id, answer);
            }
        }
    };
}

build_pane!(checkup::Checkup, |w, _| w.build_changed(), set_build);
build_pane!(sheet::Sheet, |w, _| w.build_changed());
build_pane!(calcs::Calcs, |w, _| w.build_changed());
build_pane!(
    rotation::RotationWindow,
    |w, _| w.build_changed(),
    set_build
);
build_pane!(pob_config::PobConfig, |w, other| w.build_changed(other));
build_pane!(skills::Skills, |w, other| w.build_changed(other));
build_pane!(items::Items, |w, other| w.build_changed(other));
build_pane!(build::BuildWindow, |w, other| w.build_changed(other));
build_pane!(tree::Tree, |w, _| w.build_changed());

impl App {
    /// The Trader's window, while open (in the panel for a harness run):
    /// its build kept up to date, and what it asks done.
    pub(super) fn show_trader(&mut self, ctx: &egui::Context) {
        let config = self.config();
        self.trader.configure(&config);
        if !self.trader.open {
            self.trader_iconed = false;
            self.trader_window = Placed::default();
        } else {
            let build = self.pob.current(&crate::pob::place());
            match (build, self.pob.path().map(std::path::Path::to_owned)) {
                (Some(_), Some(path)) => {
                    self.trader.problem = None;
                    let now = Some((path, self.pob.saved()));
                    if self.trader_build != now {
                        let first = self.trader_build.is_none();
                        // Another file (not the same one saved again):
                        // the Trader's results for the old build go.
                        let other = self.trader_build.as_ref().map(|(p, _)| p)
                            != now.as_ref().map(|(p, _)| p);
                        self.trader_build = now;
                        if !first {
                            self.trader.build_changed(other);
                        }
                    }
                    if self.trader.wants_info() {
                        self.trader.refresh();
                    }
                }
                _ => {
                    self.trader.problem = Some(self.no_build());
                }
            }
        }
        let asks = self.trader.take_asks();
        if !asks.is_empty() {
            match self.trader_build.clone() {
                Some((build, _)) => {
                    for (id, ask) in asks {
                        self.calc.ask(crate::pob_calc::Job {
                            id,
                            calc_dir: self.paths.cache_dir.join("pob-calc"),
                            build: build.clone(),
                            item: None,
                            skill: config.pob_skill.clone(),
                            trader: Some(ask),
                        });
                    }
                }
                None => {
                    for (id, _) in asks {
                        self.trader.answered(id, Err("no build yet".into()));
                    }
                }
            }
        }
        for s in self.trader.take_searches() {
            self.worker.trader_search(
                s.id,
                s.query,
                s.unique,
                s.want,
                s.price_in,
                config.contact_email.clone(),
            );
        }
        for used in self.trader.take_uses() {
            match used {
                trader::TraderUse::Open(url) => {
                    self.market_use(market::MarketUse::Open(url));
                }
                trader::TraderUse::Keep {
                    weights,
                    listings,
                    uniques,
                    required,
                } => {
                    self.change_config("the Trader's weights", |c| {
                        c.trader_weights = weights.clone();
                        c.trader_listings = listings;
                        c.trader_uniques = uniques;
                        c.trader_required = required.clone();
                    });
                }
                trader::TraderUse::Stats => self.worker.trader_stats(),
                trader::TraderUse::UniquePrices => self.worker.unique_prices(),
                trader::TraderUse::OpenListing { slot, listing } => {
                    self.worker.trader_listing_page(slot, listing);
                }
            }
        }
        // A preview or harness run shows the Trader in the panel.
        if !self.trader.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        trader::window(
            ctx,
            &mut self.trader,
            &mut self.upgrades,
            &mut self.trader_window.fold,
        );
        self.trader_window.follow_fold(trader::WINDOW_TITLE);
        if !self.trader_iconed
            && let Some(window) = win::find(trader::WINDOW_TITLE)
        {
            self.trader_iconed = win::use_exe_icon(window);
        }
    }

    /// The upgrade watch: its settings kept, a look started when one is due
    /// and taken in when it ends, and its note over the game. Its strip is
    /// drawn by the Trader's window.
    pub(super) fn show_upgrades(&mut self, ctx: &egui::Context) {
        if let Some(settings) = self.upgrades.take_changed() {
            self.change_config("the upgrade watch", |c| settings.put_in(c));
        }
        let config = self.config();
        self.upgrades.use_settings(&config);
        self.upgrades.take_answer();
        // Finding the build in use lists a folder: every few seconds is
        // enough, and not at all while nobody wants it.
        let stale = self
            .upgrades_build_at
            .is_none_or(|t| t.elapsed() >= UPGRADES_BUILD);
        if stale && (self.upgrades.wanted() || self.trader.open) {
            self.upgrades_build_at = Some(Instant::now());
            let found = self.pob.current(&crate::pob::place()).is_some();
            let build = self.pob.path().filter(|_| found);
            self.upgrades.follow(build, &mut self.trader.rotation);
        }
        let scripted = self.preview.is_some() || self.harness.is_some();
        // Only while the game runs: nobody can buy anything before, and a
        // scripted run has no game.
        if self
            .upgrades
            .due(|| scripted || win::is_open(&config.window_title))
        {
            let shop = self
                .worker
                .rare_shop(&config, config.display_currency.clone());
            self.upgrades
                .start(ctx, &config, self.trader.options(), shop);
        }
        if let Some(wake) = self.upgrades.wake() {
            ctx.request_repaint_after(wake);
        }
        self.show_upgrade_note(ctx, &config, scripted);
    }

    /// The upgrade watch's note, in town or a hideout. (With no log to tell
    /// where the player is, at once: better than never.)
    fn show_upgrade_note(&mut self, ctx: &egui::Context, config: &Config, scripted: bool) {
        let mut press = self.upgrades.take_press();
        let in_front = scripted || self.shared.game_in_front.load(Ordering::Relaxed);
        let free = in_front
            && self.open.is_none()
            && !self.deaths.noting()
            && !self.market.flips.has_note()
            && !self.trader.open
            && self.road.resting() != Some(false);
        let noting = self.upgrades.noting(free);
        let in_panel = matches!(&self.open, Some(o) if matches!(o.content, Content::UpgradeNote));
        if !noting {
            if in_panel {
                self.open = None;
            }
            return;
        }
        if scripted {
            if self.open.is_none() {
                let anchor = Anchor {
                    area: win::work_area_at(0, 0),
                };
                self.open = Some(Open::new(0, None, Content::UpgradeNote, anchor));
            }
        } else if in_front {
            press =
                upgrade_watch::note_window(ctx, &mut self.upgrades, &config.window_title).or(press);
        }
        let Some(press) = press else { return };
        self.upgrades.close_note();
        if press == upgrade_watch::Press::Open {
            // As from the menu: a harness run shows the window in the
            // panel the note was in, which so mustn't close first.
            self.trader.open = false;
            self.menu_pick(menu::Entry::Trader);
        } else if in_panel {
            self.open = None;
        }
    }

    /// The flip finder: its settings kept, a look sent when one is due, the
    /// currency list while it is on screen, and its note over the game. Its
    /// tab is drawn by the Market's window.
    pub(super) fn show_flips(&mut self, ctx: &egui::Context) {
        if let Some(settings) = self.market.flips.take_changed() {
            self.change_config("the flip finder", |c| settings.put_in(c));
        }
        let config = self.config();
        self.market.flips.use_settings(&config);
        let scripted = self.preview.is_some() || self.harness.is_some();
        // Only while the game runs: nobody can buy anything before, and a
        // scripted run has no game.
        if let Some(ask) = self
            .market
            .flips
            .next_look(|| scripted || win::is_open(&config.window_title))
        {
            // The player's own shop is no bargain for them.
            let typed = config.shop_account.trim();
            let own = if typed.is_empty() {
                crate::shop::signed_in_account(&self.paths.cache_dir)
            } else {
                Some(typed.to_owned())
            };
            self.worker.flip_look(ask, own);
        }
        if self.market.shows_flips() && self.market.flips.next_currency(&config) {
            let made_for = flips::FlipsTab::currency_asked_with(&config);
            self.worker
                .currency_flips(made_for, config.flip_spend.clone());
        }
        if let Some(wake) = self.market.flips.wake() {
            ctx.request_repaint_after(wake);
        }
        self.show_flip_note(ctx, &config, scripted);
    }

    /// The flip finder's note, where and when the upgrade watch's would
    /// come up ([`Self::show_upgrade_note`]), and not over that one.
    fn show_flip_note(&mut self, ctx: &egui::Context, config: &Config, scripted: bool) {
        let mut press = self.market.flips.take_press();
        let in_front = scripted || self.shared.game_in_front.load(Ordering::Relaxed);
        let free = in_front
            && self.open.is_none()
            && !self.deaths.noting()
            && !self.upgrades.has_note()
            && !self.market.shows_flips()
            && self.road.resting() != Some(false);
        let noting = self.market.flips.noting(free);
        let in_panel = matches!(&self.open, Some(o) if matches!(o.content, Content::FlipNote));
        if !noting {
            if in_panel {
                self.open = None;
            }
            return;
        }
        if scripted {
            if self.open.is_none() {
                let anchor = Anchor {
                    area: win::work_area_at(0, 0),
                };
                self.open = Some(Open::new(0, None, Content::FlipNote, anchor));
            }
        } else if in_front {
            press = flips::note_window(
                ctx,
                &mut self.market.flips,
                &mut self.icons,
                &config.window_title,
            )
            .or(press);
        }
        let Some(press) = press else { return };
        self.market.flips.close_note();
        if press == flips::Press::Open {
            self.market.flips.show_items();
            // As from the menu: a harness run shows the window in the
            // panel the note was in, which so mustn't close first.
            self.market.open = false;
            self.menu_pick(menu::Entry::Market);
            self.market.show_tab(market::FLIPS);
        } else if in_panel {
            self.open = None;
        }
    }

    /// Whose the PoB build is (`Hero's build "Poison Shadow"`), and a
    /// warning when the character being played has no build of their own.
    pub(super) fn whose_build(
        &self,
        b: &pricer_core::pob::Build,
        path: &std::path::Path,
    ) -> (String, Option<String>) {
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let playing = self.pob.playing.clone().filter(|n| !n.is_empty());
        let theirs = playing.as_deref().is_some_and(|n| {
            b.character_hash
                .as_deref()
                .is_some_and(|h| h.eq_ignore_ascii_case(&pricer_net::account::character_hash(n)))
        });
        let whose = match (&playing, theirs) {
            (Some(n), true) => format!("{n}'s build \"{name}\""),
            _ => format!("the build \"{name}\""),
        };
        let mismatch = match (&playing, theirs) {
            (Some(n), false) => Some(format!(
                "You're playing {n}, who hasn't been imported yet: these numbers are for \
                 \"{name}\". Import {n} (Settings > Character import) to see theirs."
            )),
            _ => None,
        };
        (whose, mismatch)
    }

    /// A window about the build kept up with the one in use: whose it is,
    /// that it changed (saved, switched: `mark` says), or why there's none;
    /// and its answer asked for when it has none. `part` is the window and
    /// the build it last saw. Called while the window wants to know.
    ///
    /// Each window had its own copy of this and of [`App::send_asks`] until
    /// 2026-12-24; what a window drops on a change is
    /// [`crate::build_asks`]'s.
    fn follow_build<W: BuildPane>(&mut self, mark: Mark, part: Part<W>) {
        let build = self.pob.current(&crate::pob::place());
        let path = self.pob.path().map(std::path::Path::to_owned);
        let (Some(b), Some(path)) = (build, path) else {
            let why = self.no_build();
            *part(self).0.about_build().problem = Some(why);
            return;
        };
        let (whose, mismatch) = self.whose_build(&b, &path);
        let (window, seen) = part(self);
        let about = window.about_build();
        *about.problem = None;
        *about.whose = Some(whose);
        *about.mismatch = mismatch;
        window.build_is(&path);
        if let Some(changed) = seen.look(path, mark) {
            // Another file, not the same one saved again: what was typed
            // for the old build goes with it.
            window.build_changed(changed == Changed::Other);
        }
        if window.wants_info() {
            window.refresh();
        }
    }

    /// What a window about the build has to ask PoB, sent for the build it
    /// last saw. With none seen yet, each is answered with that.
    fn send_asks<W: BuildPane>(&mut self, part: Part<W>) {
        let (window, seen) = part(self);
        let asks = window.take_asks();
        if asks.is_empty() {
            return;
        }
        let Some(build) = seen.path().map(std::path::Path::to_owned) else {
            for (id, _) in asks {
                window.answered(id, Err("no build yet".into()));
            }
            return;
        };
        let skill = self.config().pob_skill;
        for (id, ask) in asks {
            self.calc.ask(crate::pob_calc::Job {
                id,
                calc_dir: self.paths.cache_dir.join("pob-calc"),
                build: build.clone(),
                item: None,
                skill: skill.clone(),
                trader: Some(ask),
            });
        }
    }

    /// The "Ask Claude" window, while open (in the panel for a harness
    /// run): what its answer says is taken in, and what the player agreed to
    /// there done, whether it is open or not.
    pub(super) fn show_ask(&mut self, ctx: &egui::Context) {
        if !self.ask.open {
            self.ask_iconed = false;
            self.ask_window = Placed::default();
        } else {
            // Kept current only while it can be asked something.
            let build = self.pob.current(&crate::pob::place());
            let path = self.pob.path().map(std::path::Path::to_owned);
            let names = self.campaign.characters();
            let config = self.config();
            self.ask.configure(&config, build.and(path), names);
        }
        self.ask.listen();
        for wanted in self.ask.take_dos() {
            match wanted {
                ask::Do::Change(change) => {
                    let edit = crate::pob_calc::TraderAsk::Edit(change);
                    if !self.ask_plan(ask::ASK, edit) {
                        self.ask
                            .edit_answered(Some("there is no build to change".into()));
                    }
                }
                ask::Do::Rotation(code) => {
                    // Its window may never have been opened, and then knows
                    // no build to add it to.
                    if let Some(path) = self.pob.path().map(std::path::Path::to_owned) {
                        self.rotation.set_build(&path);
                        self.rotation.pasted(Some(&code));
                    }
                }
                ask::Do::Open(url) => self.market_use(market::MarketUse::Open(url)),
                ask::Do::Copy(text) => {
                    if let Err(e) = self.copy_out(text) {
                        tracing::warn!(error = %e, "the bug report wasn't copied");
                    }
                }
                ask::Do::Cheaper(on) => {
                    self.change_config("which Claude is asked", |c| c.ask_cheaper = on);
                }
            }
        }
        // A preview or harness run shows it in the panel.
        if !self.ask.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        ask::window(ctx, &mut self.ask, &mut self.ask_window.fold);
        self.ask_window.follow_fold(ask::WINDOW_TITLE);
        if !self.ask_iconed
            && let Some(window) = win::find(ask::WINDOW_TITLE)
        {
            self.ask_iconed = win::use_exe_icon(window);
        }
    }

    /// The Check-up window, while open (in the panel for a harness run):
    /// asked again when the build is saved, switched or planned on.
    pub(super) fn show_checkup(&mut self, ctx: &egui::Context) {
        let config = self.config();
        self.checkup.configure(&config);
        for ask in self.checkup.take_plan() {
            if !self.ask_plan(checkup::CHECKUP, ask) {
                tracing::warn!("no PoB build for the plan");
            }
        }
        if let Some(place) = self.checkup.take_go() {
            self.open_place(place);
        }
        if !self.checkup.open {
            self.checkup_iconed = false;
            self.checkup_window = Placed::default();
            self.checkup_missed = None;
        } else {
            let mark = Mark::Saved(self.pob.saved());
            self.follow_build(mark, |a| (&mut a.checkup, &mut a.checkup_build));
            // The tracker changes when the game's log does or a reward is
            // ticked; a look every second is plenty, and each hashes every
            // character's name.
            let due = |t: Instant| t.elapsed() >= Duration::from_secs(1);
            if self.checkup_missed.is_none_or(due) {
                self.checkup_missed = Some(Instant::now());
                let build = self.pob.current(&crate::pob::place());
                let hash = build.as_ref().and_then(|b| b.character_hash.as_deref());
                self.checkup.set_missed(self.campaign.missed(hash));
            }
        }
        self.send_asks(|a| (&mut a.checkup, &mut a.checkup_build));
        // A preview or harness run shows it in the panel.
        if !self.checkup.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let hold = checkup::window(ctx, &mut self.checkup, &mut self.checkup_window.fold);
        self.checkup_window.follow_fold(checkup::WINDOW_TITLE);
        let saved = [
            config.checkup_window_x,
            config.checkup_window_y,
            config.checkup_window_width,
            config.checkup_window_height,
        ];
        let min = points_to_pixels(ctx, checkup::MIN_SIZE);
        if let Some([x, y, w, h]) =
            self.checkup_window
                .keep(self.checkup.open, checkup::WINDOW_TITLE, saved, hold, min)
        {
            self.change_config("where the Check-up window is", |c| {
                (c.checkup_window_x, c.checkup_window_y) = (x, y);
                (c.checkup_window_width, c.checkup_window_height) = (w, h);
            });
        }
        if self.checkup_window.busy() {
            ctx.request_repaint();
        }
        if let Some(window) = win::find(checkup::WINDOW_TITLE) {
            // A click in it leaves the game in front, with the keyboard.
            win::set_styles(window, true);
            if !self.checkup_iconed {
                self.checkup_iconed = win::use_exe_icon(window);
            }
        }
    }

    /// Opens the window a Check-up finding is fixed in. One open already is
    /// left as it is (the menu's row, which this goes by, would close it).
    fn open_place(&mut self, place: pricer_core::checkup::Place) {
        use pricer_core::checkup::Place;
        let (entry, open) = match place {
            Place::Tree => (menu::Entry::Tree, self.pob_tree.open),
            Place::Skills => (menu::Entry::Skills, self.skills.open),
            Place::Items => (menu::Entry::Items, self.items.open),
            Place::Optimizer => (menu::Entry::Optimizer, self.optimizer.open),
            Place::Trader => (menu::Entry::Trader, self.trader.open),
            Place::Campaign => (menu::Entry::Campaign, self.campaign.open),
        };
        // A harness run shows one window at a time, in the panel.
        if !open || self.harness.is_some() {
            self.menu_pick(entry);
        }
    }

    /// The Character window, while open (in the panel for a harness run):
    /// asked again when the build is saved, switched or planned on.
    pub(super) fn show_sheet(&mut self, ctx: &egui::Context) {
        let config = self.config();
        self.sheet.configure(&config);
        if let Some(skill) = self.sheet.picked_skill.take() {
            self.change_config("the PoB skill", |c| c.pob_skill = skill.clone());
        }
        if let Some(ask) = self.sheet.take_plan()
            && !self.ask_plan(sheet::SHEET, ask)
        {
            tracing::warn!("no PoB build for the plan");
        }
        if !self.sheet.open {
            self.sheet_iconed = false;
            self.sheet_window = Placed::default();
        } else {
            let mark = Mark::Saved(self.pob.saved());
            self.follow_build(mark, |a| (&mut a.sheet, &mut a.sheet_build));
        }
        self.send_asks(|a| (&mut a.sheet, &mut a.sheet_build));
        // A preview or harness run shows it in the panel.
        if !self.sheet.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let hold = sheet::window(ctx, &mut self.sheet, &mut self.sheet_window.fold);
        self.sheet_window.follow_fold(sheet::WINDOW_TITLE);
        let saved = [
            config.sheet_window_x,
            config.sheet_window_y,
            config.sheet_window_width,
            config.sheet_window_height,
        ];
        let min = points_to_pixels(ctx, sheet::MIN_SIZE);
        if let Some([x, y, w, h]) =
            self.sheet_window
                .keep(self.sheet.open, sheet::WINDOW_TITLE, saved, hold, min)
        {
            self.change_config("where the Character window is", |c| {
                (c.sheet_window_x, c.sheet_window_y) = (x, y);
                (c.sheet_window_width, c.sheet_window_height) = (w, h);
            });
        }
        if self.sheet_window.busy() {
            ctx.request_repaint();
        }
        if let Some(window) = win::find(sheet::WINDOW_TITLE) {
            // A click in it leaves the game in front, with the keyboard.
            win::set_styles(window, true);
            if !self.sheet_iconed {
                self.sheet_iconed = win::use_exe_icon(window);
            }
        }
    }

    /// The Calcs window, while open (in the panel for a harness run):
    /// asked again when the build is saved, switched or planned on.
    pub(super) fn show_calcs(&mut self, ctx: &egui::Context) {
        let config = self.config();
        self.calcs.configure(&config);
        if let Some(skill) = self.calcs.picked_skill.take() {
            self.change_config("the PoB skill", |c| c.pob_skill = skill.clone());
        }
        if !self.calcs.open {
            self.calcs_iconed = false;
            self.calcs_window = Placed::default();
        } else {
            let mark = Mark::Saved(self.pob.saved());
            self.follow_build(mark, |a| (&mut a.calcs, &mut a.calcs_build));
        }
        self.send_asks(|a| (&mut a.calcs, &mut a.calcs_build));
        // A preview or harness run shows it in the panel.
        if !self.calcs.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let hold = calcs::window(ctx, &mut self.calcs, &mut self.calcs_window.fold);
        self.calcs_window.follow_fold(calcs::WINDOW_TITLE);
        let saved = [
            config.calcs_window_x,
            config.calcs_window_y,
            config.calcs_window_width,
            config.calcs_window_height,
        ];
        let min = points_to_pixels(ctx, calcs::MIN_SIZE);
        if let Some([x, y, w, h]) =
            self.calcs_window
                .keep(self.calcs.open, calcs::WINDOW_TITLE, saved, hold, min)
        {
            self.change_config("where the Calcs window is", |c| {
                (c.calcs_window_x, c.calcs_window_y) = (x, y);
                (c.calcs_window_width, c.calcs_window_height) = (w, h);
            });
        }
        if self.calcs_window.busy() {
            ctx.request_repaint();
        }
        if let Some(window) = win::find(calcs::WINDOW_TITLE) {
            // A click in it leaves the game in front, with the keyboard.
            win::set_styles(window, true);
            if !self.calcs_iconed {
                self.calcs_iconed = win::use_exe_icon(window);
            }
        }
    }

    /// The Skill rotation window, while open (in the panel for a harness run):
    /// asked again when the build is saved, switched or planned on.
    pub(super) fn show_rotation(&mut self, ctx: &egui::Context) {
        let config = self.config();
        self.rotation_clipboard();
        self.rotation
            .set_store(crate::rotation::store(&self.paths.cache_dir));
        if !self.rotation.open {
            self.rotation_iconed = false;
            self.rotation_window = Placed::default();
            // Closed while its name box was typed in: the keyboard goes
            // back to the game, as from the other windows.
            if std::mem::take(&mut self.rotation.keyboard)
                && let Some(game) = self.game
            {
                win::activate(game);
            }
        } else {
            let mark = Mark::Saved(self.pob.saved());
            self.follow_build(mark, |a| (&mut a.rotation, &mut a.rotation_build));
        }
        self.send_asks(|a| (&mut a.rotation, &mut a.rotation_build));
        // A preview or harness run shows it in the panel.
        if !self.rotation.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let hold = rotation::window(ctx, &mut self.rotation, &mut self.rotation_window.fold);
        self.rotation_window.follow_fold(rotation::WINDOW_TITLE);
        let saved = [
            config.rotation_window_x,
            config.rotation_window_y,
            config.rotation_window_width,
            config.rotation_window_height,
        ];
        let min = points_to_pixels(ctx, rotation::MIN_SIZE);
        if let Some([x, y, w, h]) =
            self.rotation_window
                .keep(self.rotation.open, rotation::WINDOW_TITLE, saved, hold, min)
        {
            self.change_config("where the Skill rotation window is", |c| {
                (c.rotation_window_x, c.rotation_window_y) = (x, y);
                (c.rotation_window_width, c.rotation_window_height) = (w, h);
            });
        }
        if self.rotation_window.busy() {
            ctx.request_repaint();
        }
        if let Some(window) = win::find(rotation::WINDOW_TITLE) {
            // A click in it leaves the game in front, with the keyboard,
            // but while the rotation's name box is typed in: then the
            // window takes the keyboard (and gives it back after), or the
            // keys would go to the game and the box couldn't be renamed.
            self.keyboard_while_typing(window, self.rotation.typing, |me| {
                &mut me.rotation.keyboard
            });
            if !self.rotation_iconed {
                self.rotation_iconed = win::use_exe_icon(window);
            }
        }
    }

    /// The Skill rotation window's Copy rotation and Paste rotation.
    fn rotation_clipboard(&mut self) {
        match self.rotation.take_clip_ask() {
            Some(rotation::ClipAsk::Copy(code)) => {
                let done = self.copy_out(code);
                self.rotation.copied(done);
            }
            Some(rotation::ClipAsk::Paste) => {
                let text = match &self.harness_clipboard {
                    Some(held) => Some(held.clone()),
                    None => clipboard_text(),
                };
                self.rotation.pasted(text.as_deref());
            }
            None => {}
        }
    }

    /// Puts `text` on the clipboard, told to its watcher as the app's own
    /// write ([`ClipWatch::own_writes`]). Not egui's `copy_text`: that
    /// writes after the frame has been drawn, when nothing can hold the
    /// watcher off any more.
    pub(super) fn copy_out(&mut self, text: String) -> Result<(), String> {
        if let Some(held) = &mut self.harness_clipboard {
            *held = text;
            return Ok(());
        }
        let _own = self.shared.clip.own_writes();
        arboard::Clipboard::new()
            .and_then(|mut c| c.set_text(text))
            .map_err(|e| e.to_string())
    }

    /// A window of the app's that leaves the keyboard with the game takes
    /// it while one of its text boxes is typed in (as the panel does), and
    /// gives it back to the game after. `given`: whether it has it now.
    pub(super) fn keyboard_while_typing(
        &mut self,
        window: Window,
        typing: bool,
        given: impl Fn(&mut Self) -> &mut bool,
    ) {
        win::set_styles(window, !typing);
        if *given(self) == typing {
            return;
        }
        *given(self) = typing;
        let in_front = win::foreground().map(|(w, _)| w);
        if let Some(to) = hand_keyboard(typing, window, self.game, in_front) {
            win::activate(to);
        }
    }

    /// Every PoB window asks again (the build or how PoB reads it changed).
    pub(super) fn pob_windows_changed(&mut self) {
        self.checkup.build_changed();
        self.sheet.build_changed();
        self.calcs.build_changed();
        self.rotation.build_changed();
        self.pob_config.build_changed(false);
        self.skills.build_changed(false);
        self.items.build_changed(false);
        self.pob_tree.build_changed();
        self.build_win.build_changed(false);
        self.optimizer.build_changed();
        // The Trader too: it lists the plan's slots, so a jewel socket just
        // allocated in the tree window must show in it. (It was left out,
        // and an open Trader kept its old slots until the build was saved:
        // found by the harness, 2026-12-23.)
        self.trader.build_changed(false);
    }

    /// The Configuration window, while open (in the panel for a harness
    /// run): asked again when the build is saved, switched or planned on;
    /// each option set goes to the build (or its plan) as an edit.
    pub(super) fn show_pob_config(&mut self, ctx: &egui::Context) {
        let config = self.config();
        self.pob_config.configure(&config);
        if let Some(skill) = self.pob_config.picked_skill.take() {
            self.change_config("the PoB skill", |c| c.pob_skill = skill.clone());
        }
        if let Some((name, on)) = self.pob_config.patch_toggled.take() {
            self.change_config("the PoB patches", |c| {
                c.pob_patches_off.retain(|n| *n != name);
                if !on {
                    c.pob_patches_off.push(name.clone());
                }
            });
            // The helper starts again with the patch on or off.
            self.pob_windows_changed();
        }
        for change in self.pob_config.take_sets() {
            if self.ask_plan(
                pob_config::POB_CONFIG,
                crate::pob_calc::TraderAsk::SetConfig(change),
            ) {
                self.pob_config.setting += 1;
            } else {
                self.pob_config.failed = Some("no build yet".into());
            }
        }
        if !self.pob_config.open {
            self.pob_config_iconed = false;
            self.pob_config_window = Placed::default();
            if std::mem::take(&mut self.pob_config.keyboard)
                && let Some(game) = self.game
            {
                win::activate(game);
            }
        } else {
            let mark = Mark::Saved(self.pob.saved());
            self.follow_build(mark, |a| (&mut a.pob_config, &mut a.pob_config_build));
        }
        self.send_asks(|a| (&mut a.pob_config, &mut a.pob_config_build));
        // A preview or harness run shows it in the panel.
        if !self.pob_config.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let hold = pob_config::window(ctx, &mut self.pob_config, &mut self.pob_config_window.fold);
        self.pob_config_window.follow_fold(pob_config::WINDOW_TITLE);
        let saved = [
            config.pob_config_window_x,
            config.pob_config_window_y,
            config.pob_config_window_width,
            config.pob_config_window_height,
        ];
        let min = points_to_pixels(ctx, pob_config::MIN_SIZE);
        if let Some([x, y, w, h]) = self.pob_config_window.keep(
            self.pob_config.open,
            pob_config::WINDOW_TITLE,
            saved,
            hold,
            min,
        ) {
            self.change_config("where the Configuration window is", |c| {
                (c.pob_config_window_x, c.pob_config_window_y) = (x, y);
                (c.pob_config_window_width, c.pob_config_window_height) = (w, h);
            });
        }
        if self.pob_config_window.busy() {
            ctx.request_repaint();
        }
        if let Some(window) = win::find(pob_config::WINDOW_TITLE) {
            // A click in it leaves the game in front, with the keyboard,
            // but while Find or a Custom Modifiers box is typed in.
            self.keyboard_while_typing(window, self.pob_config.typing, |me| {
                &mut me.pob_config.keyboard
            });
            if !self.pob_config_iconed {
                self.pob_config_iconed = win::use_exe_icon(window);
            }
        }
    }

    /// The Skills window, while open (in the panel for a harness run):
    /// asked again when the build is saved, switched or planned on; its
    /// changes go to the build's plan.
    pub(super) fn show_skills(&mut self, ctx: &egui::Context) {
        let config = self.config();
        self.skills.configure(&config);
        if let Some(skill) = self.skills.picked_skill.take() {
            self.change_config("the PoB skill", |c| c.pob_skill = skill.clone());
        }
        for ask in self.skills.take_edits() {
            if self.ask_plan(skills::SKILLS, ask) {
                self.skills.editing += 1;
            } else {
                self.skills.failed = Some("no build yet".into());
            }
        }
        if !self.skills.open {
            self.skills_iconed = false;
            self.skills_window = Placed::default();
            if std::mem::take(&mut self.skills.keyboard)
                && let Some(game) = self.game
            {
                win::activate(game);
            }
        } else {
            let mark = Mark::Saved(self.pob.saved());
            self.follow_build(mark, |a| (&mut a.skills, &mut a.skills_build));
        }
        self.send_asks(|a| (&mut a.skills, &mut a.skills_build));
        // A preview or harness run shows it in the panel.
        if !self.skills.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let hold = skills::window(ctx, &mut self.skills, &mut self.skills_window.fold);
        self.skills_window.follow_fold(skills::WINDOW_TITLE);
        let saved = [
            config.skills_window_x,
            config.skills_window_y,
            config.skills_window_width,
            config.skills_window_height,
        ];
        let min = points_to_pixels(ctx, skills::MIN_SIZE);
        if let Some([x, y, w, h]) =
            self.skills_window
                .keep(self.skills.open, skills::WINDOW_TITLE, saved, hold, min)
        {
            self.change_config("where the Skills window is", |c| {
                (c.skills_window_x, c.skills_window_y) = (x, y);
                (c.skills_window_width, c.skills_window_height) = (w, h);
            });
        }
        if self.skills_window.busy() {
            ctx.request_repaint();
        }
        if let Some(window) = win::find(skills::WINDOW_TITLE) {
            // A click in it leaves the game in front, with the keyboard,
            // but while a gem's name or a label is typed in.
            self.keyboard_while_typing(window, self.skills.typing, |me| &mut me.skills.keyboard);
            if !self.skills_iconed {
                self.skills_iconed = win::use_exe_icon(window);
            }
        }
    }

    /// The Items window, while open (in the panel for a harness run):
    /// asked again when the build is saved, switched or planned on; its
    /// changes go to the build's plan.
    pub(super) fn show_items(&mut self, ctx: &egui::Context) {
        let config = self.config();
        self.items.configure(&config);
        if let Some(skill) = self.items.picked_skill.take() {
            self.change_config("the PoB skill", |c| c.pob_skill = skill.clone());
        }
        for ask in self.craft.take_edits() {
            if self.ask_plan(craft::CRAFT_PLAN, ask) {
                self.craft.editing += 1;
            } else {
                self.craft.put_refused("no build yet");
            }
        }
        for ask in self.items.take_edits() {
            if self.ask_plan(items::ITEMS, ask) {
                self.items.editing += 1;
            } else {
                self.items.failed = Some("no build yet".into());
            }
        }
        if !self.items.open {
            self.items_iconed = false;
            self.items_window = Placed::default();
            if std::mem::take(&mut self.items.keyboard)
                && let Some(game) = self.game
            {
                win::activate(game);
            }
        } else {
            let mark = Mark::Saved(self.pob.saved());
            self.follow_build(mark, |a| (&mut a.items, &mut a.items_build));
        }
        self.send_asks(|a| (&mut a.items, &mut a.items_build));
        // A preview or harness run shows it in the panel.
        if !self.items.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let hold = items::window(ctx, &mut self.items, &mut self.items_window.fold);
        self.items_window.follow_fold(items::WINDOW_TITLE);
        let saved = [
            config.items_window_x,
            config.items_window_y,
            config.items_window_width,
            config.items_window_height,
        ];
        let min = points_to_pixels(ctx, items::MIN_SIZE);
        if let Some([x, y, w, h]) =
            self.items_window
                .keep(self.items.open, items::WINDOW_TITLE, saved, hold, min)
        {
            self.change_config("where the Items window is", |c| {
                (c.items_window_x, c.items_window_y) = (x, y);
                (c.items_window_width, c.items_window_height) = (w, h);
            });
        }
        if self.items_window.busy() {
            ctx.request_repaint();
        }
        if let Some(window) = win::find(items::WINDOW_TITLE) {
            // A click in it leaves the game in front, with the keyboard,
            // but while an item is pasted in.
            self.keyboard_while_typing(window, self.items.typing, |me| &mut me.items.keyboard);
            if !self.items_iconed {
                self.items_iconed = win::use_exe_icon(window);
            }
        }
    }

    /// The build optimizer: its window while open (in the panel for a
    /// harness run), and its search, which goes on with the window
    /// closed: started, stopped, and its best so far taken in.
    pub(super) fn show_optimizer(&mut self, ctx: &egui::Context) {
        let config = self.config();
        self.optimizer.configure(&config);
        if let Some(skill) = self.optimizer.picked_skill.take() {
            self.change_config("the PoB skill", |c| c.pob_skill = skill.clone());
        }
        // Saved at once: a long search running reads it from the file.
        if let Some(on) = self.optimizer.long.take_while_playing() {
            self.change_config("long searches while playing", |c| {
                c.long_search_while_playing = on;
            });
        }
        // What the search said.
        if let Some(run) = &self.optimizer_run {
            let mut done = false;
            while let Ok(event) = run.events.try_recv() {
                done |= matches!(event, crate::pob_calc::OptimizeEvent::Done(_));
                if let crate::pob_calc::OptimizeEvent::Done(Err(e)) = &event {
                    tracing::warn!(error = %e, "the build optimizer");
                }
                self.optimizer.event(event);
            }
            if done {
                self.optimizer_run = None;
            }
        }
        if self.optimizer.take_stop()
            && let Some(run) = &self.optimizer_run
        {
            run.stop();
        }
        if let Some(phase) = self.optimizer.take_skip()
            && let Some(run) = &self.optimizer_run
        {
            run.skip(&phase);
        }
        if let Some(to) = self.optimizer.take_focus()
            && let Some(run) = &self.optimizer_run
        {
            run.focus(to.map(pricer_core::steps::Group::name));
        }
        // Every rotation of the build's is a goal the optimizer offers.
        self.rotation
            .set_store(crate::rotation::store(&self.paths.cache_dir));
        // Before they're read, so this frame's have the length just set.
        if let Some((name, fight)) = self.optimizer.take_fight()
            && let Some(build) = self.pob.path()
        {
            self.rotation.set_fight(build, &name, fight);
        }
        let rotations = self
            .pob
            .path()
            .map(|p| self.rotation.rotations_for(p))
            .unwrap_or_default();
        self.optimizer.set_rotations(rotations);
        if let Some(mut ask) = self.optimizer.take_start() {
            // Bought rares: priced in the unique prices' currency (else the
            // display one), under the same budget, searched for listings of
            // the status the price checks use.
            if ask.currency.is_empty() {
                ask.currency = config.display_currency.clone();
            }
            ask.trade_status = crate::trader::status_of(config.listing_status).to_owned();
            // (And to price the copy of a unique it means, where its copies
            // differ.)
            let trade: Option<Box<crate::pob_calc::RareSearch<'static>>> =
                ask.asks_the_trade_site().then(|| {
                    // Each slot's budget comes with its search (the driver
                    // sends it), not with the shop.
                    let shop = self.worker.rare_shop(&config, ask.currency.clone());
                    let search: Box<crate::pob_calc::RareSearch<'static>> =
                        Box::new(move |query: &serde_json::Value, budget| match &shop {
                            Ok(shop) => shop.search(query, budget),
                            Err(e) => Err(crate::pob_calc::RareSearchError {
                                message: e.clone(),
                                again: false,
                            }),
                        });
                    search
                });
            match (
                self.pob.path().map(std::path::Path::to_owned),
                &self.optimizer_run,
            ) {
                (Some(path), None) => {
                    let waker = ctx.clone();
                    let whose = self.optimizer.whose.clone();
                    self.optimizer_run = Some(crate::pob_calc::OptimizeRun::start(
                        self.paths.cache_dir.join("pob-calc"),
                        path.clone(),
                        config.pob_skill.clone(),
                        ask,
                        trade,
                        move || waker.request_repaint(),
                    ));
                    self.optimizer.started(path, whose);
                }
                (None, _) => self.optimizer.failed = Some("no build yet".into()),
                (_, Some(_)) => {}
            }
        }
        // A long search asked for in the window: its own headless process
        // (it runs for days, so it mustn't end with the overlay).
        if let Some(mut ask) = self.optimizer.long.take_start() {
            if ask.currency.is_empty() {
                ask.currency = config.display_currency.clone();
            }
            match self.pob.path().map(std::path::Path::to_owned) {
                Some(build) => {
                    if let Err(e) = start_long_search(&self.paths, &build, &ask) {
                        self.optimizer.long.problem =
                            Some(format!("The long search didn't start: {e:#}"));
                    }
                }
                None => {
                    self.optimizer.long.problem = Some(self.no_build());
                }
            }
        }
        if let Some(preview) = self.optimizer.take_show_tree() {
            self.pob_tree.show(Some(preview));
            self.pob_tree.open = true;
            self.pob_tree_window.fold.open_out();
        }
        if self.optimizer.take_prices_ask() {
            self.worker.unique_prices();
        }
        if let Some(listing) = self.optimizer.take_open_listing() {
            // The Trader's way to a listing's page (one anonymous search
            // narrowed to it); the answer comes back under this name.
            self.worker
                .trader_listing_page(OPTIMIZER_LISTING.to_owned(), listing);
        }
        if let Some(check) = self.optimizer.take_price_check() {
            // Its search is sent at once (a rare's waits for Search by
            // default): "Find similar on trade" asked for it.
            let (x, y) = self.harness.as_ref().map_or_else(win::cursor, Harness::at);
            let anchor = Anchor {
                area: win::work_area_at(x, y),
            };
            match pricer_core::parse(&check.text) {
                Ok(item) => {
                    self.open_site_next = check.open_site;
                    self.worker.check_with(item, anchor, true);
                }
                Err(e) => self.worker.fail(
                    anchor,
                    format!("The optimizer's rare didn't read as an item ({e})."),
                ),
            }
        }
        self.optimizer
            .set_store(self.paths.cache_dir.join("pob-calc").join("optimizer.json"));
        if self.optimizer.long.cache_dir.is_none() {
            self.optimizer.long.cache_dir = Some(self.paths.cache_dir.clone());
        }
        for ask in self.calcs.take_edits() {
            if !self.ask_plan(calcs::CALCS, ask) {
                self.calcs.problem = Some("no build yet".into());
            }
        }
        for ask in self.optimizer.take_edits() {
            if self.ask_plan(optimizer::OPTIMIZER, ask) {
                self.optimizer.editing += 1;
            } else {
                self.optimizer.failed = Some("no build yet".into());
            }
        }
        self.optimizer.build_now = self.pob.path().map(std::path::Path::to_owned);
        if !self.optimizer.open {
            self.optimizer_iconed = false;
            self.optimizer_window = Placed::default();
            if std::mem::take(&mut self.optimizer.keyboard)
                && let Some(game) = self.game
            {
                win::activate(game);
            }
        } else {
            let build = self.pob.current(&crate::pob::place());
            match (build, self.pob.path().map(std::path::Path::to_owned)) {
                (Some(b), Some(path)) => {
                    self.optimizer.problem = None;
                    let (whose, mismatch) = self.whose_build(&b, &path);
                    self.optimizer.whose = Some(whose);
                    self.optimizer.mismatch = mismatch;
                    let now = Some((path, self.pob.saved()));
                    if self.optimizer_build != now {
                        let first = self.optimizer_build.is_none();
                        self.optimizer_build = now;
                        if !first {
                            self.optimizer.build_changed();
                        }
                    }
                    if self.optimizer.wants_info() {
                        self.optimizer.refresh();
                    }
                }
                _ => {
                    self.optimizer.problem = Some(self.no_build());
                }
            }
        }
        let asks = self.optimizer.take_asks();
        if !asks.is_empty() {
            match self.optimizer_build.clone() {
                Some((build, _)) => {
                    for (id, ask) in asks {
                        self.calc.ask(crate::pob_calc::Job {
                            id,
                            calc_dir: self.paths.cache_dir.join("pob-calc"),
                            build: build.clone(),
                            item: None,
                            skill: config.pob_skill.clone(),
                            trader: Some(ask),
                        });
                    }
                }
                None => {
                    for (id, _) in asks {
                        self.optimizer.answered(id, Err("no build yet".into()));
                    }
                }
            }
        }
        // A preview or harness run shows it in the panel.
        if !self.optimizer.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let hold = optimizer::window(ctx, &mut self.optimizer, &mut self.optimizer_window.fold);
        self.optimizer_window.follow_fold(optimizer::WINDOW_TITLE);
        let saved = [
            config.optimizer_window_x,
            config.optimizer_window_y,
            config.optimizer_window_width,
            config.optimizer_window_height,
        ];
        let min = points_to_pixels(ctx, optimizer::MIN_SIZE);
        if let Some([x, y, w, h]) = self.optimizer_window.keep(
            self.optimizer.open,
            optimizer::WINDOW_TITLE,
            saved,
            hold,
            min,
        ) {
            self.change_config("where the build optimizer is", |c| {
                (c.optimizer_window_x, c.optimizer_window_y) = (x, y);
                (c.optimizer_window_width, c.optimizer_window_height) = (w, h);
            });
        }
        if self.optimizer_window.busy() {
            ctx.request_repaint();
        }
        if let Some(window) = win::find(optimizer::WINDOW_TITLE) {
            // A click in it leaves the game in front, with the keyboard,
            // but while a passive is looked for.
            self.keyboard_while_typing(window, self.optimizer.typing, |me| {
                &mut me.optimizer.keyboard
            });
            if !self.optimizer_iconed {
                self.optimizer_iconed = win::use_exe_icon(window);
            }
        }
    }

    /// The Build window, while open (in the panel for a harness run):
    /// asked again when the build is saved, switched or planned on; its
    /// changes go to the build's plan.
    pub(super) fn show_build(&mut self, ctx: &egui::Context) {
        let config = self.config();
        for change in self.build_win.take_sets() {
            if self.ask_plan(build::BUILD, crate::pob_calc::TraderAsk::SetConfig(change)) {
                self.build_win.setting += 1;
            } else {
                self.build_win.failed = Some("no build yet".into());
            }
        }
        if let Some((site, code)) = self.build_win.take_share() {
            self.worker
                .share_build(config.contact_email.clone(), site, code);
        }
        if let Some(url) = self.build_win.take_open() {
            if let Some(harness) = &mut self.harness {
                harness.opened(url);
            } else if let Err(e) = open::that_detached(&url) {
                tracing::warn!(error = %e, "could not open the browser");
            }
        }
        if !self.build_win.open {
            self.build_win_iconed = false;
            self.build_win_window = Placed::default();
            if std::mem::take(&mut self.build_win.keyboard)
                && let Some(game) = self.game
            {
                win::activate(game);
            }
        } else {
            let mark = Mark::Saved(self.pob.saved());
            self.follow_build(mark, |a| (&mut a.build_win, &mut a.build_win_build));
        }
        if let Some(of) = self.build_win.history.take_keep_damage() {
            self.change_config("what the build history's damage is of", |c| {
                c.build_history_damage = of.clone();
            });
        }
        if self.build_win.open && self.build_win.tab == build::Tab::History {
            let character = self
                .pob
                .current(&crate::pob::place())
                .and_then(|b| b.character_hash.clone());
            let whose = character.zip(self.pob.path().map(std::path::Path::to_owned));
            let config = self.config();
            self.build_win.history.follow(
                ctx,
                whose,
                &config.pob_skill,
                &config.build_history_damage,
            );
        } else {
            self.build_win.history.rest();
        }
        self.send_asks(|a| (&mut a.build_win, &mut a.build_win_build));
        // A preview or harness run shows it in the panel.
        if !self.build_win.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let hold = build::window(ctx, &mut self.build_win, &mut self.build_win_window.fold);
        self.build_win_window.follow_fold(build::WINDOW_TITLE);
        let saved = [
            config.build_window_x,
            config.build_window_y,
            config.build_window_width,
            config.build_window_height,
        ];
        let min = points_to_pixels(ctx, build::MIN_SIZE);
        if let Some([x, y, w, h]) =
            self.build_win_window
                .keep(self.build_win.open, build::WINDOW_TITLE, saved, hold, min)
        {
            self.change_config("where the Build window is", |c| {
                (c.build_window_x, c.build_window_y) = (x, y);
                (c.build_window_width, c.build_window_height) = (w, h);
            });
        }
        if self.build_win_window.busy() {
            ctx.request_repaint();
        }
        if let Some(window) = win::find(build::WINDOW_TITLE) {
            // A click in it leaves the game in front, with the keyboard,
            // but while the notes are typed in.
            self.keyboard_while_typing(window, self.build_win.typing, |me| {
                &mut me.build_win.keyboard
            });
            if !self.build_win_iconed {
                self.build_win_iconed = win::use_exe_icon(window);
            }
        }
    }

    /// The passive tree window, while open (in the panel for a harness run):
    /// asked again when the build is saved, switched or planned on; its
    /// changes go to the build's plan.
    pub(super) fn show_pob_tree(&mut self, ctx: &egui::Context) {
        let config = self.config();
        self.pob_tree.configure(&config);
        self.pob_tree.rotations_kept(self.rotation.kept_times());
        if let Some(skill) = self.pob_tree.picked_skill.take() {
            self.change_config("the PoB skill", |c| c.pob_skill = skill.clone());
        }
        if let Some(rank) = self.pob_tree.take_keep_rank() {
            self.change_config("what Next passives ranks by", |c| {
                c.passives_rank = rank.clone();
            });
        }
        if let Some(name) = self.pob_tree.take_keep_rotation() {
            self.change_config("the skill rotation Next passives ranks by", |c| {
                c.passives_rotation = name.clone();
            });
        }
        for ask in self.pob_tree.take_edits() {
            if self.ask_plan(tree::TREE, ask) {
                self.pob_tree.editing += 1;
            } else {
                self.pob_tree.failed = Some("no build yet".into());
            }
        }
        self.pob_tree.import = tree::Import {
            signed_in: self.importer.account.is_some(),
            busy: self.importer.busy(),
            status: self.importer.status.clone(),
        };
        if self.pob_tree.take_import() {
            self.import_pressed(ctx, &config);
        }
        if !self.pob_tree.open {
            self.pob_tree_iconed = false;
            self.pob_tree_window = Placed::default();
            if std::mem::take(&mut self.pob_tree.keyboard)
                && let Some(game) = self.game
            {
                win::activate(game);
            }
        }
        // Closed too, while Next passives are still being worked out.
        if self.pob_tree.watching() {
            // By what it says, not when it was saved: the import writes an
            // unchanged character again every few minutes, and the passives
            // take PoB a minute or more.
            let mark = Mark::Says(self.pob.print());
            self.follow_build(mark, |a| (&mut a.pob_tree, &mut a.pob_tree_build));
        }
        self.pob_tree.note_open();
        self.send_asks(|a| (&mut a.pob_tree, &mut a.pob_tree_build));
        // A preview or harness run shows it in the panel.
        if !self.pob_tree.open || self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let hold = tree::window(ctx, &mut self.pob_tree, &mut self.pob_tree_window.fold);
        self.pob_tree_window.follow_fold(tree::WINDOW_TITLE);
        let saved = [
            config.pob_tree_window_x,
            config.pob_tree_window_y,
            config.pob_tree_window_width,
            config.pob_tree_window_height,
        ];
        let min = points_to_pixels(ctx, tree::MIN_SIZE);
        if let Some([x, y, w, h]) =
            self.pob_tree_window
                .keep(self.pob_tree.open, tree::WINDOW_TITLE, saved, hold, min)
        {
            self.change_config("where the passive tree is", |c| {
                (c.pob_tree_window_x, c.pob_tree_window_y) = (x, y);
                (c.pob_tree_window_width, c.pob_tree_window_height) = (w, h);
            });
        }
        if self.pob_tree_window.busy() {
            ctx.request_repaint();
        }
        if let Some(window) = win::find(tree::WINDOW_TITLE) {
            // A click in it leaves the game in front, with the keyboard,
            // but while a passive is looked for.
            self.keyboard_while_typing(window, self.pob_tree.typing, |me| {
                &mut me.pob_tree.keyboard
            });
            if !self.pob_tree_iconed {
                self.pob_tree_iconed = win::use_exe_icon(window);
            }
        }
    }

    /// The Loot filter: kept written on its schedule, open or not; its
    /// window while open.
    pub(super) fn show_loot_filter(&mut self, ctx: &egui::Context) {
        let config = self.config();
        // "Gear your character can't use" follows the character being
        // played: its class and weapons, from the build the app is on.
        if self.loot_filter.wants_build() {
            let build = self.pob.current(&crate::pob::place());
            // The build's file name names the character (one build per
            // character, the app's rule): its extra weapons are its own.
            let name = self
                .pob
                .path()
                .and_then(|p| p.file_stem())
                .map(|n| n.to_string_lossy().into_owned());
            self.loot_filter
                .follow_build(build.as_deref(), name.as_deref());
        }
        self.loot_filter.tick(ctx, &config, &self.paths.cache_dir);
        // A preview or harness run shows it in the panel.
        if self.preview.is_some() || self.harness.is_some() {
            return;
        }
        if !self.loot_filter.open {
            self.loot_filter_iconed = false;
            self.loot_filter_window = Placed::default();
            return;
        }
        loot_filter::window(
            ctx,
            &mut self.loot_filter,
            &mut self.loot_filter_window.fold,
        );
        self.loot_filter_window
            .follow_fold(loot_filter::WINDOW_TITLE);
        if !self.loot_filter_iconed
            && let Some(window) = win::find(loot_filter::WINDOW_TITLE)
        {
            self.loot_filter_iconed = win::use_exe_icon(window);
        }
    }

    /// The campaign tracker's window, while open.
    pub(super) fn show_campaign(&mut self, ctx: &egui::Context) {
        if let Some(hide) = self.campaign.take_hide_done() {
            self.change_config("the Campaign window's Hide done", |c| {
                c.campaign_hide_done = hide;
            });
        }
        // A preview or harness run shows the tracker in the panel.
        if self.preview.is_some() || self.harness.is_some() {
            return;
        }
        self.campaign.notice_open();
        if !self.campaign.open {
            self.campaign_iconed = false;
            self.campaign_window = Placed::default();
            return;
        }
        campaign::window(ctx, &mut self.campaign, &mut self.campaign_window.fold);
        self.campaign_window.follow_fold(campaign::WINDOW_TITLE);
        if !self.campaign_iconed
            && let Some(window) = win::find(campaign::WINDOW_TITLE)
        {
            self.campaign_iconed = win::use_exe_icon(window);
        }
    }

    /// The note after a death, and the journal's box as ticked in its tab.
    /// The journal itself is shown by [`Self::show_road`].
    pub(super) fn show_deaths(&mut self, ctx: &egui::Context) {
        if let Some(ask) = self.deaths.take_ask() {
            self.change_config("the death pictures", |c| c.death_pictures = ask);
        }
        let config = self.config();
        // The Settings have the box too.
        self.deaths.set_ask(config.death_pictures);
        self.show_death_note(ctx, &config);
    }

    /// The note that asks for a picture of the Death Summary, while there
    /// is one and the game (or a window of ours) is in front.
    fn show_death_note(&mut self, ctx: &egui::Context, config: &Config) {
        let scripted = self.preview.is_some() || self.harness.is_some();
        let mut press = self.death_note_press.take();
        if self.shared.recap_pressed.swap(false, Ordering::Relaxed) {
            press = Some(deaths::Press::Picture);
        }
        if !self.deaths.noting() {
            self.deaths.no_note();
            if matches!(&self.open, Some(o) if matches!(o.content, Content::DeathNote)) {
                self.open = None;
            }
            return;
        }
        if scripted {
            // In the panel, unless that is in use.
            if self.open.is_none() {
                self.open = Some(Open::new(
                    0,
                    None,
                    Content::DeathNote,
                    Anchor {
                        area: win::work_area_at(0, 0),
                    },
                ));
            }
        } else if self.shared.game_in_front.load(Ordering::Relaxed) {
            press = deaths::note_window(ctx, &mut self.deaths, &config.window_title).or(press);
        }
        match press {
            Some(deaths::Press::Picture) => self.deaths.take_picture(&config.window_title),
            Some(deaths::Press::Close) => self.deaths.close_note(),
            Some(deaths::Press::Journal) => {
                self.deaths.close_note();
                self.road.open = true;
                self.road.tab = road::Tab::Deaths;
            }
            None => {}
        }
    }

    /// The boss timer: its key's presses, the averages for the rotations
    /// that follow it, and its hourglass over the game.
    pub(super) fn show_boss_timer(&mut self, ctx: &egui::Context) {
        let pressed = std::mem::take(&mut *self.shared.timer_pressed.lock().unwrap());
        for at in pressed {
            self.boss_timer.press(at);
        }
        let averages = self.boss_timer.averages();
        self.optimizer.averages = averages;
        self.rotation
            .follow_timer(averages, !self.paths.user_data_read_only);
        let config = self.config();
        self.boss_timer.key = config.boss_timer_hotkey.trim().to_owned();
        self.boss_timer.watch_for(
            config
                .boss_timer_auto
                .then_some(config.window_title.as_str()),
        );
        self.boss_timer.tick(ctx);
        // A preview or harness run has it in the Boss times tab.
        if self.preview.is_some() || self.harness.is_some() {
            return;
        }
        // While it runs it's shown even if turned off: with the key alone
        // there would be no telling whether the press was taken.
        let shown = (config.boss_timer_button || self.boss_timer.showing_something())
            && self.shared.game_in_front.load(Ordering::Relaxed);
        let at = (config.boss_timer_x, config.boss_timer_y);
        let timer = &mut self.boss_timer;
        let used = self
            .boss_button
            .show(ctx, shown, boss_timer::BUTTON.title, || {
                timer.floating(ctx, at)
            });
        if used.clicked {
            self.boss_timer.press(Instant::now());
        }
        if used.right_clicked {
            self.boss_timer.cancel();
        }
        if let Some((x, y)) = used.dropped {
            self.change_config("the boss timer's place", |c| {
                (c.boss_timer_x, c.boss_timer_y) = (x, y);
            });
        }
    }

    /// The Endgame tracker, while open, and the omen's reminders on screen,
    /// open or not.
    pub(super) fn show_road(&mut self, ctx: &egui::Context) {
        if let Some(remind) = self.road.take_remind() {
            self.change_config("the omen's reminders", |c| c.omen_reminders = remind);
        }
        // One note at a time: after a death the reminder goes in the death
        // journal's, and otherwise it never takes a price panel away.
        if self.deaths.wants_omen() {
            if let Some(text) = self.road.take_reminder(true) {
                self.deaths.say_omen(text);
            }
        } else {
            let free = self.open.is_none() && !self.deaths.noting();
            if let Some(text) = self.road.take_reminder(free) {
                self.notice(text, None);
            }
        }
        self.road.notice_open();
        if self.road.take_ask() {
            self.campaign.ask_again();
        }
        if self.road.wants_price() {
            self.worker.omen_price();
        }
        if !self.road.open {
            self.road_iconed = false;
            self.road_window = Placed::default();
            return;
        }
        // A preview or harness run shows it in the panel.
        if self.preview.is_some() || self.harness.is_some() {
            return;
        }
        let config = self.config();
        let hold = road::window(
            ctx,
            &mut self.road,
            &mut self.deaths,
            &mut self.boss_timer,
            &mut self.maps,
            &mut self.icons,
            &mut self.road_window.fold,
        );
        self.road_window.follow_fold(road::WINDOW_TITLE);
        let saved = [
            config.road_window_x,
            config.road_window_y,
            config.road_window_width,
            config.road_window_height,
        ];
        let min = points_to_pixels(ctx, road::MIN_SIZE);
        if let Some([x, y, w, h]) =
            self.road_window
                .keep(self.road.open, road::WINDOW_TITLE, saved, hold, min)
        {
            self.change_config("where the Endgame tracker is", |c| {
                (c.road_window_x, c.road_window_y) = (x, y);
                (c.road_window_width, c.road_window_height) = (w, h);
            });
        }
        if self.road_window.busy() {
            ctx.request_repaint();
        }
        if let Some(window) = win::find(road::WINDOW_TITLE) {
            // A click in it leaves the game in front, with the keyboard.
            win::set_styles(window, true);
            if !self.road_iconed {
                self.road_iconed = win::use_exe_icon(window);
            }
        }
    }

    /// The crafting simulator's window, while open; asks for its data the
    /// first time.
    pub(super) fn show_craft(&mut self, ctx: &egui::Context) {
        if self.craft.wants_data() {
            self.worker.craft_data(&self.config());
        }
        if let Some(arts) = self.craft.wants_art() {
            self.worker.pictures(arts);
        }
        if let Some((n, item)) = self.craft.wants_price() {
            self.worker.craft_price(n, item);
        }
        // A skill picked in the simulator's dropdown: kept, and asked again.
        if let Some(skill) = self.craft.pob.picked_skill.take() {
            self.change_config("the PoB skill", |c| c.pob_skill = skill.clone());
        }
        // Path of Building's numbers for the item as crafted, after each orb.
        if let Some((id, item)) = self.craft.wants_pob() {
            let config = self.config();
            let build = self.pob.current(&crate::pob::place()).is_some();
            match (build, self.pob.path()) {
                (true, Some(path)) => {
                    self.craft.pob.no_build = false;
                    self.calc.ask(crate::pob_calc::Job {
                        id,
                        calc_dir: self.paths.cache_dir.join("pob-calc"),
                        build: path.to_owned(),
                        item: Some(item),
                        skill: config.pob_skill.clone(),
                        trader: None,
                    });
                }
                _ => {
                    self.craft.pob.no_build = true;
                    self.craft.pob.forget_answer();
                }
            }
        }
        // A preview or harness run shows the simulator in the panel.
        if self.preview.is_some() || self.harness.is_some() {
            return;
        }
        if !self.craft.open {
            self.craft_iconed = false;
            self.craft_window = Placed::default();
            return;
        }
        craft::window(
            ctx,
            &mut self.craft,
            &mut self.icons,
            &mut self.craft_window.fold,
        );
        self.craft_window.follow_fold(craft::WINDOW_TITLE);
        if !self.craft_iconed
            && let Some(window) = win::find(craft::WINDOW_TITLE)
        {
            self.craft_iconed = win::use_exe_icon(window);
        }
    }

    /// The market window, when open; asks for the tab shown when it has no
    /// answer yet.
    pub(super) fn show_market(&mut self, ctx: &egui::Context) {
        let config = self.config();
        if self.market.favourites != config.market_favourites
            || self.market.alert_pct != config.alert_move_pct
        {
            self.market.favourites = config.market_favourites.clone();
            self.market.alert_pct = config.alert_move_pct;
            self.market.recheck();
        }
        // A league or display currency saved in Settings (or set by a
        // harness step): the boards loaded are of the old one.
        self.market.use_settings(market::BoardsFor::of(&config));
        self.market.stash.configure(&config);
        if let Some(tab) = self.market.wanted() {
            self.worker.market(tab);
        }
        // The Kalguuran gems: the next one due is looked up, and the tab is
        // made again when a price came (no request: its poe.ninja answers
        // are kept an hour).
        if let Some(gem) = self.gem_scan.next(
            self.market.shows_gems(),
            self.market.uses_gems(),
            &config.league,
        ) {
            self.worker
                .price_gem(gem, config.league.clone(), self.gem_scan.pause);
        }
        if let Some(wake) = self.gem_scan.wake() {
            ctx.request_repaint_after(wake);
        }
        if self.market.can_remake_gems()
            && self.gem_scan.take_changed()
            && let Some(tab) = pricer_core::market::tab(pricer_core::kalguuran::KIND)
        {
            self.worker.market(tab);
        }
        self.ask_shop(ctx, &config);
        self.save_baselines();
        // A preview or harness run shows the Market in the panel.
        if self.preview.is_some() || self.harness.is_some() {
            return;
        }
        // Alerts look again at the favourites' prices every hour: wake up
        // now and then to see whether one is due.
        if config.alert_move_pct > 0 && !config.market_favourites.is_empty() {
            ctx.request_repaint_after(ALERT_WAKE);
        }
        let saved = [
            config.market_window_x,
            config.market_window_y,
            config.market_window_width,
            config.market_window_height,
        ];
        if self.market.open
            && let Some(used) = market::window(
                ctx,
                (saved[0], saved[1]),
                &mut self.market,
                &mut self.icons,
                &mut self.market_window.fold,
            )
        {
            self.market_use(used);
        }
        self.market_window.follow_fold(market::WINDOW_TITLE);
        self.keep_market_place(saved);
        if self.market_window.busy() {
            ctx.request_repaint();
        }
        // The Market's window (on the taskbar) gets the exe's icon at the
        // taskbar's size, once each time it is opened.
        if !self.market.open {
            self.market_iconed = false;
        } else if !self.market_iconed
            && let Some(window) = win::find(market::WINDOW_TITLE)
        {
            self.market_iconed = win::use_exe_icon(window);
        }
        self.save_baselines();
    }

    /// The Market's My shop tab: whose shop it is, and its next request.
    /// Nothing is asked for while the tab isn't on screen.
    fn ask_shop(&mut self, ctx: &egui::Context, config: &pricer_core::Config) {
        if !self.market.shows_shop() {
            self.shop_signed_in = None;
            return;
        }
        let typed = config.shop_account.trim();
        let account = if typed.is_empty() {
            // Opening the sign-in's file is slow for every frame. Looked at
            // again now and then: the user may be signing in just now.
            if self
                .shop_signed_in
                .as_ref()
                .is_none_or(|(at, _)| at.elapsed() >= Duration::from_secs(5))
            {
                let name = crate::shop::signed_in_account(&self.paths.cache_dir);
                self.shop_signed_in = Some((Instant::now(), name));
            }
            self.shop_signed_in.as_ref().and_then(|(_, n)| n.clone())
        } else {
            Some(typed.to_owned())
        };
        let league = config.league.trim().to_owned();
        self.market.shop.configure(account, &league);
        match self.market.shop.next_ask(std::time::SystemTime::now()) {
            Some(shop::Ask::Read(account)) => self.worker.read_shop(account, league),
            Some(shop::Ask::Price(listing)) => self.worker.price_shop_item(listing),
            None => {}
        }
        if let Some(wake) = self.market.shop.wake() {
            ctx.request_repaint_after(wake);
        }
    }
}
