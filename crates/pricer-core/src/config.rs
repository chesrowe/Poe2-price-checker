//! The user's settings: their shape, defaults, validation and TOML text.
//!
//! Reading and writing the file is the app's job; this module only turns text
//! into a [`Config`] and back, so it stays free of I/O.

use serde::{Deserialize, Serialize};

/// Every setting, with the defaults the spec gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Sent in every request's User-Agent. Trade requests are refused while empty.
    pub contact_email: String,
    /// Trade league id; empty means the first non-Standard trade league.
    pub league: String,
    /// The price-check hotkey, e.g. `Ctrl+D`.
    pub hotkey: String,
    /// The game's exact window title; the copy shortcut is sent only to it.
    pub window_title: String,
    /// Put back what was on the clipboard after a capture.
    pub restore_clipboard: bool,
    /// Price item text the game puts on the clipboard by itself while it's
    /// in front: the trade market's copy button, or Ctrl+C over an item.
    pub price_copied_items: bool,
    /// How far below a rolled value a stat filter's minimum goes, in percent.
    pub stat_range_pct: u32,
    /// Which listings a trade search asks for.
    pub listing_status: ListingStatus,
    /// Add the item's base type to rare searches.
    pub match_base_type: bool,
    /// Search a magic or rare item by its few most valuable mods (the top
    /// mods, `crate::quick`) rather than by all of them; the panel switches
    /// between the two either way.
    pub quick_mods: bool,
    /// Currency short id prices are shown in.
    pub display_currency: String,
    /// The game's install folder (holding `Bundles2`), read for currency
    /// icons; empty means look in the usual Steam places.
    pub game_dir: String,
    /// Ask the trade site for one listing a seller (EE2's "collapse
    /// listings"): each fetch reaches more sellers, but repeats go uncounted.
    pub collapse_listings: bool,
    /// Rare, magic and normal items and gems wait for Search instead of
    /// being searched at once (EE2's "smart initial search").
    pub wait_for_search: bool,
    /// Show the floating menu button, which opens the app's windows
    /// (Market at a glance, the campaign tracker, the Trader...).
    pub menu_button: bool,
    /// Draw the panel with the game's own fonts and tooltip frames (read
    /// from its files, like the icons); off, or without them, egui's own.
    pub game_look: bool,
    /// How big the panel, the Settings, the Market and the crafting window
    /// are drawn, in percent (text, buttons and pictures alike).
    pub ui_scale_pct: u32,
    /// Waystone mods to avoid and to want (mod templates, numbers as `#`),
    /// for the waystone check; clicking a mod's mark in the panel moves it.
    pub waystone_avoid: Vec<String>,
    pub waystone_want: Vec<String>,
    /// Where the menu button sits on the screen (its top left, in
    /// points); drag the button to change it.
    pub menu_x: i32,
    pub menu_y: i32,
    /// Whether the boss timer's hourglass is shown over the game.
    pub boss_timer_button: bool,
    /// Where it sits, as the menu button's place.
    pub boss_timer_x: i32,
    pub boss_timer_y: i32,
    /// Whether the boss timer starts and stops by itself, by looking at the
    /// boss's bar on the screen (`boss_watch`). Off until asked for: it
    /// takes pictures of the screen, and is younger than the presses.
    pub boss_timer_auto: bool,
    /// The key that starts and stops the boss timer; empty: none (any key
    /// picked here could be one the player uses in the game).
    pub boss_timer_hotkey: String,
    /// Where the price panel opens (its top left, in screen pixels); drag
    /// its title row to change it.
    pub panel_x: i32,
    pub panel_y: i32,
    /// Where the Market at a glance window opens (its top left, in screen
    /// pixels); moving the window changes it.
    pub market_window_x: i32,
    pub market_window_y: i32,
    /// Its size, in screen pixels (0 = its own size); resizing the window
    /// changes it.
    pub market_window_width: i32,
    pub market_window_height: i32,
    /// Where the Check-up window opens, and its size.
    pub checkup_window_x: i32,
    pub checkup_window_y: i32,
    pub checkup_window_width: i32,
    pub checkup_window_height: i32,
    /// Whose shop the Market's My shop tab shows (`Name#1234`); empty: the
    /// account signed in.
    pub shop_account: String,
    /// Where the Progress window opens, and its size.
    pub road_window_x: i32,
    pub road_window_y: i32,
    pub road_window_width: i32,
    pub road_window_height: i32,
    /// Where the Character window opens, and its size.
    pub sheet_window_x: i32,
    pub sheet_window_y: i32,
    pub sheet_window_width: i32,
    pub sheet_window_height: i32,
    /// Where the Calcs window opens, and its size.
    pub calcs_window_x: i32,
    pub calcs_window_y: i32,
    pub calcs_window_width: i32,
    pub calcs_window_height: i32,
    /// Where the Skill rotation window opens, and its size.
    pub rotation_window_x: i32,
    pub rotation_window_y: i32,
    pub rotation_window_width: i32,
    pub rotation_window_height: i32,
    /// Where the Configuration window opens, and its size.
    pub pob_config_window_x: i32,
    pub pob_config_window_y: i32,
    pub pob_config_window_width: i32,
    pub pob_config_window_height: i32,
    /// Where the Skills window opens, and its size.
    pub skills_window_x: i32,
    pub skills_window_y: i32,
    pub skills_window_width: i32,
    pub skills_window_height: i32,
    /// Where the Items window opens, and its size.
    pub items_window_x: i32,
    pub items_window_y: i32,
    pub items_window_width: i32,
    pub items_window_height: i32,
    /// Where the passive tree window opens, and its size.
    pub pob_tree_window_x: i32,
    pub pob_tree_window_y: i32,
    pub pob_tree_window_width: i32,
    pub pob_tree_window_height: i32,
    /// Where the Build window opens, and its size.
    pub build_window_x: i32,
    pub build_window_y: i32,
    pub build_window_width: i32,
    pub build_window_height: i32,
    /// Where the build optimizer's window opens, and its size.
    pub optimizer_window_x: i32,
    pub optimizer_window_y: i32,
    pub optimizer_window_width: i32,
    pub optimizer_window_height: i32,
    /// Where the Settings window opens, and its size.
    pub settings_window_x: i32,
    pub settings_window_y: i32,
    pub settings_window_width: i32,
    pub settings_window_height: i32,
    /// Where the My character window opens (the build's screens as tabs), and
    /// its size. Each screen's own keys are for it lifted out into a window.
    pub character_window_x: i32,
    pub character_window_y: i32,
    pub character_window_width: i32,
    pub character_window_height: i32,
    /// The character's sheet beside My character's tabs.
    pub sheet_sidebar: bool,
    /// Where the Upgrades window opens (the optimizer and Trade for items as
    /// tabs), and its size. The optimizer's own above is for the optimizer
    /// lifted out of it, the Trader's below for the Trader's.
    pub upgrades_window_x: i32,
    pub upgrades_window_y: i32,
    pub upgrades_window_width: i32,
    pub upgrades_window_height: i32,
    /// Where the Crafting window opens, and its size.
    pub crafting_window_x: i32,
    pub crafting_window_y: i32,
    pub crafting_window_width: i32,
    pub crafting_window_height: i32,
    pub trader_window_x: i32,
    pub trader_window_y: i32,
    pub trader_window_width: i32,
    pub trader_window_height: i32,
    /// Market at a glance's favourites: `Category:id` (`Ritual:omen-of-light`).
    pub market_favourites: Vec<String>,
    /// Flag a favourite whose price moved this many percent since last
    /// seen; 0 turns the alerts (and their hourly refresh) off.
    pub alert_move_pct: u32,
    /// A normal or magic item's base worth at least this many exalted orbs
    /// is called a good base.
    pub good_base_min: u32,
    /// Import the character into the PoB build by itself (once signed in
    /// to GGG, as Path of Building does): at start and
    /// this often while the game is open, in minutes; 0 = only when asked.
    pub pob_import_minutes: u32,
    /// The skill Path of Building's numbers are for (picked on the price
    /// panel); empty = the build's own main skill.
    pub pob_skill: String,
    /// The app's patches to Path of Building (for lines PoB doesn't read
    /// yet: `ambush`, `darkness`, `shade`) turned off; ticked in the
    /// Configuration window.
    pub pob_patches_off: Vec<String>,
    /// What Next passives (beside the passive tree) ranks by: `both`,
    /// `damage`, `defence` or one of Path of Building's stats
    /// (`PoisonDPS`); picked there.
    pub passives_rank: String,
    /// Which of the build's skill rotations Next passives ranks by (and
    /// the tree's Power colours by), by name, when ranked by the rotation;
    /// empty, or a name the build doesn't have, = the one picked in the
    /// Skill rotation window. Picked there, beside Rank by.
    pub passives_rotation: String,
    /// Which of the build's skill rotations the build history's damage is
    /// of, by name, or `main skill` for that skill alone; empty = a boss
    /// rotation, if there is one. Picked in the History tab.
    pub build_history_damage: String,
    /// Hotkeys that open and close each of the app's windows (as the menu
    /// button's rows do) while the game or one of the app's windows is in
    /// front; empty = none. Written like `hotkey` (`Ctrl+M`).
    pub market_hotkey: String,
    pub ask_hotkey: String,
    pub campaign_hotkey: String,
    pub checkup_hotkey: String,
    pub road_hotkey: String,
    pub sheet_hotkey: String,
    pub calcs_hotkey: String,
    pub rotation_hotkey: String,
    pub pob_config_hotkey: String,
    pub skills_hotkey: String,
    pub items_hotkey: String,
    pub pob_tree_hotkey: String,
    pub build_hotkey: String,
    pub optimizer_hotkey: String,
    pub trader_hotkey: String,
    pub craft_hotkey: String,
    pub loot_filter_hotkey: String,
    pub settings_hotkey: String,
    /// The Campaign window shows only what's still to get (its "Hide done"
    /// box, ticked there).
    pub campaign_hide_done: bool,
    /// Whether to remind of the Omen of Amelioration on screen (the Road
    /// to 100 window's box).
    pub omen_reminders: bool,
    /// Whether a death brings up the note that asks for a picture of the
    /// game's Death Summary (the Death journal's box).
    pub death_pictures: bool,
    /// The key that takes that picture, held only while the note asks for
    /// it. F8 unless changed: the game's own key for a screenshot.
    pub recap_hotkey: String,
    /// What the Trader's searches and scores are told by: PoB's power
    /// stats and their weights, `FullDPS:1, TotalEHP:0.5`.
    pub trader_weights: String,
    /// The listings the Trader fetches for a slot (1 to 100).
    pub trader_listings: u32,
    /// The Trader looks for uniques that help too, ranked with the rares
    /// (its window's "Uniques too").
    pub trader_uniques: bool,
    /// "Ask Claude" asks the cheaper Claude rather than the best one.
    pub ask_cheaper: bool,
    /// The Trader keeps looking for upgrades by itself, a few searches an
    /// hour, and says when one is for sale (its window's "Tell me when an
    /// upgrade is for sale"). Off by default: it searches the trade site
    /// with nobody asking each time, which is the player's to choose.
    pub upgrade_watch: bool,
    /// The most one upgrade may cost: `3 divine` (empty: not set, and the
    /// watch waits for it).
    pub upgrade_budget: String,
    /// The least an upgrade must gain, in percent of the Trader's score.
    pub upgrade_least: u32,
    /// The slots the watch leaves alone (`Ring 1`).
    pub upgrade_skip: Vec<String>,
    /// Looks for items sold under what others ask while the game is open,
    /// and says when it finds one (the Market's Flips tab). Off by default,
    /// as the upgrade watch and for its reason.
    pub flip_watch: bool,
    /// The most one item to sell on may cost: `5 divine` (empty: not set,
    /// and the finder waits for it).
    pub flip_spend: String,
    /// The least a flip must make: `1 divine` (Ches's pick, 2026-12-26).
    pub flip_profit: String,
    /// The most to spend on crafting one item, by the crafting advisor's
    /// steps: `1 divine`. Set from the start, so that it answers at once;
    /// low, so that nobody is told to spend much unasked.
    pub craft_budget: String,
    /// Long searches go on while the game is in front, rather than pause
    /// (the build optimizer has the tick, under "Keep searching"). Off by
    /// default: a search uses up to half the processor, and whoever hasn't
    /// chosen that shouldn't lose frames to it.
    pub long_search_while_playing: bool,
    /// Mods every Trader search must have, with their least values: a
    /// JSON list of `{"id", "text", "min"}` (the trade site's stat ids).
    pub trader_required: String,
    /// Install newer releases from GitHub by itself: looked for at start
    /// and every 30 minutes, and the app restarts into one when idle.
    pub auto_update: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            contact_email: String::new(),
            league: String::new(),
            hotkey: "Ctrl+D".into(),
            window_title: "Path of Exile 2".into(),
            restore_clipboard: true,
            price_copied_items: true,
            stat_range_pct: 10,
            listing_status: ListingStatus::Securable,
            match_base_type: false,
            quick_mods: true,
            display_currency: "exalted".into(),
            game_dir: String::new(),
            collapse_listings: true,
            wait_for_search: true,
            menu_button: true,
            game_look: true,
            ui_scale_pct: 100,
            waystone_avoid: crate::waystone::AVOID
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            waystone_want: crate::waystone::WANT
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            menu_x: 16,
            menu_y: 240,
            boss_timer_button: true,
            // Just below the menu button.
            boss_timer_x: 16,
            boss_timer_y: 280,
            boss_timer_auto: false,
            boss_timer_hotkey: String::new(),
            panel_x: 1300,
            panel_y: 120,
            market_window_x: 400,
            market_window_y: 120,
            market_window_width: 0,
            market_window_height: 0,
            checkup_window_x: 540,
            checkup_window_y: 140,
            checkup_window_width: 0,
            checkup_window_height: 0,
            shop_account: String::new(),
            road_window_x: 500,
            road_window_y: 160,
            road_window_width: 0,
            road_window_height: 0,
            sheet_window_x: 580,
            sheet_window_y: 120,
            sheet_window_width: 0,
            sheet_window_height: 0,
            calcs_window_x: 620,
            calcs_window_y: 100,
            calcs_window_width: 0,
            calcs_window_height: 0,
            rotation_window_x: 640,
            rotation_window_y: 120,
            rotation_window_width: 0,
            rotation_window_height: 0,
            pob_config_window_x: 660,
            pob_config_window_y: 80,
            pob_config_window_width: 0,
            pob_config_window_height: 0,
            skills_window_x: 700,
            skills_window_y: 90,
            skills_window_width: 0,
            skills_window_height: 0,
            items_window_x: 740,
            items_window_y: 100,
            items_window_width: 0,
            items_window_height: 0,
            pob_tree_window_x: 760,
            pob_tree_window_y: 80,
            pob_tree_window_width: 0,
            pob_tree_window_height: 0,
            build_window_x: 780,
            build_window_y: 120,
            build_window_width: 0,
            build_window_height: 0,
            optimizer_window_x: 800,
            optimizer_window_y: 140,
            optimizer_window_width: 0,
            optimizer_window_height: 0,
            settings_window_x: 640,
            settings_window_y: 130,
            settings_window_width: 0,
            settings_window_height: 0,
            character_window_x: 420,
            character_window_y: 90,
            character_window_width: 0,
            character_window_height: 0,
            sheet_sidebar: true,
            upgrades_window_x: 700,
            upgrades_window_y: 120,
            upgrades_window_width: 0,
            upgrades_window_height: 0,
            crafting_window_x: 640,
            crafting_window_y: 100,
            crafting_window_width: 0,
            crafting_window_height: 0,
            trader_window_x: 760,
            trader_window_y: 160,
            trader_window_width: 0,
            trader_window_height: 0,
            good_base_min: 10,
            market_favourites: Vec::new(),
            alert_move_pct: 15,
            pob_import_minutes: 15,
            pob_skill: String::new(),
            pob_patches_off: Vec::new(),
            market_hotkey: String::new(),
            ask_hotkey: String::new(),
            campaign_hotkey: String::new(),
            checkup_hotkey: String::new(),
            road_hotkey: String::new(),
            sheet_hotkey: String::new(),
            calcs_hotkey: String::new(),
            rotation_hotkey: String::new(),
            pob_config_hotkey: String::new(),
            skills_hotkey: String::new(),
            items_hotkey: String::new(),
            pob_tree_hotkey: String::new(),
            build_hotkey: String::new(),
            optimizer_hotkey: String::new(),
            trader_hotkey: String::new(),
            craft_hotkey: String::new(),
            loot_filter_hotkey: String::new(),
            settings_hotkey: String::new(),
            passives_rank: String::new(),
            passives_rotation: String::new(),
            build_history_damage: String::new(),
            campaign_hide_done: false,
            omen_reminders: true,
            death_pictures: true,
            recap_hotkey: "F8".into(),
            trader_weights: "FullDPS:1, TotalEHP:0.5".into(),
            trader_listings: crate::trader::DEFAULT_LISTINGS as u32,
            trader_uniques: true,
            ask_cheaper: false,
            upgrade_watch: false,
            upgrade_budget: String::new(),
            upgrade_least: crate::upgrade_watch::DEFAULT_LEAST,
            upgrade_skip: Vec::new(),
            flip_watch: false,
            flip_spend: String::new(),
            flip_profit: "1 divine".into(),
            craft_budget: "1 divine".into(),
            long_search_while_playing: false,
            trader_required: String::new(),
            auto_update: true,
        }
    }
}

