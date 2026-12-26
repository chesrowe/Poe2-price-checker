//! Our rules: the block that goes ahead of NeverSink's. Ported from MrW
//! Overlay's `GenerateDynamicFilterBlock` (`filter/rules.go`, MIT; see
//! `mod.rs`), with its Alt+H list left out. Exceptional bases are priced
//! from MrW's published scan or our own slow one (`exceptional.rs`).
//!
//! The game's filter stops at the first block that matches an item, so the
//! ORDER is the design: what the player asked for by name first (stack
//! sizes, hide groups, "always win" show groups), then the valuable drops
//! from the loudest look down, then the hides of the cheap, and the blanket
//! equipment hide last. Whatever none of ours matches falls through to
//! NeverSink's rules below.

use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use regex::Regex;

use super::neversink::Known;
use super::prices::Prices;
use super::settings::{
    Cheap, Choice, Group, GroupMode, ListEntry, Scope, Settings, Slider, clean_text, to_ex,
};
use super::styles::{self, Style};

/// The most values on one condition line: longer lines are split into more
/// rules, as NeverSink does, to keep them readable.
const CHUNK: usize = 15;
/// The largest stack the automatic stack rules ask for: a stackable that
/// needs more to reach the threshold doesn't drop that way.
const MAX_AUTO_STACK: u32 = 50;
/// A unique's base is hidden for being cheap only when every unique on it
/// has at least this many listings on poe.ninja: showing a junk item costs
/// a glance, hiding a valuable one costs the item.
const MIN_LISTINGS_TO_HIDE: u32 = 3;

/// Equipment classes (jewels and flasks aside): the rare tier and quality
/// rules' classes.
#[rustfmt::skip]
pub const GEAR_CLASSES: &[&str] = &[
    "Amulets", "Belts", "Body Armours", "Boots", "Bows", "Bucklers", "Crest Shields", "Crossbows",
    "Daggers", "Foci", "Gloves", "Helmets", "One Hand Maces", "One Hand Swords", "Quarterstaves",
    "Quivers", "Rings", "Sceptres", "Spears", "Staves", "Talismans", "Targes", "Tower Shields",
    "Traps", "Two Hand Maces", "Two Hand Swords", "Wands",
];
/// Every class the "hide other gear" switch hides (flasks, charms and
/// jewels too).
#[rustfmt::skip]
pub const EQUIPMENT_CLASSES: &[&str] = &[
    "Amulets", "Belts", "Body Armours", "Boots", "Bows", "Bucklers", "Charms", "Crest Shields",
    "Crossbows", "Daggers", "Foci", "Gloves", "Helmets", "Jewels", "Life Flasks", "Mana Flasks",
    "One Hand Maces", "One Hand Swords", "Quarterstaves", "Quivers", "Rings", "Sceptres",
    "Spears", "Staves", "Talismans", "Targes", "Tower Shields", "Traps", "Two Hand Maces",
    "Two Hand Swords", "Wands",
];
/// Exceptional bases: their socket classes and quality live in
/// `exceptional.rs` (one place, our scan uses them too).
use super::exceptional::{Kind, QUALITY_MIN, THREE_SOCKET_CLASSES, TWO_SOCKET_CLASSES};

/// Entries the filter knows by their class rather than a base type.
const CLASS_ONLY: &[(&str, &str)] = &[("expedition logbook", "Expedition Logbook")];

/// What the rules did, for the window and the log.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stats {
    pub threshold_ex: f64,
    pub valuable_currency: usize,
    pub cheap_currency: usize,
    pub valuable_uniques: usize,
    pub cheap_uniques: usize,
    pub stack_rules: usize,
    /// Exceptional base keys (base, sockets or quality, item levels)
    /// shown as valuable, and hidden or dimmed as cheap.
    pub valuable_exceptional: usize,
    pub cheap_exceptional: usize,
    /// Currency the player hid outright, and cheap currency the player
    /// chose to show anyway (the window's Currency section).
    pub hidden_currency: usize,
    pub shown_currency: usize,
    /// Things the player should know (an entry that names no item, a hide
    /// group that hides a valuable unique...).
    pub warnings: Vec<String>,
    /// Filled by `check::self_check`: names the game doesn't know, taken out.
    pub unknown_names: Vec<String>,
    pub dropped_rules: usize,
}

/// The block's lines, written up.
#[derive(Default)]
struct Builder {
    lines: Vec<String>,
}

impl Builder {
    /// Adds a line. Text the player typed ends up in some lines (group
    /// names, list entries), so a line break that slipped through is made
    /// a space: it could otherwise start a rule line of its own.
    fn add(&mut self, line: impl AsRef<str>) {
        self.lines.push(
            line.as_ref()
                .chars()
                .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
                .collect(),
        );
    }

    fn section(&mut self, title: &str) {
        let bar = "#".to_owned() + &"=".repeat(78);
        self.add(&bar);
        self.add(format!("# {title}"));
        self.add(&bar);
    }

    /// One `Show`/`Hide` block per chunk of `list` (none: one block with
    /// `conds` alone). An empty list writes nothing: a rule with no names
    /// would match everything its other conditions do.
    fn rule(
        &mut self,
        action: &str,
        conds: &[String],
        list: Option<(&str, &[String])>,
        look: Option<&Style>,
    ) {
        let mut emit = |extra: Option<String>| {
            self.add(action);
            for c in conds {
                self.add(format!("    {c}"));
            }
            if let Some(extra) = extra {
                self.add(format!("    {extra}"));
            }
            for l in look.map(Style::lines).unwrap_or_default() {
                self.add(format!("    {l}"));
            }
            self.add("");
        };
        let Some((key, names)) = list else {
            emit(None);
            return;
        };
        let names = dedup(names);
        for chunk in names.chunks(CHUNK) {
            let quoted: Vec<String> = chunk.iter().map(|n| quote(n)).collect();
            emit(Some(format!("{key} == {}", quoted.join(" "))));
        }
    }
}

