//! The build optimizer: Path of Building (in the `pob-calc` helper)
//! searches the main skill's support gems, its uniques for each slot and
//! the passive tree for the changes that give the most of one goal (the
//! skill's damage, defence, both, or one of PoB's stats such as Poison
//! DPS), keeping attribute requirements met, resistances where they were
//! and, when asked, a share of the other side. Each step takes the change
//! that gains most; the build is left as it was, and the answer is the
//! changes in order, each as the edit that makes it (put in the plan).
//!
//! This module holds the pure parts: what is asked, the answer, and how
//! its numbers read.

use std::borrow::Cow;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ninja::{ExchangeOverview, ItemOverview};
use crate::pob::{CalcBuild, CalcLine, Change, Edits, dps_number, thousands};
use crate::price::{BIG_CURRENCY, Money, Rates};
use crate::trader::StatChoice;

/// What to search for, and what to search.
fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// Where the window's DPS to EHP slider starts, in percent of DPS, for a
/// build it was never moved on. Not full DPS: the slider replaced the
/// "keep at least 90% of your EHP" rule (Ches, 2026-12-24: it "replaces
/// any other sort of weights like that"), and without that floor a search
/// at full DPS sells all the EHP it can. At 75, 1% more DPS counts as much
/// as 3% more EHP: damage first, but no longer blind to dying.
pub const BALANCE_START: u32 = 75;

/// The seconds of life got back that count as EHP when "Look for life
/// regen too" is first ticked. Ches's bosses die within about 10 (said on
/// 2026-12-25), and it's about as long as a pack holds anyone.
pub const RECOVERY_START: f64 = 10.0;

/// What those seconds may be set to. Past a minute nearly any regeneration
/// outweighs all the EHP there is.
pub const RECOVERY_RANGE: (f64, f64) = (1.0, 60.0);

/// What [`balance_label`] adds for life recovery, before the seconds: the
/// goal's own name is read back from the label without it.
pub(crate) const RECOVERY_LABEL: &str = ", life regen over ";

/// A search's goal with the DPS to EHP slider's place in it ("Poison DPS
/// 75%, EHP 25%"): a long search's finds are shown under it, and two
/// searches that differ only by the slider are told apart by it.
pub fn balance_label(goal_label: &str, ask: &OptimizeRequest) -> String {
    let dps = (ask.dps_share() * 100.0).round() as u32;
    let mut label = match dps {
        100.. => goal_label.to_owned(),
        // The goal still names what the DPS shown beside it is.
        0 => format!("EHP only ({goal_label} not counted)"),
        _ => format!("{goal_label} {dps}%, EHP {}%", 100 - dps),
    };
    if let Some(seconds) = ask.recovery_counted() {
        label.push_str(&format!("{RECOVERY_LABEL}{seconds:.0} s"));
    }
    label
}

/// What the slider's place means, in words: how much of one side makes up
/// for the other. `dps` is its place in percent, `label` the goal's name.
pub fn balance_words(dps: u32, label: &str) -> String {
    // 1, 1.5, 3, 19: one decimal, and none where there's nothing in it.
    let times = |a: u32, b: u32| {
        let t = format!("{:.1}", f64::from(a) / f64::from(b));
        t.strip_suffix(".0").map(str::to_owned).unwrap_or(t)
    };
    match dps {
        100.. => format!("Only {label} counts: EHP is given up for any of it."),
        0 => format!("Only EHP counts: {label} is given up for any of it."),
        50 => format!("1% more {label} counts the same as 1% more EHP."),
        51.. => format!(
            "1% more {label} counts as much as {}% more EHP.",
            times(dps, 100 - dps)
        ),
        _ => format!(
            "1% more EHP counts as much as {}% more {label}.",
            times(100 - dps, dps)
        ),
    }
}

/// In [`OptimizeRequest::slot_kinds`]: any kind PoB lets the slot hold.
pub const ANY_KIND: &str = "any";

/// The kinds a weapon slot can be locked to, as PoB up to 0.27 named its base
/// types: what the window offers. One-handed weapons first (main hand or
/// a second one), then off-hand only, then two-handed. PoB 0.28 split
/// Shield and Staff up; the names stay, as saved requests hold them, and
/// the driver (`hands.type`) puts PoB's new types under them.
pub const WEAPON_KINDS: &[&str] = &[
    "Dagger",
    "Claw",
    "One Hand Sword",
    "One Hand Axe",
    "One Hand Mace",
    "Sceptre",
    "Spear",
    "Flail",
    "Wand",
    "Shield",
    "Focus",
    "Quiver",
    "Bow",
    "Crossbow",
    "Staff",
    "Two Hand Sword",
    "Two Hand Axe",
    "Two Hand Mace",
    "Talisman",
    "Trap",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OptimizeRequest {
    /// `damage`, `defence`, `both`, or one of PoB's power stats by its id
    /// (`PoisonDPS`, `Armour`...).
    pub goal: String,
    /// The skill the goal's number is of, by its name in the build. A long
    /// search is one skill's: without this, the same goal asked for
    /// another skill went on in the first one's file, its finds ranked
    /// against numbers of a different skill (2026-12-24). None: the config's
    /// skill, as for a search kept from before this, and for the rotation
    /// goal, whose number is the rotation's whatever skill is picked.
    /// Written only when set, as `deep_passives` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    pub gems: bool,
    pub items: bool,
    /// Rare items for each slot: bought on the trade site, or made from
    /// the base's own mods (see [`RareSource`]).
    #[serde(default = "yes")]
    pub rares: bool,
    /// Where the rares come from. Bought by default: Ches found crafting
    /// one slow (7 minutes for a dagger) and its picks not things one can
    /// buy; the crafted way stays as a choice (Ches asked to keep it).
    #[serde(default)]
    pub rares_from: RareSource,
    /// The trade site's id of the currency `prices` and `budget` are in
    /// (`exalted`): a bought rare's search asks for listings up to the
    /// budget, and each listing's price is put in it. Empty: none known.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub currency: String,
    /// The listings a bought rare's search asks for, as the trade site
    /// names a status (`securable`: instant buyout). Empty: `securable`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub trade_status: String,
    /// Anoints on the build's amulet (the game's recipes).
    #[serde(default = "yes")]
    pub anoints: bool,
    /// PoB's unique jewels in the tree's jewel sockets, and the build's own
    /// radius jewels moved to where they give most. Sockets the tree hasn't
    /// allocated are tried by the passives' spending (they cost points), so
    /// only with `passives` too.
    #[serde(default = "yes")]
    pub jewels: bool,
    /// Runes, soul cores and idols in the sockets of the build's items.
    #[serde(default = "yes")]
    pub socketables: bool,
    /// PoB's unique flasks and charms in their slots, counted as kept up.
    #[serde(default = "yes")]
    pub flasks: bool,
    pub passives: bool,
    /// Passive points to spend.
    pub points: u32,
    /// Allocated passives it may refund to spend elsewhere.
    pub respec: u32,
    /// The long search looks for whole passive trees too (driver.lua's
    /// `deep_trees`): branches given up for ones further off, passives
    /// that only pay off together. Ches asked for it on 2026-12-23. On
    /// unless turned off (it takes minutes to an hour before the
    /// combinations of uniques start); the optimizer window's own search
    /// doesn't use it. Written only when off, so a long search kept from
    /// before it existed is still the same search (its file is named by
    /// its set-up) and goes on, with it.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub deep_passives: bool,
    /// The share of the other side kept (EHP for a damage goal, damage
    /// for a defence goal), from 0 (no matter) to 1.
    pub keep: f64,
    /// Elemental and chaos resistances may not drop.
    pub keep_resists: bool,
    /// Movement speed may not drop.
    #[serde(default = "yes")]
    pub keep_speed: bool,
    /// Mana while attacking nonstop: if it keeps up it must still, and
    /// if not the pool may not run dry sooner.
    #[serde(default = "yes")]
    pub keep_mana: bool,
    /// Enemy hits may not stun more easily (the stun threshold against
    /// what a hit deals after armour, and the chance to avoid stuns).
    /// EHP knows nothing of stuns, so a friend of Ches's traded his
    /// protection for damage unasked and was stunned out of every
    /// Cyclone; Ches chose on 2026-12-24 that it's kept unless unticked.
    /// Written only when off, for the reason `deep_passives` is: a long
    /// search kept from before goes on, with it.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub keep_stuns: bool,
    /// Gems and uniques above the character's level are tried too.
    pub higher_level: bool,
    /// Stop after this long, in seconds (0: when nothing gains, or when
    /// stopped).
    pub seconds: u32,
    /// poe.ninja's price of each unique, by its name (in one currency:
    /// [`UniquePrices::currency`]); each item move says its price.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub prices: BTreeMap<String, f64>,
    /// The most a unique may cost, in the prices' currency (0: any). With
    /// a budget, a unique poe.ninja has no price for isn't tried.
    #[serde(default)]
    pub budget: f64,
    /// Equipment slots left alone (PoB's names: `Helmet`, `Ring 1`,
    /// `Flask 2`...): no unique, rare, anoint or socketable goes in or on
    /// them. `Jewels` stands for every jewel socket of the tree. Picked on
    /// the window's inventory (Ches, 2026-12-19).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip_slots: Vec<String>,
    /// The most whatever is bought for a slot may cost (a unique by
    /// poe.ninja's price, a bought rare by its listing's), in the prices'
    /// currency, by PoB's slot name. Uniques have no budget of their own
    /// (Ches asked: a slot's budget is the one budget). `Jewels` is every
    /// jewel socket's. A slot not named here falls back on
    /// [`budget`](Self::budget).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub slot_budgets: BTreeMap<String, f64>,
    /// The kinds of item a weapon slot may take (Ches, 2026-12-19: "lock
    /// the main hand to daggers only, but the off-hand could freely switch
    /// between whatever"; on another build, the off-hand to shields), by
    /// slot (`Weapon 1`, `Weapon 2`; a weapon set's own slots follow them)
    /// and PoB's base types (`Dagger`, `Shield`, `Focus`...), or
    /// [`ANY_KIND`] for whatever PoB lets the slot hold. A slot not here
    /// keeps the kind worn (the build's skills may need it), as before.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub slot_kinds: BTreeMap<String, Vec<String>>,
    /// The DPS to EHP slider: the goal's share, from 1 (the goal alone)
    /// to 0 (EHP alone). The score is goal^share × EHP^(1 - share), each
    /// against the build as it is. It took the place of the survival
    /// weight, the defence and both goals and the `keep` rule in the
    /// window (Ches, 2026-12-24). None: a search kept from before it
    /// (written only when set, as a long search's file is named by its
    /// set-up: those must still be found and go on as they were).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance: Option<f64>,
    /// Life got back counts as EHP, over this many seconds of a fight:
    /// regeneration, leech and gains on hit, less what the skill costs in
    /// life (driver.lua's `life_back`). None: EHP alone. Ches asked on
    /// 2026-12-25 that the optimizer look for life regeneration, which EHP
    /// knows nothing of. It is part of EHP's side of the slider and not a
    /// weight beside it: he'd had the slider replace every other weight.
    /// Written only when set, as `balance` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<f64>,
    /// The weight the slider replaced (the goal times EHP to this power):
    /// only read, from long searches kept from before the slider, so that
    /// Continue goes on with what was asked. Nothing sets it any more.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub survival: f64,
    /// Passives the build must have, by node id: kept from refunds, and
    /// taken first (with the way to them) when not yet allocated, whatever
    /// they add.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub always: Vec<u32>,
    /// The skill rotation, for the [`ROTATION_GOAL`] (the one picked for
    /// the build in the Skill rotation window).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<crate::rotation::Rotation>,
    /// Both weapon sets searched together (Ches, 2026-12-19: "set one for
    /// mapping, set two for single target"): weapon set 1 is told by
    /// `goal` and the main skill, set 2 by these. None: set 1 alone, as
    /// before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon_sets: Option<WeaponSets>,
}

/// Weapon set 2's side of a search over both weapon sets.
///
/// Each try is worked out by PoB as each set (its weapons, its main
/// skill, the passives allocated to it) and scored as each set's goal
/// against where that set started, the two added by their weights: a 20%
/// gain counts the same in either set. Set 2's weapons count for set 2
/// only, armour and jewellery for both, and a passive may go to one set
/// when that's worth more (the game's weapon set points: a set 1 passive
/// and a set 2 passive share a point). The guards (resistances,
/// attributes, speed, mana, EHP) hold in both sets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeaponSets {
    /// Set 2's skill, by its name in the build's skill list.
    pub skill: String,
    /// Where that skill sits in the build: filled in by whoever loaded
    /// the build (the helper is asked by place, as for the main skill).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main: Option<crate::pob::SkillAt>,
    /// Set 2's goal: `damage` or one of PoB's power stats (`PoisonDPS`).
    /// Not the skill rotation, which is kept for the main skill.
    #[serde(default = "damage_goal")]
    pub goal: String,
    /// How much set 1 counts, from 0 to 1; set 2 counts the rest.
    #[serde(default = "half")]
    pub weight: f64,
}