/// Which listings a trade search asks for (`query.status.option`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListingStatus {
    /// Instant buyout through merchant tabs; falls back to `available` on few results.
    #[default]
    Securable,
    Available,
    Online,
    Any,
}

/// The sizes `ui_scale_pct` may be, in percent.
pub const UI_SCALE_PCT: std::ops::RangeInclusive<u32> = 50..=300;

/// Lines longer than this aren't lined up with the others' comments.
const ALIGN_UP_TO: usize = 40;

/// Keys an older version wrote, read without a word and dropped on the next
/// save: `overlay_timeout_secs` (the panel now closes only by its x); the
/// Market and Campaign buttons' (one menu button since: see [`MOVED`]).
const RETIRED: &[&str] = &[
    "overlay_timeout_secs",
    "market_button",
    "campaign_button",
    "market_x",
    "market_y",
    "campaign_x",
    "campaign_y",
    // The Support gems window, then a tab of the build optimizer's, which
    // Ches had taken out (2026-12-24): the optimizer tries the gems itself.
    "gems_rank",
    "gems_hotkey",
    "gems_window_x",
    "gems_window_y",
    "gems_window_width",
    "gems_window_height",
    // The Next passives window, now beside the passive tree.
    "passives_hotkey",
    "passives_window_x",
    "passives_window_y",
    "passives_window_width",
    "passives_window_height",
    // The game's tree key no longer opens a window (Ches, 2026-12-17).
    "passive_tree_key",
    // Another Path of Building to run, a character to import instead of
    // the one being played, and a build file or folder to use instead of
    // theirs (Ches, 2026-12-23: none needs to exist). The app runs its own
    // copy of PoB and follows the character played; whoever had set one
    // gets that too, with nothing to do. A build named is left as it is.
    "pob_dir",
    "pob_character",
    "pob_build",
];

