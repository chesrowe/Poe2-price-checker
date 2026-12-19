//! Socketables: runes, soul cores, idols and abyssal eyes (EE2's
//! `items.ndjson`, each one's `augment` list), what each does in which
//! item class, and which ones an item's `(rune)` lines come from.
//!
//! The item text names no socketable: only the lines they add, marked
//! `(rune)`, with the same stat from several summed into one line. So the
//! socketables are worked out from the lines ([`identify`]): the fewest
//! that add up to them exactly, the same one repeated before a mix.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::data;
use crate::item::{ModKind, ParsedItem};
use crate::items;
use crate::matching;

/// Most socketables an item is searched for (more sockets than this are
/// left unexplained): a corrupted two-hander or body armour's three, and
/// one more for safety.
const MAX_SOCKETS: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Rune,
    SoulCore,
    Idol,
    AbyssalEye,
    Other,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Rune => "rune",
            Kind::SoulCore => "soul core",
            Kind::Idol => "idol",
            Kind::AbyssalEye => "abyssal eye",
            Kind::Other => "socketable",
        }
    }
}

/// What a socketable does in some item classes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Effect {
    /// EE2's item categories (`Bow`, `Body Armour`, `Wand`...).
    pub categories: Vec<String>,
    /// With `#` for each number, e.g. `#% increased Physical Damage`.
    pub template: String,
    pub values: Vec<f64>,
    /// Its trade id (`rune.stat_...`), when the site has one.
    pub trade_id: Option<String>,
    /// A "Bonded:" effect: only with a matching socketable beside it (or a
    /// passive that grants them), so an item may or may not show it.
    pub bonded: bool,
}

impl Effect {
    /// The line it adds, numbers filled in, as the game writes it: a
    /// negative "#% increased" is "reduced" (and "more" is "less") with the
    /// number shown without its sign; a negative "to" keeps its minus.
    pub fn text(&self) -> String {
        filled(&self.template, &self.values)
    }

    /// The value its line shows: the mean of two numbers (`Adds # to #`),
    /// as `matching` reads it.
    fn value(&self) -> Option<f64> {
        (!self.values.is_empty())
            .then(|| self.values.iter().sum::<f64>() / self.values.len() as f64)
    }

    pub fn fits(&self, category: &str) -> bool {
        self.categories.iter().any(|c| applies_to(c, category))
    }
}

/// `template` with each `#` replaced by the next of `values`, worded as
/// the game words a negative "increased" or "more" (see [`Effect::text`]).
fn filled(template: &str, values: &[f64]) -> String {
    let negative = values.first().is_some_and(|v| *v < 0.0);
    let flipped = if !negative {
        None
    } else if template.contains("% increased") {
        Some(template.replacen("% increased", "% reduced", 1))
    } else if template.contains("% more") {
        Some(template.replacen("% more", "% less", 1))
    } else {
        None
    };
    let (template, sign) = match &flipped {
        Some(t) => (t.as_str(), -1.0),
        None => (template, 1.0),
    };
    let mut out = String::new();
    let mut values = values.iter();
    for c in template.chars() {
        match (c, if c == '#' { values.next() } else { None }) {
            (_, Some(v)) => out.push_str(&number(*v * sign)),
            (c, None) => out.push(c),
        }
    }
    out
}

/// Each effect's own numbers. EE2's list gives the effects of one
/// socketable in the same item classes ONE values array between them, each
/// effect taking its share in turn (one number per `#`, or one for a line
/// with none, e.g. Rune of the Prism's `[20, -10]` is +20% resistances and
/// -10% maximum resistances). It is told apart from effects with arrays of
/// their own by length: shared, every array in the group is as long as all
/// the group's shares together. Read as its own, every effect took the
/// first number (audit 2026-12-18, finding 3).
fn own_values(raw: &[RawEffect]) -> Vec<Vec<f64>> {
    let share = |e: &RawEffect| e.string.matches('#').count().max(1);
    raw.iter()
        .map(|e| {
            let group: Vec<&RawEffect> = raw
                .iter()
                .filter(|o| o.categories == e.categories)
                .collect();
            let total: usize = group.iter().map(|o| share(o)).sum();
            if group.len() < 2 || group.iter().any(|o| o.values.len() != total) {
                return e.values.clone();
            }
            let offset: usize = group
                .iter()
                .take_while(|o| !std::ptr::eq(**o, e))
                .map(|o| share(o))
                .sum();
            let n = e.string.matches('#').count();
            e.values[offset..offset + n].to_vec()
        })
        .collect()
}