fn damage_goal() -> String {
    "damage".into()
}

fn half() -> f64 {
    0.5
}

impl Default for WeaponSets {
    fn default() -> WeaponSets {
        WeaponSets {
            skill: String::new(),
            main: None,
            goal: damage_goal(),
            weight: half(),
        }
    }
}

impl WeaponSets {
    /// Set 1's share as a whole percentage, and set 2's (`60`, `40`).
    pub fn shares(&self) -> (u32, u32) {
        let one = (self.weight.clamp(0.0, 1.0) * 100.0).round() as u32;
        (one, 100 - one)
    }
}

/// Where the optimizer's rares come from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RareSource {
    /// Listings on the trade site: for each slot, Path of Building's own
    /// weighted search (its Trader's "Find best"), sent once a search and
    /// its listings scored again as the build changes. Real items, with
    /// a price, found in seconds.
    #[default]
    Trade,
    /// Made from the base's own mods, at the best tiers the character can
    /// wear: what could be crafted (or looked for), not what is for sale.
    Craft,
}

impl RareSource {
    /// The word the helper and the CLI use.
    pub fn word(self) -> &'static str {
        match self {
            RareSource::Trade => "trade",
            RareSource::Craft => "craft",
        }
    }
}

/// The goal that is the skill rotation's DPS (the whole pack's, when the
/// rotation has one).
pub const ROTATION_GOAL: &str = "rotation";

impl Default for OptimizeRequest {
    fn default() -> OptimizeRequest {
        OptimizeRequest {
            goal: "damage".into(),
            skill: None,
            gems: true,
            items: true,
            rares: true,
            rares_from: RareSource::Trade,
            currency: String::new(),
            trade_status: String::new(),
            anoints: true,
            jewels: true,
            socketables: true,
            flasks: true,
            passives: true,
            points: 0,
            respec: 10,
            keep: 0.9,
            keep_resists: true,
            keep_speed: true,
            keep_mana: true,
            keep_stuns: true,
            higher_level: false,
            seconds: 0,
            prices: BTreeMap::new(),
            budget: 0.0,
            skip_slots: Vec::new(),
            slot_budgets: BTreeMap::new(),
            slot_kinds: BTreeMap::new(),
            balance: None,
            recovery: None,
            survival: 0.0,
            always: Vec::new(),
            rotation: None,
            weapon_sets: None,
            deep_passives: true,
        }
    }
}

impl OptimizeRequest {
    /// Whether any price limit is set: the overall one or a slot's.
    pub fn has_budget(&self) -> bool {
        self.budget > 0.0 || self.slot_budgets.values().any(|b| *b > 0.0)
    }

    /// Whether poe.ninja's prices are wanted: some kind of change that a
    /// slot's budget holds by them is ticked. That is PoB's uniques (gear,
    /// flasks and charms, jewels), an anoint's emotions, the socketables,
    /// and a bought rare, whose copied runes and anoint cost too. A crafted
    /// rare has no price, nor have gems or passives.
    ///
    /// The driver doesn't try what it has no price for in a slot with a
    /// budget, so a kind missing here is silently never tried when it's
    /// ticked alone: it was only the uniques' kinds until Ches ticked just
    /// Anoints (2026-12-23), and the search ended with 0 calculations and
    /// "Nothing it tried gains".
    pub fn needs_prices(&self) -> bool {
        self.items
            || self.flasks
            || self.jewels
            || self.anoints
            || self.socketables
            || (self.rares && self.rares_from == RareSource::Trade)
    }

    /// Whether the search may ask the trade site anything: listings of
    /// rares to buy, or of the copy of a unique it means (a unique's
    /// copies can differ: Pale Sovereign's Demand's affinities), so what
    /// runs it knows to have the site at hand.
    pub fn asks_the_trade_site(&self) -> bool {
        self.items || self.flasks || self.jewels || self.buys_rares()
    }

    /// Whether rares are to be bought on the trade site (not crafted).
    pub fn buys_rares(&self) -> bool {
        self.rares && self.rares_from == RareSource::Trade
    }

    /// Whether anything is to be searched.
    pub fn searches_anything(&self) -> bool {
        self.gems
            || self.items
            || self.rares
            || self.anoints
            || self.jewels
            || self.socketables
            || self.flasks
            || (self.passives && (self.points > 0 || self.respec > 0))
    }

    /// The seconds of life got back that count as EHP, when that decides
    /// anything: at full DPS EHP isn't counted, nor what's added to it.
    pub fn recovery_counted(&self) -> Option<f64> {
        self.balance?;
        self.recovery.filter(|s| *s > 0.0 && self.dps_share() < 1.0)
    }

    /// The goal's share against EHP, from 1 to 0, as the helper scores by
    /// it (driver.lua's `W.share`): the slider's, or the old survival
    /// weight's, which ordered tries just as a share of 1 / (1 + it).
    pub fn dps_share(&self) -> f64 {
        if matches!(self.goal.as_str(), "defence" | "both") {
            return 1.0;
        }
        self.balance
            .unwrap_or(1.0 / (1.0 + self.survival.max(0.0)))
            .clamp(0.0, 1.0)
    }
}

fn is_true(on: &bool) -> bool {
    *on
}

fn yes() -> bool {
    true
}

/// PoB's comparison line as the optimizer shows it: none for a change
/// that rounds to nothing (`+0.0 Ignite DPS (+2611.5%)`), and without a
/// percentage from next to nothing (`+361.7 Total DoT DPS (+123740566.4%)`
/// reads `+361.7 Total DoT DPS`).
pub fn tidy_line(text: &str) -> Option<String> {
    let lead: String = text
        .chars()
        .take_while(|c| matches!(c, '+' | '-' | '.' | ',') || c.is_ascii_digit())
        .filter(|c| *c != ',')
        .collect();
    if let Ok(v) = lead.trim_start_matches('+').parse::<f64>()
        && v.abs() < 0.05
    {
        return None;
    }
    if let Some(open) = text.rfind(" (")
        && let Some(inner) = text[open + 2..].strip_suffix("%)")
        && let Ok(pct) = inner.trim_start_matches('+').parse::<f64>()
        && pct.abs() >= 10_000.0
    {
        return Some(text[..open].to_owned());
    }
    Some(text.to_owned())
}

/// The helper's answer: the goals the build can be searched for, the
/// points it has, and (after a search) where the search ended up.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OptimizeInfo {
    /// PoB's power stats the build has some of, in PoB's order.
    #[serde(default)]
    pub goals: Vec<StatChoice>,
    /// Passive points PoB counts as not yet spent (its count assumes every
    /// quest that gives points is done).
    #[serde(default)]
    pub spare_points: Option<u32>,
    #[serde(default)]
    pub used_points: Option<u32>,
    #[serde(default)]
    pub level: Option<u32>,
    #[serde(default)]
    pub edits: Edits,
    /// The goal searched for (none: only the facts were asked).
    #[serde(default)]
    pub goal: Option<String>,
    /// The life the build gets back a second as it is, with the main skill:
    /// shown where the set-up asks whether to look for it.
    #[serde(default)]
    pub life_back: Option<LifeBack>,
    /// The Rage `life_back` (and a search that counts it) assumes: the most
    /// the build can have, when it has Berserk, which drains life by it,
    /// and no Rage set. None: nothing assumed.
    #[serde(default)]
    pub rage_assumed: Option<f64>,
    /// EHP is shown beside the goal, on every move and in the headline:
    /// the search was asked with the DPS to EHP slider, wherever it stood
    /// (at full DPS what the damage cost in EHP matters most of all).
    #[serde(default)]
    pub two_sides: bool,
    /// The goal's value the moves' scores start from. Not always
    /// `before.score`: with both weapon sets the score is the two sets'
    /// gains added (1 at the start), not set 1's own number.
    #[serde(default)]
    pub goal_start: Option<f64>,
    /// The score the search ended at. The last move's `score_after` isn't
    /// always it: a rune put in an item found earlier is told on that
    /// item's row. None in an answer from before 2026-12-26.
    #[serde(default)]
    pub score_end: Option<f64>,
    #[serde(default)]
    pub before: Option<Numbers>,
    #[serde(default)]
    pub after: Option<Numbers>,
    /// The changes, in the order they are made.
    #[serde(default)]
    pub moves: Vec<Move>,
    /// PoB's comparison lines, the build after against before.
    #[serde(default)]
    pub lines: Vec<CalcLine>,
    /// Calculations PoB ran.
    #[serde(default)]
    pub tried: u64,
    #[serde(default)]
    pub seconds: f64,
    #[serde(default)]
    pub out_of_time: bool,
    /// Stopped by the app before it was done.
    #[serde(default)]
    pub stopped: bool,
    /// What the search was trying when it last said (`gems`, `uniques`,
    /// `rares`, `jewels`, `flasks`, `anoints`, `socketables`,
    /// `passives`), while it runs: the window's progress line names it.
    #[serde(default)]
    pub phase: Option<String>,
    /// The phases skipped from the window (Ches, 2026-12-19: "skip
    /// whatever step it's on" rather than stop the whole search), in the
    /// order they were: each was cut short and not tried again in later
    /// rounds, so a search that then "finished" didn't try those to the
    /// end, and the window says so.
    #[serde(default)]
    pub skipped: Vec<String>,
    /// The kind of change it keeps to for now ([`crate::steps::Group`]'s
    /// name; none: every kind), the last one that ran out of things to try
    /// (until another is asked for), what the focus gained since it was
    /// asked for (a share of the score then), and at which second of the
    /// search it last did.
    #[serde(default)]
    pub focus: Option<String>,
    #[serde(default)]
    pub focus_over: Option<String>,
    #[serde(default)]
    pub focus_gain: Option<f64>,
    #[serde(default)]
    pub focus_seconds: Option<f64>,
    /// The round it is on (each round tries every kind of change again);
    /// at the end, the rounds run.
    #[serde(default)]
    pub round: u32,
    #[serde(default)]
    pub notes: Vec<String>,
    /// The tree's passives (no attributes, no ascendancy), for picking
    /// ones the build must always have.
    #[serde(default)]
    pub passives: Vec<PassiveChoice>,
    /// The passives allocated at the end of the search (none for the
    /// facts, or while it runs), as the tree window shows a build's.
    #[serde(default)]
    pub tree_alloc: Vec<u32>,
    /// What its attribute passives give at the end, by node id.
    #[serde(default)]
    pub tree_chosen: BTreeMap<String, String>,
    /// The passives allocated to one weapon set at the end (1 or 2), by
    /// node id; the rest are shared. None from a helper that didn't say
    /// (then the plan leaves the build's own sets alone).
    #[serde(default)]
    pub tree_weapon_sets: Option<BTreeMap<String, u8>>,
    /// What weapon set 2 was searched for, when both were.
    #[serde(default)]
    pub weapon_set2: Option<WeaponSet2>,
    #[serde(flatten)]
    pub build: CalcBuild,
}

/// What weapon set 2 was searched for, as the helper says it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WeaponSet2 {
    /// Its skill, as PoB names it.
    #[serde(default)]
    pub skill: Option<String>,
    #[serde(default)]
    pub goal: Option<String>,
    /// The damage number set 2's skill is told by (`CombinedDPS`...).
    #[serde(default)]
    pub dps_stat: Option<String>,
    /// How much set 1 counted (0 to 1).
    #[serde(default)]
    pub weight: Option<f64>,
}

/// A passive that can be asked for ([`OptimizeRequest::always`]).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PassiveChoice {
    pub id: u32,
    pub name: String,
    /// `Normal`, `Notable` or `Keystone`.
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub alloc: bool,
    /// What it gives, as the tree says.
    #[serde(default)]
    pub stats: Vec<String>,
}

impl PassiveChoice {
    /// Whether it answers a search: every word in its name or its stats.
    pub fn matches(&self, words: &str) -> bool {
        let words: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return false;
        }
        let text = format!("{} {}", self.name, self.stats.join(" ")).to_lowercase();
        words.iter().all(|w| text.contains(w.as_str()))
    }
}

/// poe.ninja's unique prices, as the optimizer is given them: the
/// cheapest uncorrupted listing of each name, in one currency.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UniquePrices {
    /// The trade site's id of the prices' currency (`exalted`).
    pub currency: String,
    /// How many of it one divine is worth, when known.
    pub per_divine: Option<f64>,
    pub prices: BTreeMap<String, f64>,
    /// The rates the prices were converted by, to read a budget kept in
    /// another currency ([`UniquePrices::budget_from`]). Not in a price
    /// file (`--prices`): those convert divines only, by `per_divine`.
    #[serde(skip)]
    pub rates: Option<Rates>,
}