/// Retired keys whose value a new key takes when the file has no value of
/// its own for it: the menu button sits where the Market button was.
const MOVED: &[(&str, &str)] = &[("market_x", "menu_x"), ("market_y", "menu_y")];

/// The comment written beside each key in the config file, in file order.
/// Every serialized key has exactly one row (a test holds them together).
const KEYS: &[(&str, &str)] = &[
    ("contact_email", "required; sent in User-Agent"),
    ("league", "empty = first non-Standard trade league"),
    ("hotkey", ""),
    ("window_title", ""),
    ("restore_clipboard", ""),
    (
        "price_copied_items",
        "price items copied in the game (the market's copy button, Ctrl+C)",
    ),
    ("stat_range_pct", ""),
    ("listing_status", "securable | available | online | any"),
    ("match_base_type", ""),
    (
        "quick_mods",
        "search rares by their 4 most valuable mods; false = all mods",
    ),
    ("display_currency", ""),
    (
        "game_dir",
        "empty = find the Steam install (for currency icons)",
    ),
    (
        "collapse_listings",
        "one listing a seller; false shows repeats",
    ),
    (
        "wait_for_search",
        "rare/magic items and most gems wait for Search",
    ),
    (
        "menu_button",
        "the menu button: Market, Campaign, Trader, Settings...",
    ),
    (
        "game_look",
        "the game's fonts and tooltip frames (from its files)",
    ),
    (
        "ui_scale_pct",
        "how big the app is drawn, 50 to 300 percent",
    ),
    ("menu_x", "where the menu button is; drag it to move it"),
    ("menu_y", ""),
    (
        "boss_timer_button",
        "the boss timer's hourglass over the game (true/false)",
    ),
    ("boss_timer_x", "where it is; drag it to move it"),
    ("boss_timer_y", ""),
    (
        "boss_timer_auto",
        "starts and stops the boss timer by the boss's health bar on the screen (true/false)",
    ),
    (
        "boss_timer_hotkey",
        "starts and stops the boss timer (e.g. F6); empty = none",
    ),
    (
        "panel_x",
        "where the price panel opens (pixels); drag its title to move it",
    ),
    ("panel_y", ""),
    (
        "market_window_x",
        "where Market at a glance opens (pixels); move it to change",
    ),
    ("market_window_y", ""),
    (
        "market_window_width",
        "its size (pixels; 0 = its own); resize it to change",
    ),
    ("market_window_height", ""),
    (
        "checkup_window_x",
        "where the Check-up window opens (pixels); move it to change",
    ),
    ("checkup_window_y", ""),
    (
        "checkup_window_width",
        "its size (pixels; 0 = its own); resize it to change",
    ),
    ("checkup_window_height", ""),
    (
        "shop_account",
        "whose shop the Market's My shop tab shows, like Name#1234; empty = the account signed in to GGG",
    ),
    (
        "road_window_x",
        "where the Progress window opens (pixels); move it to change",
    ),
    ("road_window_y", ""),
    (
        "road_window_width",
        "its size (pixels; 0 = its own); resize it to change",
    ),
    ("road_window_height", ""),
    (
        "sheet_window_x",
        "where the Character window opens (pixels); move it to change",
    ),
    ("sheet_window_y", ""),
    (
        "sheet_window_width",
        "its size (pixels; 0 = its own); resize it to change",
    ),
    ("sheet_window_height", ""),
    (
        "calcs_window_x",
        "where the Calcs window opens (pixels); move it to change",
    ),
    ("calcs_window_y", ""),
    (
        "calcs_window_width",
        "its size (pixels; 0 = its own); resize it to change",
    ),
    ("calcs_window_height", ""),
    (
        "rotation_window_x",
        "where the Skill rotation window opens (pixels); move it to change",
    ),
    ("rotation_window_y", ""),
    (
        "rotation_window_width",
        "its size (pixels; 0 = its own); resize it to change",
    ),
    ("rotation_window_height", ""),
    (
        "pob_config_window_x",
        "where the Configuration window opens (pixels); move it to change",
    ),
    ("pob_config_window_y", ""),
    (
        "pob_config_window_width",
        "its size (pixels; 0 = its own); resize it to change",
    ),
    ("pob_config_window_height", ""),
    (
        "skills_window_x",
        "where the Skills window opens (pixels); move it to change",
    ),
    ("skills_window_y", ""),
    (
        "skills_window_width",
        "its size (pixels; 0 = its own); resize it to change",
    ),
    ("skills_window_height", ""),
    (
        "items_window_x",
        "where the Items window opens (pixels); move it to change",
    ),
    ("items_window_y", ""),
    (
        "items_window_width",
        "its size (pixels; 0 = its own); resize it to change",
    ),
    ("items_window_height", ""),
    (
        "pob_tree_window_x",
        "where the passive tree window opens (pixels); move it to change",
    ),
    ("pob_tree_window_y", ""),
    (
        "pob_tree_window_width",
        "its size (pixels; 0 = its own); resize it to change",
    ),
    ("pob_tree_window_height", ""),
    (
        "build_window_x",
        "where the Build window opens (pixels); move it to change",
    ),
    ("build_window_y", ""),
    (
        "build_window_width",
        "its size (pixels; 0 = its own); resize it to change",
    ),
    ("build_window_height", ""),
    (
        "optimizer_window_x",
        "where the build optimizer's window opens (pixels); move it to change",
    ),
    ("optimizer_window_y", ""),
    (
        "optimizer_window_width",
        "its size (pixels; 0 = its own); resize it to change",
    ),
    ("optimizer_window_height", ""),
    (
        "settings_window_x",
        "where the Settings window opens (pixels); move it to change",
    ),
    ("settings_window_y", ""),
    (
        "settings_window_width",
        "its size (pixels; 0 = its own); resize it to change",
    ),
    ("settings_window_height", ""),
    (
        "character_window_x",
        "where the My character window opens (pixels); move it to change",
    ),
    ("character_window_y", ""),
    (
        "character_window_width",
        "its size (pixels; 0 = its own); resize it to change",
    ),
    ("character_window_height", ""),
    (
        "sheet_sidebar",
        "show the character's sheet (its stats) beside My character's tabs",
    ),
    (
        "upgrades_window_x",
        "where the Upgrades window opens (pixels); move it to change",
    ),
    ("upgrades_window_y", ""),
    (
        "upgrades_window_width",
        "its size (pixels; 0 = its own); resize it to change",
    ),
    ("upgrades_window_height", ""),
    (
        "crafting_window_x",
        "where the Crafting window opens (pixels); move it to change",
    ),
    ("crafting_window_y", ""),
    (
        "crafting_window_width",
        "its size (pixels; 0 = its own); resize it to change",
    ),
    ("crafting_window_height", ""),
    (
        "trader_window_x",
        "where Trade for items opens in a window of its own (pixels); move it to change",
    ),
    ("trader_window_y", ""),
    (
        "trader_window_width",
        "its size (pixels; 0 = its own); resize it to change",
    ),
    ("trader_window_height", ""),
    (
        "market_favourites",
        "starred in Market at a glance (click a star there)",
    ),
    (
        "alert_move_pct",
        "percent a favourite must move to be flagged; 0 = off",
    ),
    (
        "good_base_min",
        "exalted; a base worth this is called a good base",
    ),
    (
        "pob_import_minutes",
        "import the character this often (signed in); 0 = by hand",
    ),
    (
        "pob_skill",
        "skill PoB's DPS is for (pick it on the panel); empty = the build's",
    ),
    (
        "pob_patches_off",
        "the app's PoB patches turned off (tick them in the Configuration window)",
    ),
    (
        "market_hotkey",
        "opens/closes Market at a glance (e.g. Ctrl+M); empty = none",
    ),
    ("ask_hotkey", "the Ask Claude window"),
    ("loot_filter_hotkey", "the Loot filter window"),
    ("campaign_hotkey", "the campaign tracker"),
    ("checkup_hotkey", "the Check-up window"),
    ("road_hotkey", "the Road to 100 (in Progress)"),
    ("sheet_hotkey", "the Character window (PoB)"),
    ("calcs_hotkey", "the Calcs window (PoB)"),
    ("rotation_hotkey", "the Skill rotation window (PoB)"),
    ("pob_config_hotkey", "the Configuration window (PoB)"),
    ("skills_hotkey", "the Skills window (PoB)"),
    ("items_hotkey", "the Items window (PoB)"),
    ("pob_tree_hotkey", "the passive tree window (PoB)"),
    ("build_hotkey", "the Build window (PoB: notes, code, share)"),
    ("optimizer_hotkey", "the build optimizer (PoB)"),
    ("trader_hotkey", "Trade for items (PoB)"),
    ("craft_hotkey", "the crafting simulator"),
    ("settings_hotkey", "the Settings"),
    (
        "passives_rank",
        "what Next passives (beside the tree) ranks by (pick it there); empty = both",
    ),
    (
        "passives_rotation",
        "the skill rotation Next passives ranks by, by name (pick it there); empty = the Skill rotation window's",
    ),
    (
        "build_history_damage",
        "the skill rotation the build history's damage is of, by name (pick it there), or main skill; empty = a boss rotation",
    ),
    (
        "campaign_hide_done",
        "the Campaign window's Hide done box (tick it there)",
    ),
    (
        "omen_reminders",
        "remind on screen when no Omen of Amelioration is active (true/false); the Road to 100's box sets it",
    ),
    (
        "death_pictures",
        "after a death, ask for a picture of the game's Death Summary (true/false); the Death journal's box sets it",
    ),
    (
        "recap_hotkey",
        "the key that takes it, held only while asked for; empty = only the note's button",
    ),
    (
        "trader_weights",
        "what the Trader's searches weigh (PoB's stats, 0 to 1)",
    ),
    (
        "trader_listings",
        "listings the Trader fetches for a slot (1-100)",
    ),
    (
        "trader_uniques",
        "the Trader looks for uniques that help too (tick it in its window)",
    ),
    (
        "ask_cheaper",
        "Ask Claude uses the cheaper Claude (pick it in its window)",
    ),
    (
        "upgrade_watch",
        "look for upgrades within the budget now and then (tick it in the Trader)",
    ),
    (
        "upgrade_budget",
        "the most one upgrade may cost, such as \"3 divine\" (set in the Trader)",
    ),
    (
        "upgrade_least",
        "the least an upgrade must gain, in percent (1-100)",
    ),
    (
        "upgrade_skip",
        "slots not looked at for upgrades (untick them in the Trader)",
    ),
    (
        "flip_watch",
        "look now and then for items sold under what others ask (tick it in the Market's Flips tab)",
    ),
    (
        "flip_spend",
        "the most one item to sell on may cost, such as \"5 divine\" (set in the Flips tab)",
    ),
    (
        "flip_profit",
        "the least a flip must make, such as \"1 divine\" (set in the Flips tab)",
    ),
    (
        "craft_budget",
        "the most to spend on crafting one item, such as \"1 divine\" (set in the Crafting window)",
    ),
    (
        "long_search_while_playing",
        "long searches go on while the game is in front, not pause",
    ),
    (
        "trader_required",
        "mods every Trader search must have (set in its window)",
    ),
    ("auto_update", "install new releases from GitHub by itself"),
    (
        "waystone_avoid",
        "waystone mods marked red (click a mark in the panel)",
    ),
    ("waystone_want", "waystone mods marked green"),
];