/// Whether an effect listed for `listed` (a socketables-list category)
/// applies to an item of base category `base` (EE2's craftable category).
/// The two lists name shields differently: bases are `Shield` (tower and
/// crest shields), `Targe` or `Buckler`, while most socketables say
/// `Shield` for every shield but bucklers, and a few say `TowerShield`,
/// `CrestShield` and `Targe` instead. Matched by name alone, a rune in a
/// targe was never found (audit 2026-12-18, finding 3).
fn applies_to(listed: &str, base: &str) -> bool {
    listed == base
        || match base {
            "Shield" => matches!(listed, "TowerShield" | "CrestShield"),
            "Targe" => listed == "Shield",
            _ => false,
        }
}

/// A number as the game writes it: `18`, `1.5`.
fn number(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{v:.0}")
    } else {
        let s = format!("{v:.2}");
        s.trim_end_matches('0').to_owned()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Socketable {
    pub name: String,
    pub kind: Kind,
    pub effects: Vec<Effect>,
}

impl Socketable {
    /// Its effects in an item of `category` (bonded ones too).
    pub fn effects_in<'a>(&'a self, category: &'a str) -> impl Iterator<Item = &'a Effect> {
        self.effects.iter().filter(move |e| e.fits(category))
    }

    /// Whether it does anything in an item of `category`.
    pub fn fits(&self, category: &str) -> bool {
        self.effects_in(category).any(|e| !e.bonded)
    }
}

#[derive(Deserialize)]
struct RawItem {
    name: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    augment: Option<Vec<RawEffect>>,
}

#[derive(Deserialize)]
struct RawEffect {
    categories: Vec<String>,
    string: String,
    #[serde(default)]
    values: Vec<f64>,
    #[serde(rename = "tradeId", default)]
    trade_id: Option<Vec<String>>,
    #[serde(rename = "socketBound", default)]
    socket_bound: bool,
}

/// Every socketable in EE2's list, in its order.
pub fn all() -> &'static [Socketable] {
    static ALL: OnceLock<Vec<Socketable>> = OnceLock::new();
    ALL.get_or_init(|| from_ndjson(data::ITEMS_NDJSON))
}

fn from_ndjson(ndjson: &str) -> Vec<Socketable> {
    data::lines(ndjson)
        .filter_map(|line| serde_json::from_str::<RawItem>(line).ok())
        .filter_map(|raw| {
            let effects = raw.augment?;
            let kind = match raw.tags.first().map(String::as_str) {
                Some("rune") => Kind::Rune,
                Some("soul_core") => Kind::SoulCore,
                Some("idol") => Kind::Idol,
                Some("abyssal_eye") => Kind::AbyssalEye,
                _ => Kind::Other,
            };
            let values = own_values(&effects);
            Some(Socketable {
                name: raw.name?,
                kind,
                effects: effects
                    .into_iter()
                    .zip(values)
                    .map(|(e, values)| Effect {
                        categories: e.categories,
                        template: e.string,
                        values,
                        trade_id: e.trade_id.and_then(|ids| ids.into_iter().next()),
                        bonded: e.socket_bound,
                    })
                    .collect(),
            })
        })
        .collect()
}

/// The socketable with this name.
pub fn find(name: &str) -> Option<&'static Socketable> {
    all().iter().find(|s| s.name == name)
}

/// A socketable's limit: what it counts against and how many a character
/// may have. The game's tooltip says "Limited to: 1", and it is per
/// CHARACTER, across everything worn (guides and 0.5's patch notes on the
/// Fox, Rabbit and Stag Idols; PoB counts it so too), so within one item
/// it is at least as strict. Most count against their own name; some share
/// one limit (`group`: every "Ancient Augment" between them, every
/// Aldur's Legacy rune between them). Read from PoB's data
/// (`data/pob/augment_limits.json`), since EE2's list doesn't say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limit {
    /// The name or group counted.
    pub key: &'static str,
    pub most: u32,
    /// Whether `key` is a group several socketables share.
    pub shared: bool,
}