impl UniquePrices {
    /// The uniques in poe.ninja's overviews, priced in `display` (in the
    /// overviews' own currency if the rates can't convert).
    pub fn from_overviews(
        overviews: &[ItemOverview],
        rates: Option<&Rates>,
        display: &str,
    ) -> UniquePrices {
        let primary = overviews
            .first()
            .map(|o| o.core.primary.clone())
            .unwrap_or_default();
        let convert = |v: f64| -> Option<f64> {
            let r = rates?;
            Some(r.from_primary(v, display)?.amount)
        };
        let converts = rates.is_some_and(|r| r.from_primary(1.0, display).is_some());
        let currency = if converts || primary.is_empty() {
            display.to_owned()
        } else {
            primary.clone()
        };
        let mut prices = BTreeMap::new();
        for line in overviews.iter().flat_map(|o| &o.lines) {
            if line.corrupted == Some(true) || line.name.is_empty() || line.primary_value <= 0.0 {
                continue;
            }
            let value = if converts {
                match convert(line.primary_value) {
                    Some(v) => v,
                    None => continue,
                }
            } else {
                line.primary_value
            };
            prices
                .entry(line.name.clone())
                .and_modify(|p: &mut f64| *p = p.min(value))
                .or_insert(value);
        }
        let per_divine = rates.and_then(|r| {
            let divine = r.to_primary(1.0, BIG_CURRENCY)?;
            Some(r.from_primary(divine, &currency)?.amount)
        });
        UniquePrices {
            currency,
            per_divine,
            prices,
            rates: rates.cloned(),
        }
    }

    /// Adds the prices of an exchange category's items (runes, soul cores,
    /// idols), by the name the game gives them, in these prices' currency.
    /// The optimizer counts the socketables it puts in a slot against the
    /// slot's budget (Ches, 2026-12-19: no rune worth divines on gloves
    /// with a 50 ex budget), so it needs their prices beside the uniques'.
    /// A unique of the same name keeps its price; an item the rates can't
    /// put in this currency is left out (no price: not tried under a
    /// budget), as a unique is.
    pub fn add_exchange(&mut self, overview: &ExchangeOverview) {
        let primary = &overview.core.primary;
        let convert = |v: f64| -> Option<f64> {
            if *primary == self.currency {
                return Some(v);
            }
            // Conversion lives in Rates (CLAUDE.md: one source of truth).
            let r = self.rates.as_ref()?;
            Some(
                r.from_primary(r.to_primary(v, primary)?, &self.currency)?
                    .amount,
            )
        };
        let mut found = Vec::new();
        for item in overview.items.iter().chain(&overview.core.items) {
            let Some(line) = overview.lines.iter().find(|l| l.id == item.id) else {
                continue;
            };
            if item.name.is_empty() || line.primary_value <= 0.0 {
                continue;
            }
            if let Some(v) = convert(line.primary_value) {
                found.push((item.name.clone(), v));
            }
        }
        for (name, v) in found {
            self.prices.entry(name).or_insert(v);
        }
    }

    /// A budget of `amount` `currency` in these prices' own currency.
    /// The optimizer window keeps its budget between runs with the
    /// currency it was set in, because the prices' currency follows the
    /// display currency: a bare 50 set as exalted was read as 50 divines
    /// once the display currency changed. `None` for the currency (a
    /// budget kept before the currency was) is taken as the prices' own,
    /// as it always was. `None` back when nothing converts it: better no
    /// budget than a wrong one.
    pub fn budget_from(&self, amount: f64, currency: Option<&str>) -> Option<f64> {
        let Some(from) = currency else {
            return Some(amount);
        };
        self.convert(amount, from, &self.currency)
    }

    /// `amount` of `from` as `to`, by these prices' rates. The optimizer
    /// window keeps its budgets in the currency the user picked for them
    /// (Ches, 2026-12-19: not only exalted), which needn't be the prices'
    /// own, so it converts both ways: a budget to the prices' currency
    /// for the search, and the budgets to a newly picked currency so
    /// "50 ex" stays worth 50 ex. `None` when nothing converts it: better
    /// no budget than a wrong one.
    pub fn convert(&self, amount: f64, from: &str, to: &str) -> Option<f64> {
        if from == to {
            return Some(amount);
        }
        // Conversion lives in Rates (CLAUDE.md: one source of truth).
        if let Some(r) = &self.rates {
            return Some(r.from_primary(r.to_primary(amount, from)?, to)?.amount);
        }
        // A price file has no rates, only how many of its currency a
        // divine is worth: divines and its own currency convert, nothing
        // else does.
        match self.per_divine {
            Some(d) if d > 0.0 && from == BIG_CURRENCY && to == self.currency => Some(amount * d),
            Some(d) if d > 0.0 && from == self.currency && to == BIG_CURRENCY => Some(amount / d),
            _ => None,
        }
    }

    /// `12 ex`, or in divines once it is worth one.
    pub fn show(&self, amount: f64) -> String {
        match self.per_divine {
            Some(d) if d > 0.0 && amount >= d && self.currency != BIG_CURRENCY => Money {
                amount: amount / d,
                currency: BIG_CURRENCY.into(),
            }
            .to_string(),
            _ => Money {
                amount,
                currency: self.currency.clone(),
            }
            .to_string(),
        }
    }
}

/// A number the helper may send as null: its JSON writes an infinite or
/// NaN number (PoB's output holds math.huge for an EHP nothing gets
/// through, NaN after a 0/0) as null. Read as 0. These numbers are only
/// shown, and a whole answer or long-search find lost to one of them is
/// worse: Ches's overnight run (2026-12-20) dropped finds to "invalid
/// type: null, expected f64".
fn null_as_zero<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    Ok(Option::<f64>::deserialize(d)?.unwrap_or(0.0))
}

/// The life (and Energy Shield) a build gets back each second while it
/// attacks nonstop, and what of: see driver.lua's `life_back`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LifeBack {
    pub regen: f64,
    /// Leech and gains on hit, from the main skill's hits.
    pub leech: f64,
    /// What the main skill costs in life.
    pub cost: f64,
    /// What the build burns of itself (Berserk while there's Rage).
    pub drain: f64,
    pub net: f64,
    /// Energy Shield is in the numbers too.
    pub with_es: bool,
}

impl LifeBack {
    /// `While attacking: 0 regeneration + 73 leech - 76 skill cost = -3 life per
    /// second`: the sum, so what's missing is seen at a glance. The cost
    /// and the drain only where there are any (most skills cost mana).
    pub fn words(&self) -> String {
        // The parts rounded, then added, so the sum adds up as shown.
        let [regen, leech, cost, drain] =
            [self.regen, self.leech, self.cost, self.drain].map(|v| v.round() + 0.0);
        let mut lost = String::new();
        for (v, what) in [(cost, "skill cost"), (drain, "drained")] {
            if v > 0.0 {
                lost.push_str(&format!(" - {v} {what}"));
            }
        }
        let of = if self.with_es {
            "life and Energy Shield"
        } else {
            "life"
        };
        format!(
            "While attacking: {regen} regeneration + {leech} leech{lost} = {} {of} per second.",
            regen + leech - cost - drain
        )
    }
}

/// A build's numbers, before or after.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Numbers {
    /// The goal's value (for `both`: damage and EHP against the build's,
    /// added: 2 at the start). Null from the helper (not a finite number)
    /// reads as 0.
    #[serde(deserialize_with = "null_as_zero")]
    pub score: f64,
    #[serde(default)]
    pub dps: Option<f64>,
    #[serde(default)]
    pub life: Option<f64>,
    #[serde(default)]
    pub energy_shield: Option<f64>,
    #[serde(default)]
    pub ehp: Option<f64>,
    #[serde(default, rename = "FireResist")]
    pub fire: Option<f64>,
    #[serde(default, rename = "ColdResist")]
    pub cold: Option<f64>,
    #[serde(default, rename = "LightningResist")]
    pub lightning: Option<f64>,
    #[serde(default, rename = "ChaosResist")]
    pub chaos: Option<f64>,
    /// Mana per second while attacking nonstop: regeneration, leech and
    /// gains on hit, less the skill's cost.
    #[serde(default)]
    pub mana_net: Option<f64>,
    /// How long the mana lasts attacking nonstop (none: it keeps up).
    #[serde(default)]
    pub mana_seconds: Option<f64>,
    /// Life got back a second, attacking nonstop ([`LifeBack::net`]). Only
    /// when the search counted it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub life_back: Option<f64>,
    /// EHP with that life counted in it, as the search's score had it
    /// (driver.lua's `ehp_with_recovery`). Only when the search counted it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ehp_counted: Option<f64>,
    /// PoB's stun threshold (none: an answer from before it was sent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stun_threshold: Option<f64>,
    /// How often the build's configured enemy stuns with an average hit,
    /// in percent (PoB's own number: nothing when under 15%).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stun_chance: Option<f64>,
    /// It can't be stunned at all (Unwavering Stance and the like).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stun_immune: bool,
    /// How many points of each attribute (`Str`, `Dex`, `Int`) it is short
    /// of what its gems and gear need; those it has enough of aren't in it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub short: BTreeMap<String, f64>,
    /// Weapon set 2's numbers, when both sets were searched: its goal's
    /// value, its skill's damage, and its defences (its weapons give
    /// their own resistances).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set2: Option<Box<Numbers>>,
}

impl Numbers {
    /// `3 Dexterity`, `3 Dexterity and 10 Intelligence`: what's missing for
    /// its gems and gear to work (none: every requirement is met).
    pub fn short_text(&self) -> Option<String> {
        let parts: Vec<String> = [
            ("Str", "Strength"),
            ("Dex", "Dexterity"),
            ("Int", "Intelligence"),
        ]
        .iter()
        .filter_map(|(id, name)| Some(format!("{} {name}", self.short.get(*id)?.ceil())))
        .collect();
        (!parts.is_empty()).then(|| parts.join(" and "))
    }

    /// `keeps up (+2.1/s)`, `lasts 14s (-3.5/s)`.
    pub fn mana_text(&self) -> Option<String> {
        let net = self.mana_net?;
        Some(match self.mana_seconds {
            Some(s) => format!("lasts {s:.0}s ({net:+.1}/s)"),
            None => format!("keeps up ({net:+.1}/s)"),
        })
    }

    /// `can't be stunned`, `threshold 3,518 (24% of average hits stun)`.
    pub fn stun_text(&self) -> Option<String> {
        if self.stun_immune {
            return Some("can't be stunned".into());
        }
        let threshold = thousands(self.stun_threshold?);
        Some(format!(
            "threshold {threshold} ({:.0}% of average hits stun)",
            self.stun_chance.unwrap_or(0.0)
        ))
    }
}

/// One change the search made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Move {
    /// `gem`, `item`, `jewel`, `flask`, `anoint`, `socket`, `passive` or
    /// `respec`.
    pub kind: String,
    pub text: String,
    /// The edit that makes it.
    pub change: Change,
    /// A support gem's: the skill it goes on, when the search tried more
    /// than one skill's supports (a rotation's skills, weapon set 2's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    /// What it gained toward the goal (`+4.2%`); a refund loses.
    pub gain: String,
    /// Where the build stands after it on the slider's two sides (none:
    /// EHP wasn't weighed in, or the goal started at nothing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sides: Option<Sides>,
    /// The score after it (null from the helper, not a finite number,
    /// reads as 0: it's only shown).
    #[serde(default, deserialize_with = "null_as_zero")]
    pub score_after: f64,
    /// A unique's price, in the request's prices' currency (none: not
    /// priced, or not an item).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<f64>,
    /// A support gem's: a Lineage one, which is bought (some for many
    /// divines), where any other costs next to nothing. Not said by
    /// searches from before 2026-12-26.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lineage: bool,
    /// A respec's row: what it is worth in the finished plan, in percent
    /// (the plan with it against the plan without it). The rows' own
    /// gains add up from the tree before the respec, so a passive bought
    /// after refunds counts from the low point they leave (Ches,
    /// 2026-12-20: a Poison Duration path shown at +84% was worth under
    /// 1%: a refund had dropped his serpent under its threshold).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net: Option<f64>,
    /// The passives taken on the way to a passive's (the "+3 on the way"
    /// of its words), by id, for its tooltip. Empty: none, or a search
    /// from before 2026-12-24, which only counted them
    /// ([`crate::pob_tree::ways`] works them out for those).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub way: Vec<u32>,
    /// A passive taken because it was asked for, not for what it adds.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wanted: bool,
    /// One of the build's own attribute passives that gives another
    /// attribute now, for what the gems and gear need: in the tree before
    /// and after, unlike any other passive's row.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub switched: bool,
    /// A rare the search made: its base and mods, as rolled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rare: Option<Rare>,
    /// A rare bought instead: which of the listings the app gave the
    /// search it is (the helper knows only its text; the app keeps the
    /// listings and puts the one picked in `listing`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trade_ref: Option<usize>,
    /// The trade site's listing of a bought rare, and its search's page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listing: Option<Box<Bought>>,
    /// An item's move: PoB's own comparison of the build with the item
    /// and without (`+12.3% Poison DPS`, `-8% Fire Resistance`), as its
    /// item tooltips list them. The optimizer's item tooltips show them
    /// as what makes the new item better than the one it replaces (Ches
    /// asked, 2026-12-19): the goal's single number doesn't say why.
    /// Empty for other moves, and for a search from before they came.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<crate::pob::CalcLine>,
    /// A gem's move: PoB's own tooltip for the gem put in (its name,
    /// tags, level, what it does), each line with PoB's colour codes,
    /// `""` between parts. Shown when the gem's row is hovered, as the
    /// game shows a gem's text (Ches asked, 2026-12-19).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tip: Vec<String>,
    /// A unique's move: the unique's text as PoB holds it, for its mod
    /// lines in the tooltip (the change names the unique only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_text: Option<String>,
}