/// A config that can't be read or used.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("config is not valid TOML: {0}")]
    Syntax(String),
    #[error("{key}: {problem}")]
    Invalid { key: &'static str, problem: String },
}

/// A config read from text, with the keys it held that no setting answers to
/// (kept out of the config, reported so a typo doesn't pass silently).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    pub config: Config,
    pub unknown_keys: Vec<String>,
}

impl Config {
    /// Reads a config from TOML text. Missing keys take their defaults.
    pub fn from_toml(text: &str) -> Result<Parsed, ConfigError> {
        let mut table: toml::Table =
            toml::from_str(text).map_err(|e| ConfigError::Syntax(e.message().to_owned()))?;
        for (old, new) in MOVED {
            if !table.contains_key(*new)
                && let Some(value) = table.get(*old).cloned()
            {
                table.insert((*new).to_owned(), value);
            }
        }
        // Both buttons hidden: the menu button that replaced them too.
        if !table.contains_key("menu_button")
            && ["market_button", "campaign_button"]
                .iter()
                .all(|k| table.get(*k).and_then(toml::Value::as_bool) == Some(false))
        {
            table.insert("menu_button".to_owned(), toml::Value::Boolean(false));
        }
        let unknown_keys = table
            .keys()
            .filter(|k| !KEYS.iter().any(|(key, _)| key == k) && !RETIRED.contains(&k.as_str()))
            .cloned()
            .collect();
        let config: Config = table.clone().try_into().map_err(|e: toml::de::Error| {
            // Serde's message doesn't name the key ("invalid type: string,
            // expected u32"): the key that fails alone is the one.
            let culprit = KEYS.iter().map(|(key, _)| *key).find(|key| {
                table.get(*key).is_some_and(|value| {
                    let alone = toml::Table::from_iter([((*key).to_owned(), value.clone())]);
                    alone.try_into::<Config>().is_err()
                })
            });
            match culprit {
                Some(key) => ConfigError::Invalid {
                    key,
                    problem: e.message().to_owned(),
                },
                None => ConfigError::Syntax(e.message().to_owned()),
            }
        })?;
        config.validate()?;
        Ok(Parsed {
            config,
            unknown_keys,
        })
    }