impl Limit {
    /// As the game words it: "Limited to 1" or "Limited to 1 Ancient
    /// Augment" (a group's id split into words).
    pub fn text(&self) -> String {
        if !self.shared {
            return format!("Limited to {} per character", self.most);
        }
        let mut words = String::new();
        for (i, c) in self.key.chars().enumerate() {
            if i > 0 && c.is_uppercase() {
                words.push(' ');
            }
            words.push(c);
        }
        format!("Limited to {} {words} per character", self.most)
    }
}

/// The limit on the socketable `name`, if it has one.
pub fn limit(name: &str) -> Option<Limit> {
    #[derive(Deserialize)]
    struct Raw {
        limit: u32,
        group: Option<String>,
    }
    static LIMITS: OnceLock<HashMap<String, Limit>> = OnceLock::new();
    let limits = LIMITS.get_or_init(|| {
        let raw: HashMap<String, Raw> =
            serde_json::from_str(data::AUGMENT_LIMITS_JSON).unwrap_or_default();
        raw.into_iter()
            .map(|(name, r)| {
                // Leaked once, for the program's life: a few hundred short
                // strings, so a `Limit` can be `Copy` and compared cheaply.
                let shared = r.group.is_some();
                let key: &'static str = Box::leak(r.group.unwrap_or_else(|| name.clone()).into());
                (
                    name,
                    Limit {
                        key,
                        most: r.limit,
                        shared,
                    },
                )
            })
            .collect()
    });
    limits.get(name).copied()
}

/// The first socketable of `names` that goes past its limit (counting
/// those sharing it), if any: one item (or one character's gear) can't
/// hold them all.
pub fn over_limit<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let mut counts: HashMap<&'static str, u32> = HashMap::new();
    for name in names {
        if let Some(l) = limit(name) {
            let n = counts.entry(l.key).or_insert(0);
            *n += 1;
            if *n > l.most {
                return Some(name);
            }
        }
    }
    None
}

/// The socketables that do something in an item of `category`.
pub fn for_category(category: &str) -> Vec<&'static Socketable> {
    all().iter().filter(|s| s.fits(category)).collect()
}

/// An item's category as the socketables' list names it (EE2's craftable
/// category of its base: `Bow`, `Body Armour`...).
pub fn category_of(item: &ParsedItem) -> Option<String> {
    let base = item.base_type.as_deref()?;
    items::index().category_of_base(base).map(str::to_owned)
}

/// The most rune sockets an item of this class (the game's name: `Bows`,
/// `Body Armours`) holds without a Vaal Orb: two on two-handed weapons and
/// body armour, one on other weapons and armour, none on jewellery and the
/// rest.
pub fn max_sockets(class: &str) -> u32 {
    const TWO: &[&str] = &[
        "Body Armours",
        "Bows",
        "Crossbows",
        "Staves",
        "Quarterstaves",
        "Warstaves",
        "Two Hand Swords",
        "Two Hand Axes",
        "Two Hand Maces",
        "Talismans",
    ];
    const ONE: &[&str] = &[
        "Helmets",
        "Gloves",
        "Boots",
        "Shields",
        "Bucklers",
        "Foci",
        "Wands",
        "Sceptres",
        "Claws",
        "Daggers",
        "Flails",
        "Spears",
        "One Hand Swords",
        "One Hand Axes",
        "One Hand Maces",
    ];
    if TWO.contains(&class) {
        2
    } else if ONE.contains(&class) {
        1
    } else {
        0
    }
}