/// A listing the search picked: what the trade site said of it, and the
/// page of the search that found it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bought {
    pub result: crate::trade::FetchResult,
    pub url: String,
}

impl Bought {
    /// `Gale Bite, Engraved Knife`, or the base alone.
    pub fn title(&self) -> String {
        crate::trader::Found::new(self.result.clone()).title()
    }

    /// Its asking price as the seller wrote it (`12 ex`).
    pub fn asking(&self) -> Option<Money> {
        self.result.listing.price.as_ref().map(|p| Money {
            amount: p.amount,
            currency: p.currency.clone(),
        })
    }

    /// The seller's account name.
    pub fn seller(&self) -> &str {
        &self.result.listing.account.name
    }
}

/// A rare item the search made for a slot.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Rare {
    pub base: String,
    /// The lowest item level its mods roll at.
    #[serde(default)]
    pub item_level: u32,
    /// The character level it needs.
    #[serde(default)]
    pub level: u32,
    #[serde(default)]
    pub implicits: Vec<String>,
    /// Its prefixes and suffixes, as rolled.
    #[serde(default)]
    pub mods: Vec<RareMod>,
}

/// One of a rare's mods (a hybrid has two lines).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RareMod {
    /// `prefix` or `suffix`.
    pub kind: String,
    pub lines: Vec<String>,
}

/// The name the search's rares go by.
pub const RARE_NAME: &str = "Optimizer's Pick";

impl Rare {
    /// Its mods' lines, in order.
    pub fn lines(&self) -> impl Iterator<Item = &str> {
        self.mods
            .iter()
            .flat_map(|m| m.lines.iter().map(String::as_str))
    }

    /// The item as the game's advanced copy (Ctrl+Alt+C) writes one, for
    /// the price check: its search finds rares like it. The advanced form
    /// is used because the parser only reads unmarked mod lines under
    /// `{ Prefix Modifier }` headers (the plain copy's lines go unread),
    /// and the headers keep a hybrid mod's two lines together. No ranges
    /// or tiers are written: the price check sets its minimums from the
    /// values alone.
    pub fn game_text(&self) -> String {
        self.game_text_with(&vec![true; self.mods.len()])
    }

    /// [`Rare::game_text`] with only the mods ticked (by index into
    /// `mods`; one missing counts as ticked): "Find similar on trade"
    /// searches for the mods that matter to the player, and the price
    /// panel builds its search from the text's mods.
    pub fn game_text_with(&self, keep: &[bool]) -> String {
        const SEP: &str = "--------";
        let mut out = vec![
            "Rarity: Rare".to_owned(),
            RARE_NAME.to_owned(),
            self.base.clone(),
            SEP.to_owned(),
        ];
        if self.level > 0 {
            out.push(format!("Requires: Level {}", self.level));
            out.push(SEP.to_owned());
        }
        out.push(format!("Item Level: {}", self.item_level.max(1)));
        if !self.implicits.is_empty() {
            out.push(SEP.to_owned());
            out.push("{ Implicit Modifier }".to_owned());
            out.extend(self.implicits.iter().cloned());
        }
        // No mods ticked: no mods section at all (an empty one reads as a
        // malformed copy).
        if (0..self.mods.len()).any(|at| keep.get(at).copied().unwrap_or(true)) {
            out.push(SEP.to_owned());
            for (at, m) in self.mods.iter().enumerate() {
                if !keep.get(at).copied().unwrap_or(true) {
                    continue;
                }
                let kind = if m.kind == "prefix" {
                    "Prefix"
                } else {
                    "Suffix"
                };
                out.push(format!("{{ {kind} Modifier \"\" }}"));
                out.extend(m.lines.iter().cloned());
            }
        }
        out.join("\n")
    }
}

/// The two sides of the DPS to EHP slider: the goal and EHP, each against
/// the build as it was (1: the same).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Sides {
    pub goal: f64,
    pub ehp: f64,
    /// Life got back, a second: not against the build's, which may be
    /// nothing or a loss. None when the search didn't count it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub life_back: Option<f64>,
}

/// Which of the results' tabs a move is listed under. Ches asked for the
/// results split so a long list reads at a glance: what's worn, the
/// skill's gems, and the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// Items and what goes in them: uniques, rares, jewels, flasks and
    /// charms, socketables, anoints.
    Gear,
    Gems,
    /// Passives taken and refunded.
    Passives,
}

impl Group {
    pub const ALL: [Group; 3] = [Group::Gear, Group::Gems, Group::Passives];

    pub fn label(self) -> &'static str {
        match self {
            Group::Gear => "Gear",
            Group::Gems => "Gems",
            Group::Passives => "Passives",
        }
    }
}

/// How a search ended, as the results' banner says it: Ches couldn't tell
/// whether a search that came back with few changes had been cut short.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// A whole round of every kind of change gained nothing: there's no
    /// more to find this way.
    Finished,
    /// Stopped from the window; more might have been found.
    Stopped,
    /// The time limit ran out; more might have been found.
    OutOfTime,
}

impl Move {
    /// The tab it's listed under.
    pub fn group(&self) -> Group {
        match self.kind.as_str() {
            "gem" => Group::Gems,
            "passive" | "respec" => Group::Passives,
            _ => Group::Gear,
        }
    }

    /// A passive taken or refunded. These go into the plan together, as
    /// the tree the search ended with ([`OptimizeInfo::changes`]), so
    /// they're kept or left out together too.
    pub fn is_passive(&self) -> bool {
        matches!(self.change, Change::Alloc { .. } | Change::Dealloc { .. })
    }

    /// How many passives its words say it takes on the way ("Allocate
    /// Toxic (+2 on the way)": 2).
    pub fn on_the_way(&self) -> usize {
        self.text
            .rsplit_once(" on the way)")
            .and_then(|(head, _)| head.rsplit_once("(+"))
            .and_then(|(_, n)| n.parse().ok())
            .unwrap_or(0)
    }

    /// The heading its kind goes under.
    pub fn kind_label(&self) -> &'static str {
        match self.kind.as_str() {
            "gem" => "Support gem",
            "item" => "Unique",
            "rare" => "Rare",
            "anoint" => "Anoint",
            "jewel" => "Jewel",
            "socket" => "Socketable",
            "flask" => "Flask or charm",
            "respec" => "Refund",
            // Set 2's skill turned on for set 2 (both weapon sets).
            "skill" => "Skill",
            _ => "Passive",
        }
    }
}

/// What the search writes on the row of a socket it allocated for a jewel.
const JEWEL_BELOW: &str = ", for the jewel below";

/// The jewel `moves` put in the socket `m` allocates, if it was allocated
/// for one: matched by the socket's own slot (`Jewel <node>`), so several
/// sockets and jewels in one build pair up whatever order they're in. The
/// last put there: a later one replaces an earlier.
pub fn jewel_for<'a>(moves: &'a [Move], m: &Move) -> Option<&'a Move> {
    let Change::Alloc { node, .. } = m.change else {
        return None;
    };
    if !m.text.contains(JEWEL_BELOW) {
        return None;
    }
    let socket = format!("Jewel {node}");
    moves.iter().rev().find(|j| match &j.change {
        Change::AddItem { slot, .. } => slot.as_deref() == Some(socket.as_str()),
        Change::Wear { slot, .. } => *slot == socket,
        _ => false,
    })
}

/// A move's words as a list shows them: a socket's name its jewel. The
/// search writes "for the jewel below", but a find lists its jewels with
/// the items, above, and the Passives tab leaves them out, so nobody could
/// tell which jewel was meant (Ches's friend, 2026-12-24). Done as they're
/// shown, not in the search, so finds already kept read right too.
pub fn words<'a>(moves: &[Move], m: &'a Move) -> Cow<'a, str> {
    if !m.is_passive() || !m.text.contains(JEWEL_BELOW) {
        return Cow::Borrowed(&m.text);
    }
    let named = match jewel_for(moves, m) {
        Some(j) => format!(", for {}", j.jewel_name()),
        None => String::new(),
    };
    Cow::Owned(m.text.replace(JEWEL_BELOW, &named))
}

impl Move {
    /// Whether it's something to buy whole: a unique (gear, a flask or
    /// charm, a jewel) or a bought rare. Not one of the build's own jewels
    /// moved to another socket, nor a crafted rare (no price is known).
    pub fn is_bought(&self) -> bool {
        self.listing.is_some()
            || (matches!(self.kind.as_str(), "item" | "jewel" | "flask")
                && matches!(self.change, Change::AddItem { .. }))
    }

    /// A jewel's name, from its row's words ("Megalomaniac in a new jewel
    /// socket 60735", "Test Spark (from the build's items) in ...", "Test
    /// Spark moved to ..."): one of the build's own is only an id in the
    /// change itself, so it's said to be theirs already.
    fn jewel_name(&self) -> String {
        for own in [" (from the build's items) in ", " moved to "] {
            if let Some((name, _)) = self.text.rsplit_once(own) {
                return format!("{name} (you have it)");
            }
        }
        let name = self.text.rsplit_once(" in ").map(|(name, _)| name);
        name.unwrap_or(&self.text).to_owned()
    }
}

impl OptimizeInfo {
    /// The goal's name: `Poison DPS`, `damage`...
    pub fn goal_label(&self, goal: &str) -> String {
        match goal {
            "damage" => "damage".into(),
            "defence" => "defence (EHP)".into(),
            "both" => "damage and defence".into(),
            ROTATION_GOAL => "Skill rotation DPS".into(),
            stat => self
                .goals
                .iter()
                .find(|g| g.stat == stat)
                .map(|g| g.label.clone())
                .unwrap_or_else(|| stat.to_owned()),
        }
    }

    /// Moves that change nothing in the end, by passive: all but a
    /// passive's last move, and that one too when the passive ends as it
    /// started (refunded, then taken again). Once the search gives its
    /// tree (`tree_alloc`), that decides how a passive ends (one refunded
    /// may come back on the way to another).
    pub fn undone(&self, at: usize) -> bool {
        let passive = |c: &Change| match c {
            Change::Dealloc { node } | Change::Alloc { node, .. } => Some(*node),
            _ => None,
        };
        let Some(node) = self.moves.get(at).and_then(|m| passive(&m.change)) else {
            return false;
        };
        // One switched to another attribute was there all along: undone only
        // if the tree gave it up after (its refund tells that).
        if self.moves[at].switched {
            return self.moves[at + 1..]
                .iter()
                .any(|m| matches!(m.change, Change::Dealloc { node: n } if n == node))
                && !self.tree_alloc.contains(&node);
        }
        let mine: Vec<&Change> = self
            .moves
            .iter()
            .filter(|m| !m.switched)
            .map(|m| &m.change)
            .filter(|c| passive(c) == Some(node))
            .collect();
        if self.moves[at + 1..]
            .iter()
            .any(|m| passive(&m.change) == Some(node))
        {
            return true;
        }
        // Its first move says how it started: a refund, allocated.
        let started = matches!(mine[0], Change::Dealloc { .. });
        let ends = if self.tree_alloc.is_empty() {
            matches!(mine[mine.len() - 1], Change::Alloc { .. })
        } else {
            self.tree_alloc.contains(&node)
        };
        started == ends
    }

    /// The whole gain toward the goal, in percent of where it started.
    pub fn gain_pct(&self) -> Option<f64> {
        let (b, a) = (self.before.as_ref()?, self.after.as_ref()?);
        if b.score.abs() < 1e-12 {
            return None;
        }
        Some((a.score / b.score - 1.0) * 100.0)
    }