fn quote(name: &str) -> String {
    format!("\"{}\"", clean_text(name))
}

/// Names without blanks or repeats, in their first order.
fn dedup(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in names {
        let n = n.trim();
        if !n.is_empty() && !out.iter().any(|o| o == n) {
            out.push(n.to_owned());
        }
    }
    out
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

/// An uncut gem's price name: "Uncut Spirit Gem (Level 20)".
static UNCUT_GEM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Uncut (Skill|Spirit|Support) Gem \(Level (\d+)\)$").unwrap());

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct UncutGem {
    kind: String,
    level: u32,
}

fn uncut_gem(name: &str) -> Option<UncutGem> {
    let c = UNCUT_GEM.captures(name.trim())?;
    let level: u32 = c[2].parse().ok().filter(|l| *l >= 1)?;
    Some(UncutGem {
        kind: c[1].to_owned(),
        level,
    })
}

/// A value group with what reaches its threshold.
struct Tier<'a> {
    group: &'a Group,
    threshold_ex: f64,
    currency: Vec<String>,
    uniques: Vec<String>,
    gems: Vec<UncutGem>,
}

/// A list of the player's, resolved into filter conditions.
#[derive(Default)]
struct ItemList {
    /// Bases matched for their uniques only (a unique's name stands for its
    /// base: the filter can't see unique names).
    unique: Vec<String>,
    /// Bases matched for every rarity but unique.
    non_unique: Vec<String>,
    /// Bases matched for every rarity.
    all: Vec<String>,
    classes: Vec<String>,
    /// Entries that name nothing the filter knows.
    unknown: Vec<String>,
}

impl ItemList {
    fn is_empty(&self) -> bool {
        self.unique.is_empty()
            && self.non_unique.is_empty()
            && self.all.is_empty()
            && self.classes.is_empty()
    }

    /// One rule per kind of entry.
    fn rules(&self, b: &mut Builder, action: &str, look: Option<&Style>) {
        b.rule(
            action,
            &["Rarity Unique".into()],
            Some(("BaseType", &self.unique)),
            look,
        );
        b.rule(
            action,
            &["Rarity Normal Magic Rare".into()],
            Some(("BaseType", &self.non_unique)),
            look,
        );
        b.rule(action, &[], Some(("BaseType", &self.all)), look);
        b.rule(action, &[], Some(("Class", &self.classes)), look);
    }
}

/// Reads a list of the player's. Stack entries ("Verisium|x500") are left
/// to the stack rules, which come before everything.
fn resolve(list: &[String], unique_to_base: &HashMap<String, String>, known: &Known) -> ItemList {
    let mut l = ItemList::default();
    for raw in list {
        let e = ListEntry::parse(raw);
        if e.min_stack > 0 {
            continue;
        }
        let lower = e.name.to_lowercase();
        if let Some(base) = unique_to_base.get(&lower) {
            l.unique.push(base.clone());
        } else if let Some((_, class)) = CLASS_ONLY.iter().find(|(k, _)| *k == lower) {
            l.classes.push((*class).to_owned());
        } else if let Some(name) = known.canon(e.name) {
            let name = name.to_owned();
            match e.scope {
                Scope::Unique => l.unique.push(name),
                Scope::NonUnique => l.non_unique.push(name),
                Scope::All => l.all.push(name),
            }
        } else {
            l.unknown.push(raw.clone());
        }
    }
    l
}