/// The lines socketables named add to an item of `category`, as the
/// game's copy shows them (without ` (rune)`): each stat once, the same
/// stat from several summed. "Bonded" effects are left out (they need a
/// match beside them).
pub fn lines<'a>(names: impl IntoIterator<Item = &'a str>, category: &str) -> Vec<String> {
    let mut summed: Vec<(String, Vec<f64>)> = Vec::new();
    for s in names.into_iter().filter_map(find) {
        for e in s.effects_in(category).filter(|e| !e.bonded) {
            match summed.iter_mut().find(|(t, _)| *t == e.template) {
                Some((_, values)) => {
                    for (v, add) in values.iter_mut().zip(&e.values) {
                        *v += add;
                    }
                }
                None => summed.push((e.template.clone(), e.values.clone())),
            }
        }
    }
    summed
        .into_iter()
        .map(|(template, values)| {
            // A wording of its own for this value ("an additional Arrow").
            if let [v] = values.as_slice()
                && let Some(worded) = crate::stats::index()
                    .lookup(&template)
                    .flat_map(|(stat, _)| &stat.matchers)
                    .find(|m| m.value == Some(*v) && !m.negate)
            {
                return worded.string.clone();
            }
            let to = template.starts_with("#% to ") || template.starts_with("# to ");
            let text = filled(&template, &values);
            // "+13% to Chaos Resistance", as the game writes a "to" stat
            // (a negative one already has its "-").
            if to && !text.starts_with('-') {
                format!("+{text}")
            } else {
                text
            }
        })
        .collect()
}

/// What sits in an item's sockets, as worked out from its `(rune)` lines.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Socketed {
    /// Its rune sockets (`Sockets: S S`).
    pub sockets: u32,
    /// The socketables found, by name, with how many of each.
    pub filled: Vec<(String, u32)>,
    /// Sockets nothing was found in.
    pub empty: u32,
    /// The rune lines the socketables found add up to, as `matching`
    /// gives their text.
    pub explained: Vec<String>,
    /// Rune lines no socketable found explains.
    pub unexplained: Vec<String>,
    /// Another set of socketables would fit the lines as well: `filled` is
    /// a likely guess, not certain.
    pub ambiguous: bool,
}

impl Socketed {
    /// How many socketables were found.
    pub fn count(&self) -> u32 {
        self.filled.iter().map(|(_, n)| n).sum()
    }
}

/// A rune line of the item: its trade id, value and text.
struct RuneLine {
    id: String,
    value: Option<f64>,
    text: String,
}

/// What sits in an item's sockets: `None` for an item with no rune
/// sockets and no rune lines.
pub fn identify(item: &ParsedItem) -> Option<Socketed> {
    let sockets = item.properties.rune_sockets.unwrap_or(0);
    let matched = matching::match_item(item);
    let mut lines = Vec::new();
    // Lines the trade site has no rune stat for: no socketable adds them.
    let mut unmatched: Vec<String> = Vec::new();
    for s in matched.stats.iter().filter(|s| s.kind == ModKind::Rune) {
        match s.trade_ids.iter().find(|i| i.starts_with("rune.")) {
            Some(id) => lines.push(RuneLine {
                id: id.clone(),
                // As matched, sign and all: socketables' values are signed
                // ("15% reduced" is -15), so an absolute value never matched
                // a negative effect (audit 2026-12-18, finding 3).
                value: s.value,
                text: s.text.clone(),
            }),
            None => unmatched.push(s.text.clone()),
        }
    }
    unmatched.extend(
        matched
            .unmatched
            .iter()
            .filter(|u| u.kind == ModKind::Rune)
            .map(|u| u.text.clone()),
    );
    if sockets == 0 && lines.is_empty() && unmatched.is_empty() {
        return None;
    }
    let category = category_of(item);
    let limit = if sockets > 0 {
        sockets
    } else {
        lines.len() as u32
    }
    .min(MAX_SOCKETS);
    let best = category
        .as_deref()
        .and_then(|c| solve(&lines, c, limit as usize));
    let (chosen, ambiguous) = best.unwrap_or_default();
    let mut filled: Vec<(String, u32)> = Vec::new();
    for s in &chosen {
        match filled.iter_mut().find(|(n, _)| *n == s.name) {
            Some((_, n)) => *n += 1,
            None => filled.push((s.name.clone(), 1)),
        }
    }
    let explained_ids: Vec<&str> = chosen
        .iter()
        .flat_map(|s| s.effects_in(category.as_deref().unwrap_or_default()))
        .filter_map(|e| e.trade_id.as_deref())
        .collect();
    let (explained, rest): (Vec<&RuneLine>, Vec<&RuneLine>) = lines
        .iter()
        .partition(|l| explained_ids.contains(&l.id.as_str()));
    let count: u32 = filled.iter().map(|(_, n)| n).sum();
    Some(Socketed {
        sockets,
        empty: sockets.saturating_sub(count),
        filled,
        explained: explained.iter().map(|l| l.text.clone()).collect(),
        unexplained: rest
            .iter()
            .map(|l| l.text.clone())
            .chain(unmatched)
            .collect(),
        ambiguous,
    })
}

