//! "Top mods": the few mods a rare's price hangs on, searched instead of
//! all of them.
//!
//! Why this exists (Ches, 2026-12-19): the default search used to turn on
//! every mod that isn't filler, plus DPS and every defence, and ask for all
//! of them at once. That finds items almost identical to the one checked,
//! which are scarce, so the answer often rested on a handful of listings,
//! a great mod counted no more than a middling one, and a search that found
//! fewer than 5 (or none) cost a second and third search (spec rule 8):
//! two or three searches a rare, against a search limit of about 30 every
//! 5 minutes. Ches compared it with mrw-overlay-poe2
//! (github.com/kadircelebi/mrw-overlay-poe2, MIT), which prices better and
//! never hits the limits, and chose to port its "quick" preset
//! (`frontend/src/lib/pricePreset.ts` there):
//!
//! - each mod gets a worth, 0 to 10: what buyers pay for it at its best
//!   tier ([`WORTHS`], a judgement about the market, not game data), scaled
//!   by its tier ([`tier_share`]);
//! - the [`LIMIT`] best with a worth of [`FLOOR`] or more are searched, on
//!   any base of the class (the plan's category; the base stays a toggle);
//! - on a weapon, its DPS stands in for the damage lines, which it already
//!   contains: physical and elemental DPS each, when that kind is at least
//!   [`DPS_PART`] of the damage (theirs; a hybrid weapon searched by its
//!   physical DPS alone would match weapons without its elemental damage);
//!   on armour, its best defence stands in for the defence lines;
//! - an item with nothing worth [`FLOOR`] is still searched by its best.
//!
//! Where this differs from theirs, on purpose:
//! - pseudo totals (total resistance, life, attributes) take part in the
//!   ranking, worth their best part plus 0.3 of each other part (their
//!   rule for two affixes of one stat). Theirs ranks only the single lines,
//!   so a ring with three resistances searched one of them; the total is
//!   what buyers compare.
//! - fractured items and exceptional bases stay on the full search here
//!   (theirs searches them as crafting bases): the app already has "Price
//!   as a base" for that.
//!
//! The full search (every non-filler mod) stays one click away: the plan
//! keeps both selections ([`Selections`]) and the panel's "Search all mods" /
//! "Search top mods" swaps them. `quick_mods = false` in the config makes
//! the full one the default again.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::item::{ModKind, ParsedItem, Rarity};
use crate::query::QueryPlan;

/// How many mods (and DPS or a defence, which count as one) the top-mods
/// search asks for. Theirs; four is enough to tell a good rare from a
/// middling one without leaving too few listings.
pub const LIMIT: usize = 4;
/// The worth below which a mod is left out (theirs): a single resistance at
/// tier 3 (5.5 x 0.8 = 4.4) is in, a +strength (3.5 x 0.8) is out.
pub const FLOOR: f64 = 3.5;
/// A mod the table doesn't know: middling, so it can still be picked on an
/// item with little else.
const OTHER_WORTH: f64 = 4.0;
/// A weapon's main DPS (half its damage or more): what a weapon is bought
/// for above all.
const DPS_WORTH: f64 = 9.0;
/// A weapon's lesser kind of DPS, when it is still [`DPS_PART`] of the
/// damage (theirs): a real part of what the weapon does, but not the
/// reason it is bought.
const SECOND_DPS_WORTH: f64 = 6.0;
/// The share of a weapon's damage a kind of DPS needs to be searched by
/// (theirs). Below it, a few points of cold on a physical weapon say
/// nothing about its price, and would only narrow the search.
pub const DPS_PART: f64 = 0.3;

/// Which selection of mods a plan searches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Selection {
    /// The few mods the price hangs on (this module).
    Top,
    /// Every mod that isn't filler: the search before top mods existed.
    #[default]
    All,
}

/// The on/off state of every filter a selection decides, so the panel can
/// swap between the two without rebuilding the plan (the user's own edits
/// to bounds stay; only what is on changes).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Flags {
    pub stats: Vec<bool>,
    /// One for each of the plan's DPS filters, in its order.
    pub dps: Vec<bool>,
    pub defences: Vec<bool>,
}

impl Flags {
    fn of(plan: &QueryPlan) -> Self {
        Self {
            stats: plan.stats.iter().map(|s| s.enabled).collect(),
            dps: plan.dps.iter().map(|d| d.enabled).collect(),
            defences: plan.defences.iter().map(|d| d.enabled).collect(),
        }
    }

