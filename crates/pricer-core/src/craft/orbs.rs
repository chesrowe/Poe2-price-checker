//! The item being crafted and the orbs that change it.
//!
//! Each orb is a list of [`Step`]s; where the game would pick at random
//! (which mod is added, which is removed, the values a Divine Orb rolls),
//! the step asks the person to pick instead. The rules are the orbs' own
//! descriptions in the game's `CurrencyItems` table (1.0):
//!
//! - Transmutation: a Normal item becomes Magic with 1 modifier.
//! - Augmentation: a Magic item gets a new modifier (up to two).
//! - Regal: a Magic item becomes Rare, its modifiers kept, 1 added.
//! - Alchemy: a Normal or Magic item becomes Rare with 4 modifiers; its
//!   modifiers aren't kept.
//! - Exalted: a Rare item gets a new modifier (up to six).
//! - Chaos: removes a modifier from a Rare item and adds a new one.
//! - Annulment: removes a modifier from a Magic or Rare item.
//! - Divine: rolls the values of the modifiers again.
//! - Fracturing: fractures a modifier of a Rare item with at least 4
//!   modifiers, none fractured.
//! - Chance: a Normal item becomes one of the uniques made on its base, or
//!   is destroyed. Which, and how likely each is, the game keeps on its
//!   servers: the person picks.
//!
//! - Vaal Orb and Architect's Orb: see [`super::vaal`].
//!
//! Greater and Perfect orbs add only modifiers of at least their level
//! (the game's `orb_levels`). Fractured modifiers can't be removed or
//! rolled again, and a corrupted item can't be changed (but by Architect's
//! Orb, which takes only corrupted ones).

use super::desc::{Descriptions, Value};
use super::pool::{self, Entry, ItemMod};
use super::{Affix, CraftData, ModDef};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OrbKind {
    Transmutation,
    Augmentation,
    Regal,
    Alchemy,
    Exalted,
    Chaos,
    Annulment,
    Divine,
    Fracturing,
    Chance,
    Vaal,
    Architect,
    Artificer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tier {
    Normal,
    Greater,
    Perfect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Orb {
    pub kind: OrbKind,
    pub tier: Tier,
}

impl OrbKind {
    pub const ALL: [OrbKind; 13] = [
        OrbKind::Transmutation,
        OrbKind::Augmentation,
        OrbKind::Regal,
        OrbKind::Alchemy,
        OrbKind::Exalted,
        OrbKind::Chaos,
        OrbKind::Annulment,
        OrbKind::Divine,
        OrbKind::Fracturing,
        OrbKind::Chance,
        OrbKind::Vaal,
        OrbKind::Architect,
        OrbKind::Artificer,
    ];

    /// Whether the game has Greater and Perfect versions.
    pub fn tiered(self) -> bool {
        matches!(
            self,
            OrbKind::Transmutation
                | OrbKind::Augmentation
                | OrbKind::Regal
                | OrbKind::Exalted
                | OrbKind::Chaos
        )
    }
}

impl Orb {
    pub fn new(kind: OrbKind, tier: Tier) -> Orb {
        Orb { kind, tier }
    }

    /// The game's name: `Greater Exalted Orb`, `Perfect Orb of Transmutation`.
    pub fn name(self) -> String {
        let base = match self.kind {
            OrbKind::Transmutation => "Orb of Transmutation",
            OrbKind::Augmentation => "Orb of Augmentation",
            OrbKind::Regal => "Regal Orb",
            OrbKind::Alchemy => "Orb of Alchemy",
            OrbKind::Exalted => "Exalted Orb",
            OrbKind::Chaos => "Chaos Orb",
            OrbKind::Annulment => "Orb of Annulment",
            OrbKind::Divine => "Divine Orb",
            OrbKind::Fracturing => "Fracturing Orb",
            OrbKind::Chance => "Orb of Chance",
            OrbKind::Vaal => "Vaal Orb",
            OrbKind::Architect => "Architect's Orb",
            OrbKind::Artificer => "Artificer's Orb",
        };
        match self.tier {
            Tier::Normal => base.to_owned(),
            Tier::Greater => format!("Greater {base}"),
            Tier::Perfect => format!("Perfect {base}"),
        }
    }

    /// The lowest level of the modifiers it adds: 0 for a plain orb, the
    /// game's number for Greater and Perfect ones (`None`: the game's
    /// files didn't give it, so the orb isn't offered).
    pub fn min_level(self, data: &CraftData) -> Option<u32> {
        if self.tier == Tier::Normal {
            return Some(0);
        }
        let name = self.name();
        data.orb_levels
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, l)| *l)
    }

    /// What using it does, in order.
    pub fn steps(self) -> Vec<Step> {
        match self.kind {
            OrbKind::Transmutation => vec![Step::Become(Rarity::Magic), Step::Add],
            OrbKind::Augmentation | OrbKind::Exalted => vec![Step::Add],
            OrbKind::Regal => vec![Step::Become(Rarity::Rare), Step::Add],
            OrbKind::Alchemy => vec![
                Step::Clear,
                Step::Become(Rarity::Rare),
                Step::Add,
                Step::Add,
                Step::Add,
                Step::Add,
            ],
            OrbKind::Chaos => vec![Step::Remove, Step::Add],
            OrbKind::Annulment => vec![Step::Remove],
            OrbKind::Divine => vec![Step::Reroll],
            OrbKind::Fracturing => vec![Step::Fracture],
            OrbKind::Chance => vec![Step::Chance],
            OrbKind::Vaal | OrbKind::Architect => vec![Step::Outcome],
            OrbKind::Artificer => vec![Step::Socket],
        }
    }
}