    /// This config with some keys set from TOML text (`key = value` lines),
    /// checked as a whole file would be.
    pub fn with_toml(&self, text: &str) -> Result<Parsed, ConfigError> {
        let mut table = toml::Table::try_from(self).expect("a Config always serializes");
        let changes: toml::Table =
            toml::from_str(text).map_err(|e| ConfigError::Syntax(e.message().to_owned()))?;
        table.extend(changes);
        let text = toml::to_string(&table).expect("a table always serializes");
        Config::from_toml(&text)
    }

    /// `after`'s changes from `before`, made to `on_disk`: the keys this
    /// program changed take its values, every other key keeps what the file
    /// holds (it may have been edited by hand since the program read it).
    pub fn merged(before: &Config, after: &Config, on_disk: &Config) -> Config {
        let table = |c: &Config| toml::Table::try_from(c).expect("a Config always serializes");
        let (before, wanted) = (table(before), table(after));
        let mut out = table(on_disk);
        for (key, value) in &wanted {
            if before.get(key) != Some(value) {
                out.insert(key.clone(), value.clone());
            }
        }
        // A key this program cleared (an option set to none) goes too.
        for key in before.keys().filter(|k| !wanted.contains_key(*k)) {
            out.remove(key);
        }
        toml::Value::Table(out)
            .try_into()
            .unwrap_or_else(|_| after.clone())
    }

    /// The config as the file's text: one `key = value` line each, in [`KEYS`]
    /// order, with its comment.
    pub fn to_toml(&self) -> String {
        let table = toml::Table::try_from(self).expect("a Config always serializes");
        let lines: Vec<(String, &str)> = KEYS
            .iter()
            .map(|(key, comment)| {
                let value = table
                    .get(*key)
                    .unwrap_or_else(|| panic!("{key} not serialized"));
                (format!("{key} = {value}"), *comment)
            })
            .collect();
        // Comments line up, except after a long line (a list), which would
        // push them all far right.
        let width = lines
            .iter()
            .map(|(l, _)| l.len())
            .filter(|&n| n <= ALIGN_UP_TO)
            .max()
            .unwrap_or(0);
        let mut out = String::new();
        for ((line, comment), (key, _)) in lines.into_iter().zip(KEYS) {
            // A long list goes one item a line, its comment after `[`.
            if let Some(toml::Value::Array(items)) = table.get(*key)
                && line.len() > ALIGN_UP_TO
            {
                out.push_str(&format!("{key} = ["));
                if !comment.is_empty() {
                    out.push_str(&format!("  # {comment}"));
                }
                out.push('\n');
                for item in items {
                    out.push_str(&format!("    {item},\n"));
                }
                out.push_str("]\n");
                continue;
            }
            if comment.is_empty() {
                out.push_str(&line);
            } else {
                out.push_str(&format!("{line:<width$}  # {comment}"));
            }
            out.push('\n');
        }
        out
    }