/// Our block, from the player's settings and the league's prices.
/// `written_at` is named in the header (the caller's clock).
pub fn generate(s: &Settings, p: &Prices, known: &Known, written_at: &str) -> (String, Stats) {
    let ex_per = |u| p.ex_per(u);
    let thr = s.threshold_ex(ex_per);
    let off = s.threshold_off;
    let div_ex = p.divine_ex;
    let mut st = Stats {
        threshold_ex: thr,
        ..Stats::default()
    };
    let mut b = Builder::default();

    // ---- the value groups, highest threshold first ----------------------
    // A drop belongs to the highest threshold it reaches, whatever order
    // the player made the groups in.
    let mut tiers: Vec<Tier> = Vec::new();
    for g in s.groups.iter().filter(|g| g.mode == GroupMode::Value) {
        let threshold_ex = to_ex(g.threshold, g.unit, ex_per);
        if threshold_ex <= thr && !off {
            st.warnings.push(format!(
                "Group \"{}\" ({threshold_ex:.0} ex) is at or below the main threshold \
                 ({thr:.0} ex), so it would never be used: raise it.",
                g.name
            ));
            continue;
        }
        tiers.push(Tier {
            group: g,
            threshold_ex,
            currency: Vec::new(),
            uniques: Vec::new(),
            gems: Vec::new(),
        });
    }
    tiers.sort_by(|a, c| c.threshold_ex.total_cmp(&a.threshold_ex));
    let tier_for = |tiers: &[Tier], v: f64| tiers.iter().position(|t| v >= t.threshold_ex);
    // Whether a worth is shown as valuable: a value group's, or the main
    // threshold's while it is on.
    let valuable = |tiers: &[Tier], v: f64| tier_for(tiers, v).is_some() || (!off && v >= thr);

    // ---- stackables: valuable or cheap ----------------------------------
    struct Cur {
        name: String,
        category: String,
        ex: f64,
        /// Cheap, but the player chose to show it (its kind or itself):
        /// kept for the stack rules, left out of the cheap hide, and shown
        /// in its own section.
        shown: bool,
    }
    let mut valuable_cur: Vec<Cur> = Vec::new();
    let mut cheap_cur: Vec<Cur> = Vec::new();
    // What the player hid outright: one Hide rule near the top, so neither
    // a price look nor NeverSink's rules below can show it.
    let mut hidden_cur: Vec<String> = Vec::new();
    for c in &p.currency {
        // An uncut gem is priced per kind and level, a name no rule can
        // match: it goes to its value tier as a level condition and is never
        // hidden for its price (the gem sliders decide below the tiers).
        if let Some(gem) = uncut_gem(&c.name) {
            if let Some(i) = tier_for(&tiers, c.value_ex) {
                tiers[i].gems.push(gem);
            }
            continue;
        }
        let Some(name) = known.canon(&c.name) else {
            continue;
        };
        // A Divine Orb is worth one divine by definition (its line and the
        // rate can differ a little, and the gap dropped it out of a player's
        // own "1 divine" group in MrW's).
        let value = if name == "Divine Orb" && div_ex > 0.0 {
            div_ex
        } else {
            c.value_ex
        };
        let choice = s.currency_choice(name, &c.category);
        if choice == Choice::Hide {
            // Hidden whatever it's worth: the player asked by name or kind,
            // and that outranks every price (a Divine Orb too, if asked).
            hidden_cur.push(name.to_owned());
            continue;
        }
        let cur = Cur {
            name: name.to_owned(),
            category: c.category.clone(),
            ex: value,
            shown: choice == Choice::Show,
        };
        if let Some(i) = tier_for(&tiers, value) {
            tiers[i].currency.push(cur.name);
        } else if name == "Divine Orb" {
            // It has its own spotlight below.
        } else if name == "Exalted Orb" && !(value >= thr && !off) {
            // The unit prices are counted in: never hidden for its price
            // (a 10 ex threshold would hide every exalt). The Exalted Orb's
            // own "Hide" in the window's Currency section is how it goes;
            // else NeverSink shows it, or our "show" section if the player
            // chose that (NeverSink's strictest levels hide it).
            if cur.shown {
                cheap_cur.push(cur);
            }
        } else if !off && value >= thr {
            valuable_cur.push(cur);
        } else {
            cheap_cur.push(cur);
        }
    }

    // ---- unique bases ----------------------------------------------------
    let mut unique_to_base: HashMap<String, String> = HashMap::new();
    // A base as the filter writes it -> its uniques' prices.
    let mut base_info: HashMap<String, &super::prices::UniqueBase> = HashMap::new();
    let mut valuable_uniques: Vec<String> = Vec::new();
    let mut cheap_uniques: Vec<String> = Vec::new();
    for (base, ub) in &p.unique_bases {
        let Some(name) = known.canon(base) else {
            continue;
        };
        for u in &ub.uniques {
            unique_to_base.insert(u.name.to_lowercase(), name.to_owned());
        }
        base_info.insert(name.to_owned(), ub);
        if let Some(i) = tier_for(&tiers, ub.max_ex) {
            tiers[i].uniques.push(name.to_owned());
        } else if off {
        } else if ub.max_ex >= thr {
            valuable_uniques.push(name.to_owned());
        } else if ub
            .uniques
            .iter()
            .all(|u| u.listings >= MIN_LISTINGS_TO_HIDE)
        {
            cheap_uniques.push(name.to_owned());
        }
    }
    valuable_uniques.sort();
    cheap_uniques.sort();
    st.valuable_uniques =
        valuable_uniques.len() + tiers.iter().map(|t| t.uniques.len()).sum::<usize>();
    st.cheap_uniques = cheap_uniques.len();
    st.valuable_currency =
        valuable_cur.len() + tiers.iter().map(|t| t.currency.len()).sum::<usize>();

    // A show group's entry that names nothing writes no rule, so say so, as
    // for the hide groups and the lists (audit, 2026-12-26: a typo here
    // left the item to the hides below without a word). Stack entries go
    // through `stack_groups`, which reads bases alone.
    for g in s.groups.iter().filter(|g| g.mode == GroupMode::Show) {
        for raw in &g.items {
            let e = ListEntry::parse(raw);
            let names_something = if e.min_stack > 0 {
                known.canon(e.name).is_some()
            } else {
                resolve(std::slice::from_ref(raw), &unique_to_base, known)
                    .unknown
                    .is_empty()
            };
            if !names_something {
                st.warnings.push(format!(
                    "\"{raw}\" in \"{}\" names no item the filter knows.",
                    g.name
                ));
            }
        }
    }

    // ---- header ----------------------------------------------------------
    let bar = "#".to_owned() + &"=".repeat(78);
    b.add(&bar);
    b.add("# poe2-pricer's loot filter: price rules on top of NeverSink's filter.");
    b.add("# Rules ported from MrW Overlay (MIT); NeverSink's filter is MIT too.");
    if off {
        b.add("# Value threshold: off (only the value groups go by price).");
    } else {
        b.add(format!(
            "# Value threshold: {} {} = {thr:.1} ex",
            s.min_value,
            s.unit.short()
        ));
    }
    b.add(format!("# 1 divine = {div_ex:.1} ex (poe.ninja)"));
    b.add(format!("# Written {written_at}"));
    b.add(format!("# Below the threshold: {}", s.cheap.label()));
    b.add(&bar);
    b.add("");

    // ---- 0. stack sizes the player asked for (the most specific rules) ---
    stack_groups(&mut b, s, known);

    // ---- 0b. NeverSink's exotic gear, repeated ahead of our hides --------
    if s.show_exotics && !known.exotics.is_empty() {
        b.section("NEVERSINK'S EXOTIC GEAR (valuable bases and mods; kept above our hides)");
        for block in &known.exotics {
            for line in block.lines() {
                b.add(line);
            }
            b.add("");
        }
    }

    // ---- 1. the player's hide groups (first: they really are unconditional)
    for g in s.groups.iter().filter(|g| g.mode == GroupMode::Hide) {
        let mut keep: Vec<String> = Vec::new();
        for raw in &g.items {
            let name = ListEntry::parse(raw).name.to_lowercase();
            if let Some(base) = unique_to_base.get(&name) {
                // Never hide a base for one junk unique when another unique
                // on it is valuable.
                if let Some(ub) = base_info.get(base)
                    && valuable(&tiers, ub.max_ex)
                    && !ub.top_name.eq_ignore_ascii_case(&name)
                {
                    st.warnings.push(format!(
                        "\"{raw}\" in \"{}\" isn't hidden: {base} can also be {}, which is valuable.",
                        g.name, ub.top_name
                    ));
                    continue;
                }
            }
            keep.push(raw.clone());
        }
        let l = resolve(&keep, &unique_to_base, known);
        for raw in &l.unknown {
            st.warnings.push(format!(
                "\"{raw}\" in \"{}\" names no item the filter knows.",
                g.name
            ));
        }
        // A plain base means every rarity, uniques too: say so when that
        // hides a valuable unique ("Utility Belt" hides Mageblood).
        for base in &l.all {
            if let Some(ub) = base_info.get(base)
                && valuable(&tiers, ub.max_ex)
            {
                st.warnings.push(format!(
                    "\"{}\" hides every {base}, {} too (use \"{base}|nonunique\" to keep it).",
                    g.name, ub.top_name
                ));
            }
        }
        if !l.is_empty() {
            b.section(&format!("YOUR HIDE GROUP: {}", g.name.to_uppercase()));
            l.rules(&mut b, "Hide", None);
        }
    }

    // Explicit hides outrank every price look. No class condition: an
    // exact base type names only that currency, and runes, soul cores and
    // idols aren't of the "Stackable Currency" class.
    if !hidden_cur.is_empty() {
        hidden_cur.sort();
        b.section("CURRENCY YOU HIDE");
        b.rule("Hide", &[], Some(("BaseType", &hidden_cur)), None);
    }
    st.hidden_currency = hidden_cur.len();
    if s.hide_gold {
        b.rule(
            "Hide",
            &strings(&["Class == \"Stackable Currency\"", "BaseType == \"Gold\""]),
            None,
            None,
        );
    }

    // Show groups set to "always" go before every price look; the others
    // after them, so a valuable item keeps its louder look.
    show_groups(&mut b, s, &unique_to_base, known, true);

    // ---- 2. the divine spotlight ------------------------------------------
    // Its own look even when a value group's range covers it: only an
    // "always" show group above outranks it.
    b.section("DIVINE ORB");
    b.rule(
        "Show",
        &strings(&[
            "Class == \"Stackable Currency\"",
            "BaseType == \"Divine Orb\"",
        ]),
        None,
        Some(&styles::DIVINE),
    );

    // ---- 3. value groups, highest first (the first match wins, so a
    // 10-divine drop can't be caught by a 1-divine group below it) ----------
    for t in &mut tiers {
        if t.currency.len() + t.uniques.len() + t.gems.len() == 0 {
            continue;
        }
        b.section(&format!(
            "YOUR VALUE GROUP: {} ({} {} = {:.0} ex)",
            t.group.name.to_uppercase(),
            t.group.threshold,
            t.group.unit.short(),
            t.threshold_ex
        ));
        t.currency.sort();
        t.uniques.sort();
        t.gems.sort();
        b.rule(
            "Show",
            &[],
            Some(("BaseType", &t.currency)),
            Some(&styles::GROUP),
        );
        b.rule(
            "Show",
            &["Rarity Unique".into()],
            Some(("BaseType", &t.uniques)),
            Some(&styles::GROUP),
        );
        for g in &t.gems {
            // No `==`: an uncut gem's level is part of its base type ("Uncut
            // Support Gem (Level 5)"), so an exact name never matches; the
            // level is its own condition. NeverSink matches them so too.
            b.rule(
                "Show",
                &[
                    format!("BaseType \"Uncut {} Gem\"", g.kind),
                    format!("GemLevel == {}", g.level),
                ],
                None,
                Some(&styles::GROUP),
            );
        }
    }

    // ---- 4. stacks worth the threshold ------------------------------------
    // A stackable below the threshold can still drop as a valuable stack (20
    // splinters at 7 ex are 140 ex). Only what NeverSink tiers by stack size
    // gets these (an orb drops one at a time). For each stack size where the
    // stack reaches the threshold, a divine or a value group, it gets the
    // look one item of that worth would; smaller stacks fall through to the
    // hide below.
    let mut breakpoints: Vec<f64> = Vec::new();
    if !off {
        breakpoints.push(thr);
        if div_ex > thr {
            breakpoints.push(div_ex);
        }
    }
    breakpoints.extend(tiers.iter().map(|t| t.threshold_ex));
    // (stack size, look key) -> names, larger stacks first.
    let mut stacks: BTreeMap<(std::cmp::Reverse<u32>, String), (Style, Vec<String>)> =
        BTreeMap::new();
    for c in &cheap_cur {
        if c.ex <= 0.0 || !known.stacked.contains(&c.name) {
            continue;
        }
        let mut seen = Vec::new();
        for level in &breakpoints {
            let n = (level / c.ex - 1e-9).ceil();
            if !(2.0..=f64::from(MAX_AUTO_STACK)).contains(&n) {
                continue;
            }
            let n = n as u32;
            if seen.contains(&n) {
                continue;
            }
            seen.push(n);
            let worth = f64::from(n) * c.ex;
            let (key, look) = match tier_for(&tiers, worth) {
                Some(i) => (format!("tier:{i}"), styles::GROUP),
                None => {
                    let (apex, high) = styles::currency_looks(&c.category);
                    if div_ex > 0.0 && worth >= div_ex {
                        (format!("apex:{}", c.category), apex)
                    } else {
                        (format!("high:{}", c.category), high)
                    }
                }
            };
            stacks
                .entry((std::cmp::Reverse(n), key))
                .or_insert_with(|| (look, Vec::new()))
                .1
                .push(c.name.clone());
        }
    }
    if !stacks.is_empty() {
        b.section("STACKS WORTH THE THRESHOLD");
        for ((std::cmp::Reverse(n), _), (look, names)) in &mut stacks {
            names.sort();
            b.rule(
                "Show",
                &[format!("StackSize >= {n}")],
                Some(("BaseType", names)),
                Some(look),
            );
        }
        st.stack_rules = stacks.len();
    }

    // ---- 5. valuable stackables, by category -------------------------------
    if !valuable_cur.is_empty() {
        b.section("VALUABLE CURRENCY AND STACKABLES");
        let mut by_cat: BTreeMap<&str, Vec<&Cur>> = BTreeMap::new();
        for c in &valuable_cur {
            by_cat.entry(c.category.as_str()).or_default().push(c);
        }
        for (cat, list) in by_cat {
            let (apex_look, high_look) = styles::currency_looks(cat);
            let mut apex: Vec<String> = list
                .iter()
                .filter(|c| c.ex >= div_ex)
                .map(|c| c.name.clone())
                .collect();
            let mut high: Vec<String> = list
                .iter()
                .filter(|c| c.ex < div_ex)
                .map(|c| c.name.clone())
                .collect();
            apex.sort();
            high.sort();
            b.add(format!("# --- {} ---", styles::category_theme(cat).name));
            b.rule("Show", &[], Some(("BaseType", &apex)), Some(&apex_look));
            b.rule("Show", &[], Some(("BaseType", &high)), Some(&high_look));
        }
    }

    // ---- exceptional bases: valuable or cheap -----------------------------
    // Priced per base, kind (sockets or quality), minimum and item level
    // range (MrW's servers price 79-81 and 82+ apart). A cheap one is
    // hidden only on good, recent evidence (`Prices::exceptional_hideable`).
    // Value groups aside (MrW puts them in its groups' tiers; ours keeps
    // groups to currency, uniques and gems for now), the main threshold
    // decides, and with it off they are neither marked nor hidden.
    let mut valuable_ex: BTreeMap<ExGroup, Vec<String>> = BTreeMap::new();
    let mut cheap_ex: BTreeMap<ExGroup, Vec<String>> = BTreeMap::new();
    // The lowest item level with a priced range: below it nothing was
    // priced (MrW's servers start at 79) and NeverSink decides.
    let mut ilvl_floor = 0;
    for e in &p.exceptional {
        let Some(name) = known.canon(&e.base) else {
            continue;
        };
        let g = ExGroup {
            kind: e.kind,
            min: e.min,
            min_ilvl: e.min_ilvl,
            max_ilvl: e.max_ilvl,
        };
        if e.min_ilvl > 0 && (ilvl_floor == 0 || e.min_ilvl < ilvl_floor) {
            ilvl_floor = e.min_ilvl;
        }
        if off {
            continue;
        }
        if e.samples > 0 && e.value_ex >= thr {
            valuable_ex.entry(g).or_default().push(name.to_owned());
        } else if p.exceptional_hideable.contains(&e.key()) {
            cheap_ex.entry(g).or_default().push(name.to_owned());
        }
    }
    st.valuable_exceptional = valuable_ex.values().map(Vec::len).sum();
    st.cheap_exceptional = cheap_ex.values().map(Vec::len).sum();

    // ---- 6. valuable unique bases ------------------------------------------
    if !valuable_uniques.is_empty() {
        b.section("VALUABLE UNIQUES (by the dearest unique their base can be)");
        b.rule(
            "Show",
            &["Rarity Unique".into()],
            Some(("BaseType", &valuable_uniques)),
            Some(&styles::UNIQUE),
        );
    }

    // ---- 6b. valuable exceptional bases ------------------------------------
    // Rare ones too (a rare with the sockets is still the base a crafter
    // wants); corrupted ones not (a Vaal Orb's socket isn't the same item).
    if !valuable_ex.is_empty() {
        b.section("VALUABLE EXCEPTIONAL BASES (extra sockets or 21%+ quality)");
        for (g, names) in &mut valuable_ex {
            names.sort();
            names.dedup();
            let mut conds = vec![
                "Corrupted False".to_owned(),
                "Rarity Normal Magic Rare".to_owned(),
            ];
            conds.extend(g.conditions());
            b.rule(
                "Show",
                &conds,
                Some(("BaseType", names)),
                Some(&EXCEPTIONAL_VALUABLE),
            );
        }
    }

    // ---- 7. chance bases (Orb of Chance needs a normal item) ---------------
    let mut chance: Vec<String> = Vec::new();
    for raw in &s.chance_bases {
        if let Some(base) = unique_to_base.get(&raw.trim().to_lowercase()) {
            chance.push(base.clone());
        } else if let Some(name) = known.canon(raw) {
            chance.push(name.to_owned());
        } else {
            st.warnings.push(format!(
                "Chance base \"{raw}\" names no item the filter knows."
            ));
        }
    }
    if !chance.is_empty() {
        b.section("CHANCE BASES");
        b.rule(
            "Show",
            &["Rarity Normal".into()],
            Some(("BaseType", &chance)),
            Some(&styles::CHANCE),
        );
    }

    // ---- 8. rares, jewels, quality, waystones, gems, keys ------------------
    let gear = strings(GEAR_CLASSES);
    match s.rare_tier {
        Slider::Off => {}
        Slider::Hide => {
            b.section("RARE EQUIPMENT: hidden");
            b.rule(
                "Hide",
                &["Rarity Rare".into()],
                Some(("Class", &gear)),
                None,
            );
        }
        // The tiers below are hidden further down (8.10), not here: a rare
        // of a low tier may still be one the rules in between show.
        Slider::From(n) => {
            b.section(&format!("RARE EQUIPMENT: unidentified tier {n}+"));
            b.rule(
                "Show",
                &["Rarity Rare".into(), format!("UnidentifiedItemTier >= {n}")],
                Some(("Class", &gear)),
                Some(&styles::RARE),
            );
        }
    }
    if s.rare_jewel_tier != Slider::Off {
        b.section(&format!(
            "RARE JEWELS: {}",
            s.rare_jewel_tier.label("tier ")
        ));
        if let Slider::From(n) = s.rare_jewel_tier {
            let look = if n < super::settings::MAX_RARE_TIER {
                styles::RARE_JEWEL_QUIET
            } else {
                styles::RARE_JEWEL
            };
            b.rule(
                "Show",
                &[
                    "Class == \"Jewels\"".into(),
                    "Rarity Rare".into(),
                    format!("UnidentifiedItemTier >= {n}"),
                ],
                None,
                Some(&look),
            );
        }
        // Normal/magic/rare only: unique jewels follow the unique rules.
        b.rule(
            "Hide",
            &strings(&["Class == \"Jewels\"", "Rarity Normal Magic Rare"]),
            None,
            None,
        );
    }
    if s.quality > 0 {
        b.section(&format!("QUALITY {}%+", s.quality));
        b.rule(
            "Show",
            &[
                "Rarity Normal Magic Rare".into(),
                format!("Quality >= {}", s.quality),
            ],
            Some(("Class", &gear)),
            Some(&styles::QUALITY),
        );
    }
    match s.waystone_tier {
        Slider::Off => {}
        Slider::Hide => {
            b.section("WAYSTONES: hidden");
            b.rule("Hide", &["Class == \"Waystones\"".into()], None, None);
        }
        Slider::From(n) => {
            // From the tier up shown, below it hidden: the player asked to
            // start there.
            b.section(&format!("WAYSTONES: tier {n}+"));
            b.rule(
                "Show",
                &[
                    "Class == \"Waystones\"".into(),
                    format!("WaystoneTier >= {n}"),
                ],
                None,
                Some(&styles::WAYSTONE),
            );
            b.rule("Hide", &["Class == \"Waystones\"".into()], None, None);
        }
    }
    // Skill and spirit gems share a slider; supports have their own (they
    // drop far more often). No `==`: see the value groups' gems above.
    let skill_gems = "BaseType \"Uncut Skill Gem\" \"Uncut Spirit Gem\"".to_owned();
    let support_gems = "BaseType \"Uncut Support Gem\"".to_owned();
    if s.uncut_gem_level != Slider::Off || s.uncut_support_level != Slider::Off {
        b.section(&format!(
            "UNCUT GEMS: {} / supports {}",
            s.uncut_gem_level.label("level "),
            s.uncut_support_level.label("level ")
        ));
    }
    for (slider, cond) in [
        (s.uncut_gem_level, &skill_gems),
        (s.uncut_support_level, &support_gems),
    ] {
        match slider {
            Slider::Off => {}
            Slider::Hide => b.rule("Hide", std::slice::from_ref(cond), None, None),
            Slider::From(n) => {
                b.rule(
                    "Show",
                    &[cond.clone(), format!("GemLevel >= {n}")],
                    None,
                    Some(&styles::UNCUT_GEM),
                );
                b.rule("Hide", std::slice::from_ref(cond), None, None);
            }
        }
    }
    if s.pinnacle_keys {
        b.section("PINNACLE KEYS");
        b.rule(
            "Show",
            &["Class == \"Pinnacle Keys\"".into()],
            None,
            Some(&styles::PINNACLE),
        );
    }

    // ---- 8.7 the other show groups (after the price looks, before hides) --
    show_groups(&mut b, s, &unique_to_base, known, false);

    // ---- 8.8 "always show": never hidden, shown plainly --------------------
    let always = resolve(&s.always_show, &unique_to_base, known);
    for raw in &always.unknown {
        st.warnings.push(format!(
            "Always-show entry \"{raw}\" names no item the filter knows."
        ));
    }
    if !always.is_empty() {
        b.section("ALWAYS SHOW");
        always.rules(&mut b, "Show", Some(&styles::KEEP));
    }

    // ---- 8.9 cheap currency the player chose to show -----------------------
    // After every price look (a valuable one keeps its louder look, and a
    // stack worth the threshold its stack look) and before the cheap hide
    // and NeverSink's rules, whose stricter levels hide low currency.
    let mut shown: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for c in cheap_cur.iter().filter(|c| c.shown) {
        shown
            .entry(c.category.as_str())
            .or_default()
            .push(c.name.clone());
    }
    st.shown_currency = shown.values().map(Vec::len).sum();
    if !shown.is_empty() {
        b.section("CURRENCY YOU SHOW (cheap, shown anyway)");
        for (cat, names) in &mut shown {
            names.sort();
            b.rule(
                "Show",
                &[],
                Some(("BaseType", names)),
                Some(&styles::shown_currency_look(cat)),
            );
        }
    }

    // ---- 8.10 rares below the chosen tier -----------------------------------
    // "Tier 5 and up" means the lower ones go, as with the jewels, waystones
    // and gems. MrW's rules only showed the chosen tiers and left the rest
    // to NeverSink, whose Strict shows most tierless rares, so the setting
    // seemed to do nothing (Ches, 2026-12-24). After every show above (the
    // quality slider, the player's groups and "always show" list, valuable
    // exceptional bases), so those keep a low-tier rare.
    //
    // Unidentified ones only: an identified rare has no tier to go by, and
    // hiding it would also hide what the player drops. "Not identified"
    // rather than a tier under n, so a rare the game gives no tier is hidden
    // whichever way the game compares it. Tier 1 is every rare, so it hides
    // nothing.
    if let Slider::From(n) = s.rare_tier
        && n > 1
    {
        b.section(&format!("RARE EQUIPMENT: unidentified below tier {n}"));
        for block in &known.special_rares {
            for line in block.lines() {
                b.add(line);
            }
            b.add("");
        }
        b.rule(
            "Hide",
            &strings(&["Rarity Rare", "Identified False"]),
            Some(("Class", &gear)),
            None,
        );
    }

    // ---- 9. below the threshold ---------------------------------------------
    if !off && s.cheap != Cheap::Leave {
        let (action, look) = match s.cheap {
            Cheap::Dim => ("Show", Some(&styles::DIM)),
            _ => ("Hide", None),
        };
        b.section(&format!(
            "BELOW THE THRESHOLD: {}",
            s.cheap.label().to_uppercase()
        ));
        let mut names: Vec<String> = cheap_cur
            .iter()
            .filter(|c| !c.shown)
            .map(|c| c.name.clone())
            .collect();
        names.sort();
        b.rule(action, &[], Some(("BaseType", &names)), look);
        b.rule(
            action,
            &["Rarity Unique".into()],
            Some(("BaseType", &cheap_uniques)),
            look,
        );
        // Normal and magic only: a rare's mods may be worth more than its
        // base (NeverSink judges those).
        for (g, names) in &mut cheap_ex {
            names.sort();
            names.dedup();
            let mut conds = vec![
                "Corrupted False".to_owned(),
                "Rarity Normal Magic".to_owned(),
            ];
            conds.extend(g.conditions());
            b.rule(action, &conds, Some(("BaseType", names)), look);
        }
        st.cheap_currency = names.len();
    } else {
        st.cheap_uniques = 0;
        st.cheap_exceptional = 0;
    }

    // ---- 10/11. strict equipment cleanup -------------------------------------
    if s.hide_other_gear {
        // Exceptional bases no price above caught (none yet, or a base not
        // scanned) are worth a look: shown, never hidden. With prices by
        // item level, lower items aren't "unpriced": not worth pricing.
        b.section("EXCEPTIONAL BASES (not priced: shown)");
        let unpriced = |c: String| {
            let mut conds = vec![
                "Corrupted False".to_owned(),
                "Rarity Normal Magic".to_owned(),
                c,
            ];
            if ilvl_floor > 0 {
                conds.push(format!("ItemLevel >= {ilvl_floor}"));
            }
            conds
        };
        b.rule(
            "Show",
            &unpriced("Sockets >= 2".into()),
            Some(("Class", &strings(TWO_SOCKET_CLASSES))),
            Some(&EXCEPTIONAL),
        );
        b.rule(
            "Show",
            &unpriced("Sockets >= 3".into()),
            Some(("Class", &strings(THREE_SOCKET_CLASSES))),
            Some(&EXCEPTIONAL),
        );
        b.rule(
            "Show",
            &unpriced(format!("Quality >= {QUALITY_MIN}")),
            Some(("Class", &gear)),
            Some(&EXCEPTIONAL),
        );
        b.section("HIDE ALL OTHER NORMAL, MAGIC AND RARE EQUIPMENT");
        b.rule(
            "Hide",
            &["Rarity Normal Magic Rare".into()],
            Some(("Class", &strings(EQUIPMENT_CLASSES))),
            None,
        );
    }

    // ---- 12. gear the character can't use (normal and magic) ---------------
    // Last: every show above (valuable and exceptional bases, chance bases,
    // quality, the player's groups, NeverSink's exotics) has had its turn,
    // and with "hide other gear" on, its unpriced exceptional bases too.
    if s.hide_off_class {
        off_class(&mut b, s, &mut st);
    }

    (b.lines.join("\n"), st)
}