    fn apply(&self, plan: &mut QueryPlan) {
        // Only when the plan still has the filters these were taken from
        // (a plan edited elsewhere, e.g. "Price as a base", is left alone).
        if self.stats.len() != plan.stats.len()
            || self.dps.len() != plan.dps.len()
            || self.defences.len() != plan.defences.len()
        {
            return;
        }
        for (s, &on) in plan.stats.iter_mut().zip(&self.stats) {
            s.enabled = on;
        }
        for (d, &on) in plan.dps.iter_mut().zip(&self.dps) {
            d.enabled = on;
        }
        for (d, &on) in plan.defences.iter_mut().zip(&self.defences) {
            d.enabled = on;
        }
    }
}

/// Both selections of a plan that has a top-mods one.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Selections {
    pub top: Flags,
    pub all: Flags,
}

impl QueryPlan {
    /// Switches the plan to `to`, when it has both selections. Returns
    /// whether anything changed.
    pub fn select(&mut self, to: Selection) -> bool {
        let Some(both) = self.selections.clone() else {
            return false;
        };
        if self.selection == Some(to) {
            return false;
        }
        match to {
            Selection::Top => both.top.apply(self),
            Selection::All => both.all.apply(self),
        }
        self.selection = Some(to);
        true
    }
}

/// Whether an item gets a top-mods search: a magic or rare item that can
/// still be changed, with mods, of a kind priced by its mods.
///
/// Left on the full search, as theirs leaves them: corrupted, mirrored,
/// sanctified and unmodifiable items (finished: worth what they have),
/// normal and unidentified ones (priced as bases already), and waystones,
/// tablets, relics, flasks and charms (priced by their totals and base).
/// Fractured items stay too (see the module's notes).
pub fn applies(item: &ParsedItem, category: Option<&str>) -> bool {
    let f = &item.flags;
    let finished = f.corrupted || f.mirrored || f.sanctified || f.unmodifiable;
    let Some(c) = category else {
        return false;
    };
    matches!(item.rarity, Rarity::Magic | Rarity::Rare)
        && !f.unidentified
        && !f.fractured
        && !finished
        && !["map.", "sanctum.", "flask."]
            .iter()
            .any(|p| c.starts_with(p))
}

/// Gives each stat its worth (always: the panel shows them either way)
/// and, with `select` (`quick_mods`) and for an item [`applies`] holds for,
/// keeps both selections on the plan and starts it on top mods. `totals`
/// are the pseudo totals' places in `plan.stats` and their parts' places.
pub fn apply(
    plan: &mut QueryPlan,
    item: &ParsedItem,
    totals: &[(usize, Vec<usize>)],
    select: bool,
) {
    let category = plan.category.clone();
    let category = category.as_deref();
    let class = Class::of(category);

    // Each mod line's own worth, kept on the plan either way. Totals get
    // theirs from their parts below; the open-affix counts get none.
    for s in plan.stats.iter_mut().filter(|s| s.kind != ModKind::Pseudo) {
        s.worth = Some(round2(mod_worth(&s.text, class) * tier_share(s.tier)));
    }
    // A total: its best part, plus 0.3 of each other part. Only the item's
    // own rolls count: an implicit (a ruby ring's fire resistance) comes
    // with every ring of the base, so it adds nothing to this one's worth
    // (it still adds to the total's value, which is what is searched).
    for (at, parts) in totals {
        let mut worths: Vec<f64> = parts
            .iter()
            .filter_map(|&i| plan.stats.get(i))
            .filter(|s| is_affix(s.kind))
            .filter_map(|s| s.worth)
            .collect();
        worths.sort_by(|a, b| b.total_cmp(a));
        let worth = worths.first().map_or(0.0, |best| {
            (best + worths.iter().skip(1).map(|w| w * 0.3).sum::<f64>()).min(10.0)
        });
        plan.stats[*at].worth = Some(round2(worth));
    }

    plan.totals = totals.to_vec();
    if !select || !applies(item, category) {
        return;
    }
    let all = Flags::of(plan);
    let dps = !plan.dps.is_empty() && class.is_weapon() && !class.is_caster();
    let picks = picks(plan, class, totals, &all, dps);

    let good: Vec<Pick> = picks
        .iter()
        .filter(|(w, _)| *w >= FLOOR)
        .take(LIMIT)
        .map(|(_, p)| *p)
        .collect();
    // A poor item still needs something to be searched by.
    let chosen = if good.is_empty() {
        picks.first().map(|(_, p)| vec![*p]).unwrap_or_default()
    } else {
        good
    };

    let mut top = Flags {
        stats: vec![false; plan.stats.len()],
        dps: vec![false; plan.dps.len()],
        defences: vec![false; plan.defences.len()],
    };
    for pick in &chosen {
        match *pick {
            Pick::Dps(d) => top.dps[d] = true,
            Pick::Defence(d) => top.defences[d] = true,
            Pick::Total(i) => top.stats[i] = true,
            Pick::Mod(m) => {
                // Every line of the mod the full search has on.
                for (i, s) in plan.stats.iter().enumerate() {
                    if s.mod_index == m && all.stats[i] && s.kind != ModKind::Pseudo {
                        top.stats[i] = true;
                    }
                }
            }
        }
    }
    // Mods that set how many affixes the item may have (Tenebrous
    // jewellery's implicits) change what every other mod is worth: always
    // searched (theirs).
    for (i, s) in plan.stats.iter().enumerate() {
        if all.stats[i] && s.trade_ids.iter().any(|id| AFFIX_COUNT.is_match(id)) {
            top.stats[i] = true;
        }
    }

    top.apply(plan);
    plan.selections = Some(Selections { top, all });
    plan.selection = Some(Selection::Top);
}