/// The best set of socketables for the lines (most lines explained, then
/// fewest socketables, then fewest different ones), and whether another
/// set ties with it.
fn solve(
    lines: &[RuneLine],
    category: &str,
    limit: usize,
) -> Option<(Vec<&'static Socketable>, bool)> {
    let ids: Vec<&str> = lines.iter().map(|l| l.id.as_str()).collect();
    // A candidate does something here, and every line it must add is there.
    let candidates: Vec<&'static Socketable> = all()
        .iter()
        .filter(|s| {
            let mut required = s.effects_in(category).filter(|e| !e.bonded).peekable();
            required.peek().is_some()
                && required.all(|e| e.trade_id.as_deref().is_some_and(|id| ids.contains(&id)))
        })
        .collect();
    // (score, the pick, whether another pick ties with it)
    type Best = ((usize, usize, usize), Vec<usize>, bool);
    let mut best: Option<Best> = None;
    let mut pick = Vec::new();
    search(&candidates, 0, limit, &mut pick, &mut |pick| {
        // No more of a limited one than the game lets a character have:
        // two Panther Idols can't explain a doubled line.
        if over_limit(pick.iter().map(|&i| candidates[i].name.as_str())).is_some() {
            return;
        }
        let Some(explained) = adds_up(pick.iter().map(|&i| candidates[i]), lines, category) else {
            return;
        };
        let mut distinct = pick.to_vec();
        distinct.dedup();
        // Higher is better.
        let score = (
            explained,
            usize::MAX - pick.len(),
            usize::MAX - distinct.len(),
        );
        match &mut best {
            Some((s, _, tie)) if *s == score => *tie = true,
            Some((s, _, _)) if *s > score => {}
            _ => best = Some((score, pick.to_vec(), false)),
        }
    });
    best.filter(|(score, _, _)| score.0 > 0)
        .map(|(_, pick, tie)| (pick.into_iter().map(|i| candidates[i]).collect(), tie))
}

/// Calls `found` with every multiset of `candidates` (as sorted indexes)
/// of size 1 to `left`.
fn search(
    candidates: &[&Socketable],
    from: usize,
    left: usize,
    pick: &mut Vec<usize>,
    found: &mut impl FnMut(&[usize]),
) {
    if left == 0 {
        return;
    }
    for i in from..candidates.len() {
        pick.push(i);
        found(pick);
        search(candidates, i, left - 1, pick, found);
        pick.pop();
    }
}