/// One part of an orb's effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Become(Rarity),
    /// Removes every modifier.
    Clear,
    /// Adds a modifier: the person picks one of [`CraftItem::addable`].
    Add,
    /// Removes a modifier: the person picks one of [`CraftItem::removable`].
    Remove,
    /// Rolls the values again: the person sets them.
    Reroll,
    /// Fractures a modifier: the person picks one of [`CraftItem::removable`].
    Fracture,
    /// Picks which of an essence's modifiers it adds (before it removes
    /// one, as that depends on it).
    Choose,
    /// An Orb of Chance's outcome: the person picks one of the base's
    /// uniques, or the item destroyed.
    Chance,
    /// A Vaal Orb's or Architect's Orb's outcome ([`super::vaal::Outcome`]):
    /// the person picks, or rolls.
    Outcome,
    /// A corruption enchantment to add: picked, or rolled by the weights.
    Enchant,
    /// The side of a desecration's Unrevealed mod, when both are free.
    Side,
    /// Puts the Unrevealed mod on the side picked (no pick).
    Veil,
    /// Corrupts the item (no pick).
    Corrupt,
    /// A reveal at the Well of Souls: one of the options picked.
    Reveal,
    /// Adds a rune socket (no pick).
    Socket,
    /// Marks a modifier for the Reforging Bench: always the person's pick,
    /// as in the game.
    Mark,
    /// The Reforging Bench: what the next mark becomes.
    Forge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rarity {
    Normal,
    Magic,
    Rare,
    /// Made by an Orb of Chance: its name in [`CraftItem::unique`].
    Unique,
}

/// The item in the simulator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CraftItem {
    pub base: String,
    pub item_level: u32,
    pub rarity: Rarity,
    pub mods: Vec<ItemMod>,
    pub corrupted: bool,
    /// The unique an Orb of Chance made it (its mods aren't simulated).
    pub unique: Option<String>,
    /// An Orb of Chance destroyed it: nothing more can be used on it.
    pub destroyed: bool,
    /// Its corruption enchantments (a Vaal Orb's, Architect's Orb's).
    pub enchants: Vec<ItemMod>,
    /// Sockets a Vaal Orb added past the item's limit.
    pub added_sockets: u32,
    /// Its own rune sockets and what's in every socket.
    pub sockets: Sockets,
    /// The unique's own mods, as rolled (empty when Path of Building's
    /// list didn't have it).
    pub unique_lines: Vec<super::uniques::Rolled>,
}

/// An item's rune sockets and what's in them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sockets {
    /// Read from a copy (or set): the copy's own `Sockets:` and rune lines
    /// are written from these. Left `false`, they stay as the copy had them
    /// (a Vaal Orb's sockets added).
    pub known: bool,
    /// Its own sockets (as copied, or added by Artificer's Orbs); a Vaal
    /// Orb's are [`CraftItem::added_sockets`].
    pub own: u32,
    /// The most its class holds: Artificer's Orbs stop there.
    pub max: u32,
    /// Its base's category in the socketables' list (`Bow`): what fits.
    pub category: Option<String>,
    /// What's in each socket, in order (`None`: empty). Shorter than the
    /// sockets when the last ones are empty.
    pub filled: Vec<Option<String>>,
    /// Rune lines the copy had that no known socketable adds: kept as
    /// they were.
    pub other_lines: Vec<String>,
}