/// What can be picked, and what turning it on means.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Pick {
    /// Every line of the mod with this `mod_index`.
    Mod(usize),
    /// The pseudo total at this place in `plan.stats`.
    Total(usize),
    /// The DPS filter at this place in `plan.dps`.
    Dps(usize),
    /// The defence filter at this place in `plan.defences`.
    Defence(usize),
}

/// Everything the ranking can pick from, best first (equals in the item's
/// own order): the mods the full search (`all`) has on that are the item's
/// own rolls (an implicit is the base's; a rune can be bought and
/// socketed), the totals that start on in place of their parts, and:
/// - with `dps`, the weapon's DPS in place of its damage lines (theirs; a
///   caster weapon is bought for its spell mods, not its damage): each kind
///   that is [`DPS_PART`] of the damage, the main one worth [`DPS_WORTH`],
///   a lesser one [`SECOND_DPS_WORTH`];
/// - on armour, its best defence in place of its defence lines, worth the
///   best of them plus 0.5 for each other (theirs).
fn picks(
    plan: &QueryPlan,
    class: Class,
    totals: &[(usize, Vec<usize>)],
    all: &Flags,
    dps: bool,
) -> Vec<(f64, Pick)> {
    let mut picks: Vec<(f64, Pick)> = Vec::new();
    if dps {
        let total: f64 = plan.dps.iter().map(|d| d.value).sum();
        for (i, d) in plan.dps.iter().enumerate() {
            let share = d.value / total;
            if share >= DPS_PART {
                let worth = if share >= 0.5 {
                    DPS_WORTH
                } else {
                    SECOND_DPS_WORTH
                };
                picks.push((worth, Pick::Dps(i)));
            }
        }
    }
    let mut defence_worth = 0.0_f64;
    // The parts of totals that start on are searched through the total.
    let in_total: Vec<usize> = totals
        .iter()
        .filter(|(at, _)| all.stats[*at])
        .flat_map(|(_, parts)| parts.iter().copied())
        .collect();
    let mut mods: Vec<(usize, f64)> = Vec::new(); // mod_index -> best line
    for (i, s) in plan.stats.iter().enumerate() {
        if !all.stats[i] {
            continue;
        }
        if s.kind == ModKind::Pseudo {
            if totals.iter().any(|(at, _)| *at == i) {
                picks.push((s.worth.unwrap_or(0.0), Pick::Total(i)));
            }
            continue;
        }
        if !is_affix(s.kind) || in_total.contains(&i) {
            continue;
        }
        // Every line must be one (a filter summed from two mods has a line
        // for each: "103% increased Armour\n41% increased Armour").
        let all_lines = |re: &Regex| s.text.lines().all(|l| re.is_match(&wording(l)));
        if dps && all_lines(&DAMAGE_LINE) {
            continue;
        }
        let worth = s.worth.unwrap_or(0.0);
        if class.is_armour() && all_lines(&DEFENCE_LINE) {
            defence_worth = if defence_worth > 0.0 {
                defence_worth.max(worth) + 0.5
            } else {
                worth
            };
            continue;
        }
        match mods.iter_mut().find(|(m, _)| *m == s.mod_index) {
            Some((_, w)) => *w = w.max(worth),
            None => mods.push((s.mod_index, worth)),
        }
    }
    picks.extend(mods.into_iter().map(|(m, w)| (w, Pick::Mod(m))));
    let best_defence = plan
        .defences
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.value.total_cmp(&b.1.value))
        .map(|(i, _)| i);
    if let Some(d) = best_defence
        && defence_worth > 0.0
    {
        picks.push((round2(defence_worth), Pick::Defence(d)));
    }
    // Best first; equals keep the item's own order (a stable sort).
    picks.sort_by(|a, b| b.0.total_cmp(&a.0));
    picks
}