/// How many lines a set of socketables explains, if it fits them all: each
/// line one of them adds shows their sum (bonded effects either all
/// counted or none), and every line they must add is there.
fn adds_up<'a>(
    chosen: impl Iterator<Item = &'a Socketable>,
    lines: &[RuneLine],
    category: &str,
) -> Option<usize> {
    // Per trade id: the sum without bonded effects, and with them.
    let mut sums: HashMap<&str, (f64, f64, bool)> = HashMap::new();
    for s in chosen {
        for e in s.effects_in(category) {
            let Some(id) = e.trade_id.as_deref() else {
                continue;
            };
            let entry = sums.entry(id).or_insert((0.0, 0.0, false));
            let v = e.value().unwrap_or(0.0);
            if !e.bonded {
                entry.0 += v;
                entry.2 = true;
            }
            entry.1 += v;
        }
    }
    let mut explained = 0;
    for (id, (plain, all, required)) in &sums {
        match lines.iter().find(|l| l.id == *id) {
            Some(line) => {
                let fits = |sum: f64| line.value.is_none_or(|v| (v - sum).abs() < 0.51);
                let any_value = *plain == 0.0 && *all == 0.0;
                if !(any_value || fits(*plain) || fits(*all)) {
                    return None;
                }
                explained += 1;
            }
            None if *required => return None,
            None => {}
        }
    }
    Some(explained)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> ParsedItem {
        let path = format!("{}/../../fixtures/items/{name}", env!("CARGO_MANIFEST_DIR"));
        crate::parse::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn item(text: &str) -> ParsedItem {
        crate::parse::parse(text).unwrap()
    }

    #[test]
    fn the_list_has_every_kind() {
        let iron = find("Greater Iron Rune").unwrap();
        assert_eq!(iron.kind, Kind::Rune);
        assert!(iron.fits("Bow") && iron.fits("Helmet") && !iron.fits("Ring"));
        assert_eq!(
            iron.effects_in("Bow").next().unwrap().text(),
            "18% increased Physical Damage"
        );
        assert_eq!(find("Soul Core of Tacati").unwrap().kind, Kind::SoulCore);
        assert_eq!(find("Bear Idol").unwrap().kind, Kind::Idol);
        assert_eq!(find("Amanamu's Gaze").unwrap().kind, Kind::AbyssalEye);
        assert!(for_category("Ring").is_empty());
        assert!(for_category("Body Armour").len() > 50);
    }

    #[test]
    fn two_lines_of_numbers_show_both() {
        let bear = find("Bear Idol").unwrap();
        assert_eq!(
            bear.effects_in("Sceptre").next().unwrap().text(),
            "Allies in your Presence deal 12 to 18 added Attack Physical Damage"
        );
    }

    #[test]
    fn one_rune_is_named() {
        let s = identify(&item(
            "Item Class: Bows\nRarity: Rare\nGale Thirst\nRider Bow\n--------\nSockets: S \n\
             --------\nItem Level: 80\n--------\n18% increased Physical Damage (rune)\n",
        ))
        .unwrap();
        assert_eq!(s.sockets, 1);
        assert_eq!(s.filled, [("Greater Iron Rune".to_owned(), 1)]);
        assert_eq!((s.empty, s.ambiguous), (0, false));
        assert!(s.unexplained.is_empty());
        assert_eq!(s.explained, ["18% increased Physical Damage"]);
    }

    #[test]
    fn a_summed_line_is_split_into_its_runes() {
        // 38% = a Perfect (20%) and a Greater (18%) Iron Rune; the arrow
        // comes from a third socketable.
        let s = identify(&fixture("ee2_bow_three_augments.txt")).unwrap();
        assert_eq!(s.sockets, 3);
        let names: Vec<&str> = s.filled.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"Perfect Iron Rune"), "{s:?}");
        assert!(names.contains(&"Greater Iron Rune"), "{s:?}");
        assert_eq!(s.count(), 3, "{s:?}");
        assert_eq!(s.empty, 0);
        assert!(s.unexplained.is_empty(), "{s:?}");
    }

    #[test]
    fn the_same_rune_thrice_beats_a_mix() {
        // 54% from three sockets: 3 Greater Iron Runes, not 20+20+14.
        let s = identify(&fixture("ee2_armour_high_value_rare_item.txt")).unwrap();
        assert_eq!(s.filled, [("Greater Iron Rune".to_owned(), 3)], "{s:?}");
        assert!(!s.ambiguous);
    }

    #[test]
    fn empty_sockets_are_counted() {
        let s = identify(&item(
            "Item Class: Bows\nRarity: Rare\nGale Thirst\nRider Bow\n--------\nSockets: S S \n\
             --------\nItem Level: 80\n--------\n18% increased Physical Damage (rune)\n",
        ))
        .unwrap();
        assert_eq!((s.count(), s.empty), (1, 1));
        let none = identify(&item(
            "Item Class: Bows\nRarity: Rare\nGale Thirst\nRider Bow\n--------\nSockets: S S \n\
             --------\nItem Level: 80\n",
        ))
        .unwrap();
        assert_eq!((none.count(), none.empty), (0, 2));
    }

    #[test]
    fn a_line_no_socketable_adds_is_unexplained() {
        let s = identify(&item(
            "Item Class: Bows\nRarity: Rare\nGale Thirst\nRider Bow\n--------\nSockets: S \n\
             --------\nItem Level: 80\n--------\n17% increased Physical Damage (rune)\n",
        ))
        .unwrap();
        assert!(s.filled.is_empty());
        assert_eq!(s.unexplained, ["17% increased Physical Damage"]);
    }

    #[test]
    fn a_rune_line_the_site_has_no_rune_stat_for_is_unexplained() {
        let s = identify(&fixture("rare_es_chest_low_quality.txt")).unwrap();
        assert_eq!((s.count(), s.empty), (0, 2));
        assert_eq!(s.unexplained, ["18% increased Energy Shield"]);
    }

    #[test]
    fn lines_sum_the_same_stat_and_mark_to_stats() {
        assert_eq!(
            lines(["Greater Iron Rune", "Perfect Iron Rune"], "Bow"),
            ["38% increased Physical Damage"]
        );
        assert_eq!(
            lines(["Soul Core of Tacati"], "Helmet"),
            ["+13% to Chaos Resistance"]
        );
        assert!(lines(["Greater Iron Rune"], "Ring").is_empty());
        assert_eq!(
            lines(["Countess Seske's Rune of Archery"], "Bow"),
            ["Bow Attacks fire an additional Arrow"]
        );
    }

    /// Ches (2026-12-19): "Limited to: 1" socketables (his Panther Idol)
    /// can't be in an item twice, so a doubled line isn't two of them.
    #[test]
    fn a_limited_socketable_is_never_found_twice() {
        let one = identify(&item(
            "Item Class: Body Armours\nRarity: Rare\nGale Shell\nAbyssal Cuirass\n--------\n\
             Sockets: S S \n--------\nItem Level: 80\n--------\n\
             10% of Armour also applies to Chaos Damage (rune)\n",
        ))
        .unwrap();
        assert_eq!(one.filled, [("Panther Idol".to_owned(), 1)], "{one:?}");
        let two = identify(&item(
            "Item Class: Body Armours\nRarity: Rare\nGale Shell\nAbyssal Cuirass\n--------\n\
             Sockets: S S \n--------\nItem Level: 80\n--------\n\
             20% of Armour also applies to Chaos Damage (rune)\n",
        ))
        .unwrap();
        assert!(
            !two.filled.contains(&("Panther Idol".to_owned(), 2)),
            "{two:?}"
        );
    }

    #[test]
    fn limits_are_per_name_or_shared() {
        let panther = limit("Panther Idol").unwrap();
        assert_eq!(
            (panther.key, panther.most, panther.shared),
            ("Panther Idol", 1, false)
        );
        assert_eq!(panther.text(), "Limited to 1 per character");
        let gaze = limit("Amanamu's Gaze").unwrap();
        assert_eq!((gaze.key, gaze.shared), ("AncientAugment", true));
        assert_eq!(gaze.text(), "Limited to 1 Ancient Augment per character");
        assert_eq!(limit("Greater Iron Rune"), None);
        assert_eq!(limit("Cat Idol"), None);
        assert_eq!(over_limit(["Greater Iron Rune", "Greater Iron Rune"]), None);
        assert_eq!(
            over_limit(["Panther Idol", "Panther Idol"]),
            Some("Panther Idol")
        );
        assert_eq!(
            over_limit(["Amanamu's Gaze", "Kurgal's Gaze"]),
            Some("Kurgal's Gaze")
        );
        // Every limited one PoB lists is in EE2's list too, but one or two
        // EE2 doesn't have yet: most of them must be found.
        let found = all().iter().filter(|s| limit(&s.name).is_some()).count();
        assert!(found > 200, "{found}");
    }

    #[test]
    fn two_handers_and_body_armour_hold_two() {
        assert_eq!(max_sockets("Body Armours"), 2);
        assert_eq!(max_sockets("Bows"), 2);
        assert_eq!(max_sockets("Helmets"), 1);
        assert_eq!(max_sockets("Rings"), 0);
    }

    /// Audit (2026-12-18), finding 3a: targes are their own base category
    /// in EE2's list, but 73 socketables name only `Shield` (and
    /// `Buckler`) for every shield, so a rune in a targe was never found.
    #[test]
    fn a_rune_in_a_targe_is_named() {
        let s = identify(&item(
            "Item Class: Shields\nRarity: Rare\nGale Thirst\nAureate Targe\n--------\n\
             Sockets: S \n--------\nItem Level: 80\n--------\n\
             18% increased Armour, Evasion and Energy Shield (rune)\n",
        ))
        .unwrap();
        assert_eq!(s.filled, [("Greater Iron Rune".to_owned(), 1)], "{s:?}");
        // And the tower and crest shields (EE2's `Shield` base) take the
        // effects listed as `TowerShield` / `CrestShield`.
        // (Legacy of Svalinn's effects are bonded, so `fits` says no.)
        let svalinn = find("Legacy of Svalinn").unwrap();
        assert_eq!(svalinn.effects_in("Shield").count(), 2);
        assert_eq!(svalinn.effects_in("Targe").count(), 2);
        assert!(find("Greater Iron Rune").unwrap().fits("Targe"));
    }

    /// Audit (2026-12-18), finding 3b: the effects of one socketable in the
    /// same item classes share one values array, each taking its own
    /// numbers in turn; each read the whole array as its own.
    #[test]
    fn effects_sharing_a_values_array_take_their_own_numbers() {
        let prism = find("Rune of the Prism").unwrap();
        let texts: Vec<String> = prism.effects_in("Body Armour").map(Effect::text).collect();
        assert_eq!(
            texts,
            [
                "20% to all Elemental Resistances",
                "-10% to all Maximum Elemental Resistances"
            ]
        );
        let accumulation = find("Rune of Accumulation").unwrap();
        let texts: Vec<String> = accumulation
            .effects_in("Gloves")
            .map(Effect::text)
            .collect();
        assert_eq!(
            texts,
            [
                "Gain 3 Life per Enemy Hit with Attacks",
                "Gain 1 Mana per Enemy Hit with Attacks"
            ]
        );
        // An effect of its own (another item class) keeps its own array.
        assert!(
            accumulation
                .effects_in("Bow")
                .next()
                .unwrap()
                .text()
                .ends_with("total of 32")
        );
        assert_eq!(
            lines(["Rune of the Prism"], "Body Armour"),
            [
                "+20% to all Elemental Resistances",
                "-10% to all Maximum Elemental Resistances"
            ]
        );
    }

    /// Audit (2026-12-18), finding 3c: a negative "increased" effect is
    /// written "reduced" by the game, and the item's value (negative) must
    /// be compared as it is, not made absolute.
    #[test]
    fn a_negative_effect_reads_and_matches_as_the_game_shows_it() {
        let quipolatl = find("Soul Core of Quipolatl").unwrap();
        assert_eq!(
            quipolatl.effects_in("Boots").next().unwrap().text(),
            "15% reduced Slowing Potency of Debuffs on You"
        );
        let s = identify(&item(
            "Item Class: Boots\nRarity: Rare\nGale Thirst\nAdherent Leggings\n--------\n\
             Sockets: S \n--------\nItem Level: 80\n--------\n\
             15% reduced Slowing Potency of Debuffs on You (rune)\n",
        ))
        .unwrap();
        assert_eq!(
            s.filled,
            [("Soul Core of Quipolatl".to_owned(), 1)],
            "{s:?}"
        );
        let s = identify(&item(
            "Item Class: Body Armours\nRarity: Rare\nGale Thirst\nGarment\n--------\n\
             Sockets: S \n--------\nItem Level: 80\n--------\n\
             +20% to all Elemental Resistances (rune)\n\
             -10% to all Maximum Elemental Resistances (rune)\n",
        ))
        .unwrap();
        assert_eq!(s.filled, [("Rune of the Prism".to_owned(), 1)], "{s:?}");
        assert!(s.unexplained.is_empty(), "{s:?}");
    }

    #[test]
    fn an_item_without_sockets_has_nothing() {
        assert!(identify(&fixture("rare_ruby_ring.txt")).is_none());
    }
}