    /// `Poison DPS 1,234 to 2,345 (+90.0%)`: the goal's numbers. For
    /// `both`, damage and EHP each.
    pub fn summary(&self) -> Vec<String> {
        let (Some(goal), Some(b), Some(a)) = (&self.goal, &self.before, &self.after) else {
            return Vec::new();
        };
        let pct = |x: f64, y: f64| {
            if x.abs() < 1e-12 {
                String::new()
            } else {
                format!(" ({:+.1}%)", (y / x - 1.0) * 100.0)
            }
        };
        let dps = |n: &Numbers| n.dps.unwrap_or(0.0);
        let ehp = |n: &Numbers| n.ehp.unwrap_or(0.0);
        let dps_line = || {
            format!(
                "Damage {} to {}{}",
                dps_number(dps(b)),
                dps_number(dps(a)),
                pct(dps(b), dps(a))
            )
        };
        let ehp_line = || {
            format!(
                "EHP {} to {}{}",
                thousands(ehp(b)),
                thousands(ehp(a)),
                pct(ehp(b), ehp(a))
            )
        };
        let mut lines = match goal.as_str() {
            "damage" => vec![dps_line(), ehp_line()],
            "defence" => vec![ehp_line(), dps_line()],
            "both" => vec![dps_line(), ehp_line()],
            _ => vec![
                format!(
                    "{} {} to {}{}",
                    self.goal_label(goal),
                    dps_number(b.score),
                    dps_number(a.score),
                    pct(b.score, a.score)
                ),
                dps_line(),
                ehp_line(),
            ],
        };
        if let (Some(mb), Some(ma)) = (b.mana_text(), a.mana_text()) {
            lines.push(format!("Mana attacking nonstop: {mb}, then {ma}"));
        }
        if let (Some(lb), Some(la)) = (b.life_back, a.life_back) {
            lines.push(format!(
                "Life back while attacking: {lb:+.0}/s, then {la:+.0}/s"
            ));
        }
        // Said only when it changed: most plans leave it alone, and the
        // summary is to stay short.
        let stuns = |b: &Numbers, a: &Numbers| match (b.stun_text(), a.stun_text()) {
            (Some(b), Some(a)) if b != a => Some(format!("Stuns: {b}, then {a}")),
            _ => None,
        };
        lines.extend(stuns(b, a));
        // The same for what it was short of. (Still short: the search's
        // notes say so, and what it means.)
        if let (Some(short), None) = (b.short_text(), a.short_text()) {
            lines.push(format!("Requirements: was {short} short, now met"));
        }
        // Both weapon sets: each set's own lines, named (set 2's goal,
        // its skill's damage, its EHP: its weapons give their own).
        if let (Some(b2), Some(a2)) = (&b.set2, &a.set2) {
            for line in &mut lines {
                *line = format!("Set 1: {line}");
            }
            let goal2 = self
                .weapon_set2
                .as_ref()
                .and_then(|w| w.goal.as_deref())
                .unwrap_or("damage");
            if goal2 != "damage" {
                lines.push(format!(
                    "Set 2: {} {} to {}{}",
                    self.goal_label(goal2),
                    dps_number(b2.score),
                    dps_number(a2.score),
                    pct(b2.score, a2.score)
                ));
            }
            lines.push(format!(
                "Set 2: Damage {} to {}{}",
                dps_number(dps(b2)),
                dps_number(dps(a2)),
                pct(dps(b2), dps(a2))
            ));
            lines.push(format!(
                "Set 2: EHP {} to {}{}",
                thousands(ehp(b2)),
                thousands(ehp(a2)),
                pct(ehp(b2), ehp(a2))
            ));
            lines.extend(stuns(b2, a2).map(|line| format!("Set 2: {line}")));
        }
        lines
    }

    /// How the search ended (see [`Ending`]).
    pub fn ending(&self) -> Ending {
        if self.stopped {
            Ending::Stopped
        } else if self.out_of_time {
            Ending::OutOfTime
        } else {
            Ending::Finished
        }
    }

    /// Where the moves' scores start from.
    fn score_start(&self) -> Option<f64> {
        self.goal_start.or(Some(self.before.as_ref()?.score))
    }

    /// What each move added to the goal's value, in the goal's own units
    /// (Poison DPS...): its `score_after` less the one before it (the
    /// first, less the build's). The window shows these rather than each
    /// move's own `gain` (a percent of where that step started, so the
    /// percents compound and don't add up: Ches couldn't tell what "+x%"
    /// was against). They add up to the whole gain, telescoping, whatever
    /// moves were superseded on the way (a slot filled twice keeps the
    /// later move, whose step then counts both).
    pub fn step_gains(&self) -> Vec<f64> {
        let mut last = self.score_start().unwrap_or(0.0);
        self.moves
            .iter()
            .map(|m| {
                let step = m.score_after - last;
                last = m.score_after;
                step
            })
            .collect()
    }

    /// What each move did to the goal and to EHP, in percent of the start
    /// (so each adds up down the list, as [`OptimizeInfo::step_gains`]
    /// does), and to the life got back, a second: shown instead of one number with the slider, since a change
    /// may be taken for either. None where the helper gave no sides
    /// (the goal started at nothing).
    pub fn step_sides(&self) -> Vec<Option<Sides>> {
        let mut last = Sides {
            goal: 1.0,
            ehp: 1.0,
            life_back: self.before.as_ref().and_then(|b| b.life_back),
        };
        self.moves
            .iter()
            .map(|m| {
                let now = m.sides?;
                let step = Sides {
                    goal: (now.goal - last.goal) * 100.0,
                    ehp: (now.ehp - last.ehp) * 100.0,
                    life_back: now.life_back.zip(last.life_back).map(|(a, b)| a - b),
                };
                last = now;
                Some(step)
            })
            .collect()
    }

    /// `step`, as a percent of the goal's value at the start (none when
    /// it started at nothing, as a stat the build has none of does).
    pub fn share_of_start(&self, step: f64) -> Option<f64> {
        let start = self.score_start()?;
        (start.abs() > 1e-12).then_some(step / start * 100.0)
    }

    /// The goal's value before and after, when it is one number in units
    /// of its own (not for `both`, whose score only weighs damage against
    /// defence).
    pub fn headline(&self) -> Option<(f64, f64)> {
        let goal = self.goal.as_deref()?;
        if goal == "both" {
            return None;
        }
        Some((self.before.as_ref()?.score, self.after.as_ref()?.score))
    }

    /// Whether `c` fills a jewel socket that only this search's tree reaches.
    /// With the tree left out, that jewel has nowhere to go: put in, it would
    /// count for nothing in a socket that isn't allocated.
    pub fn needs_tree(&self, c: &Change) -> bool {
        let slot = match c {
            Change::AddItem { slot, .. } => slot.as_deref(),
            Change::Equip { slot, .. } | Change::Wear { slot, .. } => Some(slot.as_str()),
            _ => None,
        };
        slot.and_then(|s| s.strip_prefix("Jewel ")?.parse::<u32>().ok())
            .is_some_and(|socket| {
                self.moves.iter().any(|m| {
                    m.way.contains(&socket)
                        || matches!(m.change, Change::Alloc { node, .. } if node == socket)
                })
            })
    }

    /// The edits for the moves kept: [`OptimizeInfo::changes`] less the
    /// moves (by index) the window's ticks leave out. Passives go in as
    /// the search's whole tree or not at all (`tree`): a passive alone
    /// may hang on others taken with it, so they can't be picked apart.
    /// Ches asked to leave out a change he'd never make (a Mageblood)
    /// without searching again.
    pub fn changes_kept(
        &self,
        left_out: &std::collections::BTreeSet<usize>,
        tree: bool,
    ) -> Vec<Change> {
        let passive = |c: &Change| {
            matches!(
                c,
                Change::Alloc { .. } | Change::Dealloc { .. } | Change::SetTree { .. }
            )
        };
        let kept: Vec<&Move> = self
            .moves
            .iter()
            .enumerate()
            .filter(|(at, m)| !left_out.contains(at) && (tree || !self.needs_tree(&m.change)))
            .map(|(_, m)| m)
            .collect();
        // Without the search's tree (a search still running), each move
        // is its own edit, in order, as `changes` has them.
        if self.tree_alloc.is_empty() {
            return gems_first(
                kept.iter()
                    .filter(|m| tree || !passive(&m.change))
                    .map(|m| m.change.clone())
                    .collect(),
            );
        }
        // The other moves' edits, in order; the tree, if kept, before them
        // (a jewel goes in a socket the tree allocates).
        let others: Vec<Change> = kept
            .iter()
            .filter(|m| !passive(&m.change))
            .map(|m| m.change.clone())
            .collect();
        if !tree {
            return gems_first(others);
        }
        let tree_changes: Vec<Change> = self.changes().into_iter().filter(passive).collect();
        gems_first(tree_changes.into_iter().chain(others).collect())
    }

    /// What the uniques picked cost (gear, flasks, charms and jewels),
    /// added (those with a price), and how many have none. Jewels weren't
    /// counted until 2026-12-24, nor was their price shown on their rows: a
    /// friend of Ches found out on the trade site that one cost 10 divines.
    pub fn uniques_cost(&self) -> (f64, usize) {
        // Bought rares cost too (their price is in the same currency).
        let items = self.moves.iter().filter(|m| m.is_bought());
        let cost = items.clone().filter_map(|m| m.price).sum();
        (cost, items.filter(|m| m.price.is_none()).count())
    }

    /// The edits that make the search's build: the passive tree put in at
    /// once as the search ended it (played one by one, a refund takes the
    /// passives hanging from it along, and one refunded and taken back on
    /// the way may not come back), then its other moves in order.
    pub fn changes(&self) -> Vec<Change> {
        let passive = |c: &Change| matches!(c, Change::Alloc { .. } | Change::Dealloc { .. });
        if self.tree_alloc.is_empty() || !self.moves.iter().any(|m| passive(&m.change)) {
            return gems_first(self.moves.iter().map(|m| m.change.clone()).collect());
        }
        // The tree first: a jewel goes in a socket it allocates.
        let mut out = vec![Change::SetTree {
            nodes: self.tree_alloc.clone(),
            chosen: self.tree_chosen.clone(),
            weapon_sets: self.tree_weapon_sets.clone(),
        }];
        out.extend(
            self.moves
                .iter()
                .filter(|m| !passive(&m.change))
                .map(|m| m.change.clone()),
        );
        gems_first(out)
    }
}