/// The "gear your character can't use" hides (`class_gear` says why they
/// go by attributes and by the build's weapons).
fn off_class(b: &mut Builder, s: &Settings, st: &mut Stats) {
    use super::class_gear::{self, Attr};
    let attrs = class_gear::class_attributes(&s.class);
    let mut kept = s.build_weapons.clone();
    kept.extend(s.keep_weapons.iter().cloned());
    let weapons = class_gear::hidden_weapons(&kept);
    let Some(attrs) = attrs else {
        st.warnings.push(if s.class.is_empty() {
            "No class known yet for \"gear your character can't use\": no armour is hidden \
             (pick one, or import your character in the Settings)."
                .to_owned()
        } else {
            format!(
                "\"{}\" isn't a class the loot filter knows: no armour is hidden for it.",
                s.class
            )
        });
        if weapons.is_empty() {
            return;
        }
        b.section("WEAPONS YOUR CHARACTER DOESN'T USE (normal and magic)");
        b.rule(
            "Hide",
            &["Rarity Normal Magic".into()],
            Some(("Class", &weapons)),
            None,
        );
        return;
    };
    b.section(&format!(
        "GEAR YOUR CHARACTER CAN'T USE (normal and magic): {}",
        s.class.to_uppercase()
    ));
    let armour = strings(class_gear::ARMOUR_CLASSES);
    for attr in [Attr::Str, Attr::Dex, Attr::Int] {
        if attrs.contains(&attr) {
            continue;
        }
        // A hybrid base has two defences: one the class doesn't use is
        // enough to hide it (a Shadow has no use for armour/evasion).
        b.rule(
            "Hide",
            &[
                "Rarity Normal Magic".into(),
                class_gear::defence_condition(attr).into(),
            ],
            Some(("Class", &armour)),
            None,
        );
    }
    if weapons.is_empty() {
        st.warnings.push(
            "No weapons known for \"gear your character can't use\": weapons aren't hidden \
             (tick the ones you use, or import your character in the Settings)."
                .to_owned(),
        );
    } else {
        b.rule(
            "Hide",
            &["Rarity Normal Magic".into()],
            Some(("Class", &weapons)),
            None,
        );
    }
}