/// One of an item's mods (or a total, or its defence mods together) with
/// its worth: what the first look (`crate::triage`) weighs.
#[derive(Debug, Clone, PartialEq)]
pub struct Rated {
    /// The line as the item shows it ("+95 to maximum Life"), or
    /// "defence mods" for an armour piece's defence lines together.
    pub name: String,
    pub worth: f64,
}

/// An item's mods ranked by worth, best first, as the top-mods search
/// ranks them, but each weapon damage line on its own (a weapon's DPS is
/// worth a fixed 9 to the search, which says nothing of how good the
/// damage is). Empty for an item without a trade category.
pub fn rated(item: &ParsedItem) -> Vec<Rated> {
    let plan = crate::query::build(
        item,
        &crate::query::QueryOptions {
            stat_range_pct: 10,
            listing_status: crate::ListingStatus::Securable,
            match_base_type: false,
            collapse_listings: false,
            trade_stats: None,
            // The full search's filters: what the picks are taken from.
            quick_mods: false,
        },
    );
    let class = Class::of(plan.category.as_deref());
    let all = Flags::of(&plan);
    picks(&plan, class, &plan.totals, &all, false)
        .into_iter()
        .map(|(worth, pick)| Rated {
            name: match pick {
                Pick::Mod(m) => plan
                    .stats
                    .iter()
                    .filter(|s| s.mod_index == m && s.kind != ModKind::Pseudo)
                    .max_by(|a, b| a.worth.unwrap_or(0.0).total_cmp(&b.worth.unwrap_or(0.0)))
                    .map_or_else(String::new, |s| s.text.replace('\n', " / ")),
                Pick::Total(i) => plan.stats[i].text.clone(),
                Pick::Defence(_) => "defence mods".to_owned(),
                Pick::Dps(_) => "DPS".to_owned(),
            },
            worth,
        })
        .collect()
}

/// The item's own rolled mods, which the ranking picks from.
fn is_affix(kind: ModKind) -> bool {
    matches!(
        kind,
        ModKind::Explicit | ModKind::Fractured | ModKind::Crafted | ModKind::Desecrated
    )
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// What the item is, as far as worths go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    /// Wands and staves: bought for spells.
    Caster,
    /// Bought for minions and allies (and spells).
    Sceptre,
    /// Weapons that attack, and quivers.
    Martial,
    /// Body armour, helmets, gloves, boots, shields, bucklers.
    Armour,
    /// A focus: armour that a caster holds.
    Focus,
    Other,
}

impl Class {
    fn of(category: Option<&str>) -> Self {
        match category.unwrap_or("") {
            "weapon.sceptre" => Self::Sceptre,
            "weapon.wand" | "weapon.staff" => Self::Caster,
            "armour.focus" => Self::Focus,
            "armour.quiver" => Self::Martial,
            c if c.starts_with("weapon.") => Self::Martial,
            c if c.starts_with("armour.") => Self::Armour,
            _ => Self::Other,
        }
    }

    fn is_weapon(self) -> bool {
        matches!(self, Self::Caster | Self::Sceptre | Self::Martial)
    }

    fn is_caster(self) -> bool {
        matches!(self, Self::Caster | Self::Sceptre | Self::Focus)
    }

    fn is_armour(self) -> bool {
        matches!(self, Self::Armour | Self::Focus)
    }
}

/// Tier 1 is a mod's best roll; each step down takes a tenth off, to no
/// less than 0.4. A mod without a tier (an essence's, a desecrated one, a
/// copy without the advanced text) counts as a good one, 0.8 (theirs).
pub fn tier_share(tier: Option<u32>) -> f64 {
    match tier {
        Some(t) if t > 0 => (1.1 - f64::from(t) * 0.1).max(0.4),
        _ => 0.8,
    }
}

/// A line with its rolls and ranges taken out: "+#% to Cold Resistance".
fn wording(line: &str) -> String {
    static RANGES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\([^()]*\)").unwrap());
    static NUMBERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+(?:\.\d+)?").unwrap());
    static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
    let line = RANGES.replace_all(line, "");
    let line = NUMBERS.replace_all(&line, "#");
    SPACES.replace_all(&line, " ").trim().to_owned()
}