/// A search's edits with the gems' before the rest, each kind in its order.
///
/// A gem's edit names its skill group by number, as the build had them when
/// the search began. An item that grants a skill (or a passive that does)
/// has a group of its own, gone with it: every group after it moves up one,
/// and a support meant for one skill went to the next, or was refused
/// (audit, 2026-12-26). Gems need nothing the other edits bring.
pub(crate) fn gems_first(changes: Vec<Change>) -> Vec<Change> {
    let (mut gems, rest): (Vec<_>, Vec<_>) = changes.into_iter().partition(|c| {
        matches!(
            c,
            Change::Gem { .. }
                | Change::AddGem { .. }
                | Change::RemoveGem { .. }
                | Change::Group { .. }
        )
    });
    gems.extend(rest);
    gems
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The deeper passive search is on unless turned off, and only being
    /// off is written: a long search's file is named by its set-up, and
    /// one kept from before the choice existed must still be found.
    #[test]
    fn the_deeper_passive_search_is_written_only_when_off() {
        let on = OptimizeRequest::default();
        let text = serde_json::to_string(&on).unwrap();
        assert!(!text.contains("deep_passives"), "{text}");
        let back: OptimizeRequest = serde_json::from_str(&text).unwrap();
        assert!(back.deep_passives);
        let off = OptimizeRequest {
            deep_passives: false,
            ..on
        };
        let back: OptimizeRequest =
            serde_json::from_str(&serde_json::to_string(&off).unwrap()).unwrap();
        assert!(!back.deep_passives);
    }

    /// The slider's place in a goal's name and in words, and searches
    /// kept from before it read as they were scored.
    #[test]
    fn the_balance_in_words() {
        let ask = |goal: &str, balance: Option<f64>, survival: f64| OptimizeRequest {
            goal: goal.into(),
            balance,
            survival,
            ..Default::default()
        };
        let label = |a: &OptimizeRequest| balance_label("Poison DPS", a);
        assert_eq!(label(&ask("PoisonDPS", Some(1.0), 0.0)), "Poison DPS");
        assert_eq!(
            label(&ask("PoisonDPS", Some(0.75), 0.0)),
            "Poison DPS 75%, EHP 25%"
        );
        assert_eq!(
            label(&ask("PoisonDPS", Some(0.0), 0.0)),
            "EHP only (Poison DPS not counted)"
        );
        // Kept from before the slider: the goal alone, or its old weight.
        assert_eq!(label(&ask("PoisonDPS", None, 0.0)), "Poison DPS");
        assert_eq!(ask("PoisonDPS", None, 3.0).dps_share(), 0.25);
        assert_eq!(ask("defence", Some(0.3), 0.0).dps_share(), 1.0);

        assert_eq!(
            balance_words(100, "DPS"),
            "Only DPS counts: EHP is given up for any of it."
        );
        assert_eq!(
            balance_words(0, "DPS"),
            "Only EHP counts: DPS is given up for any of it."
        );
        assert_eq!(
            balance_words(75, "DPS"),
            "1% more DPS counts as much as 3% more EHP."
        );
        assert_eq!(
            balance_words(50, "DPS"),
            "1% more DPS counts the same as 1% more EHP."
        );
        assert_eq!(
            balance_words(40, "DPS"),
            "1% more EHP counts as much as 1.5% more DPS."
        );
    }

    /// The set-up of a long search kept from before the slider is written
    /// as it was: its file is named by that text.
    #[test]
    fn a_set_up_without_a_balance_is_written_as_before() {
        let text = serde_json::to_string(&OptimizeRequest::default()).unwrap();
        assert!(
            !text.contains("balance") && !text.contains("survival"),
            "{text}"
        );
        let old: OptimizeRequest =
            serde_json::from_str(&text.replacen('{', r#"{"survival":1.5,"#, 1)).unwrap();
        assert_eq!(old.dps_share(), 0.4);
        assert!(serde_json::to_string(&old).unwrap().contains("survival"));
    }

    /// Life recovery is named beside the slider's place, so two searches
    /// that differ by it are told apart, and only where it counts.
    #[test]
    fn life_recovery_is_part_of_what_is_asked() {
        let ask = |balance, recovery| OptimizeRequest {
            balance,
            recovery,
            ..Default::default()
        };
        assert_eq!(
            balance_label("DPS", &ask(Some(0.75), Some(10.0))),
            "DPS 75%, EHP 25%, life regen over 10 s"
        );
        // At full DPS EHP isn't counted, nor what's added to it.
        assert_eq!(balance_label("DPS", &ask(Some(1.0), Some(10.0))), "DPS");
        assert_eq!(ask(None, Some(10.0)).recovery_counted(), None);
        // Not asked, a set-up is written as before it existed: a long
        // search's file is named by it.
        let text = serde_json::to_string(&ask(Some(0.75), None)).unwrap();
        assert!(!text.contains("recovery"), "{text}");
    }

    /// Where the life goes, as a sum that adds up as it's shown.
    #[test]
    fn life_back_in_words() {
        let mut back = LifeBack {
            leech: 73.47,
            cost: 76.0,
            net: -2.53,
            ..Default::default()
        };
        assert_eq!(
            back.words(),
            "While attacking: 0 regeneration + 73 leech - 76 skill cost = -3 life per second."
        );
        back.drain = 87.4;
        assert!(
            back.words()
                .contains("- 76 skill cost - 87 drained = -90 life")
        );
        (back.cost, back.drain) = (0.0, 0.0);
        back.with_es = true;
        assert_eq!(
            back.words(),
            "While attacking: 0 regeneration + 73 leech = 73 life and Energy Shield per second."
        );
    }

    /// Each move's life recovery is its own, from where the build began.
    #[test]
    fn each_moves_life_back_adds_up() {
        let info: OptimizeInfo = serde_json::from_str(
            r#"{"two_sides": true, "goal": "damage", "before": {"score": 100, "life_back": -3},
                "after": {"score": 100, "life_back": 217}, "moves": [
                {"kind": "item", "text": "a", "gain": "", "score_after": 1,
                 "change": {"kind": "alloc", "node": 1}, "sides": {"goal": 1, "ehp": 1, "life_back": 47}},
                {"kind": "item", "text": "b", "gain": "", "score_after": 1,
                 "change": {"kind": "alloc", "node": 2}, "sides": {"goal": 1, "ehp": 1, "life_back": 217}}
            ]}"#,
        )
        .unwrap();
        let steps: Vec<f64> = info
            .step_sides()
            .iter()
            .filter_map(|s| s.as_ref()?.life_back)
            .collect();
        assert_eq!(steps, [50.0, 170.0]);
        let line = "Life back while attacking: -3/s, then +217/s";
        assert!(info.summary().iter().any(|l| l == line));
    }

    /// Each move's DPS and EHP, against the start, add up to the whole.
    #[test]
    fn each_moves_two_sides_add_up() {
        let info: OptimizeInfo = serde_json::from_str(
            r#"{"two_sides": true, "goal_start": 100, "moves": [
                {"kind": "passive", "text": "a", "gain": "", "score_after": 1,
                 "change": {"kind": "alloc", "node": 1}, "sides": {"goal": 0.97, "ehp": 1.25}},
                {"kind": "passive", "text": "b", "gain": "", "score_after": 1,
                 "change": {"kind": "alloc", "node": 2}, "sides": {"goal": 1.07, "ehp": 1.25}}
            ]}"#,
        )
        .unwrap();
        assert!(info.two_sides);
        let steps: Vec<Sides> = info.step_sides().into_iter().flatten().collect();
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} {b}");
        near(steps[0].goal, -3.0);
        near(steps[0].ehp, 25.0);
        near(steps[1].goal, 10.0);
        near(steps[1].ehp, 0.0);
    }

    const ANSWER: &str = r#"{
        "ok": true,
        "goals": [{"stat": "PoisonDPS", "label": "Poison DPS"}, {"stat": "Life", "label": "Life"}],
        "spare_points": 3, "used_points": 80, "level": 60,
        "edits": {"undo": 0, "redo": 0, "unsaved": false},
        "goal": "PoisonDPS",
        "before": {"score": 100, "dps": 50, "life": 900, "ehp": 2000, "FireResist": 75},
        "after": {"score": 150, "dps": 60, "life": 900, "ehp": 1900, "FireResist": 75},
        "moves": [
            {"kind": "gem", "text": "Deadly Poison II in place of Brutality I",
             "change": {"kind": "add_gem", "group": 2, "name": "Deadly Poison II", "replace": 3},
             "gain": "+20.0%", "score_after": 120},
            {"kind": "item", "text": "Snakebite in Gloves",
             "change": {"kind": "add_item", "source": "unique", "name": "Snakebite, Assassin's Mitts",
                        "wear": true, "slot": "Gloves"},
             "gain": "+10.0%", "score_after": 132},
            {"kind": "respec", "text": "Refund Hale", "change": {"kind": "dealloc", "node": 7},
             "gain": "-1.0%", "score_after": 130.7},
            {"kind": "passive", "text": "Allocate Toxic (+1 on the way)",
             "change": {"kind": "alloc", "node": 42}, "gain": "+14.8%", "score_after": 150}
        ],
        "lines": [{"text": "+20% Poison DPS", "good": true}],
        "tried": 1234, "seconds": 12.5, "out_of_time": false, "notes": [],
        "skill": "Viper Strike", "dps_stat": "CombinedAvg", "dps": 50
    }"#;

    #[test]
    fn reads_the_helpers_answer() {
        let info: OptimizeInfo = serde_json::from_str(ANSWER).unwrap();
        assert_eq!(info.moves.len(), 4);
        assert_eq!(info.spare_points, Some(3));
        assert_eq!(info.build.skill.as_deref(), Some("Viper Strike"));
        assert_eq!(
            info.changes(),
            vec![
                Change::AddGem {
                    group: 2,
                    name: "Deadly Poison II".into(),
                    replace: Some(3)
                },
                Change::AddItem {
                    item: crate::pob::NewItem::Unique {
                        name: "Snakebite, Assassin's Mitts".into()
                    },
                    wear: true,
                    slot: Some("Gloves".into()),
                    active: false
                },
                Change::Dealloc { node: 7 },
                Change::Alloc {
                    node: 42,
                    attribute: None,
                    weapon_set: None
                },
            ]
        );
        assert_eq!(info.moves[2].kind_label(), "Refund");
        assert!((info.gain_pct().unwrap() - 50.0).abs() < 1e-9);
    }

    #[test]
    fn sums_up_the_goal_then_damage_and_ehp() {
        let info: OptimizeInfo = serde_json::from_str(ANSWER).unwrap();
        assert_eq!(
            info.summary(),
            vec![
                "Poison DPS 100 to 150 (+50.0%)",
                "Damage 50.0 to 60.0 (+20.0%)",
                "EHP 2,000 to 1,900 (-5.0%)",
            ]
        );
    }

    #[test]
    fn a_percentage_from_next_to_nothing_is_dropped() {
        let t = |s: &str| tidy_line(s);
        assert_eq!(
            t("+361.7 Total DoT DPS (+123740566.4%)").as_deref(),
            Some("+361.7 Total DoT DPS")
        );
        assert_eq!(
            t("+162 Total Life (+29.1%)").as_deref(),
            Some("+162 Total Life (+29.1%)")
        );
        assert_eq!(
            t("-14.5% Movement Speed Modifier").as_deref(),
            Some("-14.5% Movement Speed Modifier")
        );
        assert_eq!(t("+0.0 Ignite DPS (+2611.5%)"), None);
        assert_eq!(t("-0.0 Ignite DPS"), None);
        assert_eq!(t("+1,234 Armour").as_deref(), Some("+1,234 Armour"));
    }

    #[test]
    fn the_mana_while_attacking_reads_plainly() {
        let mut info: OptimizeInfo = serde_json::from_str(ANSWER).unwrap();
        let b = info.before.as_mut().unwrap();
        b.mana_net = Some(2.14);
        let a = info.after.as_mut().unwrap();
        a.mana_net = Some(-3.5);
        a.mana_seconds = Some(14.2);
        assert_eq!(
            info.summary().last().unwrap(),
            "Mana attacking nonstop: keeps up (+2.1/s), then lasts 14s (-3.5/s)"
        );
    }

    /// The summary says what a plan does to stuns, only when it changes it.
    #[test]
    fn what_a_plan_does_to_stuns_reads_plainly() {
        let mut info: OptimizeInfo = serde_json::from_str(ANSWER).unwrap();
        let says = |info: &OptimizeInfo| {
            info.summary()
                .into_iter()
                .find(|line| line.contains("Stuns"))
        };
        assert_eq!(says(&info), None, "an answer from before the numbers");
        let b = info.before.as_mut().unwrap();
        b.stun_threshold = Some(5506.6);
        b.stun_chance = Some(0.0);
        let a = info.after.as_mut().unwrap();
        a.stun_threshold = Some(3518.0);
        a.stun_chance = Some(24.3);
        assert_eq!(
            says(&info).unwrap(),
            "Stuns: threshold 5,507 (0% of average hits stun), \
             then threshold 3,518 (24% of average hits stun)"
        );
        info.after.as_mut().unwrap().stun_immune = true;
        assert_eq!(
            says(&info).unwrap(),
            "Stuns: threshold 5,507 (0% of average hits stun), then can't be stunned"
        );
        info.after = info.before.clone();
        assert_eq!(says(&info), None, "unchanged: not said");
    }

    /// The stun rule is on unless turned off, and only written when off:
    /// a long search's file is named by its set-up, so one kept from
    /// before the rule must still read as the same search.
    #[test]
    fn stun_protection_is_kept_unless_turned_off() {
        let text = serde_json::to_string(&OptimizeRequest::default()).unwrap();
        assert!(!text.contains("keep_stuns"), "{text}");
        let back: OptimizeRequest = serde_json::from_str(&text).unwrap();
        assert!(back.keep_stuns);
        let off = OptimizeRequest {
            keep_stuns: false,
            ..back
        };
        let text = serde_json::to_string(&off).unwrap();
        let back: OptimizeRequest = serde_json::from_str(&text).unwrap();
        assert!(!back.keep_stuns);
    }

    /// "Allocate Jewel Socket, for the jewel below", in a list with no
    /// jewel below it (Ches's friend, 2026-12-24): each socket names its
    /// own jewel, by the socket.
    #[test]
    fn a_sockets_row_names_the_jewel_it_is_for() {
        let moves: Vec<Move> = [
            ("Allocate Jewel Socket (+2 on the way), for the jewel below",
             r#"{"kind":"alloc","node":11}"#),
            ("Allocate Jewel Socket, for the jewel below", r#"{"kind":"alloc","node":22}"#),
            ("Allocate Jewel Socket, for the jewel below", r#"{"kind":"alloc","node":33}"#),
            ("Test Spark (from the build's items) in a new jewel socket 22",
             r#"{"kind":"wear","slot":"Jewel 22","id":4}"#),
            ("Heart in the Well in a new jewel socket 11",
             r#"{"kind":"add_item","source":"unique","name":"Heart in the Well, Diamond","wear":true,"slot":"Jewel 11"}"#),
        ]
        .into_iter()
        .map(|(text, change)| {
            serde_json::from_value(serde_json::json!({
                "kind": "passive", "text": text, "gain": "", "score_after": 1.0,
                "change": serde_json::from_str::<serde_json::Value>(change).unwrap(),
            }))
            .unwrap()
        })
        .collect();
        assert_eq!(
            words(&moves, &moves[0]),
            "Allocate Jewel Socket (+2 on the way), for Heart in the Well"
        );
        assert_eq!(
            words(&moves, &moves[1]),
            "Allocate Jewel Socket, for Test Spark (you have it)"
        );
        // No jewel in it after all: nothing promised.
        assert_eq!(words(&moves, &moves[2]), "Allocate Jewel Socket");
        assert_eq!(words(&moves, &moves[4]), moves[4].text);
    }

    /// A build that starts short of what its gear needs says so, and that
    /// the plan makes up for it; one that isn't says nothing.
    #[test]
    fn what_a_build_is_short_of_in_words() {
        let mut info: OptimizeInfo = serde_json::from_value(serde_json::json!({
            "goal": "damage",
            "before": {"score": 1.0, "short": {"Dex": 2.5, "Str": 10}},
            "after": {"score": 1.0},
        }))
        .unwrap();
        let said = |info: &OptimizeInfo| info.summary().pop().unwrap();
        assert_eq!(
            said(&info),
            "Requirements: was 10 Strength and 3 Dexterity short, now met"
        );
        info.after = info.before.clone();
        assert!(!said(&info).starts_with("Requirements"));
    }

    /// An attribute passive switched to another attribute isn't bought: its
    /// row stands while the passive does, and a refund after it still shows.
    #[test]
    fn a_switched_passive_is_no_purchase() {
        let mut info: OptimizeInfo = serde_json::from_value(serde_json::json!({
            "moves": [
                {"kind": "passive", "text": "Change", "gain": "", "switched": true,
                 "change": {"kind": "alloc", "node": 1, "attribute": "Dexterity"}},
                {"kind": "respec", "text": "Refund", "gain": "",
                 "change": {"kind": "dealloc", "node": 1}},
            ],
            "tree_alloc": [2],
        }))
        .unwrap();
        assert!(info.undone(0) && !info.undone(1));
        info.moves.truncate(1);
        info.tree_alloc = vec![1, 2];
        assert!(!info.undone(0));
    }

    #[test]
    fn a_refund_taken_back_later_is_undone() {
        let mv = |change: Change| Move {
            kind: "passive".into(),
            text: String::new(),
            change,
            skill: None,
            gain: String::new(),
            score_after: 0.0,
            sides: None,
            price: None,
            net: None,
            lineage: false,
            way: Vec::new(),
            wanted: false,
            switched: false,
            rare: None,
            trade_ref: None,
            listing: None,
            lines: Vec::new(),
            tip: Vec::new(),
            item_text: None,
        };
        let mut info = OptimizeInfo {
            moves: vec![
                mv(Change::Dealloc { node: 1 }),
                mv(Change::Dealloc { node: 2 }),
                mv(Change::Alloc {
                    node: 3,
                    attribute: None,
                    weapon_set: None,
                }),
                mv(Change::Alloc {
                    node: 4,
                    attribute: None,
                    weapon_set: None,
                }),
            ],
            ..Default::default()
        };
        // While it runs there's no tree yet: nothing is hidden.
        assert!((0..4).all(|at| !info.undone(at)));
        // A passive refunded and taken again changes nothing: neither shows.
        info.moves.push(mv(Change::Alloc {
            node: 2,
            attribute: None,
            weapon_set: None,
        }));
        assert!(info.undone(1) && info.undone(4));
        // Taken, refunded, taken: the last stands.
        info.moves.push(mv(Change::Dealloc { node: 3 }));
        info.moves.push(mv(Change::Alloc {
            node: 3,
            attribute: None,
            weapon_set: None,
        }));
        assert!(info.undone(2) && info.undone(5) && !info.undone(6));
        info.moves.truncate(4);
        // 1 came back (on the way to 3); 4 was refunded again.
        info.tree_alloc = vec![1, 3, 9];
        assert_eq!(
            (0..5).map(|at| info.undone(at)).collect::<Vec<_>>(),
            [true, false, false, true, false]
        );
    }

    #[test]
    fn a_dry_answer_has_no_summary() {
        let info: OptimizeInfo = serde_json::from_str(
            r#"{"ok": true, "goals": [], "spare_points": 0, "edits": {"undo":0,"redo":0,"unsaved":false}}"#,
        )
        .unwrap();
        assert!(info.summary().is_empty());
        assert!(info.moves.is_empty());
        assert_eq!(info.gain_pct(), None);
    }

    /// Ches (2026-12-23): with only Anoints ticked the search was sent no
    /// prices, so with a budget on the amulet it tried none. Every kind a
    /// budget holds by price asks for them on its own.
    #[test]
    fn each_kind_a_budget_holds_needs_prices() {
        let none = OptimizeRequest {
            items: false,
            rares: false,
            anoints: false,
            jewels: false,
            socketables: false,
            flasks: false,
            ..OptimizeRequest::default()
        };
        assert!(!none.needs_prices(), "gems and passives cost nothing");
        type Tick = fn(&mut OptimizeRequest);
        let kinds: [(&str, Tick); 6] = [
            ("uniques", |r| r.items = true),
            ("anoints", |r| r.anoints = true),
            ("jewels", |r| r.jewels = true),
            ("socketables", |r| r.socketables = true),
            ("flasks", |r| r.flasks = true),
            ("bought rares", |r| {
                r.rares = true;
                r.rares_from = RareSource::Trade;
            }),
        ];
        for (name, tick) in kinds {
            let mut r = none.clone();
            tick(&mut r);
            assert!(r.needs_prices(), "{name}");
        }
        let mut r = none.clone();
        r.rares = true;
        r.rares_from = RareSource::Craft;
        assert!(!r.needs_prices(), "a crafted rare has no price");
    }

    #[test]
    fn uniques_are_priced_at_their_cheapest_uncorrupted_listing() {
        let rates: crate::ninja::ExchangeOverview = serde_json::from_str(
            r#"{"core": {"primary": "exalted", "secondary": "divine", "items": [],
                         "rates": {"divine": 0.01}},
                "lines": [{"id": "divine", "primaryValue": 100}], "items": []}"#,
        )
        .unwrap();
        let rates = Rates::from_overview(&rates).unwrap();
        let uniques: ItemOverview = serde_json::from_str(
            r#"{"core": {"primary": "exalted", "secondary": "divine", "items": [], "rates": {}},
                "lines": [
                  {"name": "Plaguefinger", "baseType": "Leather Gloves", "primaryValue": 12},
                  {"name": "Plaguefinger", "baseType": "Leather Gloves", "primaryValue": 3,
                   "corrupted": true},
                  {"name": "Plaguefinger", "baseType": "Leather Gloves", "primaryValue": 9},
                  {"name": "Mageblood", "baseType": "Heavy Belt", "primaryValue": 25000}
                ]}"#,
        )
        .unwrap();
        let p = UniquePrices::from_overviews(&[uniques], Some(&rates), "exalted");
        assert_eq!(p.currency, "exalted");
        assert_eq!(p.prices.get("Plaguefinger"), Some(&9.0));
        assert_eq!(p.prices.get("Mageblood"), Some(&25000.0));
        assert_eq!(p.per_divine, Some(100.0));
        assert_eq!(p.show(9.0), "9 ex");
        assert_eq!(p.show(25000.0), "250 div");
    }

    /// Runes, soul cores and idols are priced beside the uniques (a slot's
    /// budget holds what's socketed in it too, Ches 2026-12-19), put in
    /// the uniques' currency; a unique of the same name keeps its own, and
    /// one the rates can't convert is left out.
    #[test]
    fn socketables_are_priced_beside_the_uniques() {
        let rates: crate::ninja::ExchangeOverview = serde_json::from_str(
            r#"{"core": {"primary": "exalted", "secondary": "divine", "items": [],
                         "rates": {"divine": 0.01}},
                "lines": [{"id": "divine", "primaryValue": 100}], "items": []}"#,
        )
        .unwrap();
        let rates = Rates::from_overview(&rates).unwrap();
        let uniques: ItemOverview = serde_json::from_str(
            r#"{"core": {"primary": "exalted", "secondary": "divine", "items": [], "rates": {}},
                "lines": [{"name": "Atziri's Rule", "baseType": "Idol", "primaryValue": 7}]}"#,
        )
        .unwrap();
        let mut p = UniquePrices::from_overviews(&[uniques], Some(&rates), "exalted");
        let runes: crate::ninja::ExchangeOverview = serde_json::from_str(
            r#"{"core": {"primary": "divine", "secondary": "exalted", "items": [], "rates": {}},
                "items": [{"id": "a", "name": "Greater Iron Rune"},
                          {"id": "b", "name": "Atziri's Rule"},
                          {"id": "c", "name": "Unlisted Rune"}],
                "lines": [{"id": "a", "primaryValue": 2}, {"id": "b", "primaryValue": 1}]}"#,
        )
        .unwrap();
        p.add_exchange(&runes);
        assert_eq!(p.prices.get("Greater Iron Rune"), Some(&200.0));
        assert_eq!(p.prices.get("Atziri's Rule"), Some(&7.0));
        assert_eq!(p.prices.get("Unlisted Rune"), None);
        // Without rates, only a category in the prices' own currency.
        let mut bare = UniquePrices {
            currency: "exalted".into(),
            ..UniquePrices::default()
        };
        bare.add_exchange(&runes);
        assert!(bare.prices.is_empty());
    }

    /// The window keeps its unique budget between runs. A budget of 50
    /// set while prices came in exalted must still mean 50 exalted once
    /// they come in divines (the display currency changed): read as a
    /// bare number it became 50 divines, letting through uniques worth
    /// 400 times as much (build-math audit).
    #[test]
    fn a_kept_budget_keeps_its_currency() {
        let rates: crate::ninja::ExchangeOverview = serde_json::from_str(
            r#"{"core": {"primary": "divine", "secondary": "exalted", "items": [],
                         "rates": {"exalted": 400}},
                "lines": [], "items": []}"#,
        )
        .unwrap();
        let rates = Rates::from_overview(&rates).unwrap();
        let p = UniquePrices::from_overviews(&[], Some(&rates), "divine");
        assert_eq!(p.currency, "divine");
        let close = |a: Option<f64>, b: f64| a.is_some_and(|a| (a - b).abs() < 1e-9);
        // 50 exalted, in the prices' divines.
        assert!(close(p.budget_from(50.0, Some("exalted")), 0.125));
        // Already in the prices' currency, or kept before the currency was
        // (taken as the prices' own, as it always was).
        assert!(close(p.budget_from(2.0, Some("divine")), 2.0));
        assert!(close(p.budget_from(2.0, None), 2.0));
        // A currency nothing converts: no budget rather than a wrong one.
        assert_eq!(p.budget_from(5.0, Some("mirror")), None);
        // Prices read from a file (no rates): only divines convert, by
        // per_divine.
        let file = UniquePrices {
            currency: "exalted".into(),
            per_divine: Some(400.0),
            ..UniquePrices::default()
        };
        assert!(close(file.budget_from(0.5, Some("divine")), 200.0));
        assert_eq!(file.budget_from(5.0, Some("chaos")), None);
    }

    /// Ches (2026-12-19): budgets can be set in any currency, not only
    /// exalted, so the window converts between two currencies neither of
    /// which need be the prices' own (exalted budgets, divine prices).
    #[test]
    fn a_budget_converts_between_any_two_currencies() {
        let rates: crate::ninja::ExchangeOverview = serde_json::from_str(
            r#"{"core": {"primary": "divine", "secondary": "exalted", "items": [],
                         "rates": {"exalted": 400, "chaos": 20}},
                "lines": [], "items": []}"#,
        )
        .unwrap();
        let rates = Rates::from_overview(&rates).unwrap();
        let p = UniquePrices::from_overviews(&[], Some(&rates), "exalted");
        let close = |a: Option<f64>, b: f64| a.is_some_and(|a| (a - b).abs() < 1e-9);
        // 2 divines are 40 chaos, and 40 chaos are 800 exalted.
        assert!(close(p.convert(2.0, "divine", "chaos"), 40.0));
        assert!(close(p.convert(40.0, "chaos", "exalted"), 800.0));
        assert!(close(p.convert(3.0, "chaos", "chaos"), 3.0));
        assert_eq!(p.convert(1.0, "mirror", "divine"), None);
        // A price file converts its own currency and divines, both ways.
        let file = UniquePrices {
            currency: "exalted".into(),
            per_divine: Some(400.0),
            ..UniquePrices::default()
        };
        assert!(close(file.convert(200.0, "exalted", "divine"), 0.5));
        assert!(close(file.convert(0.5, "divine", "exalted"), 200.0));
        assert_eq!(file.convert(1.0, "chaos", "divine"), None);
    }

    #[test]
    fn a_passive_is_found_by_its_name_or_what_it_gives() {
        let p = PassiveChoice {
            id: 1,
            name: "Shadow Dancing".into(),
            kind: "Notable".into(),
            alloc: false,
            stats: vec!["10% increased Movement Speed while Stealthed".into()],
        };
        assert!(p.matches("movement stealth"));
        assert!(p.matches("shadow"));
        assert!(!p.matches("movement life"));
        assert!(!p.matches("  "));
    }

    #[test]
    fn the_uniques_picked_are_added_up() {
        let mut info: OptimizeInfo = serde_json::from_str(ANSWER).unwrap();
        assert_eq!(info.uniques_cost(), (0.0, 1));
        info.moves[1].price = Some(9.0);
        assert_eq!(info.uniques_cost(), (9.0, 0));
    }

    const RARE_MOVE: &str = r#"{
        "kind": "rare", "text": "A rare Engraved Knife in Weapon 2", "gain": "+320.6%",
        "change": {"kind": "add_item", "source": "text", "item": "Rarity: RARE\nOptimizer's Pick\nEngraved Knife",
            "wear": true, "slot": "Weapon 2"},
        "rare": {"base": "Engraved Knife", "item_level": 46, "level": 36,
            "implicits": ["Damage of Ambushing Hits with this weapon is Lucky"],
            "mods": [
                {"kind": "prefix", "lines": ["122% increased Physical Damage"]},
                {"kind": "prefix", "lines": ["Adds 13 to 22 Physical Damage"]},
                {"kind": "prefix", "lines": ["40% increased Physical Damage", "+85 to Accuracy Rating"]},
                {"kind": "suffix", "lines": ["+18% to Critical Damage Bonus"]},
                {"kind": "suffix", "lines": ["+23 to Dexterity"]}
            ]}
    }"#;

    #[test]
    fn a_rare_reads_as_the_games_copy_with_each_mod_under_its_header() {
        let m: Move = serde_json::from_str(RARE_MOVE).unwrap();
        assert_eq!(m.kind_label(), "Rare");
        let rare = m.rare.as_ref().unwrap();
        assert_eq!(rare.lines().count(), 6);
        let item = crate::parse::parse(&rare.game_text()).unwrap();
        assert_eq!(item.rarity, crate::item::Rarity::Rare);
        assert_eq!(item.name, RARE_NAME);
        assert_eq!(item.base_type.as_deref(), Some("Engraved Knife"));
        assert_eq!(item.item_level, Some(46));
        assert!(item.unparsed_lines.is_empty(), "{:?}", item.unparsed_lines);
        let kinds: Vec<(crate::item::ModKind, Option<crate::item::Affix>, usize)> = item
            .mods
            .iter()
            .map(|m| (m.kind, m.affix, m.lines.len()))
            .collect();
        use crate::item::{Affix, ModKind};
        assert_eq!(
            kinds,
            [
                (ModKind::Implicit, None, 1),
                (ModKind::Explicit, Some(Affix::Prefix), 1),
                (ModKind::Explicit, Some(Affix::Prefix), 1),
                (ModKind::Explicit, Some(Affix::Prefix), 2),
                (ModKind::Explicit, Some(Affix::Suffix), 1),
                (ModKind::Explicit, Some(Affix::Suffix), 1),
            ]
        );
        // Its search is of daggers like it.
        assert_eq!(
            crate::category::trade_category(&item),
            Some("weapon.dagger")
        );
    }

    #[test]
    fn a_move_without_a_rare_says_none() {
        let mut m: Move = serde_json::from_str(RARE_MOVE).unwrap();
        m.rare = None;
        let back: Move = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(back.rare, None);
    }

    #[test]
    fn the_request_says_if_it_searches_anything() {
        let mut r = OptimizeRequest {
            gems: false,
            items: false,
            respec: 0,
            ..Default::default()
        };
        assert!(r.searches_anything(), "anoints are still searched");
        r.anoints = false;
        r.jewels = false;
        r.socketables = false;
        r.flasks = false;
        assert!(r.searches_anything(), "rares are still searched");
        r.rares = false;
        assert!(!r.searches_anything());
        // Each kind alone is a search.
        for one in [
            |r: &mut OptimizeRequest| r.rares = true,
            |r: &mut OptimizeRequest| r.jewels = true,
            |r: &mut OptimizeRequest| r.socketables = true,
            |r: &mut OptimizeRequest| r.flasks = true,
        ] {
            let mut alone = r.clone();
            one(&mut alone);
            assert!(alone.searches_anything(), "{alone:?}");
        }
        r.respec = 2;
        assert!(r.searches_anything());
    }

    #[test]
    fn step_gains_add_up_to_the_whole_gain() {
        let info: OptimizeInfo = serde_json::from_str(ANSWER).unwrap();
        let steps = info.step_gains();
        assert_eq!(steps.len(), 4);
        assert!((steps[0] - 20.0).abs() < 1e-9);
        assert!((steps[1] - 12.0).abs() < 1e-9);
        assert!((steps[2] + 1.3).abs() < 1e-9);
        let total: f64 = steps.iter().sum();
        assert!((total - 50.0).abs() < 1e-9);
        // Against the 100 it started at.
        assert!((info.share_of_start(steps[1]).unwrap() - 12.0).abs() < 1e-9);
        assert_eq!(info.headline(), Some((100.0, 150.0)));
    }

    #[test]
    fn a_search_says_how_it_ended() {
        let mut info: OptimizeInfo = serde_json::from_str(ANSWER).unwrap();
        assert_eq!(info.ending(), Ending::Finished);
        info.out_of_time = true;
        assert_eq!(info.ending(), Ending::OutOfTime);
        info.stopped = true;
        assert_eq!(info.ending(), Ending::Stopped);
    }

    #[test]
    fn moves_left_out_are_not_put_in() {
        let info: OptimizeInfo = serde_json::from_str(ANSWER).unwrap();
        let groups: Vec<Group> = info.moves.iter().map(Move::group).collect();
        assert_eq!(
            groups,
            vec![Group::Gems, Group::Gear, Group::Passives, Group::Passives]
        );
        // The unique left out, the passives kept.
        let left_out = std::collections::BTreeSet::from([1]);
        let kept = info.changes_kept(&left_out, true);
        assert_eq!(kept.len(), 3);
        assert!(matches!(kept[0], Change::AddGem { .. }));
        assert!(matches!(kept[1], Change::Dealloc { node: 7 }));
        // The tree left out: the gem alone.
        let kept = info.changes_kept(&left_out, false);
        assert_eq!(kept.len(), 1);
        assert!(matches!(kept[0], Change::AddGem { .. }));
        // With the search's tree, it goes in as one edit, after the gems
        // (their groups' numbers are the build's as it was).
        let mut info = info;
        info.tree_alloc = vec![42, 1, 2];
        let kept = info.changes_kept(&std::collections::BTreeSet::new(), true);
        assert!(matches!(kept[0], Change::AddGem { .. }));
        assert!(matches!(kept[1], Change::SetTree { .. }));
        assert_eq!(kept.len(), 3);
        assert_eq!(kept, info.changes());
    }

    /// The tree unticked: a jewel for a socket it would have taken (as the
    /// passive itself or on the way to one) stays out with it, one for a
    /// socket the build has goes in.
    #[test]
    fn a_jewel_for_a_new_socket_goes_with_the_tree() {
        let mut info: OptimizeInfo = serde_json::from_str(ANSWER).unwrap();
        let passive = info
            .moves
            .iter()
            .position(|m| matches!(m.change, Change::Alloc { .. }));
        let passive = passive.expect("a passive taken");
        let Change::Alloc { node, .. } = info.moves[passive].change else {
            unreachable!()
        };
        info.moves[passive].way = vec![555];
        let jewel = info
            .moves
            .iter()
            .find(|m| matches!(m.change, Change::AddItem { .. }));
        let mut jewel = jewel.expect("an item put on").clone();
        for socket in [node, 555, 777] {
            if let Change::AddItem { slot, .. } = &mut jewel.change {
                *slot = Some(format!("Jewel {socket}"));
            }
            info.moves.push(jewel.clone());
        }
        let jewels = |tree: bool| {
            let kept = info.changes_kept(&std::collections::BTreeSet::new(), tree);
            let slots = kept.into_iter().filter_map(|c| match c {
                Change::AddItem { slot, .. } => slot,
                _ => None,
            });
            slots.filter(|s| s.starts_with("Jewel")).collect::<Vec<_>>()
        };
        assert_eq!(jewels(true).len(), 3);
        assert_eq!(jewels(false), ["Jewel 777"]);
    }

    #[test]
    fn a_rares_text_has_only_the_mods_ticked() {
        let rare = Rare {
            base: "Engraved Knife".into(),
            item_level: 75,
            level: 66,
            implicits: vec![],
            mods: vec![
                RareMod {
                    kind: "prefix".into(),
                    lines: vec!["142% increased Physical Damage".into()],
                },
                RareMod {
                    kind: "suffix".into(),
                    lines: vec!["+24 to Dexterity".into()],
                },
            ],
        };
        let text = rare.game_text_with(&[true, false]);
        assert!(text.contains("142% increased Physical Damage"));
        assert!(!text.contains("Dexterity"));
        assert_eq!(rare.game_text(), rare.game_text_with(&[true, true]));
        let none = rare.game_text_with(&[false, false]);
        assert!(!none.contains("Modifier"));
        assert!(pricer_core_parse_ok(&text));
    }

    fn pricer_core_parse_ok(text: &str) -> bool {
        crate::parse(text).is_ok()
    }

    /// Both weapon sets: each set's numbers named, set 2's from its own
    /// numbers; the tree's sets go into the plan's tree; a set 2 share is
    /// what's left of set 1's.
    #[test]
    fn both_weapon_sets_read_as_each_sets_own() {
        let n = |score: f64, dps: f64, ehp: f64| Numbers {
            score,
            dps: Some(dps),
            ehp: Some(ehp),
            ..Default::default()
        };
        let mut before = n(100.0, 100.0, 1000.0);
        before.set2 = Some(Box::new(n(50.0, 200.0, 900.0)));
        let mut after = n(120.0, 120.0, 1000.0);
        after.set2 = Some(Box::new(n(75.0, 210.0, 990.0)));
        let info = OptimizeInfo {
            goal: Some("damage".into()),
            before: Some(before),
            after: Some(after),
            weapon_set2: Some(WeaponSet2 {
                skill: Some("High Velocity Rounds".into()),
                goal: Some("PoisonDPS".into()),
                ..Default::default()
            }),
            tree_alloc: vec![1, 2, 3],
            tree_weapon_sets: Some(BTreeMap::from([("2".to_owned(), 1), ("3".to_owned(), 2)])),
            moves: vec![Move {
                kind: "passive".into(),
                text: "Allocate X (weapon set 1)".into(),
                change: Change::Alloc {
                    node: 2,
                    attribute: None,
                    weapon_set: Some(1),
                },
                skill: None,
                gain: "set 1 +20.0%, set 2 0%".into(),
                score_after: 0.0,
                sides: None,
                price: None,
                net: None,
                lineage: false,
                way: Vec::new(),
                wanted: false,
                switched: false,
                rare: None,
                trade_ref: None,
                listing: None,
                lines: Vec::new(),
                tip: Vec::new(),
                item_text: None,
            }],
            ..Default::default()
        };
        let lines = info.summary();
        assert_eq!(lines[0], "Set 1: Damage 100 to 120 (+20.0%)", "{lines:?}");
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("Set 2: ") && l.contains("50.0 to 75.0 (+50.0%)")),
            "{lines:?}"
        );
        assert!(
            lines.contains(&"Set 2: Damage 200 to 210 (+5.0%)".to_owned()),
            "{lines:?}"
        );
        assert!(
            lines.contains(&"Set 2: EHP 900 to 990 (+10.0%)".to_owned()),
            "{lines:?}"
        );
        // The plan's tree names each passive's set.
        let tree = serde_json::to_value(&info.changes()[0]).unwrap();
        assert_eq!(tree["weapon_sets"], serde_json::json!({ "2": 1, "3": 2 }));
        // A helper that didn't say: the build's own sets are left alone.
        let old = OptimizeInfo {
            tree_weapon_sets: None,
            ..info.clone()
        };
        assert!(
            serde_json::to_value(&old.changes()[0])
                .unwrap()
                .get("weapon_sets")
                .is_none()
        );
        let ws = WeaponSets {
            weight: 0.6,
            ..Default::default()
        };
        assert_eq!(ws.shares(), (60, 40));
        // As the window and CLI send it, and the defaults read back.
        let back: WeaponSets = serde_json::from_str(r#"{"skill": "Viper Strike"}"#).unwrap();
        assert_eq!((back.goal.as_str(), back.weight), ("damage", 0.5));
    }
}