/// One rule's worth of exceptional prices: the same kind, minimum and
/// item level range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct ExGroup {
    kind: Kind,
    min: u32,
    min_ilvl: u32,
    max_ilvl: u32,
}

impl ExGroup {
    fn conditions(&self) -> Vec<String> {
        let mut c = vec![match self.kind {
            Kind::Quality => format!("Quality >= {}", self.min),
            Kind::Sockets => format!("Sockets >= {}", self.min),
        }];
        if self.min_ilvl > 0 {
            c.push(format!("ItemLevel >= {}", self.min_ilvl));
        }
        if self.max_ilvl > 0 {
            c.push(format!("ItemLevel <= {}", self.max_ilvl));
        }
        c
    }
}

/// MrW's valuable exceptional base look: cyan, with a beam.
const EXCEPTIONAL_VALUABLE: Style = Style {
    font: 42,
    text: "255 255 255 255",
    border: "0 210 255 255",
    bg: "0 40 70 240",
    beam: "Cyan",
    icon: "1 Cyan Diamond",
    sound: "2",
};

/// MrW's "exceptional, not priced yet" look.
const EXCEPTIONAL: Style = Style {
    font: 36,
    text: "200 230 255 255",
    border: "0 150 200 255",
    bg: "0 25 45 220",
    beam: "",
    icon: "",
    sound: "",
};