/// What buyers pay for a mod at its best tier, 0 to 10; the first match
/// counts. Theirs (pricePreset.ts `worths`), kept in their order so the
/// two rank alike; the totals' lines at the end are ours (pseudo totals
/// get their worth from their parts, these are for a total met alone).
static WORTHS: LazyLock<Vec<(Regex, f64)>> = LazyLock::new(|| {
    [
        // Ours, first so it wins: a defence against enemies' hits ("Hits
        // against you have 44% reduced Critical Damage Bonus") isn't the
        // offence its words match below ("Critical Damage", 7).
        (r"against you|on you$", 3.5),
        (r"to Level of all .*Skills?$", 10.0),
        (r"additional (?:Arrow|Projectile)", 10.0),
        (r"increased Movement Speed$", 10.0),
        (r"to Spirit$|increased Spirit$", 9.0),
        (r"Rarity of Items found", 8.0),
        (r"of (?:Elemental )?Damage as Extra|as Extra .* Damage", 8.0),
        (
            r"increased (?:Attack|Cast) Speed$|increased Attack and Cast Speed$",
            8.0,
        ),
        (r"to all maximum|to maximum .*Resistance", 8.0),
        (r"% increased maximum (?:Life|Energy Shield)$", 8.0),
        (
            r"Critical (?:Damage Bonus|Spell Damage Bonus)|Critical Damage",
            7.0,
        ),
        (r"Penetrat", 7.0),
        (r"^Adds # to # .*damage to (?:Attacks|Spells)", 7.0),
        // Ours: a weapon's own flat damage ("Adds 5 to 82 Lightning
        // Damage", local). The top-mods search uses the weapon's DPS
        // instead, but the first look (`crate::triage`) weighs each line,
        // and theirs left these at the unknown 4.
        (
            r"^Adds # to # (?:Physical|Fire|Cold|Lightning|Chaos) Damage$",
            6.0,
        ),
        (r"increased .*Spell.* Damage$|increased Spell Damage", 7.5),
        (r"to all Elemental Resistances$", 7.0),
        (r"to maximum Life$", 6.5),
        (r"Critical Hit Chance", 6.0),
        (r"to Chaos Resistance$", 6.0),
        (r"Cooldown Recovery", 6.0),
        (r"Minions? ", 3.5),
        (
            r"to (?:Fire|Cold|Lightning)(?: and (?:Fire|Cold|Lightning|Chaos))? Resistances?$",
            5.5,
        ),
        (r"% increased .*Damage", 5.5),
        (r"to maximum Energy Shield$", 5.0),
        (r"increased (?:Armour|Evasion|Energy Shield)", 5.0),
        (r"to all Attributes$", 5.0),
        (r"Area of Effect", 4.5),
        (r"Deflection Rating", 4.0),
        (r"to (?:Strength|Dexterity|Intelligence)", 3.5),
        (r"Leech", 3.5),
        (r"to (?:Armour|Evasion Rating)$", 3.0),
        (r"Accuracy Rating", 3.0),
        (r"to maximum Mana$", 3.0),
        (r"Mana Regeneration", 3.0),
        (r"Threshold|Life Regeneration|Regenerate", 2.5),
        (r"per Enemy (?:Killed|Hit)|on Kill", 2.0),
        (r"Thorns|Physical Damage taken", 2.0),
        (r"reduced Attribute Requirements|Light Radius", 1.0),
        // Ours: the pseudo totals' own wording ("+#% total Elemental
        // Resistance", "+# total maximum Life").
        (r"total Elemental Resistance$", 7.0),
        (r"total to Chaos Resistance$", 6.0),
        (r"total maximum Life$", 6.5),
        (r"total maximum Mana$", 3.0),
        (r"total to all Attributes$", 5.0),
        (r"total to (?:Strength|Dexterity|Intelligence)$", 3.5),
    ]
    .into_iter()
    .map(|(re, w)| (Regex::new(&format!("(?i){re}")).unwrap(), w))
    .collect()
});

static CASTER_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)Spell|Cast Speed|Mana Regeneration").unwrap());
static ATTACK_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)Attack|Melee|Projectile|Arrow|Accuracy").unwrap());
static SKILLS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)Skills?$").unwrap());
static ALLIES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)Minion|Allies|Presence").unwrap());