impl CraftItem {
    /// Every socket it has, its own and a Vaal Orb's.
    pub fn socket_count(&self) -> u32 {
        self.sockets.own + self.added_sockets
    }

    /// What's in socket `i` (`None`: empty, or no such socket).
    pub fn in_socket(&self, i: usize) -> Option<&str> {
        self.sockets.filled.get(i).and_then(|s| s.as_deref())
    }

    /// The rune lines its socketables add, as the copy shows them (without
    /// ` (rune)`), then the copy's own ones no known socketable adds.
    pub fn rune_lines(&self) -> Vec<String> {
        let names = self.sockets.filled.iter().flatten().map(String::as_str);
        let mut out = match &self.sockets.category {
            Some(c) => crate::socketables::lines(names, c),
            None => Vec::new(),
        };
        out.extend(self.sockets.other_lines.iter().cloned());
        out
    }

    /// Why `name` can't go into socket `i`, or `None`. A corrupted item
    /// still takes socketables in the sockets it has.
    pub fn socket_refuses(&self, i: usize, name: &str) -> Option<String> {
        if self.destroyed {
            return Some("The item was destroyed".into());
        }
        if i >= self.socket_count() as usize {
            return Some("The item has no such socket".into());
        }
        let Some(s) = crate::socketables::find(name) else {
            return Some(format!("{name} isn't a socketable"));
        };
        let fits = self.sockets.category.as_deref().is_some_and(|c| s.fits(c));
        if !fits {
            return Some(format!("{name} does nothing in this item"));
        }
        // "Limited to: 1" is per character, across everything worn, so
        // one item can't hold more either (Ches, 2026-12-19). What's in
        // socket `i` doesn't count: it would be destroyed.
        let limit = crate::socketables::limit(name)?;
        let here = self
            .sockets
            .filled
            .iter()
            .enumerate()
            .filter(|(j, n)| {
                *j != i
                    && n.as_deref()
                        .and_then(crate::socketables::limit)
                        .is_some_and(|l| l.key == limit.key)
            })
            .count() as u32;
        (here >= limit.most).then(|| {
            let what = if limit.most == 1 { "one" } else { "that many" };
            format!(
                "{name} is {}, and this item has {what} already",
                limit.text().replacen("Limited", "limited", 1)
            )
        })
    }

    /// Puts `name` into socket `i`; what was there is gone (the game
    /// destroys it). Returns it.
    pub fn socket(&mut self, i: usize, name: &str) -> Option<String> {
        if self.sockets.filled.len() <= i {
            self.sockets.filled.resize(i + 1, None);
        }
        self.sockets.filled[i].replace(name.to_owned())
    }