    /// Checks the values a type alone can't hold to.
    pub fn validate(&self) -> Result<(), ConfigError> {
        let invalid = |key, problem: &str| {
            Err(ConfigError::Invalid {
                key,
                problem: problem.into(),
            })
        };
        if !self.contact_email.trim().is_empty() && !is_valid_contact(&self.contact_email) {
            return invalid(
                "contact_email",
                "must look like name@host, printable ASCII without spaces or parentheses",
            );
        }
        if self.hotkey.trim().is_empty() {
            return invalid("hotkey", "must not be empty");
        }
        if is_copy_keys(&self.hotkey) {
            // Windows fires a hotkey on injected keys too: the copy the app
            // sends would press the hotkey again, without end (rule 1).
            return invalid(
                "hotkey",
                "can't be Ctrl+Alt+C, the keys the app sends to copy the item",
            );
        }
        if self.window_title.trim().is_empty() {
            return invalid("window_title", "must not be empty");
        }
        if self.stat_range_pct > 100 {
            return invalid("stat_range_pct", "must be between 0 and 100");
        }
        if !(1..=crate::trader::MAX_LISTINGS as u32).contains(&self.trader_listings) {
            return invalid("trader_listings", "must be between 1 and 100");
        }
        if !(1..=100).contains(&self.upgrade_least) {
            return invalid("upgrade_least", "must be between 1 and 100");
        }
        for (key, text, may_be_unset) in [
            ("upgrade_budget", &self.upgrade_budget, true),
            ("flip_spend", &self.flip_spend, true),
            ("flip_profit", &self.flip_profit, false),
            ("craft_budget", &self.craft_budget, true),
        ] {
            if text.trim().is_empty() && may_be_unset {
                continue;
            }
            if crate::upgrade_watch::Budget::parse(text).is_none() {
                return invalid(
                    key,
                    "must be an amount and exalted, chaos or divine, such as \"3 divine\"",
                );
            }
        }
        if !UI_SCALE_PCT.contains(&self.ui_scale_pct) {
            return invalid("ui_scale_pct", "must be between 50 and 300");
        }
        if self.display_currency.trim().is_empty() {
            return invalid("display_currency", "must not be empty");
        }
        // One another key of the app holds isn't refused: F8 may be a
        // window's in a config older than this key. That one keeps it, and
        // the note has its button.
        if is_copy_keys(&self.recap_hotkey) {
            return invalid(
                "recap_hotkey",
                "can't be Ctrl+Alt+C, the keys the app sends to copy the item",
            );
        }
        let mut taken = vec![("hotkey", self.hotkey.as_str())];
        let timer = ("boss_timer_hotkey", self.boss_timer_hotkey.as_str());
        for (key, keys) in self.window_hotkeys().into_iter().chain([timer]) {
            if keys.trim().is_empty() {
                continue;
            }
            if is_copy_keys(keys) {
                return invalid(
                    key,
                    "can't be Ctrl+Alt+C, the keys the app sends to copy the item",
                );
            }
            if let Some((other, _)) = taken.iter().find(|(_, t)| same_keys(t, keys)) {
                let problem = if *other == "hotkey" {
                    format!("{keys} is already the price hotkey")
                } else {
                    format!("{keys} is already {other}")
                };
                return Err(ConfigError::Invalid { key, problem });
            }
            taken.push((key, keys));
        }
        Ok(())
    }