/// The show groups' rules, in the player's order: those set to beat the
/// price looks (`always`), or the rest.
fn show_groups(
    b: &mut Builder,
    s: &Settings,
    unique_to_base: &HashMap<String, String>,
    known: &Known,
    always: bool,
) {
    for g in s
        .groups
        .iter()
        .filter(|g| g.mode == GroupMode::Show && g.always == always)
    {
        let l = resolve(&g.items, unique_to_base, known);
        if l.is_empty() {
            continue;
        }
        b.section(&format!("YOUR SHOW GROUP: {}", g.name.to_uppercase()));
        l.rules(b, "Show", Some(&styles::GROUP));
    }
}

/// The show groups' entries that ask for a stack size ("Simulacrum
/// Splinter|x15"). They are the most specific rules the player writes, so
/// they come before everything, hide groups too: hiding a splinter while
/// showing stacks of 15 then works. Larger stacks first.
fn stack_groups(b: &mut Builder, s: &Settings, known: &Known) {
    let mut entries: Vec<(u32, &Group, Vec<String>)> = Vec::new();
    for g in s.groups.iter().filter(|g| g.mode == GroupMode::Show) {
        let mut by_stack: BTreeMap<u32, Vec<String>> = BTreeMap::new();
        for raw in &g.items {
            let e = ListEntry::parse(raw);
            if e.min_stack == 0 {
                continue;
            }
            if let Some(name) = known.canon(e.name) {
                by_stack
                    .entry(e.min_stack)
                    .or_default()
                    .push(name.to_owned());
            }
        }
        entries.extend(by_stack.into_iter().map(|(n, bases)| (n, g, bases)));
    }
    entries.sort_by_key(|e| std::cmp::Reverse(e.0));
    for (n, g, mut bases) in entries {
        bases.sort();
        b.section(&format!(
            "YOUR SHOW GROUP: {} (STACKS OF {n}+)",
            g.name.to_uppercase()
        ));
        b.rule(
            "Show",
            &[format!("StackSize >= {n}")],
            Some(("BaseType", &bases)),
            Some(&styles::GROUP),
        );
    }
}

#[cfg(test)]
mod tests;