    /// Why `orb` can't be used on the item now, or `None`.
    pub fn refuses(&self, orb: Orb, data: &CraftData) -> Option<String> {
        if self.destroyed {
            return Some("The item was destroyed".into());
        }
        if orb.kind == OrbKind::Architect {
            return (!self.corrupted).then(|| "Needs a corrupted item".into());
        }
        if self.corrupted {
            return Some("The item is corrupted".into());
        }
        if orb.min_level(data).is_none() {
            return Some(format!(
                "The game's files didn't give the {}'s modifier level",
                orb.name()
            ));
        }
        // The game's words for a Minimum Modifier Level: such currency
        // "cannot be used on items with an item level below" it.
        if let Some(least) = orb.min_level(data).filter(|&l| self.item_level < l) {
            return Some(format!("Needs an item of level {least} or more"));
        }
        let count = self.mods.len();
        let removable = self.removable().len();
        let full = |rare| {
            [Affix::Prefix, Affix::Suffix]
                .iter()
                .all(|&a| self.mods.iter().filter(|m| m.affix == a).count() >= pool::slots(rare))
        };
        let need = |rarities: &[Rarity], what: &str| {
            (!rarities.contains(&self.rarity)).then(|| format!("Needs {what} item"))
        };
        match orb.kind {
            OrbKind::Transmutation => need(&[Rarity::Normal], "a Normal"),
            OrbKind::Augmentation => need(&[Rarity::Magic], "a Magic")
                .or_else(|| full(false).then(|| "The item has no free modifier slot".into())),
            OrbKind::Regal => need(&[Rarity::Magic], "a Magic"),
            OrbKind::Alchemy => need(&[Rarity::Normal, Rarity::Magic], "a Normal or Magic"),
            OrbKind::Exalted => need(&[Rarity::Rare], "a Rare")
                .or_else(|| full(true).then(|| "The item has six modifiers".into())),
            OrbKind::Chaos => need(&[Rarity::Rare], "a Rare")
                .or_else(|| (removable == 0).then(|| "No modifier can be removed".into())),
            OrbKind::Annulment => need(&[Rarity::Magic, Rarity::Rare], "a Magic or Rare")
                .or_else(|| (removable == 0).then(|| "No modifier can be removed".into())),
            OrbKind::Divine => {
                need(&[Rarity::Magic, Rarity::Rare], "a Magic or Rare").or_else(|| {
                    (!self.mods.iter().any(|m| !m.fractured && m.id.is_some()))
                        .then(|| "No modifier can be rolled again".into())
                })
            }
            OrbKind::Fracturing => need(&[Rarity::Rare], "a Rare").or_else(|| {
                if self.mods.iter().any(|m| m.fractured) {
                    Some("The item already has a fractured modifier".into())
                } else if self.mods.iter().any(|m| m.forge.is_some()) {
                    // What it would do to a mark isn't known.
                    Some("Reforge the item's Forgemarks first".into())
                } else if count < 4 {
                    Some("Needs at least 4 modifiers".into())
                } else {
                    None
                }
            }),
            OrbKind::Chance => need(&[Rarity::Normal], "a Normal"),
            OrbKind::Vaal | OrbKind::Architect => None,
            OrbKind::Artificer => match self.sockets.max {
                0 => Some("This item can't have rune sockets".into()),
                max if self.sockets.own >= max => {
                    Some(format!("The item has all the sockets it can hold ({max})"))
                }
                _ => None,
            },
        }
    }

    /// Whether a mod of the item is desecrated (revealed or not): a bone
    /// takes only items with none.
    pub fn desecrated(&self) -> bool {
        self.mods.iter().any(|m| m.desecrated)
    }

    /// The mods a step can remove or fracture: every one not fractured.
    pub fn removable(&self) -> Vec<usize> {
        (0..self.mods.len())
            .filter(|&i| !self.mods[i].fractured)
            .collect()
    }

    /// The mods of the base's `pool` an Add step of `orb` can add now.
    pub fn addable<'a>(&self, pool: &[Entry<'a>], data: &CraftData, orb: Orb) -> Vec<Entry<'a>> {
        let min = orb.min_level(data).unwrap_or(u32::MAX);
        pool::addable(
            pool,
            self.item_level,
            min,
            self.rarity == Rarity::Rare,
            &self.mods,
        )
    }

    /// Adds `m` with these rolls (one per stat; missing ones roll their max).
    pub fn add(&mut self, m: &ModDef, values: &[i64], descriptions: &Descriptions) {
        let values: Vec<i64> = m
            .stats
            .iter()
            .enumerate()
            .map(|(i, s)| s.keep(values.get(i).copied().unwrap_or(s.max)))
            .collect();
        let mut item_mod = ItemMod {
            id: Some(m.id.clone()),
            affix: m.affix,
            name: m.name.clone(),
            families: m.families.clone(),
            lines: Vec::new(),
            values,
            fractured: false,
            crafted: false,
            desecrated: false,
            veil: None,
            forge: None,
        };
        item_mod.lines = lines_of(m, &item_mod.values, descriptions);
        self.mods.push(item_mod);
        self.mods.sort_by_key(|m| m.affix == Affix::Suffix);
    }

    /// Sets a mod's rolls (a Divine Orb), each kept in its range.
    pub fn set_values(&mut self, index: usize, m: &ModDef, values: &[i64], d: &Descriptions) {
        if let Some(item_mod) = self.mods.get_mut(index) {
            item_mod.values = m
                .stats
                .iter()
                .zip(values)
                .map(|(s, &v)| s.keep(v))
                .collect();
            item_mod.lines = lines_of(m, &item_mod.values, d);
        }
    }
}