/// The lines a weapon's DPS already holds: with any base of the class
/// searched, the DPS compares, these don't.
static DAMAGE_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^#% increased Physical Damage$|^Adds # to # (?:Physical|Fire|Cold|Lightning|Chaos) Damage$|^#% increased Attack Speed$",
    )
    .unwrap()
});
/// The lines an armour piece's defences already hold.
static DEFENCE_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^#% increased (?:Armour|Evasion Rating|Evasion|Energy Shield)(?:(?:,| and) ?(?:Armour|Evasion Rating|Evasion|Energy Shield))*$|^\+?# to (?:Armour|Evasion Rating|maximum Energy Shield)$",
    )
    .unwrap()
});
/// Tenebrous jewellery's implicits: more (or fewer) affixes allowed.
static AFFIX_COUNT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\.stat_(?:3182714256|718638445)$").unwrap());

/// A mod's worth at its best tier on an item of `category` (a trade
/// category, e.g. `weapon.dagger`), as the rating table gives it: for the
/// backtest's per-mod evidence (`crate::backtest::mod_evidence`), which
/// sets each rating beside what the mod does to asking prices.
pub fn base_worth(line: &str, category: &str) -> f64 {
    mod_worth(line, Class::of(Some(category)))
}

/// A mod's lines with their rolls taken out, one wording a line, joined by
/// " / ": how the backtest groups a mod across items.
pub fn mod_wording(lines: &[&str]) -> String {
    lines
        .iter()
        .map(|l| wording(l))
        .collect::<Vec<_>>()
        .join(" / ")
}

/// A line's worth at its best tier, for this kind of item.
fn mod_worth(line: &str, class: Class) -> f64 {
    // A mod of several lines is worth its best line.
    line.lines()
        .map(|l| line_worth(l, class))
        .fold(0.0, f64::max)
}