    /// The windows' hotkeys: each key's name and what it holds.
    pub fn window_hotkeys(&self) -> [(&'static str, &str); 18] {
        [
            ("market_hotkey", &self.market_hotkey),
            ("loot_filter_hotkey", &self.loot_filter_hotkey),
            ("campaign_hotkey", &self.campaign_hotkey),
            ("checkup_hotkey", &self.checkup_hotkey),
            ("road_hotkey", &self.road_hotkey),
            ("sheet_hotkey", &self.sheet_hotkey),
            ("calcs_hotkey", &self.calcs_hotkey),
            ("rotation_hotkey", &self.rotation_hotkey),
            ("pob_config_hotkey", &self.pob_config_hotkey),
            ("skills_hotkey", &self.skills_hotkey),
            ("items_hotkey", &self.items_hotkey),
            ("pob_tree_hotkey", &self.pob_tree_hotkey),
            ("build_hotkey", &self.build_hotkey),
            ("optimizer_hotkey", &self.optimizer_hotkey),
            ("trader_hotkey", &self.trader_hotkey),
            ("craft_hotkey", &self.craft_hotkey),
            ("ask_hotkey", &self.ask_hotkey),
            ("settings_hotkey", &self.settings_hotkey),
        ]
    }

    /// The contact email, if one is set and usable. Trade requests need it.
    pub fn contact(&self) -> Option<&str> {
        let email = self.contact_email.trim();
        is_valid_contact(email).then_some(email)
    }
}

/// Whether `email` can go in the User-Agent as a contact: `local@host`, visible
/// ASCII only, nothing that would break the header's parenthesised comment.
/// Whether a hotkey as written (`Ctrl+Alt+C`, `alt + control + KeyC`) is
/// the copy keys the app sends: exactly Ctrl and Alt, and C. Every
/// spelling global-hotkey (0.11, on Windows) reads as those, folded the way
/// it folds them (`to_uppercase`).
pub fn is_copy_keys(hotkey: &str) -> bool {
    let mut ctrl = false;
    let mut alt = false;
    let mut c = false;
    for part in hotkey.split('+').map(|p| p.trim().to_uppercase()) {
        match part.as_str() {
            "CTRL" | "CONTROL" | "COMMANDORCONTROL" | "COMMANDORCTRL" | "CMDORCTRL"
            | "CMDORCONTROL" => ctrl = true,
            "ALT" | "OPTION" => alt = true,
            "C" | "KEYC" => c = true,
            _ => return false,
        }
    }
    ctrl && alt && c
}

/// Whether two hotkeys as written are the same keys: the same parts in any
/// order and case, Ctrl and Control alike (`ctrl + m` is `Control+M`).
pub fn same_keys(a: &str, b: &str) -> bool {
    let parts = |text: &str| {
        let mut parts: Vec<String> =
            text.split('+')
                .map(|p| match p.trim().to_uppercase().as_str() {
                    "CONTROL" | "COMMANDORCONTROL" | "COMMANDORCTRL" | "CMDORCTRL"
                    | "CMDORCONTROL" => "CTRL".to_owned(),
                    "OPTION" => "ALT".to_owned(),
                    k => k
                        .strip_prefix("KEY")
                        .filter(|r| r.len() == 1)
                        .unwrap_or(k)
                        .to_owned(),
                })
                .collect();
        parts.sort();
        parts
    };
    parts(a) == parts(b)
}

pub fn is_valid_contact(email: &str) -> bool {
    let email = email.trim();
    let header_safe = email
        .bytes()
        .all(|b| b.is_ascii_graphic() && !matches!(b, b'(' | b')' | b'\\'));
    match email.split_once('@') {
        Some((local, host)) => {
            header_safe && !local.is_empty() && !host.is_empty() && !host.contains('@')
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_changed_and_checked_like_a_file() {
        let base = Config::default();
        let changed = base
            .with_toml("pob_skill = \"Viper Strike\"\nwindow_title = \"Other\"")
            .unwrap();
        assert_eq!(changed.config.pob_skill, "Viper Strike");
        assert_eq!(changed.config.window_title, "Other");
        assert_eq!(changed.config.league, base.league);
        assert!(changed.unknown_keys.is_empty());
        assert_eq!(
            base.with_toml("no_such_key = 1").unwrap().unknown_keys,
            ["no_such_key"]
        );
        assert!(base.with_toml("pob_skill = 3").is_err());
        assert!(base.with_toml("pob_skill = ").is_err());
    }

    #[test]
    fn keys_name_every_serialized_setting_once() {
        let table = toml::Table::try_from(Config::default()).unwrap();
        let mut serialized: Vec<&str> = table.keys().map(String::as_str).collect();
        let mut listed: Vec<&str> = KEYS.iter().map(|(k, _)| *k).collect();
        serialized.sort_unstable();
        listed.sort_unstable();
        assert_eq!(serialized, listed);
    }

    #[test]
    fn the_default_file_reads_back_as_the_default() {
        let text = Config::default().to_toml();
        assert!(text.starts_with("contact_email = \"\""), "{text}");
        assert!(
            text.contains("# securable | available | online | any"),
            "{text}"
        );
        let parsed = Config::from_toml(&text).unwrap();
        assert_eq!(parsed.config, Config::default());
        assert!(parsed.unknown_keys.is_empty());
    }

    #[test]
    fn a_changed_config_round_trips() {
        let config = Config {
            contact_email: "someone@example.com".into(),
            league: "Hardcore".into(),
            hotkey: "Ctrl+Shift+D".into(),
            window_title: "Path of Exile 2 (test)".into(),
            restore_clipboard: false,
            price_copied_items: false,
            stat_range_pct: 25,
            listing_status: ListingStatus::Online,
            match_base_type: true,
            quick_mods: false,
            display_currency: "divine".into(),
            game_dir: "D:/Games/Path of Exile 2".into(),
            collapse_listings: false,
            wait_for_search: false,
            boss_timer_button: false,
            boss_timer_x: 12,
            boss_timer_y: 34,
            boss_timer_auto: true,
            boss_timer_hotkey: "Ctrl+F12".into(),
            menu_button: false,
            game_look: false,
            ui_scale_pct: 150,
            waystone_avoid: vec!["Monsters are Armoured".into()],
            waystone_want: Vec::new(),
            menu_x: 900,
            menu_y: -30,
            panel_x: -1500,
            panel_y: 40,
            market_window_x: -1200,
            market_window_y: 300,
            market_window_width: 700,
            market_window_height: 900,
            checkup_window_x: 50,
            checkup_window_y: 70,
            checkup_window_width: 440,
            checkup_window_height: 640,
            shop_account: "Me#1234".into(),
            road_window_x: 45,
            road_window_y: 65,
            road_window_width: 390,
            road_window_height: 480,
            sheet_window_x: 40,
            sheet_window_y: 60,
            sheet_window_width: 360,
            sheet_window_height: 800,
            calcs_window_x: 60,
            calcs_window_y: 80,
            calcs_window_width: 560,
            calcs_window_height: 820,
            rotation_window_x: 70,
            rotation_window_y: 85,
            rotation_window_width: 640,
            rotation_window_height: 620,
            pob_config_window_x: 80,
            pob_config_window_y: 90,
            pob_config_window_width: 470,
            pob_config_window_height: 810,
            skills_window_x: 90,
            skills_window_y: 100,
            skills_window_width: 520,
            skills_window_height: 760,
            items_window_x: 100,
            items_window_y: 110,
            items_window_width: 560,
            items_window_height: 720,
            pob_tree_window_x: 120,
            pob_tree_window_y: 130,
            pob_tree_window_width: 900,
            pob_tree_window_height: 800,
            build_window_x: 130,
            build_window_y: 140,
            build_window_width: 520,
            build_window_height: 560,
            optimizer_window_x: 140,
            optimizer_window_y: 150,
            optimizer_window_width: 520,
            optimizer_window_height: 700,
            settings_window_x: 130,
            settings_window_y: 140,
            settings_window_width: 610,
            settings_window_height: 770,
            character_window_x: 140,
            character_window_y: 150,
            character_window_width: 1100,
            character_window_height: 850,
            sheet_sidebar: false,
            upgrades_window_x: 160,
            upgrades_window_y: 170,
            upgrades_window_width: 800,
            upgrades_window_height: 860,
            crafting_window_x: 165,
            crafting_window_y: 175,
            crafting_window_width: 990,
            crafting_window_height: 720,
            trader_window_x: 180,
            trader_window_y: 190,
            trader_window_width: 730,
            trader_window_height: 770,
            good_base_min: 25,
            market_favourites: vec!["Ritual:omen-of-light".into()],
            alert_move_pct: 0,
            pob_import_minutes: 0,
            pob_skill: "Fragmentation Rounds".into(),
            pob_patches_off: vec!["shade".into()],
            market_hotkey: "Ctrl+M".into(),
            ask_hotkey: "Ctrl+Shift+K".into(),
            campaign_hotkey: "Ctrl+Shift+C".into(),
            checkup_hotkey: "Ctrl+F8".into(),
            road_hotkey: "Ctrl+F9".into(),
            sheet_hotkey: "F6".into(),
            calcs_hotkey: "F5".into(),
            rotation_hotkey: "Ctrl+F5".into(),
            pob_config_hotkey: "F4".into(),
            skills_hotkey: "F3".into(),
            items_hotkey: "F2".into(),
            pob_tree_hotkey: "F1".into(),
            build_hotkey: "Ctrl+F1".into(),
            optimizer_hotkey: "Ctrl+F2".into(),
            trader_hotkey: "F8".into(),
            craft_hotkey: "F9".into(),
            loot_filter_hotkey: "F10".into(),
            settings_hotkey: "Ctrl+Shift+S".into(),
            passives_rank: "PoisonDPS".into(),
            passives_rotation: "Bossing".into(),
            build_history_damage: "main skill".into(),
            campaign_hide_done: true,
            omen_reminders: false,
            death_pictures: false,
            recap_hotkey: "Ctrl+F11".into(),
            trader_weights: "Life:1".into(),
            trader_listings: 40,
            trader_uniques: false,
            ask_cheaper: true,
            upgrade_watch: true,
            upgrade_budget: "3 divine".into(),
            upgrade_least: 8,
            upgrade_skip: vec!["Ring 1".into()],
            flip_watch: true,
            flip_spend: "5 divine".into(),
            flip_profit: "150 exalted".into(),
            craft_budget: "2 divine".into(),
            long_search_while_playing: true,
            trader_required: r#"[{"id":"pseudo.pseudo_total_dexterity","text":"+# total to Dexterity","min":10.0}]"#.into(),
            auto_update: false,
        };
        assert_eq!(Config::from_toml(&config.to_toml()).unwrap().config, config);
    }

    #[test]
    fn the_spec_s_example_file_reads_as_the_default() {
        let spec = r#"
contact_email = ""            # required; sent in User-Agent
league = ""                   # empty = first non-Standard trade league
hotkey = "Ctrl+D"
window_title = "Path of Exile 2"
restore_clipboard = true
stat_range_pct = 10
listing_status = "securable"  # securable | available | online | any
match_base_type = false
display_currency = "exalted"
overlay_timeout_secs = 8
"#;
        assert_eq!(Config::from_toml(spec).unwrap().config, Config::default());
    }

    #[test]
    fn a_retired_key_is_read_without_a_word() {
        let parsed = Config::from_toml("overlay_timeout_secs = 8\n").unwrap();
        assert_eq!(parsed.config, Config::default());
        assert!(parsed.unknown_keys.is_empty());
        assert!(!parsed.config.to_toml().contains("overlay_timeout_secs"));
    }

    /// Whoever had named a PoB folder, a character or a build goes back to
    /// the app's own copy and the character being played, without a word (Ches,
    /// 2026-12-23); the rest of their file stays.
    #[test]
    fn a_pob_folder_character_and_build_once_set_are_let_go() {
        let parsed = Config::from_toml(
            "pob_dir = \"D:/PoB\"\npob_character = \"Alpha\"\npob_build = \"D:/b.xml\"\nleague = \"Standard\"\n",
        )
        .unwrap();
        let expected = Config {
            league: "Standard".into(),
            ..Config::default()
        };
        assert_eq!(parsed.config, expected);
        assert!(parsed.unknown_keys.is_empty());
        let saved = parsed.config.to_toml();
        for key in ["pob_dir", "pob_character", "pob_build"] {
            assert!(!saved.contains(key), "{key}");
        }
    }

    #[test]
    fn a_window_hotkey_must_not_clash() {
        let ok = Config {
            market_hotkey: "Ctrl+M".into(),
            skills_hotkey: "Ctrl+Shift+G".into(),
            ..Config::default()
        };
        assert_eq!(ok.validate(), Ok(()));
        let price = Config {
            craft_hotkey: "d + ctrl".into(),
            ..Config::default()
        };
        assert!(
            matches!(price.validate(), Err(ConfigError::Invalid { key: "craft_hotkey", ref problem }) if problem.contains("already the price hotkey")),
            "{:?}",
            price.validate()
        );
        let twice = Config {
            market_hotkey: "Ctrl+M".into(),
            settings_hotkey: "control+KeyM".into(),
            ..Config::default()
        };
        assert!(matches!(
            twice.validate(),
            Err(ConfigError::Invalid {
                key: "settings_hotkey",
                ..
            })
        ));
        let copy = Config {
            trader_hotkey: "Ctrl+Alt+C".into(),
            ..Config::default()
        };
        assert!(copy.validate().is_err());
        assert!(same_keys("Ctrl+Shift+M", "shift + control + KeyM"));
        assert!(!same_keys("Ctrl+M", "Ctrl+Shift+M"));
    }

    #[test]
    fn the_menu_button_takes_the_market_button_s_place() {
        let old = "market_button = true\ncampaign_button = false\nmarket_x = -900\nmarket_y = 300\ncampaign_x = 5\ncampaign_y = 6\n";
        let parsed = Config::from_toml(old).unwrap();
        assert!(parsed.unknown_keys.is_empty(), "{:?}", parsed.unknown_keys);
        let c = &parsed.config;
        assert_eq!((c.menu_x, c.menu_y, c.menu_button), (-900, 300, true));
        let saved = c.to_toml();
        for gone in ["market_button", "campaign_x", "market_x"] {
            assert!(!saved.contains(gone), "{gone} in\n{saved}");
        }
        // The new keys win once there.
        let both = Config::from_toml("market_x = 1\nmenu_x = 2\n").unwrap();
        assert_eq!(both.config.menu_x, 2);
        // Both old buttons hidden: so is the menu button; one hidden isn't.
        let hidden = "market_button = false\ncampaign_button = false\n";
        assert!(!Config::from_toml(hidden).unwrap().config.menu_button);
        let one = "market_button = false\n";
        assert!(Config::from_toml(one).unwrap().config.menu_button);
    }

    #[test]
    fn missing_keys_take_defaults_and_unknown_keys_are_reported() {
        let parsed = Config::from_toml("league = \"Standard\"\nhotkye = \"Ctrl+F\"\n").unwrap();
        assert_eq!(
            parsed.config,
            Config {
                league: "Standard".into(),
                ..Config::default()
            }
        );
        assert_eq!(parsed.unknown_keys, ["hotkye"]);
    }

    #[test]
    fn a_value_of_the_wrong_kind_names_its_key() {
        let e =
            Config::from_toml("league = \"Standard\"\nalert_move_pct = \"lots\"\n").unwrap_err();
        assert!(
            matches!(
                &e,
                ConfigError::Invalid {
                    key: "alert_move_pct",
                    ..
                }
            ),
            "{e}"
        );
        assert!(e.to_string().starts_with("alert_move_pct: "), "{e}");
    }

    #[test]
    fn a_save_keeps_keys_edited_by_hand_meanwhile() {
        let before = Config::default();
        // The app moved the menu button...
        let after = Config {
            menu_x: 300,
            ..before.clone()
        };
        // ...while the file got a league by hand.
        let on_disk = Config {
            league: "Standard".into(),
            ..before.clone()
        };
        let saved = Config::merged(&before, &after, &on_disk);
        assert_eq!(saved.menu_x, 300, "the app's change");
        assert_eq!(saved.league, "Standard", "the hand edit");
        // A key both changed: the app's value.
        let both = Config {
            league: "Hardcore".into(),
            ..before.clone()
        };
        assert_eq!(Config::merged(&before, &both, &on_disk).league, "Hardcore");
    }

    #[test]
    fn the_copy_keys_are_refused_as_the_hotkey() {
        // Every spelling global-hotkey 0.11 reads as Ctrl, Alt and C, in its
        // own case folding (`to_uppercase`: a dotless "ı" is an I to it).
        for copy in [
            "Ctrl+Alt+C",
            "alt + control + KeyC",
            "CmdOrCtrl+Option+c",
            "CommandOrCtrl+Alt+C",
            "CmdOrControl+Alt+C",
            "Alt+CmdOrControl+KeyC",
            "Ctrl+CommandOrCtrl+Option+c",
            "Ctrl+Opt\u{131}on+C",
        ] {
            assert!(is_copy_keys(copy), "{copy}");
            let toml = format!("hotkey = \"{copy}\"\n");
            assert!(
                matches!(
                    Config::from_toml(&toml),
                    Err(ConfigError::Invalid { key: "hotkey", .. })
                ),
                "{copy}"
            );
        }
        for other in ["Ctrl+D", "Ctrl+Shift+Alt+C", "Alt+C", "Ctrl+C"] {
            assert!(!is_copy_keys(other), "{other}");
        }
    }

    #[test]
    fn bad_values_are_refused_by_key() {
        let err = |text: &str| Config::from_toml(text).unwrap_err();
        assert!(matches!(
            err("stat_range_pct = 101"),
            ConfigError::Invalid {
                key: "stat_range_pct",
                ..
            }
        ));
        assert!(matches!(
            err("contact_email = \"no at sign\""),
            ConfigError::Invalid {
                key: "contact_email",
                ..
            }
        ));
        // Values of the wrong kind name their key too.
        assert!(matches!(
            err("listing_status = \"cheap\""),
            ConfigError::Invalid {
                key: "listing_status",
                ..
            }
        ));
        assert!(matches!(
            err("stat_range_pct = -1"),
            ConfigError::Invalid {
                key: "stat_range_pct",
                ..
            }
        ));
        for pct in [
            "ui_scale_pct = 49",
            "ui_scale_pct = 301",
            "ui_scale_pct = 0",
        ] {
            assert!(
                matches!(
                    err(pct),
                    ConfigError::Invalid {
                        key: "ui_scale_pct",
                        ..
                    }
                ),
                "{pct}"
            );
        }
        for pct in [50, 100, 300] {
            let text = format!("ui_scale_pct = {pct}");
            assert_eq!(Config::from_toml(&text).unwrap().config.ui_scale_pct, pct);
        }
        assert!(matches!(err("not toml at all"), ConfigError::Syntax(_)));
    }

    #[test]
    fn contacts() {
        assert!(is_valid_contact("me@example.com"));
        assert!(is_valid_contact("  me+poe@mail.example.org "));
        for bad in [
            "",
            "me",
            "@example.com",
            "me@",
            "me@a@b",
            "me @example.com",
            "me@ex(ample).com",
            "mé@example.com",
        ] {
            assert!(!is_valid_contact(bad), "{bad:?} accepted");
        }
        assert_eq!(Config::default().contact(), None);
        let config = Config {
            contact_email: " me@example.com ".into(),
            ..Config::default()
        };
        assert_eq!(config.contact(), Some("me@example.com"));
    }
}