/// The lines a mod shows with these rolls.
pub fn lines_of(m: &ModDef, values: &[i64], d: &Descriptions) -> Vec<String> {
    let stats: Vec<(&str, Value)> = m
        .stats
        .iter()
        .zip(values)
        .map(|(s, &v)| (s.id.as_str(), Value::fixed(v)))
        .collect();
    d.lines(&stats).0
}

/// The lines a mod shows with its ranges: `+(21-25)% to Fire Resistance`.
pub fn range_lines(m: &ModDef, d: &Descriptions) -> Vec<String> {
    let stats: Vec<(&str, Value)> = m
        .stats
        .iter()
        .map(|s| {
            (
                s.id.as_str(),
                Value {
                    min: s.min,
                    max: s.max,
                },
            )
        })
        .collect();
    d.lines(&stats).0
}

/// A mod's tier in the base's `pool`: 1 for the highest level of its kind
/// (same affix, families and stats; the numbering the game's advanced copy
/// uses).
pub fn tier(m: &ModDef, pool: &[Entry]) -> usize {
    1 + pool
        .iter()
        .filter(|e| {
            let o = e.m;
            o.affix == m.affix
                && o.families == m.families
                && o.stats
                    .iter()
                    .map(|s| &s.id)
                    .eq(m.stats.iter().map(|s| &s.id))
                && o.level > m.level
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::craft::coe::CoeData;
    use crate::craft::{BaseDef, StatRange, desc};

    /// Audit (2026-12-18): a stat range stored min above max panicked in
    /// `clamp`; it is kept within either way round.
    #[test]
    fn a_range_stored_backwards_doesnt_panic() {
        let r = StatRange {
            id: "x".into(),
            min: 10,
            max: 5,
        };
        assert_eq!(r.keep(20), 10);
        assert_eq!(r.keep(1), 5);
        assert_eq!(r.keep(7), 7);
        assert!(r.holds(7) && !r.holds(11));
    }

    fn data() -> (CraftData, CoeData) {
        let m = |id: &str, affix, level, family: &str, stat: &str, min, max| ModDef {
            id: id.into(),
            name: id.into(),
            affix,
            level,
            families: vec![family.into()],
            stats: vec![StatRange {
                id: stat.into(),
                min,
                max,
            }],
            enchant: false,
        };
        let data = CraftData {
            mods: vec![
                m(
                    "Life1",
                    Affix::Prefix,
                    1,
                    "Life",
                    "base_maximum_life",
                    10,
                    19,
                ),
                m(
                    "Life7",
                    Affix::Prefix,
                    54,
                    "Life",
                    "base_maximum_life",
                    70,
                    84,
                ),
                m(
                    "Mana1",
                    Affix::Prefix,
                    1,
                    "Mana",
                    "base_maximum_mana",
                    10,
                    14,
                ),
                m("Str1", Affix::Suffix, 1, "Str", "additional_strength", 5, 8),
                m("Fire1", Affix::Suffix, 1, "Fire", "fire_res", 6, 10),
                m("Cold1", Affix::Suffix, 1, "Cold", "cold_res", 6, 10),
            ],
            bases: vec![BaseDef {
                id: "Ring1".into(),
                name: "Iron Ring".into(),
                class: "Rings".into(),
                drop_level: 1,
            }],
            descriptions: desc::parse(
                "description\n\t1 base_maximum_life\n\t1\n\t\t# \"{0:+d} to maximum Life\"\n",
                |_| true,
            ),
            orb_levels: vec![("Greater Exalted Orb".into(), 35)],
            omens: vec![],
            essences: vec![],
            currencies: vec![],
            blood: Default::default(),
        };
        let mut coe = CoeData::default();
        coe.base_class.insert("Ring1".into(), 1);
        coe.class_mods
            .insert(1, data.mods.iter().map(|m| (m.id.clone(), 100)).collect());
        (data, coe)
    }

    fn item(rarity: Rarity) -> CraftItem {
        CraftItem {
            base: "Iron Ring".into(),
            item_level: 60,
            rarity,
            mods: Vec::new(),
            corrupted: false,
            unique: None,
            destroyed: false,
            enchants: Vec::new(),
            added_sockets: 0,
            sockets: Default::default(),
            unique_lines: Vec::new(),
        }
    }

    #[test]
    fn each_orb_needs_its_rarity() {
        let (d, _) = data();
        let normal = item(Rarity::Normal);
        let ex = Orb::new(OrbKind::Exalted, Tier::Normal);
        assert_eq!(normal.refuses(ex, &d).as_deref(), Some("Needs a Rare item"));
        let tr = Orb::new(OrbKind::Transmutation, Tier::Normal);
        assert_eq!(normal.refuses(tr, &d), None);
        // Perfect Exalted's level isn't in this data: not offered.
        let perfect = Orb::new(OrbKind::Exalted, Tier::Perfect);
        assert!(
            item(Rarity::Rare)
                .refuses(perfect, &d)
                .unwrap()
                .contains("files")
        );
        let mut corrupted = item(Rarity::Rare);
        corrupted.corrupted = true;
        assert!(corrupted.refuses(ex, &d).unwrap().contains("corrupted"));
    }

    #[test]
    fn adding_follows_slots_and_greater_orbs_raise_the_floor() {
        let (d, coe) = data();
        let descriptions = Descriptions::new(d.descriptions.clone());
        let (pool, _) = pool::pool_for(&d, &coe, &d.bases[0]);
        let mut it = item(Rarity::Rare);
        let greater = Orb::new(OrbKind::Exalted, Tier::Greater);
        let ids = |v: Vec<Entry>| v.iter().map(|e| e.m.id.clone()).collect::<Vec<_>>();
        // Life's low tier is left out; the others have nothing as high, and
        // the game never leaves out a whole type (`pool::at_least`).
        assert_eq!(
            ids(it.addable(&pool, &d, greater)),
            ["Life7", "Mana1", "Cold1", "Fire1", "Str1"]
        );
        // Nor does it take an item below its level.
        let mut low = item(Rarity::Rare);
        low.item_level = 1;
        assert!(
            low.refuses(greater, &d)
                .unwrap()
                .starts_with("Needs an item")
        );
        let life = d.mod_by_id("Life7").unwrap();
        it.add(life, &[90], &descriptions);
        assert_eq!(it.mods[0].values, [84], "clamped to its range");
        assert_eq!(it.mods[0].lines, ["+84 to maximum Life"]);
        let plain = Orb::new(OrbKind::Exalted, Tier::Normal);
        assert_eq!(
            ids(it.addable(&pool, &d, plain)),
            ["Mana1", "Cold1", "Fire1", "Str1"]
        );
        // A full rare takes no Exalted Orb.
        for id in ["Mana1", "Str1", "Fire1", "Cold1"] {
            it.add(d.mod_by_id(id).unwrap(), &[], &descriptions);
        }
        assert_eq!(it.mods.len(), 5);
        assert!(it.refuses(plain, &d).is_none());
        it.mods.push(ItemMod {
            id: None,
            affix: Affix::Prefix,
            name: "Unknown".into(),
            families: Vec::new(),
            lines: Vec::new(),
            values: Vec::new(),
            fractured: true,
            crafted: false,
            desecrated: false,
            veil: None,
            forge: None,
        });
        assert_eq!(
            it.refuses(plain, &d).as_deref(),
            Some("The item has six modifiers")
        );
        // Prefixes before suffixes.
        assert_eq!(it.mods[0].affix, Affix::Prefix);
        assert_eq!(it.mods[3].affix, Affix::Suffix);
        // The fractured one can't be removed.
        assert_eq!(it.removable().len(), 5);
        let fracture = Orb::new(OrbKind::Fracturing, Tier::Normal);
        assert!(it.refuses(fracture, &d).unwrap().contains("fractured"));
    }

    #[test]
    fn tiers_count_from_the_top_on_the_base() {
        let (d, coe) = data();
        let (pool, _) = pool::pool_for(&d, &coe, &d.bases[0]);
        assert_eq!(tier(d.mod_by_id("Life7").unwrap(), &pool), 1);
        assert_eq!(tier(d.mod_by_id("Life1").unwrap(), &pool), 2);
    }

    #[test]
    fn orb_names_are_the_games() {
        assert_eq!(
            Orb::new(OrbKind::Transmutation, Tier::Perfect).name(),
            "Perfect Orb of Transmutation"
        );
        assert_eq!(
            Orb::new(OrbKind::Exalted, Tier::Greater).name(),
            "Greater Exalted Orb"
        );
        assert_eq!(Orb::new(OrbKind::Alchemy, Tier::Normal).steps().len(), 6);
    }
}