fn line_worth(line: &str, class: Class) -> f64 {
    let text = wording(line);
    let mut worth = WORTHS
        .iter()
        .find(|(re, _)| re.is_match(&text))
        .map_or(OTHER_WORTH, |(_, w)| *w);
    // A sceptre is bought for minions and allies.
    if class == Class::Sceptre && ALLIES.is_match(&text) {
        worth = 7.5;
    }
    // An attack line on a caster's weapon, or a spell line on an attacker's,
    // is worth less to whoever buys it.
    if class.is_caster()
        && ATTACK_LINE.is_match(&text)
        && !CASTER_LINE.is_match(&text)
        && !SKILLS.is_match(&text)
    {
        worth *= 0.4;
    }
    if class == Class::Martial && CASTER_LINE.is_match(&text) {
        worth *= 0.4;
    }
    worth
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;
    use crate::query::{self, QueryOptions};

    fn plan(fixture: &str, quick_mods: bool) -> QueryPlan {
        let path = format!(
            "{}/../../fixtures/items/{fixture}",
            env!("CARGO_MANIFEST_DIR")
        );
        let item = parse(&std::fs::read_to_string(path).unwrap()).unwrap();
        query::build(
            &item,
            &QueryOptions {
                stat_range_pct: 10,
                listing_status: crate::ListingStatus::Securable,
                match_base_type: false,
                collapse_listings: false,
                trade_stats: None,
                quick_mods,
            },
        )
    }

    fn on(plan: &QueryPlan) -> Vec<String> {
        plan.stats
            .iter()
            .filter(|s| s.enabled)
            .map(|s| s.text.clone())
            .collect()
    }

    #[test]
    fn a_bow_is_searched_by_its_dps_not_its_damage_lines() {
        // Three flat elemental prefixes, T1 accuracy and light radius: the
        // DPS holds the prefixes; accuracy (3) and light radius (1) are
        // under the floor.
        let p = plan("ee2_rare_item.txt", true);
        assert_eq!(p.selection, Some(Selection::Top));
        assert!(p.dps[0].enabled);
        assert!(on(&p).is_empty(), "{:?}", on(&p));
    }

    /// A plan for an item's text, with top mods on.
    fn plan_of(text: &str) -> QueryPlan {
        query::build(
            &parse(text).unwrap(),
            &QueryOptions {
                stat_range_pct: 10,
                listing_status: crate::ListingStatus::Securable,
                match_base_type: false,
                collapse_listings: false,
                trade_stats: None,
                quick_mods: true,
            },
        )
    }

    /// A rare bow with 50-50 physical damage (60 at 20% quality) and the
    /// given lightning damage, at one attack a second.
    fn hybrid_bow(lightning: &str) -> String {
        format!(
            "Item Class: Bows\nRarity: Rare\nX\nRider Bow\n--------\n\
             Physical Damage: 50-50\nLightning Damage: {lightning} (augmented)\n\
             Attacks per Second: 1.00\n--------\nItem Level: 80\n--------\n\
             {{ Prefix Modifier \"x\" (Tier: 1) }}\nAdds {} Lightning Damage\n",
            lightning.replace('-', " to ")
        )
    }

    /// mrw-overlay-poe2 searches a weapon by its physical and its elemental
    /// DPS, each that is 30% of the damage or more (2026-12-19, Ches asked
    /// ours to match): a hybrid bow searched by its physical DPS alone, with
    /// its lightning line left to the DPS, matched bows without lightning.
    #[test]
    fn a_hybrid_weapon_is_searched_by_both_kinds_of_dps() {
        let p = plan_of(&hybrid_bow("30-40"));
        let kinds: Vec<_> = p.dps.iter().map(|d| (d.kind, d.value, d.enabled)).collect();
        // 60 physical, 35 lightning: 37% of the damage.
        assert_eq!(
            kinds,
            [
                (crate::query::DpsKind::Pdps, 60.0, true),
                (crate::query::DpsKind::Edps, 35.0, true)
            ]
        );
        // The lightning line is in the elemental DPS, not searched itself.
        assert!(on(&p).is_empty(), "{:?}", on(&p));
        // The request asks for both.
        let request = serde_json::to_value(p.to_request()).unwrap();
        let equipment = &request["query"]["filters"]["equipment_filters"]["filters"];
        assert_eq!(equipment["pdps"]["min"], 54.0);
        assert_eq!(equipment["edps"]["min"], 31.0);

        // "Search all mods" is the full search as before: the larger kind
        // only, the lightning line itself on.
        let mut all = p.clone();
        all.select(Selection::All);
        let kinds: Vec<_> = all.dps.iter().map(|d| d.enabled).collect();
        assert_eq!(kinds, [true, false]);
        assert_eq!(on(&all), ["Adds 30 to 40 Lightning Damage"]);
    }

    #[test]
    fn a_little_elemental_damage_is_not_searched_by() {
        // 60 physical, 15 lightning: 20% of the damage, under the 30%.
        let p = plan_of(&hybrid_bow("10-20"));
        let kinds: Vec<_> = p.dps.iter().map(|d| (d.kind, d.enabled)).collect();
        assert_eq!(
            kinds,
            [
                (crate::query::DpsKind::Pdps, true),
                (crate::query::DpsKind::Edps, false)
            ]
        );
    }

    #[test]
    fn an_elemental_weapon_leads_with_its_elemental_dps() {
        // 60 physical, 105 lightning: lightning first, and both searched
        // (physical is 36%).
        let p = plan_of(&hybrid_bow("100-110"));
        let kinds: Vec<_> = p.dps.iter().map(|d| (d.kind, d.enabled)).collect();
        assert_eq!(
            kinds,
            [
                (crate::query::DpsKind::Edps, true),
                (crate::query::DpsKind::Pdps, true)
            ]
        );
        // The full search: the elemental DPS only, as before.
        let mut all = p;
        all.select(Selection::All);
        assert_eq!(
            all.dps.iter().map(|d| d.enabled).collect::<Vec<_>>(),
            [true, false]
        );
    }

    #[test]
    fn armour_is_searched_by_its_best_defence_and_its_best_mods() {
        let p = plan("ee2_armour_high_value_rare_item.txt", true);
        assert!(p.defences[0].enabled);
        assert_eq!(
            on(&p),
            [
                "+32 to Strength",
                "Hits against you have 44% reduced Critical Damage Bonus"
            ]
        );
    }

    /// Ches's example (2026-12-19): the full search asked for all six mods
    /// and the armour, found mostly dearer items with other rolls, and said
    /// 42.5 ex; mrw-overlay-poe2's quick price asked for the life and the
    /// armour, found 3,474, many at 1 ex. Top mods now picks the same two.
    #[test]
    fn ches_s_blood_mantle_is_searched_by_its_life_and_armour() {
        let p = plan("rare_blood_mantle_cuirass.txt", true);
        assert_eq!(on(&p), ["+241 total maximum Life"]);
        assert_eq!(p.defences.len(), 1);
        assert!(p.defences[0].enabled, "the armour, for the armour lines");
        // The defence lines' worth: the best (67% increased Armour at T5,
        // 5 x 0.6 = 3) plus 0.5 for the other (+220 Armour), 3.5: just in.
        // Fire resistance at T5 (5.5 x 0.6 = 3.3) is just out.
        let full = plan("rare_blood_mantle_cuirass.txt", false);
        // The full search: every line but the filler stun threshold, with
        // the totals for life and fire resistance, and the armour too.
        assert_eq!(on(&full).len(), 5, "{:?}", on(&full));
        assert!(full.defences[0].enabled);
    }

    #[test]
    fn totals_stand_in_for_their_resistances_and_life() {
        let p = plan("rare_cultist_gauntlets.txt", true);
        assert_eq!(
            on(&p),
            ["+32% total Elemental Resistance", "+120 total maximum Life"]
        );
        // Worth its best part (T3 life, 6.5 x 0.8 = 5.2) plus 0.3 of each
        // other part (the strength that adds to it, 1.75).
        let life = p.stats.iter().find(|s| s.text == "+120 total maximum Life");
        assert_eq!(life.unwrap().worth, Some(5.73));
    }

    #[test]
    fn at_most_four_are_picked_and_the_rest_wait_for_all_mods() {
        for fixture in [
            "ee2_rare_item.txt",
            "ee2_armour_high_value_rare_item.txt",
            "ee2_two_implicit_item.txt",
            "rare_es_chest_low_quality.txt",
        ] {
            let p = plan(fixture, true);
            let picked = on(&p).len()
                + p.dps.iter().filter(|d| d.enabled).count()
                + p.defences.iter().filter(|d| d.enabled).count();
            assert!((1..=LIMIT).contains(&picked), "{fixture}: {picked}");
        }
    }

    #[test]
    fn all_mods_is_the_old_search_and_top_mods_comes_back() {
        let full = plan("ee2_armour_high_value_rare_item.txt", false);
        assert_eq!(full.selection, None, "quick_mods = false: no switch");
        let mut p = plan("ee2_armour_high_value_rare_item.txt", true);
        let top = p.clone();
        assert!(p.select(Selection::All));
        assert_eq!(p.selection, Some(Selection::All));
        assert_eq!(on(&p), on(&full));
        assert_eq!(p.defences, full.defences);
        assert!(!p.select(Selection::All), "already there");
        assert!(p.select(Selection::Top));
        assert_eq!(p, top);
    }

    #[test]
    fn finished_and_unique_items_keep_the_full_search() {
        // A unique: no selection at all.
        assert_eq!(plan("ee2_unique_item.txt", true).selection, None);
        // A corrupted rare: worth what it has.
        let text = std::fs::read_to_string(format!(
            "{}/../../fixtures/items/rare_cultist_gauntlets.txt",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
            + "\n--------\nCorrupted";
        let item = parse(&text).unwrap();
        assert!(item.flags.corrupted);
        assert!(!applies(&item, Some("armour.gloves")));
    }

    #[test]
    fn a_tier_takes_a_tenth_off_down_to_four_tenths() {
        assert_eq!(tier_share(Some(1)), 1.0);
        assert!((tier_share(Some(3)) - 0.8).abs() < 1e-9);
        assert_eq!(tier_share(Some(9)), 0.4);
        assert_eq!(tier_share(None), 0.8);
    }

    #[test]
    fn wording_takes_rolls_and_ranges_out() {
        assert_eq!(
            wording("+27(23-29)% to Chaos Resistance"),
            "+#% to Chaos Resistance"
        );
        assert_eq!(
            wording("Adds 5 to 10 Fire Damage to Attacks"),
            "Adds # to # Fire Damage to Attacks"
        );
    }

    #[test]
    fn the_table_ranks_as_buyers_pay() {
        let w = |l: &str| line_worth(l, Class::Other);
        assert_eq!(w("+3 to Level of all Spell Skills"), 10.0);
        assert_eq!(w("30% increased Movement Speed"), 10.0);
        assert_eq!(w("+40% to Fire Resistance"), 5.5);
        assert_eq!(w("+80 to maximum Life"), 6.5);
        assert_eq!(w("+10 to Strength"), 3.5);
        assert_eq!(w("15% increased Light Radius"), 1.0);
        assert_eq!(w("Something new in a patch"), OTHER_WORTH);
    }

    #[test]
    fn off_class_lines_are_worth_less() {
        assert!((line_worth("20% increased Cast Speed", Class::Martial) - 3.2).abs() < 1e-9);
        assert!(
            (line_worth("+100 to Accuracy Rating", Class::Caster) - 1.2).abs() < 1e-9,
            "an attack line on a wand"
        );
        assert_eq!(
            line_worth("Minions deal 50% increased Damage", Class::Sceptre),
            7.5
        );
    }
}
