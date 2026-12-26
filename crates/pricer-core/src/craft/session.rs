//! One crafting session: the item, the orb being used and what it still
//! has to do, and the steps taken (to undo). The window shows it and calls
//! these; everything a click does is here, so it is tested without one.
//!
//! Where the game rolls, the person picks, or asks for a roll: an added
//! mod by Craft of Exile's estimated weights; a removed or fractured mod,
//! and a value in its range, evenly (the game says only "a random
//! modifier"; even odds are the usual assumption, and the window says so).

use super::abyss::{self, Bone, Veil};
use super::coe::{CoeData, CoeEssence, ModKind};
use super::desc::Descriptions;
use super::forge::{self, ForgeSlot, Mark, Material};
use super::omens::{OmenKind, Rule, Target};
use super::orbs::{CraftItem, Orb, OrbKind, Rarity, Step};
use super::pool::{self, Entry};
use super::uniques::UniqueDef;
use super::vaal::{self, Extra, Outcome};
use super::{Affix, BaseDef, CraftData, CurrencyDef, ModDef};

/// A small random number source (SplitMix64): seeded from the clock in the
/// window, from a number in tests and harness runs.
#[derive(Debug, Clone)]
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Dice {
        Dice(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number from 0 up to `n` (not included); 0 for `n` 0.
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next_u64() % n }
    }

    /// A roll in `min..=max`.
    pub fn roll(&mut self, min: i64, max: i64) -> i64 {
        let (lo, hi) = (min.min(max), min.max(max));
        lo + self.below((hi - lo) as u64 + 1) as i64
    }
}

/// What the person is asked for now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// Pick an orb.
    Orb,
    /// Pick a mod to add (of [`Session::addable`]), or roll one.
    Add,
    /// Pick a mod to remove (of [`CraftItem::removable`]), or roll one.
    Remove,
    /// Pick a mod to fracture, or roll one.
    Fracture,
    /// Set the mods' values, or roll them (a Divine Orb).
    Reroll,
    /// Pick which of the essence's mods it adds, or roll for it.
    Choose,
    /// Pick what an Orb of Chance made: one of [`Session::chance_uniques`],
    /// or the item destroyed.
    Chance,
    /// Pick what a Vaal Orb or Architect's Orb did (of
    /// [`Session::outcomes`]), or roll.
    Outcome,
    /// Pick the corruption enchantment added (of [`Session::enchants`]),
    /// or roll.
    Enchant,
    /// Pick the side of a desecration's Unrevealed mod, or roll.
    Side,
    /// Pick the mod revealed (of [`Session::reveal_offers`], or of the
    /// options rolled), or roll the options.
    Reveal,
    /// Pick the modifier a reforging material marks (of
    /// [`Session::markable`]). Never rolled: the game lets the person pick.
    Mark,
    /// Pick what the next mark became at the Reforging Bench (of
    /// [`Session::forge_offers`]), or roll it.
    Forge,
}

/// A desecration in use.
#[derive(Debug, Clone, PartialEq, Eq)]
struct DesecrationUse {
    veil: Veil,
    /// A Necromancy omen's side.
    side_only: Option<Affix>,
    /// The side picked (or the only one free).
    side: Option<Affix>,
}

/// A mod a reveal can offer.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RevealOffer {
    id: String,
    weight: u32,
    desecrated: bool,
    lich: Option<super::coe::Lich>,
}

/// A reveal in progress.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RevealUse {
    /// The Unrevealed mod's place on the item.
    index: usize,
    offers: Vec<RevealOffer>,
    lich: Option<super::coe::Lich>,
    /// The options rolled (empty: none yet).
    options: Vec<String>,
    /// How many times the options can still be rolled (two with an Omen
    /// of Abyssal Echoes).
    rolls_left: u8,
}

/// An essence in use.
#[derive(Debug, Clone, PartialEq, Eq)]
struct EssenceUse {
    /// The mods it can add (the game's ids).
    mods: Vec<String>,
    /// The one picked (a Perfect or Corrupted essence picks before it
    /// removes).
    chosen: Option<String>,
    /// It adds a fractured mod (Essence of the Breach).
    fractures: bool,
}

/// What an orb can take back: the session as it was before it.
#[derive(Debug, Clone)]
struct Before {
    item: CraftItem,
    used: Vec<(String, u32)>,
    /// The omens the orb used up: what undo gives back. Undo once put back
    /// the toggles as they were before the orb, whole, so a toggle changed
    /// since was changed back too (audit 2026-12-18).
    spent: Vec<OmenKind>,
}

#[derive(Debug, Clone)]
pub struct Session {
    pub item: CraftItem,
    pub base: BaseDef,
    /// The orb in use and the steps it still has to do.
    pub orb: Option<Orb>,
    /// The essence in use (its name), when not an orb.
    pub essence: Option<String>,
    essence_use: Option<EssenceUse>,
    steps: Vec<Step>,
    /// How the omens used with the orb in use change it.
    rule: Rule,
    /// The omens active now: each changes the next orb of its kind, then
    /// is used up.
    pub omens: Vec<OmenKind>,
    /// The session before each orb, to undo.
    undo: Vec<Before>,
    /// The item as it came, to start over.
    start: CraftItem,
    /// What each orb did, newest last.
    pub log: Vec<String>,
    /// Orbs used since the start, by name.
    pub used: Vec<(String, u32)>,
    desecration: Option<DesecrationUse>,
    reveal: Option<RevealUse>,
    /// The reforging material in use.
    material: Option<Material>,
}

impl Session {
    pub fn new(mut item: CraftItem, base: BaseDef) -> Session {
        // What its class holds and takes, from its base.
        item.sockets.max = crate::socketables::max_sockets(&base.class);
        if let Some(c) = crate::items::index().category_of_base(&base.name) {
            item.sockets.category = Some(c.to_owned());
        }
        Session {
            start: item.clone(),
            item,
            base,
            orb: None,
            essence: None,
            essence_use: None,
            steps: Vec::new(),
            rule: Rule::default(),
            omens: Vec::new(),
            undo: Vec::new(),
            log: Vec::new(),
            used: Vec::new(),
            desecration: None,
            reveal: None,
            material: None,
        }
    }

    pub fn ask(&self) -> Ask {
        match self.steps.first() {
            None => Ask::Orb,
            Some(Step::Add) => Ask::Add,
            Some(Step::Remove) => Ask::Remove,
            Some(Step::Fracture) => Ask::Fracture,
            Some(Step::Reroll) => Ask::Reroll,
            Some(Step::Choose) => Ask::Choose,
            Some(Step::Chance) => Ask::Chance,
            Some(Step::Outcome) => Ask::Outcome,
            Some(Step::Enchant) => Ask::Enchant,
            Some(Step::Side) => Ask::Side,
            Some(Step::Reveal) => Ask::Reveal,
            Some(Step::Mark) => Ask::Mark,
            Some(Step::Forge) => Ask::Forge,
            // Done as soon as they come up (`advance`).
            Some(Step::Become(_) | Step::Clear | Step::Veil | Step::Corrupt | Step::Socket) => {
                Ask::Orb
            }
        }
    }

    /// The orb or essence in use, by name.
    pub fn using(&self) -> Option<String> {
        self.orb.map(Orb::name).or_else(|| self.essence.clone())
    }

    /// Makes `omen` active, or not (when it is). One that can't go with an
    /// active one (the other side's omen of the same orb) is made inactive.
    /// Only omens the game's files name (`data.omens`) can be.
    pub fn toggle_omen(&mut self, omen: OmenKind, data: &CraftData) {
        if let Some(at) = self.omens.iter().position(|&o| o == omen) {
            self.omens.remove(at);
            return;
        }
        if omen_name(omen, data).is_none() {
            return;
        }
        self.omens.retain(|o| !o.rivals(omen));
        self.omens.push(omen);
    }

    /// Uses `orb`, with the active omens of its kind, unless the item
    /// refuses it (why, then). Those omens are used up.
    pub fn use_orb(&mut self, orb: Orb, data: &CraftData, pool: &[Entry]) -> Result<(), String> {
        if !self.steps.is_empty() {
            return Err("Finish the orb in use first".into());
        }
        if let Some(why) = self.item.refuses(orb, data) {
            return Err(why);
        }
        let omens: Vec<OmenKind> = self
            .omens
            .iter()
            .copied()
            .filter(|o| o.target() == Target::Orb(orb.kind))
            .collect();
        let rule = Rule::of(&omens);
        if let Some(why) = self.omen_refuses(rule, pool) {
            return Err(why);
        }
        self.undo.push(Before {
            item: self.item.clone(),
            used: self.used.clone(),
            spent: Vec::new(),
        });
        self.orb = Some(orb);
        self.rule = rule;
        self.steps = orb.steps();
        if rule.extra_add {
            self.steps.push(Step::Add);
        }
        if rule.extra_remove {
            self.steps.push(Step::Remove);
        }
        self.spend(orb.name(), &omens, data);
        self.advance(data, pool);
        Ok(())
    }

    /// Notes `what` used with `omens` (used up): counted, and logged as
    /// "Exalted Orb with Omen of Greater Exaltation".
    fn spend(&mut self, what: String, omens: &[OmenKind], data: &CraftData) {
        self.spend_counting(what, true, omens, data);
    }

    /// As [`Session::spend`]; `count` false for what costs nothing (a
    /// reveal at the Well of Souls).
    fn spend_counting(&mut self, what: String, count: bool, omens: &[OmenKind], data: &CraftData) {
        let spent: Vec<OmenKind> = self
            .omens
            .iter()
            .copied()
            .filter(|o| omens.contains(o))
            .collect();
        if let Some(before) = self.undo.last_mut() {
            before.spent.extend(spent);
        }
        self.omens.retain(|o| !omens.contains(o));
        let mut names = vec![what];
        names.extend(omens.iter().filter_map(|&o| omen_name(o, data)));
        for name in names.iter().skip(usize::from(!count)) {
            match self.used.iter_mut().find(|(n, _)| n == name) {
                Some((_, count)) => *count += 1,
                None => self.used.push((name.clone(), 1)),
            }
        }
        let mut entry = names[0].clone();
        if names.len() > 1 {
            entry.push_str(" with ");
            entry.push_str(&names[1..].join(" and "));
        }
        self.log.push(entry);
    }

    /// The mods `essence` could add to the item now (the game's ids), or
    /// why it can't be used. Lesser to Greater essences make a Magic item
    /// Rare; Perfect and Corrupted essences and alloys take a Rare item. An
    /// item holds one crafted mod at most, and none of a family it has.
    pub fn essence_mods(
        &self,
        essence: &CoeEssence,
        coe: &CoeData,
        data: &CraftData,
    ) -> Result<Vec<String>, String> {
        if self.item.destroyed {
            return Err("The item was destroyed".into());
        }
        if self.item.corrupted {
            return Err("The item is corrupted".into());
        }
        let mods = coe.essence_mods(essence, &self.base.id);
        if mods.is_empty() {
            return Err(format!("Can't be used on {}", self.base.class));
        }
        let rarity = if essence.removes {
            Rarity::Rare
        } else {
            Rarity::Magic
        };
        if self.item.rarity != rarity {
            return Err(format!("Needs a {} item", rarity_name(rarity)));
        }
        if self.item.mods.iter().any(|m| m.crafted) {
            return Err("The item already has a crafted modifier".into());
        }
        let taken: Vec<&str> = self
            .item
            .mods
            .iter()
            .flat_map(|m| m.families.iter().map(String::as_str))
            .collect();
        let fit: Vec<String> = mods
            .iter()
            .filter(|id| {
                data.mod_by_id(id)
                    .is_some_and(|m| !m.families.iter().any(|f| taken.contains(&f.as_str())))
            })
            .cloned()
            .collect();
        if fit.is_empty() {
            return Err("A modifier of the same kind is already on the item".into());
        }
        Ok(fit)
    }

    /// Uses an essence (`def`, the game's; `essence`, what it adds), with
    /// the active Crystallisation omens when it removes a mod; or says why
    /// not. One of its mods is added (the person picks, or rolls: each is
    /// as likely), after a mod is removed if it removes one: of the
    /// omen's side, or of the added mod's side when that side is full.
    pub fn use_essence(
        &mut self,
        def: &CurrencyDef,
        essence: &CoeEssence,
        coe: &CoeData,
        data: &CraftData,
        pool: &[Entry],
    ) -> Result<(), String> {
        if !self.steps.is_empty() {
            return Err("Finish the orb in use first".into());
        }
        let mut mods = self.essence_mods(essence, coe, data)?;
        let omens: Vec<OmenKind> = if essence.removes {
            self.omens
                .iter()
                .copied()
                .filter(|o| o.target() == Target::Essence)
                .collect()
        } else {
            Vec::new()
        };
        let rule = Rule::of(&omens);
        if essence.removes {
            // Only mods that a removal can make room for: something to
            // remove, and a free slot of their side after it.
            mods.retain(|id| {
                data.mod_by_id(id).is_some_and(|m| {
                    let a = m.affix;
                    let free =
                        self.item.mods.iter().filter(|x| x.affix == a).count() < pool::slots(true);
                    !self.removal(a, rule).is_empty()
                        && (free || rule.remove_only.is_none_or(|side| side == a))
                })
            });
            if mods.is_empty() {
                return Err(match rule.remove_only {
                    Some(Affix::Prefix) => "No prefix modifier can be removed to make room",
                    Some(Affix::Suffix) => "No suffix modifier can be removed to make room",
                    None => "No modifier can be removed",
                }
                .into());
            }
        }
        self.undo.push(Before {
            item: self.item.clone(),
            used: self.used.clone(),
            spent: Vec::new(),
        });
        self.essence = Some(def.name.clone());
        self.rule = rule;
        self.steps = if !essence.removes {
            vec![Step::Become(Rarity::Rare), Step::Add]
        } else if mods.len() > 1 {
            vec![Step::Choose, Step::Remove, Step::Add]
        } else {
            vec![Step::Remove, Step::Add]
        };
        let chosen = (essence.removes && mods.len() == 1).then(|| mods[0].clone());
        self.essence_use = Some(EssenceUse {
            mods,
            chosen,
            fractures: def.text.contains("Fractured"),
        });
        self.spend(def.name.clone(), &omens, data);
        self.advance(data, pool);
        Ok(())
    }

    /// The mods a removal before adding a mod of side `adds` can take: the
    /// omen's side, or `adds` when its slots are full (else any).
    fn removal(&self, adds: Affix, rule: Rule) -> Vec<usize> {
        let full = self.item.mods.iter().filter(|m| m.affix == adds).count() >= pool::slots(true);
        let side = rule.remove_only.or(full.then_some(adds));
        self.item
            .removable()
            .into_iter()
            .filter(|&i| side.is_none_or(|a| self.item.mods[i].affix == a))
            .collect()
    }

    /// Why the omens make `orb` do nothing on the item (an Omen of
    /// Sinistral Exaltation with no prefix slot free, say), or `None`.
    fn omen_refuses(&self, rule: Rule, pool: &[Entry]) -> Option<String> {
        let side = |a: Affix| match a {
            Affix::Prefix => "prefix",
            Affix::Suffix => "suffix",
        };
        // Only Regal and Exalted Orbs add to one side; either leaves the
        // item Rare.
        if let Some(a) = rule.add_only {
            let count = self.item.mods.iter().filter(|m| m.affix == a).count();
            if count >= pool::slots(true) {
                return Some(format!("The item has no free {} slot", side(a)));
            }
        }
        if let Some(a) = rule.remove_only
            && !self
                .item
                .removable()
                .iter()
                .any(|&i| self.item.mods[i].affix == a)
        {
            return Some(format!("No {} modifier can be removed", side(a)));
        }
        if rule.desecrated_only
            && !self
                .item
                .removable()
                .iter()
                .any(|&i| self.item.mods[i].desecrated)
        {
            return Some("No desecrated modifier can be removed".into());
        }
        if rule.homogenise && self.item_tags(pool).is_empty() {
            return Some("No modifier on the item has a type to match".into());
        }
        None
    }

    /// The shown tags of the item's mods (by the pool's entries).
    fn item_tags<'a>(&self, pool: &[Entry<'a>]) -> Vec<&'a str> {
        let mut tags: Vec<&str> = Vec::new();
        for m in &self.item.mods {
            let Some(id) = m.id.as_deref() else { continue };
            if let Some(e) = pool.iter().find(|e| e.m.id == id) {
                for t in e.tags {
                    if !tags.contains(&t.as_str()) {
                        tags.push(t);
                    }
                }
            }
        }
        tags
    }

    /// Does the steps that need no pick, and ends the orb when none are
    /// left. An Add with nothing to add ends it too (the game's orb would
    /// do nothing more).
    fn advance(&mut self, data: &CraftData, pool: &[Entry]) {
        loop {
            match self.steps.first().copied() {
                Some(Step::Become(r)) => {
                    self.item.rarity = r;
                    self.steps.remove(0);
                }
                Some(Step::Clear) => {
                    self.item.mods.retain(|m| m.fractured);
                    self.steps.remove(0);
                }
                Some(Step::Add) if self.addable(data, pool).is_empty() => {
                    self.note("nothing left that could be added");
                    self.steps.remove(0);
                }
                Some(Step::Remove) if self.pick_candidates(data).is_empty() => {
                    self.note("nothing left that could be removed");
                    self.steps.remove(0);
                    // A Vaal Orb's Chaos Orb effect adds only what it removed.
                    if self.orb.is_some_and(|o| o.kind == OrbKind::Vaal)
                        && self.steps.first() == Some(&Step::Add)
                    {
                        self.steps.remove(0);
                    }
                }
                Some(Step::Side) => {
                    let Some(d) = &mut self.desecration else {
                        self.steps.remove(0);
                        continue;
                    };
                    let free = |a: Affix| {
                        self.item.mods.iter().filter(|m| m.affix == a).count() < pool::slots(true)
                    };
                    match abyss::side(free(Affix::Prefix), free(Affix::Suffix), d.side_only) {
                        Some(a) => {
                            d.side = Some(a);
                            self.steps.remove(0);
                        }
                        None => return,
                    }
                }
                Some(Step::Veil) => {
                    self.steps.remove(0);
                    if let Some(d) = self.desecration.clone()
                        && let Some(side) = d.side
                    {
                        self.item.mods.push(unrevealed(side, d.veil));
                        self.item.mods.sort_by_key(|m| m.affix == Affix::Suffix);
                        self.note(&format!("added an Unrevealed {}", side_word(side)));
                    }
                }
                Some(Step::Forge) => {
                    let Some(at) = self.next_mark() else {
                        self.steps.remove(0);
                        continue;
                    };
                    if !self.forge_offers(data, pool).is_empty() {
                        return;
                    }
                    // Not seen in the game; the mark goes rather than stop
                    // the bench.
                    self.item.mods.remove(at);
                    self.note("a mark had nothing it could become");
                    self.steps.remove(0);
                }
                Some(Step::Corrupt) => {
                    self.item.corrupted = true;
                    self.steps.remove(0);
                }
                Some(Step::Socket) => {
                    self.item.sockets.own += 1;
                    self.steps.remove(0);
                    self.note("a rune socket added");
                }
                Some(_) => return,
                None => {
                    self.orb = None;
                    self.essence = None;
                    self.essence_use = None;
                    self.desecration = None;
                    self.reveal = None;
                    self.material = None;
                    self.rule = Rule::default();
                    return;
                }
            }
        }
    }

    fn note(&mut self, what: &str) {
        if let Some(last) = self.log.last_mut() {
            // "Chaos Orb: removed +6 to Strength; added +14 to Strength".
            last.push_str(if last.contains(": ") { "; " } else { ": " });
            last.push_str(what);
        }
    }

    /// The mods the current Add step can add (as the omens in use allow).
    pub fn addable<'a>(&self, data: &'a CraftData, pool: &[Entry<'a>]) -> Vec<Entry<'a>> {
        if let Some(e) = &self.essence_use {
            return self.essence_entries(e, data);
        }
        let Some(orb) = self.orb else {
            return Vec::new();
        };
        let mut out = self.item.addable(pool, data, orb);
        let rule = self.rule;
        // An Alchemy's maximum prefixes (or suffixes): that side while it
        // has room, then the other.
        let only = rule.add_only.or_else(|| {
            let a = rule.fill_first?;
            let count = self.item.mods.iter().filter(|m| m.affix == a).count();
            Some(if count < pool::slots(true) {
                a
            } else {
                other(a)
            })
        });
        if let Some(a) = only {
            out.retain(|e| e.m.affix == a);
        }
        if rule.homogenise {
            let tags = self.item_tags(pool);
            out.retain(|e| e.tags.iter().any(|t| tags.contains(&t.as_str())));
        }
        out
    }

    /// The essence's mods the step can take, each as likely: to choose
    /// (Perfect ones), those something can make room for; to add, the one
    /// chosen, or any with a free slot.
    fn essence_entries<'a>(&self, e: &EssenceUse, data: &'a CraftData) -> Vec<Entry<'a>> {
        let ask = self.ask();
        if !matches!(ask, Ask::Add | Ask::Choose) {
            return Vec::new();
        }
        let free =
            |a: Affix| self.item.mods.iter().filter(|m| m.affix == a).count() < pool::slots(true);
        let ids: Vec<&String> = match (&e.chosen, ask) {
            (Some(id), Ask::Add) => vec![id],
            _ => e.mods.iter().collect(),
        };
        ids.into_iter()
            .filter_map(|id| data.mod_by_id(id))
            .filter(|m| ask == Ask::Choose || free(m.affix))
            .map(|m| Entry {
                m,
                weight: 1,
                tags: &[],
            })
            .collect()
    }

    /// The mods the current step can pick: for a Remove, those the omens in
    /// use allow (a side; the lowest level), else every one not fractured.
    pub fn pick_candidates(&self, data: &CraftData) -> Vec<usize> {
        let mut out = self.item.removable();
        if self.ask() != Ask::Remove {
            return out;
        }
        if let Some(adds) = self
            .essence_use
            .as_ref()
            .and_then(|e| e.chosen.as_deref())
            .and_then(|id| data.mod_by_id(id))
        {
            return self.removal(adds.affix, self.rule);
        }
        if let Some(a) = self.rule.remove_only {
            out.retain(|&i| self.item.mods[i].affix == a);
        }
        if self.rule.desecrated_only {
            out.retain(|&i| self.item.mods[i].desecrated);
        }
        if self.rule.lowest {
            let level = |i: usize| {
                self.item.mods[i]
                    .id
                    .as_deref()
                    .and_then(|id| data.mod_by_id(id))
                    .map(|m| m.level)
            };
            // Mods not recognised have no level to compare; they're only
            // picked when no other is left.
            if let Some(low) = out.iter().filter_map(|&i| level(i)).min() {
                out.retain(|&i| level(i) == Some(low));
            }
        }
        out
    }

    /// Adds `m` (it must be addable now), its values rolled.
    pub fn add(
        &mut self,
        m: &ModDef,
        data: &CraftData,
        pool: &[Entry],
        d: &Descriptions,
        dice: &mut Dice,
    ) -> Result<(), String> {
        let ask = self.ask();
        if !matches!(ask, Ask::Add | Ask::Choose) {
            return Err("No mod is being added".into());
        }
        if !self.addable(data, pool).iter().any(|e| e.m.id == m.id) {
            return Err(format!("{} can't be added now", m.name));
        }
        if ask == Ask::Choose {
            if let Some(e) = &mut self.essence_use {
                e.chosen = Some(m.id.clone());
            }
            self.steps.remove(0);
            self.advance(data, pool);
            return Ok(());
        }
        let values: Vec<i64> = m.stats.iter().map(|s| dice.roll(s.min, s.max)).collect();
        self.item.add(m, &values, d);
        let fractures = self.essence_use.as_ref().map(|e| e.fractures);
        let added = match self
            .item
            .mods
            .iter_mut()
            .find(|x| x.id.as_deref() == Some(m.id.as_str()))
        {
            Some(x) => {
                if let Some(fractures) = fractures {
                    x.crafted = true;
                    x.fractured = fractures;
                }
                described(x)
            }
            None => m.name.clone(),
        };
        self.note(&format!("added {added}"));
        self.steps.remove(0);
        self.advance(data, pool);
        Ok(())
    }

    /// Adds a mod picked by the weights. `None`: nothing has weight.
    pub fn roll_add(
        &mut self,
        data: &CraftData,
        pool: &[Entry],
        d: &Descriptions,
        dice: &mut Dice,
    ) -> Option<String> {
        let entries = self.addable(data, pool);
        let total = pool::total_weight(&entries);
        let picked = pool::pick(&entries, dice.below(total))?;
        self.add(picked.m, data, pool, d, dice).ok()?;
        Some(picked.m.id.clone())
    }

    /// Removes mod `index` (a Remove step), or fractures it (a Fracture step).
    pub fn pick_mod(
        &mut self,
        index: usize,
        data: &CraftData,
        pool: &[Entry],
    ) -> Result<(), String> {
        let ask = self.ask();
        if !matches!(ask, Ask::Remove | Ask::Fracture) {
            return Err("No mod is being picked".into());
        }
        if !self.item.removable().contains(&index) {
            return Err("That mod is fractured".into());
        }
        if !self.pick_candidates(data).contains(&index) {
            return Err("The omens in use don't let that mod be removed".into());
        }
        let name = described(&self.item.mods[index]);
        if ask == Ask::Remove {
            self.item.mods.remove(index);
            self.note(&format!("removed {name}"));
        } else {
            self.item.mods[index].fractured = true;
            self.note(&format!("fractured {name}"));
        }
        self.steps.remove(0);
        self.advance(data, pool);
        Ok(())
    }

    /// Picks the mod to remove or fracture evenly.
    pub fn roll_mod(&mut self, data: &CraftData, pool: &[Entry], dice: &mut Dice) -> Option<usize> {
        let choices = self.pick_candidates(data);
        let index = *choices.get(dice.below(choices.len() as u64) as usize)?;
        self.pick_mod(index, data, pool).ok()?;
        Some(index)
    }

    /// Sets mod `index`'s values (a Divine Orb's step, before it is done).
    pub fn set_values(&mut self, index: usize, values: &[i64], data: &CraftData, d: &Descriptions) {
        if self.ask() != Ask::Reroll {
            return;
        }
        let Some(m) = self.item.mods.get(index) else {
            return;
        };
        if m.fractured {
            return;
        }
        if let Some(def) = m.id.as_deref().and_then(|id| data.mod_by_id(id)) {
            self.item.set_values(index, def, values, d);
        }
    }

    /// Rolls every value the Divine Orb changes, evenly in its range.
    pub fn roll_values(&mut self, data: &CraftData, d: &Descriptions, dice: &mut Dice) {
        for i in 0..self.item.mods.len() {
            let def = self.item.mods[i]
                .id
                .as_deref()
                .and_then(|id| data.mod_by_id(id));
            if let Some(def) = def {
                let values: Vec<i64> = def.stats.iter().map(|s| dice.roll(s.min, s.max)).collect();
                self.set_values(i, &values, data, d);
            }
        }
    }

    /// Ends a Divine Orb's step (the values as set).
    pub fn done(&mut self, data: &CraftData, pool: &[Entry]) {
        if self.ask() == Ask::Reroll {
            self.steps.remove(0);
            self.advance(data, pool);
        }
    }

    /// The uniques an Orb of Chance can make of the item: those made on its
    /// base (the trade site's list, by way of EE2's).
    pub fn chance_uniques(&self) -> Vec<&'static str> {
        crate::items::index().uniques_on(&self.base.name)
    }

    /// Ends an Orb of Chance: the item becomes `unique` (one of
    /// [`Session::chance_uniques`]), or is destroyed (`None`).
    /// Its mods are rolled from `uniques` (Path of Building's list; none
    /// when it doesn't have the unique).
    pub fn chance(
        &mut self,
        unique: Option<&str>,
        uniques: &[UniqueDef],
        data: &CraftData,
        pool: &[Entry],
        dice: &mut Dice,
    ) -> Result<(), String> {
        if self.ask() != Ask::Chance {
            return Err("No Orb of Chance is in use".into());
        }
        match unique {
            Some(name) => {
                if !self.chance_uniques().contains(&name) {
                    return Err(format!("{name} isn't made on {}", self.base.name));
                }
                self.item.rarity = Rarity::Unique;
                self.item.unique = Some(name.to_owned());
                self.item.mods.clear();
                self.item.unique_lines = uniques
                    .iter()
                    .find(|u| u.name == name && u.base == self.base.name)
                    .or_else(|| uniques.iter().find(|u| u.name == name))
                    .map(|u| u.lines.iter().map(|l| l.roll(dice)).collect())
                    .unwrap_or_default();
                self.note(&format!("became {name}"));
            }
            None => {
                self.item.destroyed = true;
                self.note("destroyed the item");
            }
        }
        self.steps.remove(0);
        self.advance(data, pool);
        Ok(())
    }

    /// Takes back the last orb (or the one in use).
    pub fn undo(&mut self) -> bool {
        let Some(before) = self.undo.pop() else {
            return false;
        };
        self.item = before.item;
        // The omens the orb used up come back; the toggles changed since
        // stay as they are (a returned one's rivals give way to it, as a
        // toggle's do).
        for omen in before.spent {
            if !self.omens.contains(&omen) {
                self.omens.retain(|o| !o.rivals(omen));
                self.omens.push(omen);
            }
        }
        self.used = before.used;
        self.orb = None;
        self.essence = None;
        self.essence_use = None;
        self.desecration = None;
        self.reveal = None;
        self.material = None;
        self.rule = Rule::default();
        self.steps.clear();
        self.log.pop();
        true
    }

    fn keep_for_undo(&mut self) {
        self.undo.push(Before {
            item: self.item.clone(),
            used: self.used.clone(),
            spent: Vec::new(),
        });
    }

    /// What the Vaal Orb or Architect's Orb in use can do, each with its
    /// chance in percent.
    pub fn outcomes(&self) -> Vec<(Outcome, f64)> {
        match self.orb.map(|o| o.kind) {
            Some(OrbKind::Vaal) => vaal::vaal_outcomes(
                &self.base.class,
                self.item.rarity == Rarity::Unique,
                self.rule.always_changes,
            ),
            Some(OrbKind::Architect) => vaal::architect_outcomes(),
            _ => Vec::new(),
        }
    }

    /// Ends the outcome step with `outcome` (one of [`Session::outcomes`]).
    pub fn pick_outcome(
        &mut self,
        outcome: Outcome,
        data: &CraftData,
        coe: &CoeData,
        pool: &[Entry],
        dice: &mut Dice,
    ) -> Result<(), String> {
        if self.ask() != Ask::Outcome {
            return Err("No Vaal Orb is in use".into());
        }
        if !self.outcomes().iter().any(|(o, _)| *o == outcome) {
            return Err("That can't happen to this item".into());
        }
        let vaal = self.orb.is_some_and(|o| o.kind == OrbKind::Vaal);
        self.steps.remove(0);
        let mut then = Vec::new();
        match outcome {
            Outcome::NoChange => self.note("no change"),
            Outcome::Reroll(n) => {
                self.note(&match n {
                    1 => "a modifier replaced".to_owned(),
                    n => format!("{n} modifiers replaced"),
                });
                for _ in 0..n {
                    then.extend([Step::Remove, Step::Add]);
                }
            }
            Outcome::Enchant => {
                if self.enchants(data, coe).is_empty() {
                    self.note("no corruption enchantment fits the item");
                } else {
                    then.push(Step::Enchant);
                }
            }
            Outcome::Extra(Extra::Socket) => {
                self.item.added_sockets += 1;
                self.note("a socket added past its limit");
            }
            Outcome::Extra(Extra::Quality) => {
                self.note("its quality changed by up to 10% (not simulated)");
            }
            Outcome::Extra(Extra::Nothing) => self.note("no change (it can't hold a socket)"),
            Outcome::Values => {
                for line in &mut self.item.unique_lines {
                    line.scale(dice.roll(vaal::WILD_DIVINE.0, vaal::WILD_DIVINE.1));
                }
                self.note("its modifiers' rolls scaled");
            }
            Outcome::Destroyed => {
                self.item.destroyed = true;
                self.note("destroyed the item");
            }
        }
        if vaal {
            then.push(Step::Corrupt);
        }
        then.append(&mut self.steps);
        self.steps = then;
        self.advance(data, pool);
        Ok(())
    }

    /// Picks the outcome by the chances.
    pub fn roll_outcome(
        &mut self,
        data: &CraftData,
        coe: &CoeData,
        pool: &[Entry],
        dice: &mut Dice,
    ) -> Option<Outcome> {
        let outcomes = self.outcomes();
        // In ten-thousandths, so thirds and twelfths add up.
        let weights: Vec<u64> = outcomes
            .iter()
            .map(|(_, c)| (c * 100.0).round() as u64)
            .collect();
        let mut at = dice.below(weights.iter().sum());
        let picked = outcomes.iter().zip(&weights).find_map(|(o, &w)| {
            if at < w {
                Some(o.0)
            } else {
                at -= w;
                None
            }
        })?;
        self.pick_outcome(picked, data, coe, pool, dice).ok()?;
        Some(picked)
    }

    /// The corruption enchantments the item could get now: the base's own
    /// (Craft of Exile's list, by its weights), up to the item's level,
    /// none of a kind it has.
    pub fn enchants<'a>(&self, data: &'a CraftData, coe: &CoeData) -> Vec<Entry<'a>> {
        let taken: Vec<&str> = self
            .item
            .enchants
            .iter()
            .flat_map(|m| m.families.iter().map(String::as_str))
            .collect();
        coe.mods_of(&self.base.id)
            .iter()
            .filter(|(id, _)| coe.kind_of(id) == ModKind::Corruption)
            .filter_map(|(id, weight)| {
                let m = data.mod_by_id(id)?;
                (m.enchant
                    && m.level <= self.item.item_level
                    && !m.families.iter().any(|f| taken.contains(&f.as_str())))
                .then_some(Entry {
                    m,
                    weight: *weight,
                    tags: &[],
                })
            })
            .collect()
    }

    /// Adds the corruption enchantment `m` (of [`Session::enchants`]).
    pub fn add_enchant(
        &mut self,
        m: &ModDef,
        data: &CraftData,
        coe: &CoeData,
        pool: &[Entry],
        d: &Descriptions,
        dice: &mut Dice,
    ) -> Result<(), String> {
        if self.ask() != Ask::Enchant {
            return Err("No enchantment is being added".into());
        }
        if !self.enchants(data, coe).iter().any(|e| e.m.id == m.id) {
            return Err("That enchantment can't be added".into());
        }
        let e = enchant_mod(m, dice, d);
        self.note(&format!("enchanted with {}", described(&e)));
        self.item.enchants.push(e);
        self.steps.remove(0);
        self.advance(data, pool);
        Ok(())
    }

    /// Adds an enchantment picked by the weights.
    pub fn roll_enchant(
        &mut self,
        data: &CraftData,
        coe: &CoeData,
        pool: &[Entry],
        d: &Descriptions,
        dice: &mut Dice,
    ) -> Option<String> {
        let entries = self.enchants(data, coe);
        let picked = pool::pick(&entries, dice.below(pool::total_weight(&entries)))?;
        self.add_enchant(picked.m, data, coe, pool, d, dice).ok()?;
        Some(picked.m.id.clone())
    }

    /// Why the Orb of Sacrifice `slot`'s can't be used now, or `None`.
    pub fn sacrifice_refuses(&self, slot: super::coe::BoneSlot, coe: &CoeData) -> Option<String> {
        if self.item.destroyed {
            return Some("The item was destroyed".into());
        }
        if coe.bone_slot(&self.base.id) != Some(slot) {
            return Some(format!("Can't be used on {}", self.base.class));
        }
        if self.item.rarity != Rarity::Rare {
            return Some("Needs a Rare item".into());
        }
        if self.upgradable(coe).is_empty() {
            return Some("No corruption enchantment it can upgrade".into());
        }
        None
    }

    /// The enchantments an Orb of Sacrifice can upgrade: their places, and
    /// what each becomes.
    fn upgradable(&self, coe: &CoeData) -> Vec<(usize, String)> {
        self.item
            .enchants
            .iter()
            .enumerate()
            .filter_map(|(i, e)| Some((i, coe.corruption_upgrades.get(e.id.as_deref()?)?.clone())))
            .collect()
    }

    /// Uses an Orb of Sacrifice (`def`, the game's): an enchantment
    /// upgraded (one of them at random, rolled anew), then a mod removed
    /// (picked, or rolled).
    #[allow(clippy::too_many_arguments)]
    pub fn use_sacrifice(
        &mut self,
        def: &CurrencyDef,
        slot: super::coe::BoneSlot,
        data: &CraftData,
        coe: &CoeData,
        pool: &[Entry],
        d: &Descriptions,
        dice: &mut Dice,
    ) -> Result<(), String> {
        if !self.steps.is_empty() {
            return Err("Finish the orb in use first".into());
        }
        if let Some(why) = self.sacrifice_refuses(slot, coe) {
            return Err(why);
        }
        let choices: Vec<(usize, &ModDef)> = self
            .upgradable(coe)
            .into_iter()
            .filter_map(|(i, id)| Some((i, data.mod_by_id(&id)?)))
            .collect();
        let Some(&(at, upgrade)) = choices.get(dice.below(choices.len() as u64) as usize) else {
            return Err("The game's files don't have the upgraded enchantment".into());
        };
        self.keep_for_undo();
        self.essence = Some(def.name.clone());
        self.spend(def.name.clone(), &[], data);
        let e = enchant_mod(upgrade, dice, d);
        self.note(&format!("upgraded to {}", described(&e)));
        self.item.enchants[at] = e;
        self.steps = vec![Step::Remove];
        self.advance(data, pool);
        Ok(())
    }

    /// Why `bone` can't be used now, or `None`.
    pub fn bone_refuses(&self, bone: Bone, coe: &CoeData) -> Option<String> {
        if self.item.destroyed {
            return Some("The item was destroyed".into());
        }
        if self.item.corrupted {
            return Some("The item is corrupted".into());
        }
        if coe.bone_slot(&self.base.id) != Some(bone.slot) {
            return Some(format!("Can't be used on {}", self.base.class));
        }
        if self.item.rarity != Rarity::Rare {
            return Some("Needs a Rare item".into());
        }
        if let Some(max) = bone.max_item_level()
            && self.item.item_level > max
        {
            return Some(format!("Takes items of level {max} at most"));
        }
        if self.item.desecrated() {
            return Some("The item already has a desecrated modifier".into());
        }
        None
    }

    /// Uses `bone` (`def`, the game's) with the active desecration omens:
    /// see [`super::abyss`].
    pub fn use_bone(
        &mut self,
        def: &CurrencyDef,
        bone: Bone,
        data: &CraftData,
        coe: &CoeData,
        pool: &[Entry],
    ) -> Result<(), String> {
        if !self.steps.is_empty() {
            return Err("Finish the orb in use first".into());
        }
        if let Some(why) = self.bone_refuses(bone, coe) {
            return Err(why);
        }
        let mut omens: Vec<OmenKind> = self
            .omens
            .iter()
            .copied()
            .filter(|o| o.target() == Target::Desecration)
            // The lords' omens are for weapons and jewellery.
            .filter(|o| o.lich().is_none() || bone.slot != super::coe::BoneSlot::Rib)
            .collect();
        let mut veil = Veil {
            min_level: bone.min_level(),
            lich: omens.iter().find_map(|o| o.lich()),
            otherworldly: bone.tier == abyss::BoneTier::Altered,
        };
        let mark = self.item.mods.iter().position(|m| {
            !m.fractured
                && m.id
                    .as_deref()
                    .is_some_and(|id| abyss::ABYSS_MARKS.contains(&id))
        });
        let putrefy = mark.is_none() && omens.contains(&OmenKind::Putrefaction);
        let mut side_only = None;
        let mut steps = Vec::new();
        if let Some(at) = mark {
            // The Mark is replaced: its side, and mods of 40% of the item's
            // level or more. Necromancy isn't asked.
            omens.retain(|o| o.side().is_none() && *o != OmenKind::Putrefaction);
            veil.min_level = veil.min_level.max(self.item.item_level * 2 / 5);
            side_only = Some(self.item.mods[at].affix);
        } else if !putrefy {
            omens.retain(|o| *o != OmenKind::Putrefaction);
            side_only = omens.iter().find_map(|o| o.side());
            let full = |a: Affix| {
                self.item.mods.iter().filter(|m| m.affix == a).count() >= pool::slots(true)
            };
            let needs_room = match side_only {
                Some(a) => full(a),
                None => full(Affix::Prefix) && full(Affix::Suffix),
            };
            if needs_room {
                let can = self
                    .item
                    .removable()
                    .into_iter()
                    .any(|i| side_only.is_none_or(|a| self.item.mods[i].affix == a));
                if !can {
                    return Err("No modifier can be removed to make room".into());
                }
                steps.push(Step::Remove);
            }
        }
        self.keep_for_undo();
        self.essence = Some(def.name.clone());
        self.rule = Rule {
            remove_only: side_only,
            ..Rule::default()
        };
        self.spend(def.name.clone(), &omens, data);
        if let Some(at) = mark {
            let gone = self.item.mods.remove(at);
            self.note(&format!("replaced {}", described(&gone)));
        }
        if putrefy {
            self.item.mods.retain(|m| m.fractured);
            for side in [Affix::Prefix, Affix::Suffix] {
                let room = pool::slots(true)
                    .saturating_sub(self.item.mods.iter().filter(|m| m.affix == side).count());
                for _ in 0..room {
                    self.item.mods.push(unrevealed(side, veil));
                }
            }
            self.item.mods.sort_by_key(|m| m.affix == Affix::Suffix);
            self.item.corrupted = true;
            self.note("every modifier replaced by an Unrevealed one; corrupted");
        } else {
            steps.extend([Step::Side, Step::Veil]);
        }
        self.desecration = Some(DesecrationUse {
            veil,
            side_only,
            side: None,
        });
        self.steps = steps;
        self.advance(data, pool);
        Ok(())
    }

    /// The sides a desecration's Unrevealed mod can go on now (both, when
    /// it is asked).
    pub fn pick_side(
        &mut self,
        side: Affix,
        data: &CraftData,
        pool: &[Entry],
    ) -> Result<(), String> {
        if self.ask() != Ask::Side {
            return Err("No side is being picked".into());
        }
        if let Some(d) = &mut self.desecration {
            d.side = Some(side);
        }
        self.steps.remove(0);
        self.advance(data, pool);
        Ok(())
    }

    /// Picks the side evenly.
    pub fn roll_side(
        &mut self,
        data: &CraftData,
        pool: &[Entry],
        dice: &mut Dice,
    ) -> Option<Affix> {
        let side = if dice.below(2) == 0 {
            Affix::Prefix
        } else {
            Affix::Suffix
        };
        self.pick_side(side, data, pool).ok()?;
        Some(side)
    }

    /// The modifiers `material` can mark now: none already marked; a
    /// suffix for a Bloodvial; one with a higher tier for an Upgrading
    /// Forgemark.
    pub fn markable(&self, material: Material, pool: &[Entry]) -> Vec<usize> {
        self.item
            .removable()
            .into_iter()
            .filter(|&i| {
                let m = &self.item.mods[i];
                m.forge.is_none()
                    && match material.mark {
                        Mark::Forge(_) => true,
                        Mark::Blood(_) => m.affix == forge::BLOOD_SIDE,
                        Mark::Upgrade => {
                            m.id.as_deref()
                                .is_some_and(|id| next_tier(id, pool).is_some())
                        }
                    }
            })
            .collect()
    }

    /// Why a reforging material can't be used now, or `None`.
    pub fn material_refuses(
        &self,
        material: Material,
        data: &CraftData,
        coe: &CoeData,
        pool: &[Entry],
    ) -> Option<String> {
        if self.item.destroyed {
            return Some("The item was destroyed".into());
        }
        if self.item.corrupted {
            return Some("The item is corrupted".into());
        }
        let cant = || Some(format!("Can't be used on {}", self.base.class));
        match material.mark {
            Mark::Blood(vial) => {
                if data.blood.is_empty() {
                    return Some("The app's list of bloodforged modifiers isn't in yet".into());
                }
                if data.blood.pool(&self.base.id, Some(vial)).is_empty() {
                    return cant();
                }
            }
            _ if material.slot != ForgeSlot::of(&self.base, coe) => return cant(),
            _ => {}
        }
        if self.item.rarity != Rarity::Rare {
            return Some("Needs a Rare item".into());
        }
        if self.item.mods.iter().any(|m| m.fractured) {
            return Some("The item already has a fractured modifier".into());
        }
        if let Some(why) = material.level_refuses(self.item.item_level) {
            return Some(why);
        }
        if let Mark::Blood(vial) = material.mark {
            if self
                .item
                .mods
                .iter()
                .any(|m| matches!(m.forge, Some(Mark::Blood(_))))
            {
                return Some("The item already has a Bloodmark".into());
            }
            // All of them are of level 65: asked of the game's files, not
            // written here.
            if self.blood_offers(vial, None, data).is_empty() {
                return Some("The item's level is too low for its bloodforged modifiers".into());
            }
        }
        self.markable(material, pool).is_empty().then(|| {
            match material.mark {
                Mark::Forge(_) => "No modifier can be marked",
                Mark::Upgrade => "No modifier has a higher tier",
                Mark::Blood(_) => "No suffix can be marked",
            }
            .into()
        })
    }

    /// Uses a reforging material (`def`, the game's): the person then picks
    /// the modifier it marks.
    pub fn use_material(
        &mut self,
        def: &CurrencyDef,
        material: Material,
        data: &CraftData,
        coe: &CoeData,
        pool: &[Entry],
    ) -> Result<(), String> {
        if !self.steps.is_empty() {
            return Err("Finish the orb in use first".into());
        }
        if let Some(why) = self.material_refuses(material, data, coe, pool) {
            return Err(why);
        }
        self.keep_for_undo();
        self.essence = Some(def.name.clone());
        self.material = Some(material);
        self.spend(def.name.clone(), &[], data);
        self.steps = vec![Step::Mark];
        Ok(())
    }

    /// Marks modifier `index` with the material in use.
    pub fn mark(&mut self, index: usize, data: &CraftData, pool: &[Entry]) -> Result<(), String> {
        let Some(material) = self.material.filter(|_| self.ask() == Ask::Mark) else {
            return Err("No modifier is being marked".into());
        };
        if !self.markable(material, pool).contains(&index) {
            return Err("That modifier can't be marked".into());
        }
        let was = described(&self.item.mods[index]);
        if material.mark == Mark::Upgrade {
            self.item.mods[index].forge = Some(Mark::Upgrade);
        } else {
            self.item.mods[index] = marked(self.item.mods[index].affix, material.mark);
        }
        self.note(&format!("marked {was}"));
        self.steps.remove(0);
        self.advance(data, pool);
        Ok(())
    }

    /// The reforging material in use.
    pub fn material(&self) -> Option<Material> {
        self.material
    }

    /// The mark the bench is turning.
    pub fn forging(&self) -> Option<Mark> {
        (self.ask() == Ask::Forge)
            .then(|| self.item.mods[self.next_mark()?].forge)
            .flatten()
    }

    /// Whether the item has a mark to take to the Reforging Bench (and
    /// nothing is in use).
    pub fn can_reforge(&self) -> bool {
        self.steps.is_empty()
            && !self.item.destroyed
            && !self.item.corrupted
            && self.next_mark().is_some()
    }

    /// The Reforging Bench: every mark becomes a Fractured modifier, one
    /// after the other. (The game does them at once; none can be of a
    /// family another has, so which goes first hardly matters.)
    pub fn start_reforge(&mut self, data: &CraftData, pool: &[Entry]) -> Result<(), String> {
        if !self.steps.is_empty() {
            return Err("Finish the orb in use first".into());
        }
        if !self.can_reforge() {
            return Err("The item has no Forgemark or Bloodmark".into());
        }
        self.keep_for_undo();
        self.spend_counting("Reforging Bench".into(), false, &[], data);
        let marks = self.item.mods.iter().filter(|m| m.forge.is_some()).count();
        self.steps = vec![Step::Forge; marks];
        self.advance(data, pool);
        Ok(())
    }

    /// The mark the bench turns next: Upgrading ones first, as what they
    /// become is certain and leaves their family taken.
    fn next_mark(&self) -> Option<usize> {
        let mods = &self.item.mods;
        mods.iter()
            .position(|m| m.forge == Some(Mark::Upgrade))
            .or_else(|| mods.iter().position(|m| m.forge.is_some()))
    }

    /// What the next mark can become, with weights: Craft of Exile's
    /// estimates for a Forgemark, even for a Bloodmark (nobody knows
    /// better), the one next tier for an Upgrading Forgemark.
    pub fn forge_offers<'a>(&self, data: &'a CraftData, pool: &[Entry<'a>]) -> Vec<Entry<'a>> {
        let Some(at) = self.next_mark() else {
            return Vec::new();
        };
        let m = &self.item.mods[at];
        match m.forge {
            Some(Mark::Upgrade) => {
                m.id.as_deref()
                    .and_then(|id| next_tier(id, pool))
                    .into_iter()
                    .collect()
            }
            Some(Mark::Blood(vial)) => self.blood_offers(vial, Some(at), data),
            Some(mark @ Mark::Forge(_)) => {
                // The mark's own slot is free for what takes its place.
                let mut others = self.item.mods.clone();
                others.remove(at);
                let mut out =
                    pool::addable(pool, self.item.item_level, mark.min_level(), true, &others);
                out.retain(|e| e.m.affix == m.affix);
                out
            }
            None => Vec::new(),
        }
    }

    /// `vial`'s modifiers the item can take, but for `except`'s family.
    fn blood_offers<'a>(
        &self,
        vial: forge::Vial,
        except: Option<usize>,
        data: &'a CraftData,
    ) -> Vec<Entry<'a>> {
        let taken: Vec<&str> = self
            .item
            .mods
            .iter()
            .enumerate()
            .filter(|&(i, _)| Some(i) != except)
            .flat_map(|(_, m)| m.families.iter().map(String::as_str))
            .collect();
        data.blood
            .pool(&self.base.id, Some(vial))
            .into_iter()
            .filter_map(|id| data.mod_by_id(id))
            .filter(|m| {
                m.level <= self.item.item_level
                    && !m.families.iter().any(|f| taken.contains(&f.as_str()))
            })
            .map(|m| Entry {
                m,
                weight: 1,
                tags: &[],
            })
            .collect()
    }

    /// The next mark becomes `m` (one of [`Session::forge_offers`]), its
    /// values rolled, Fractured.
    pub fn forge(
        &mut self,
        m: &ModDef,
        data: &CraftData,
        pool: &[Entry],
        d: &Descriptions,
        dice: &mut Dice,
    ) -> Result<(), String> {
        if self.ask() != Ask::Forge {
            return Err("Nothing is being reforged".into());
        }
        if !self.forge_offers(data, pool).iter().any(|e| e.m.id == m.id) {
            return Err(format!("The mark can't become {}", m.name));
        }
        let Some(at) = self.next_mark() else {
            return Err("Nothing is being reforged".into());
        };
        self.item.mods.remove(at);
        let values: Vec<i64> = m.stats.iter().map(|s| dice.roll(s.min, s.max)).collect();
        self.item.add(m, &values, d);
        let mut shown = m.name.clone();
        if let Some(x) = self
            .item
            .mods
            .iter_mut()
            .find(|x| x.id.as_deref() == Some(m.id.as_str()))
        {
            x.fractured = true;
            shown = described(x);
        }
        self.note(&format!("reforged into {shown}"));
        self.steps.remove(0);
        self.advance(data, pool);
        Ok(())
    }

    /// The next mark becomes one picked by the weights.
    pub fn roll_forge(
        &mut self,
        data: &CraftData,
        pool: &[Entry],
        d: &Descriptions,
        dice: &mut Dice,
    ) -> Option<String> {
        let offers = self.forge_offers(data, pool);
        let picked = pool::pick(&offers, dice.below(pool::total_weight(&offers)))?;
        self.forge(picked.m, data, pool, d, dice).ok()?;
        Some(picked.m.id.clone())
    }

    /// Whether a mod is waiting to be revealed (and nothing is in use).
    pub fn can_reveal(&self) -> bool {
        self.steps.is_empty()
            && !self.item.destroyed
            && self.item.mods.iter().any(|m| m.veil.is_some())
    }

    /// Starts revealing the first Unrevealed mod at the Well of Souls,
    /// with an active Omen of Abyssal Echoes (used up).
    pub fn start_reveal(&mut self, data: &CraftData, coe: &CoeData) -> Result<(), String> {
        if !self.steps.is_empty() {
            return Err("Finish the orb in use first".into());
        }
        let Some(index) = self.item.mods.iter().position(|m| m.veil.is_some()) else {
            return Err("No modifier is Unrevealed".into());
        };
        let side = self.item.mods[index].affix;
        let veil = self.item.mods[index].veil.unwrap_or_default();
        let taken: Vec<&str> = self
            .item
            .mods
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != index)
            .flat_map(|(_, m)| m.families.iter().map(String::as_str))
            .collect();
        let offers: Vec<RevealOffer> = coe
            .mods_of(&self.base.id)
            .iter()
            .filter_map(|(id, weight)| {
                let (desecrated, lich) = match coe.kind_of(id) {
                    ModKind::Affix => (false, None),
                    ModKind::Desecrated { lich } => (true, lich),
                    ModKind::Otherworldly if veil.otherworldly => (false, None),
                    _ => return None,
                };
                let m = data.mod_by_id(id)?;
                (!m.enchant
                    && m.affix == side
                    && m.level <= self.item.item_level
                    && m.level >= veil.min_level
                    && !m.families.iter().any(|f| taken.contains(&f.as_str())))
                .then(|| RevealOffer {
                    id: id.clone(),
                    weight: *weight,
                    desecrated,
                    lich,
                })
            })
            .collect();
        let omens: Vec<OmenKind> = self
            .omens
            .iter()
            .copied()
            .filter(|o| o.target() == Target::Reveal)
            .collect();
        self.keep_for_undo();
        let rolls_left = if omens.is_empty() { 1 } else { 2 };
        self.spend_counting("Revealed at the Well of Souls".into(), false, &omens, data);
        self.reveal = Some(RevealUse {
            index,
            offers,
            lich: veil.lich,
            options: Vec::new(),
            rolls_left,
        });
        self.steps = vec![Step::Reveal];
        Ok(())
    }

    /// The mods the reveal can offer (all of them, before the options are
    /// rolled; the options, after).
    pub fn reveal_offers<'a>(&self, data: &'a CraftData) -> Vec<abyss::Offer<'a>> {
        let Some(r) = &self.reveal else {
            return Vec::new();
        };
        r.offers
            .iter()
            .filter(|o| r.options.is_empty() || r.options.contains(&o.id))
            .filter_map(|o| {
                Some(abyss::Offer {
                    m: data.mod_by_id(&o.id)?,
                    weight: o.weight,
                    desecrated: o.desecrated,
                    lich: o.lich,
                })
            })
            .collect()
    }

    /// How many more times the reveal's options can be rolled.
    pub fn reveal_rolls_left(&self) -> u8 {
        self.reveal.as_ref().map_or(0, |r| r.rolls_left)
    }

    /// Whether the options were rolled (else every mod that could be
    /// offered is listed).
    pub fn reveal_rolled(&self) -> bool {
        self.reveal.as_ref().is_some_and(|r| !r.options.is_empty())
    }

    /// Rolls the reveal's three options (three more, the second time).
    pub fn roll_reveal(&mut self, data: &CraftData, dice: &mut Dice) -> Result<(), String> {
        let Some(r) = &self.reveal else {
            return Err("Nothing is being revealed".into());
        };
        if r.rolls_left == 0 {
            return Err("The options can't be rolled again".into());
        }
        let all: Vec<abyss::Offer> = r
            .offers
            .iter()
            .filter_map(|o| {
                Some(abyss::Offer {
                    m: data.mod_by_id(&o.id)?,
                    weight: o.weight,
                    desecrated: o.desecrated,
                    lich: o.lich,
                })
            })
            .collect();
        let picked: Vec<String> = abyss::roll_options(&all, r.lich, dice)
            .into_iter()
            .map(|m| m.id.clone())
            .collect();
        let rolled_again = !r.options.is_empty();
        if let Some(r) = &mut self.reveal {
            for id in picked {
                if !r.options.contains(&id) {
                    r.options.push(id);
                }
            }
            r.rolls_left -= 1;
        }
        if rolled_again {
            self.note("options rolled again");
        }
        Ok(())
    }

    /// Reveals the Unrevealed mod as `m` (one of [`Session::reveal_offers`]).
    pub fn reveal(
        &mut self,
        m: &ModDef,
        data: &CraftData,
        pool: &[Entry],
        d: &Descriptions,
        dice: &mut Dice,
    ) -> Result<(), String> {
        if self.ask() != Ask::Reveal {
            return Err("Nothing is being revealed".into());
        }
        if !self.reveal_offers(data).iter().any(|o| o.m.id == m.id) {
            return Err(format!("{} isn't offered", m.name));
        }
        let Some(index) = self.reveal.as_ref().map(|r| r.index) else {
            return Err("Nothing is being revealed".into());
        };
        let fractured = self.item.mods[index].fractured;
        self.item.mods.remove(index);
        let values: Vec<i64> = m.stats.iter().map(|s| dice.roll(s.min, s.max)).collect();
        self.item.add(m, &values, d);
        let mut shown = m.name.clone();
        if let Some(x) = self
            .item
            .mods
            .iter_mut()
            .find(|x| x.id.as_deref() == Some(m.id.as_str()) && !x.desecrated)
        {
            x.desecrated = true;
            x.fractured = fractured;
            shown = described(x);
        }
        self.note(&format!("revealed {shown}"));
        self.steps.remove(0);
        self.advance(data, pool);
        Ok(())
    }

    /// Rolls the options if they weren't, then picks one of them evenly
    /// (the game shows them; which is best is the person's to say).
    pub fn roll_reveal_pick(
        &mut self,
        data: &CraftData,
        pool: &[Entry],
        d: &Descriptions,
        dice: &mut Dice,
    ) -> Option<String> {
        if !self.reveal_rolled() {
            self.roll_reveal(data, dice).ok()?;
        }
        let offers = self.reveal_offers(data);
        let m = offers.get(dice.below(offers.len() as u64) as usize)?.m;
        self.reveal(m, data, pool, d, dice).ok()?;
        Some(m.id.clone())
    }

    /// Puts the socketable `name` into socket `i` (over what's there,
    /// which the game destroys), unless the item refuses it (why, then).
    /// Undo takes it back.
    pub fn socket(&mut self, i: usize, name: &str, data: &CraftData) -> Result<(), String> {
        if !self.steps.is_empty() {
            return Err("Finish the orb in use first".into());
        }
        if let Some(why) = self.item.socket_refuses(i, name) {
            return Err(why);
        }
        self.keep_for_undo();
        let was = self.item.socket(i, name);
        self.spend(name.to_owned(), &[], data);
        self.note(&match was {
            Some(old) if old != name => format!("into socket {}, destroying {old}", i + 1),
            _ => format!("into socket {}", i + 1),
        });
        Ok(())
    }

    /// Back to the item as it came (no omen active).
    pub fn reset(&mut self) {
        *self = Session::new(self.start.clone(), self.base.clone());
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
}

/// An Unrevealed mod of `side`, as a bone leaves it.
fn unrevealed(side: Affix, veil: Veil) -> pool::ItemMod {
    pool::ItemMod {
        id: None,
        affix: side,
        name: String::new(),
        families: Vec::new(),
        lines: vec![format!("Unrevealed {} modifier", side_word(side))],
        values: Vec::new(),
        fractured: false,
        crafted: false,
        desecrated: true,
        veil: Some(veil),
        forge: None,
    }
}

/// A mark in a modifier's place, on its side.
pub(super) fn marked(side: Affix, mark: Mark) -> pool::ItemMod {
    pool::ItemMod {
        id: None,
        affix: side,
        name: String::new(),
        families: Vec::new(),
        lines: vec![mark.label()],
        values: Vec::new(),
        fractured: false,
        crafted: false,
        desecrated: false,
        veil: None,
        forge: Some(mark),
    }
}

/// The pool's next tier up from the modifier `id`.
fn next_tier<'a>(id: &str, pool: &[Entry<'a>]) -> Option<Entry<'a>> {
    let now = pool.iter().find(|e| e.m.id == id)?.m;
    pool.iter()
        .filter(|e| pool::kind(e.m) == pool::kind(now) && e.m.level > now.level)
        .min_by_key(|e| e.m.level)
        .copied()
}

fn side_word(a: Affix) -> &'static str {
    match a {
        Affix::Prefix => "prefix",
        Affix::Suffix => "suffix",
    }
}

/// A corruption enchantment, rolled.
fn enchant_mod(m: &ModDef, dice: &mut Dice, d: &Descriptions) -> pool::ItemMod {
    let values: Vec<i64> = m.stats.iter().map(|s| dice.roll(s.min, s.max)).collect();
    pool::ItemMod {
        id: Some(m.id.clone()),
        affix: m.affix,
        name: m.name.clone(),
        families: m.families.clone(),
        lines: super::orbs::lines_of(m, &values, d),
        values,
        fractured: false,
        crafted: false,
        desecrated: false,
        veil: None,
        forge: None,
    }
}

fn other(a: Affix) -> Affix {
    match a {
        Affix::Prefix => Affix::Suffix,
        Affix::Suffix => Affix::Prefix,
    }
}

/// An omen's name in the game (`None`: the game's files don't have it).
pub fn omen_name(omen: OmenKind, data: &CraftData) -> Option<String> {
    data.omens
        .iter()
        .find(|o| o.id == omen.id())
        .map(|o| o.name.clone())
}

/// A mod as the log names it: its lines with their rolls (`+32 to maximum
/// Life`), or its name when it has none to show.
fn described(m: &pool::ItemMod) -> String {
    if m.lines.is_empty() {
        m.name.clone()
    } else {
        m.lines.join(", ")
    }
}

/// The orbs a session offers: every kind, with Greater and Perfect where
/// the game has them.
pub fn orbs() -> Vec<Orb> {
    use super::orbs::Tier;
    OrbKind::ALL
        .iter()
        .flat_map(|&k| {
            let tiers: &[Tier] = if k.tiered() {
                &[Tier::Normal, Tier::Greater, Tier::Perfect]
            } else {
                &[Tier::Normal]
            };
            tiers.iter().map(move |&t| Orb::new(k, t))
        })
        .collect()
}

/// Whether `rarity` items are what the simulator holds (a convenience for
/// the window's label).
pub fn rarity_name(rarity: Rarity) -> &'static str {
    match rarity {
        Rarity::Normal => "Normal",
        Rarity::Magic => "Magic",
        Rarity::Rare => "Rare",
        Rarity::Unique => "Unique",
    }
}

/// The pool of the session's base, for the window to keep beside it.
pub fn pool_of<'a>(data: &'a CraftData, coe: &'a CoeData, base: &BaseDef) -> Vec<Entry<'a>> {
    pool::pool_for(data, coe, base).0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::craft::orbs::Tier;
    use crate::craft::{Affix, StatRange, desc};

    fn setup() -> (CraftData, CoeData, Descriptions) {
        let m = |id: &str, affix, level, family: &str, min, max| ModDef {
            id: id.into(),
            name: id.into(),
            affix,
            level,
            families: vec![family.into()],
            stats: vec![StatRange {
                id: format!("{family}_stat"),
                min,
                max,
            }],
            enchant: false,
        };
        let data = CraftData {
            mods: vec![
                m("Life1", Affix::Prefix, 1, "Life", 10, 19),
                m("Mana1", Affix::Prefix, 1, "Mana", 10, 14),
                m("Armour1", Affix::Prefix, 1, "Armour", 10, 14),
                m("Rarity1", Affix::Prefix, 1, "Rarity", 10, 14),
                m("Str1", Affix::Suffix, 1, "Str", 5, 8),
                m("Fire1", Affix::Suffix, 1, "Fire", 6, 10),
                m("Cold1", Affix::Suffix, 1, "Cold", 6, 10),
                m("Light1", Affix::Suffix, 1, "Light", 6, 10),
            ],
            bases: vec![BaseDef {
                id: "Ring1".into(),
                name: "Iron Ring".into(),
                class: "Rings".into(),
                drop_level: 1,
            }],
            descriptions: desc::parse(
                "description\n\t1 Life_stat\n\t1\n\t\t# \"{0:+d} to maximum Life\"\n",
                |_| true,
            ),
            orb_levels: vec![],
            omens: vec![],
            essences: vec![],
            currencies: vec![],
            blood: Default::default(),
        };
        let mut coe = CoeData::default();
        coe.base_class.insert("Ring1".into(), 1);
        coe.class_mods.insert(
            1,
            data.mods
                .iter()
                .map(|m| (m.id.clone(), if m.id == "Life1" { 900 } else { 100 }))
                .collect(),
        );
        let d = Descriptions::new(data.descriptions.clone());
        (data, coe, d)
    }

    fn session(data: &CraftData) -> Session {
        Session::new(
            CraftItem {
                base: "Iron Ring".into(),
                item_level: 80,
                rarity: Rarity::Normal,
                mods: Vec::new(),
                corrupted: false,
                unique: None,
                destroyed: false,
                enchants: Vec::new(),
                added_sockets: 0,
                sockets: Default::default(),
                unique_lines: Vec::new(),
            },
            data.bases[0].clone(),
        )
    }

    /// A session on a normal Rider Bow (two sockets at most), from the
    /// ring setup's data.
    fn bow(data: &CraftData) -> Session {
        let mut s = session(data);
        s.item.base = "Rider Bow".into();
        Session::new(
            s.item,
            BaseDef {
                id: "Metadata/Items/Weapons/TwoHandWeapons/Bows/Bow5".into(),
                name: "Rider Bow".into(),
                class: "Bows".into(),
                drop_level: 1,
            },
        )
    }

    #[test]
    fn artificers_orbs_add_sockets_up_to_the_class_s_limit() {
        let (data, coe, _) = setup();
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let artificer = Orb::new(OrbKind::Artificer, Tier::Normal);
        let ring = session(&data);
        assert_eq!(
            ring.item.refuses(artificer, &data).as_deref(),
            Some("This item can't have rune sockets")
        );
        let mut s = bow(&data);
        assert_eq!(s.item.sockets.max, 2);
        s.use_orb(artificer, &data, &pool).unwrap();
        s.use_orb(artificer, &data, &pool).unwrap();
        assert_eq!((s.item.socket_count(), s.ask()), (2, Ask::Orb));
        assert_eq!(
            s.log.last().unwrap(),
            "Artificer's Orb: a rune socket added"
        );
        assert_eq!(
            s.use_orb(artificer, &data, &pool).unwrap_err(),
            "The item has all the sockets it can hold (2)"
        );
        // A Vaal Orb's socket goes past it, and Artificer's still stop.
        s.item.added_sockets = 1;
        assert_eq!(s.item.socket_count(), 3);
        assert!(s.item.refuses(artificer, &data).is_some());
        s.item.corrupted = true;
        assert_eq!(
            s.item.refuses(artificer, &data).as_deref(),
            Some("The item is corrupted")
        );
    }

    #[test]
    fn a_socketable_goes_into_a_socket_over_what_was_there_and_undo_takes_it_back() {
        let (data, coe, _) = setup();
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut s = bow(&data);
        assert_eq!(
            s.socket(0, "Greater Iron Rune", &data).unwrap_err(),
            "The item has no such socket"
        );
        s.use_orb(Orb::new(OrbKind::Artificer, Tier::Normal), &data, &pool)
            .unwrap();
        assert_eq!(
            s.socket(0, "Bear Idol", &data).unwrap_err(),
            "Bear Idol does nothing in this item"
        );
        s.socket(0, "Iron Rune", &data).unwrap();
        s.socket(0, "Greater Iron Rune", &data).unwrap();
        assert_eq!(s.item.in_socket(0), Some("Greater Iron Rune"));
        assert_eq!(
            s.log.last().unwrap(),
            "Greater Iron Rune: into socket 1, destroying Iron Rune"
        );
        assert_eq!(s.item.rune_lines(), ["18% increased Physical Damage"]);
        assert!(s.used.contains(&("Greater Iron Rune".to_owned(), 1)));
        // Corrupted, it still takes one in the socket it has.
        s.item.corrupted = true;
        s.socket(0, "Perfect Iron Rune", &data).unwrap();
        assert!(s.undo());
        assert_eq!(s.item.in_socket(0), Some("Greater Iron Rune"));
        assert!(s.undo());
        assert_eq!(s.item.in_socket(0), Some("Iron Rune"));
    }

    /// Ches (2026-12-19): a "Limited to: 1" socketable (per character, so
    /// per item too) can't go in a second socket of the same item; in
    /// place of itself it still can.
    #[test]
    fn a_limited_socketable_goes_in_one_socket_only() {
        let (data, coe, _) = setup();
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut s = bow(&data);
        for _ in 0..2 {
            s.use_orb(Orb::new(OrbKind::Artificer, Tier::Normal), &data, &pool)
                .unwrap();
        }
        let seske = "Countess Seske's Rune of Archery";
        s.socket(0, seske, &data).unwrap();
        assert_eq!(
            s.socket(1, seske, &data).unwrap_err(),
            format!("{seske} is limited to 1 per character, and this item has one already")
        );
        s.socket(0, seske, &data).unwrap();
        // Ones without a limit, twice: fine.
        s.socket(0, "Greater Iron Rune", &data).unwrap();
        s.socket(1, "Greater Iron Rune", &data).unwrap();
    }

    #[test]
    fn an_orb_of_chance_makes_a_unique_of_the_base_or_destroys_the_item() {
        let (data, coe, _) = setup();
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let chance = Orb::new(OrbKind::Chance, Tier::Normal);
        let mut s = session(&data);
        assert_eq!(
            s.chance_uniques(),
            ["Blackheart", "Icefang Orbit", "Prized Pain", "Venopuncture"]
        );
        let uniques = crate::craft::uniques::parse_pob(
            "[[\nBlackheart\nIron Ring\nImplicits: 1\n+(2-4) to all Attributes\n(10-20)% increased Chaos Damage\n]]",
        );
        let mut dice = Dice::new(5);
        // Nothing to pick before the orb is used.
        assert!(
            s.chance(Some("Blackheart"), &uniques, &data, &pool, &mut dice)
                .is_err()
        );
        s.use_orb(chance, &data, &pool).unwrap();
        assert_eq!(s.ask(), Ask::Chance);
        // Another base's unique isn't an outcome.
        assert!(
            s.chance(Some("Headhunter"), &uniques, &data, &pool, &mut dice)
                .is_err()
        );
        s.chance(Some("Blackheart"), &uniques, &data, &pool, &mut dice)
            .unwrap();
        // Its own mods (PoB's list), rolled; the implicit is the base's.
        assert_eq!(s.item.unique_lines.len(), 1);
        assert!((10..=20).contains(&s.item.unique_lines[0].values[0]));
        assert_eq!(s.ask(), Ask::Orb, "the orb is done");
        assert_eq!(
            (s.item.rarity, s.item.unique.as_deref()),
            (Rarity::Unique, Some("Blackheart"))
        );
        assert_eq!(s.log, ["Orb of Chance: became Blackheart"]);
        // A unique takes no more orbs here (but a Vaal Orb).
        for kind in [OrbKind::Chance, OrbKind::Transmutation, OrbKind::Exalted] {
            assert!(
                s.use_orb(Orb::new(kind, Tier::Normal), &data, &pool)
                    .is_err()
            );
        }
        // Undone, then destroyed: nothing can be used on it, Undo brings it back.
        assert!(s.undo());
        assert_eq!(
            (s.item.rarity, s.item.unique.as_deref()),
            (Rarity::Normal, None)
        );
        s.use_orb(chance, &data, &pool).unwrap();
        s.chance(None, &uniques, &data, &pool, &mut dice).unwrap();
        assert!(s.item.destroyed);
        assert_eq!(s.log, ["Orb of Chance: destroyed the item"]);
        assert_eq!(
            s.use_orb(Orb::new(OrbKind::Alchemy, Tier::Normal), &data, &pool)
                .unwrap_err(),
            "The item was destroyed"
        );
        assert!(s.undo());
        assert!(!s.item.destroyed);
        // Only a Normal item takes it.
        s.use_orb(Orb::new(OrbKind::Transmutation, Tier::Normal), &data, &pool)
            .unwrap();
        s.add(
            data.mod_by_id("Str1").unwrap(),
            &data,
            &pool,
            &Descriptions::new(Vec::new()),
            &mut Dice::new(1),
        )
        .unwrap();
        assert_eq!(
            s.use_orb(chance, &data, &pool).unwrap_err(),
            "Needs a Normal item"
        );
    }

    #[test]
    fn transmute_then_regal_then_exalt_by_picking() {
        let (data, coe, d) = setup();
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut dice = Dice::new(7);
        let mut s = session(&data);
        assert_eq!(s.ask(), Ask::Orb);
        s.use_orb(Orb::new(OrbKind::Transmutation, Tier::Normal), &data, &pool)
            .unwrap();
        assert_eq!((s.ask(), s.item.rarity), (Ask::Add, Rarity::Magic));
        let life = data.mod_by_id("Life1").unwrap();
        s.add(life, &data, &pool, &d, &mut dice).unwrap();
        assert_eq!(s.ask(), Ask::Orb, "the orb is done");
        assert!((10..=19).contains(&s.item.mods[0].values[0]));
        assert!(s.item.mods[0].lines[0].ends_with("to maximum Life"));
        // A second life mod can't be added (its family), nor an Exalt used.
        let ex = Orb::new(OrbKind::Exalted, Tier::Normal);
        assert_eq!(
            s.use_orb(ex, &data, &pool).unwrap_err(),
            "Needs a Rare item"
        );
        s.use_orb(Orb::new(OrbKind::Regal, Tier::Normal), &data, &pool)
            .unwrap();
        assert!(s.add(life, &data, &pool, &d, &mut dice).is_err());
        assert!(s.addable(&data, &pool).iter().all(|e| e.m.id != "Life1"));
        s.add(data.mod_by_id("Str1").unwrap(), &data, &pool, &d, &mut dice)
            .unwrap();
        assert_eq!(s.item.rarity, Rarity::Rare);
        assert_eq!(s.item.mods.len(), 2);
        // The log names a mod by its text and roll; one with no text to
        // show (Str1 has no description here) by its name.
        let life_line = s.item.mods[0].lines[0].clone();
        assert_eq!(
            s.log,
            [
                format!("Orb of Transmutation: added {life_line}"),
                "Regal Orb: added Str1".to_owned()
            ]
        );
        // Undo takes the Regal back.
        assert!(s.undo());
        assert_eq!((s.item.rarity, s.item.mods.len()), (Rarity::Magic, 1));
        assert_eq!(s.used, [("Orb of Transmutation".to_owned(), 1)]);
        s.reset();
        assert_eq!((s.item.rarity, s.item.mods.len()), (Rarity::Normal, 0));
    }

    #[test]
    fn alchemy_asks_for_four_and_chaos_removes_then_adds() {
        let (data, coe, d) = setup();
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut dice = Dice::new(1);
        let mut s = session(&data);
        s.use_orb(Orb::new(OrbKind::Alchemy, Tier::Normal), &data, &pool)
            .unwrap();
        for _ in 0..4 {
            assert_eq!(s.ask(), Ask::Add);
            assert!(s.roll_add(&data, &pool, &d, &mut dice).is_some());
        }
        assert_eq!((s.ask(), s.item.mods.len()), (Ask::Orb, 4));
        s.use_orb(Orb::new(OrbKind::Chaos, Tier::Normal), &data, &pool)
            .unwrap();
        assert_eq!(s.ask(), Ask::Remove);
        s.pick_mod(0, &data, &pool).unwrap();
        assert_eq!((s.ask(), s.item.mods.len()), (Ask::Add, 3));
        s.roll_add(&data, &pool, &d, &mut dice).unwrap();
        assert_eq!((s.ask(), s.item.mods.len()), (Ask::Orb, 4));
        let chaos = s.log.last().unwrap();
        assert!(
            chaos.starts_with("Chaos Orb: removed ") && chaos.contains("; added "),
            "{chaos}"
        );
        // Fracturing: four mods, one picked; it then can't be removed.
        s.use_orb(Orb::new(OrbKind::Fracturing, Tier::Normal), &data, &pool)
            .unwrap();
        s.pick_mod(1, &data, &pool).unwrap();
        assert!(s.item.mods[1].fractured);
        s.use_orb(Orb::new(OrbKind::Annulment, Tier::Normal), &data, &pool)
            .unwrap();
        assert_eq!(
            s.pick_mod(1, &data, &pool).unwrap_err(),
            "That mod is fractured"
        );
        for _ in 0..20 {
            let mut again = s.clone();
            let removed = again.roll_mod(&data, &pool, &mut dice).unwrap();
            assert_ne!(removed, 1, "a roll never takes the fractured one");
        }
    }

    #[test]
    fn rolls_follow_the_weights() {
        let (data, coe, d) = setup();
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut dice = Dice::new(42);
        let mut life = 0;
        for _ in 0..1000 {
            let mut s = session(&data);
            s.use_orb(Orb::new(OrbKind::Transmutation, Tier::Normal), &data, &pool)
                .unwrap();
            if s.roll_add(&data, &pool, &d, &mut dice).as_deref() == Some("Life1") {
                life += 1;
            }
        }
        // Life weighs 900 of 1600: about 56%.
        assert!((500..620).contains(&life), "{life}");
    }

    #[test]
    fn divine_sets_values_in_range_and_skips_fractured() {
        let (data, coe, d) = setup();
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut dice = Dice::new(3);
        let mut s = session(&data);
        s.use_orb(Orb::new(OrbKind::Transmutation, Tier::Normal), &data, &pool)
            .unwrap();
        s.add(
            data.mod_by_id("Life1").unwrap(),
            &data,
            &pool,
            &d,
            &mut dice,
        )
        .unwrap();
        s.use_orb(Orb::new(OrbKind::Divine, Tier::Normal), &data, &pool)
            .unwrap();
        assert_eq!(s.ask(), Ask::Reroll);
        s.set_values(0, &[99], &data, &d);
        assert_eq!(s.item.mods[0].values, [19], "kept in range");
        s.roll_values(&data, &d, &mut dice);
        assert!((10..=19).contains(&s.item.mods[0].values[0]));
        s.done(&data, &pool);
        assert_eq!(s.ask(), Ask::Orb);
        assert_eq!(orbs().len(), 23);
    }

    /// The setup with every omen named, the elemental resistances and life
    /// tagged, and a rare ring holding `ids`.
    pub(super) fn omen_setup(ids: &[&str]) -> (CraftData, CoeData, Descriptions, CraftItem) {
        use crate::craft::CurrencyDef;
        let (mut data, mut coe, d) = setup();
        data.omens = OmenKind::ALL
            .iter()
            .map(|k| CurrencyDef {
                id: k.id().into(),
                name: format!("Omen of {k:?}"),
                text: String::new(),
            })
            .collect();
        for (id, tags) in [
            ("Life1", vec!["life"]),
            ("Mana1", vec!["mana"]),
            ("Str1", vec!["attribute"]),
            ("Fire1", vec!["elemental", "fire", "resistance"]),
            ("Cold1", vec!["elemental", "cold", "resistance"]),
            ("Light1", vec!["elemental", "lightning", "resistance"]),
        ] {
            coe.mod_tags
                .insert(id.into(), tags.into_iter().map(String::from).collect());
        }
        // Cold is the higher-level resistance.
        data.mods
            .iter_mut()
            .find(|m| m.id == "Cold1")
            .unwrap()
            .level = 20;
        let mut item = CraftItem {
            base: "Iron Ring".into(),
            item_level: 80,
            rarity: Rarity::Rare,
            mods: Vec::new(),
            corrupted: false,
            unique: None,
            destroyed: false,
            enchants: Vec::new(),
            added_sockets: 0,
            sockets: Default::default(),
            unique_lines: Vec::new(),
        };
        for id in ids {
            let m = data.mod_by_id(id).unwrap().clone();
            item.add(&m, &[m.stats[0].min], &d);
        }
        (data, coe, d, item)
    }

    fn mod_ids(s: &Session) -> Vec<&str> {
        s.item.mods.iter().filter_map(|m| m.id.as_deref()).collect()
    }

    #[test]
    fn omens_toggle_and_rivals_give_way() {
        let (data, _, _, item) = omen_setup(&[]);
        let mut s = Session::new(item, data.bases[0].clone());
        s.toggle_omen(OmenKind::SinistralExaltation, &data);
        s.toggle_omen(OmenKind::GreaterExaltation, &data);
        s.toggle_omen(OmenKind::DextralExaltation, &data);
        assert_eq!(
            s.omens,
            [OmenKind::GreaterExaltation, OmenKind::DextralExaltation]
        );
        s.toggle_omen(OmenKind::GreaterExaltation, &data);
        assert_eq!(s.omens, [OmenKind::DextralExaltation]);
        // Omens the game's files don't name can't be made active.
        let mut none = Session::new(s.item.clone(), s.base.clone());
        none.toggle_omen(OmenKind::Whittling, &CraftData::default());
        assert!(none.omens.is_empty());
    }

    #[test]
    fn sinistral_and_greater_exaltation_add_two_prefixes_then_are_used_up() {
        let (data, coe, d, item) = omen_setup(&["Life1", "Str1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut dice = Dice::new(5);
        let mut s = Session::new(item, data.bases[0].clone());
        s.toggle_omen(OmenKind::SinistralExaltation, &data);
        s.toggle_omen(OmenKind::GreaterExaltation, &data);
        s.toggle_omen(OmenKind::Whittling, &data);
        s.use_orb(Orb::new(OrbKind::Exalted, Tier::Normal), &data, &pool)
            .unwrap();
        assert!(
            s.addable(&data, &pool)
                .iter()
                .all(|e| e.m.affix == Affix::Prefix)
        );
        assert!(
            s.add(
                data.mod_by_id("Fire1").unwrap(),
                &data,
                &pool,
                &d,
                &mut dice
            )
            .is_err()
        );
        s.roll_add(&data, &pool, &d, &mut dice).unwrap();
        assert_eq!(s.ask(), Ask::Add, "a second mod");
        s.roll_add(&data, &pool, &d, &mut dice).unwrap();
        assert_eq!(s.ask(), Ask::Orb);
        let prefixes = s
            .item
            .mods
            .iter()
            .filter(|m| m.affix == Affix::Prefix)
            .count();
        assert_eq!((s.item.mods.len(), prefixes), (4, 3));
        assert!(
            s.log[0].starts_with(
                "Exalted Orb with Omen of SinistralExaltation and Omen of GreaterExaltation: added "
            ),
            "{}",
            s.log[0]
        );
        // Used up; the Chaos omen waits for a Chaos Orb.
        assert_eq!(s.omens, [OmenKind::Whittling]);
        assert!(
            s.used
                .iter()
                .any(|(n, c)| n == "Omen of GreaterExaltation" && *c == 1)
        );
        // Undo gives them back.
        assert!(s.undo());
        assert_eq!(s.omens.len(), 3);
        assert_eq!(s.used, []);
        assert_eq!(s.item.mods.len(), 2);
    }

    /// Audit (2026-12-18): undo put back the omen toggles as they were
    /// before the orb, so an omen turned off (or on) since was changed back
    /// too. Undo gives back the omens the orb used up, and leaves the rest
    /// as they are now.
    #[test]
    fn undo_gives_back_the_used_omens_and_keeps_the_toggles_since() {
        let (data, coe, d, item) = omen_setup(&["Life1", "Str1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut dice = Dice::new(5);
        let mut s = Session::new(item, data.bases[0].clone());
        s.toggle_omen(OmenKind::SinistralExaltation, &data);
        s.toggle_omen(OmenKind::Whittling, &data);
        s.use_orb(Orb::new(OrbKind::Exalted, Tier::Normal), &data, &pool)
            .unwrap();
        s.roll_add(&data, &pool, &d, &mut dice).unwrap();
        assert_eq!(s.omens, [OmenKind::Whittling]);
        // Changed after the orb: Whittling off.
        s.toggle_omen(OmenKind::Whittling, &data);
        assert!(s.undo());
        assert_eq!(s.omens, [OmenKind::SinistralExaltation]);
    }

    #[test]
    fn a_side_omen_with_nothing_on_its_side_is_refused_and_kept() {
        let (data, coe, _, item) = omen_setup(&["Life1", "Mana1", "Armour1", "Str1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut s = Session::new(item, data.bases[0].clone());
        s.toggle_omen(OmenKind::SinistralExaltation, &data);
        let exalt = Orb::new(OrbKind::Exalted, Tier::Normal);
        assert_eq!(
            s.use_orb(exalt, &data, &pool).unwrap_err(),
            "The item has no free prefix slot"
        );
        assert_eq!(s.omens, [OmenKind::SinistralExaltation]);
        let (data, coe, _, item) = omen_setup(&["Str1", "Fire1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut s = Session::new(item, data.bases[0].clone());
        s.toggle_omen(OmenKind::SinistralErasure, &data);
        assert_eq!(
            s.use_orb(Orb::new(OrbKind::Chaos, Tier::Normal), &data, &pool)
                .unwrap_err(),
            "No prefix modifier can be removed"
        );
    }

    #[test]
    fn whittling_with_dextral_erasure_removes_the_lowest_suffix() {
        let (data, coe, d, item) = omen_setup(&["Life1", "Cold1", "Fire1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut dice = Dice::new(9);
        let mut s = Session::new(item, data.bases[0].clone());
        s.toggle_omen(OmenKind::Whittling, &data);
        s.toggle_omen(OmenKind::DextralErasure, &data);
        s.use_orb(Orb::new(OrbKind::Chaos, Tier::Normal), &data, &pool)
            .unwrap();
        // Life1 and Fire1 are both level 1, but Life1 is a prefix.
        assert_eq!(s.pick_candidates(&data), [2]);
        assert!(s.pick_mod(0, &data, &pool).is_err());
        assert_eq!(s.roll_mod(&data, &pool, &mut dice), Some(2));
        s.roll_add(&data, &pool, &d, &mut dice).unwrap();
        let ids = mod_ids(&s);
        assert!(ids.contains(&"Life1") && ids.contains(&"Cold1") && ids.len() == 3);
        // Whittling alone: the lowest of all (a tie: either).
        let (data, coe, _, item) = omen_setup(&["Life1", "Cold1", "Fire1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut s = Session::new(item, data.bases[0].clone());
        s.toggle_omen(OmenKind::Whittling, &data);
        s.use_orb(Orb::new(OrbKind::Chaos, Tier::Normal), &data, &pool)
            .unwrap();
        assert_eq!(s.pick_candidates(&data), [0, 2]);
    }

    #[test]
    fn greater_annulment_removes_two_or_what_is_left() {
        let (data, coe, _, item) = omen_setup(&["Life1", "Str1", "Fire1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut dice = Dice::new(2);
        let mut s = Session::new(item, data.bases[0].clone());
        s.toggle_omen(OmenKind::GreaterAnnulment, &data);
        s.toggle_omen(OmenKind::DextralAnnulment, &data);
        s.use_orb(Orb::new(OrbKind::Annulment, Tier::Normal), &data, &pool)
            .unwrap();
        s.roll_mod(&data, &pool, &mut dice).unwrap();
        assert_eq!(s.ask(), Ask::Remove);
        s.roll_mod(&data, &pool, &mut dice).unwrap();
        assert_eq!((s.ask(), mod_ids(&s)), (Ask::Orb, vec!["Life1"]));
        // One suffix left to take: the second removal finds none.
        let (data, coe, _, item) = omen_setup(&["Life1", "Fire1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut s = Session::new(item, data.bases[0].clone());
        s.toggle_omen(OmenKind::GreaterAnnulment, &data);
        s.toggle_omen(OmenKind::DextralAnnulment, &data);
        s.use_orb(Orb::new(OrbKind::Annulment, Tier::Normal), &data, &pool)
            .unwrap();
        s.pick_mod(1, &data, &pool).unwrap();
        assert_eq!(s.ask(), Ask::Orb);
        assert!(
            s.log[0].ends_with("; nothing left that could be removed"),
            "{}",
            s.log[0]
        );
    }

    #[test]
    fn sinistral_alchemy_fills_the_prefixes_then_adds_a_suffix() {
        let (data, coe, d, mut item) = omen_setup(&[]);
        item.rarity = Rarity::Normal;
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut dice = Dice::new(11);
        let mut s = Session::new(item, data.bases[0].clone());
        s.toggle_omen(OmenKind::SinistralAlchemy, &data);
        s.use_orb(Orb::new(OrbKind::Alchemy, Tier::Normal), &data, &pool)
            .unwrap();
        for _ in 0..4 {
            s.roll_add(&data, &pool, &d, &mut dice).unwrap();
        }
        let affixes: Vec<Affix> = s.item.mods.iter().map(|m| m.affix).collect();
        assert_eq!(
            affixes,
            [Affix::Prefix, Affix::Prefix, Affix::Prefix, Affix::Suffix]
        );
    }

    #[test]
    fn homogenising_exaltation_adds_only_a_mod_sharing_a_tag() {
        let (data, coe, _, item) = omen_setup(&["Life1", "Fire1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut s = Session::new(item, data.bases[0].clone());
        s.toggle_omen(OmenKind::HomogenisingExaltation, &data);
        s.use_orb(Orb::new(OrbKind::Exalted, Tier::Normal), &data, &pool)
            .unwrap();
        let ids: Vec<&str> = s
            .addable(&data, &pool)
            .iter()
            .map(|e| e.m.id.as_str())
            .collect();
        assert_eq!(ids, ["Cold1", "Light1"]);
        // An item whose mods have no tags has nothing to match.
        let (data, coe, _, item) = omen_setup(&["Rarity1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut s = Session::new(item, data.bases[0].clone());
        s.toggle_omen(OmenKind::HomogenisingExaltation, &data);
        assert!(
            s.use_orb(Orb::new(OrbKind::Exalted, Tier::Normal), &data, &pool)
                .is_err()
        );
    }

    fn essence(item: &str, removes: bool, mods: &[&str]) -> (CurrencyDef, CoeEssence) {
        let def = CurrencyDef {
            id: format!("Metadata/Items/Currency/{item}"),
            name: item.into(),
            text: if item.contains("Breach") {
                "Removes a random modifier and augments a Rare item with a new guaranteed Fractured Crafted modifier".into()
            } else {
                String::new()
            },
        };
        let e = CoeEssence {
            item: def.id.clone(),
            removes,
            mods: [(1, mods.iter().map(|m| (*m).to_owned()).collect())].into(),
        };
        (def, e)
    }

    #[test]
    fn a_lesser_essence_makes_a_magic_item_rare_with_its_crafted_mod() {
        let (data, coe, d, mut item) = omen_setup(&["Life1"]);
        item.rarity = Rarity::Magic;
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut dice = Dice::new(4);
        let mut s = Session::new(item, data.bases[0].clone());
        let (def, e) = essence("LesserEssenceOfFire", false, &["Fire1", "Life1"]);
        // Life is on the item already: only Fire is offered.
        assert_eq!(s.essence_mods(&e, &coe, &data).unwrap(), ["Fire1"]);
        s.use_essence(&def, &e, &coe, &data, &pool).unwrap();
        assert_eq!((s.ask(), s.item.rarity), (Ask::Add, Rarity::Rare));
        assert_eq!(s.using().as_deref(), Some("LesserEssenceOfFire"));
        let offered: Vec<&str> = s
            .addable(&data, &pool)
            .iter()
            .map(|e| e.m.id.as_str())
            .collect();
        assert_eq!(offered, ["Fire1"]);
        s.roll_add(&data, &pool, &d, &mut dice).unwrap();
        assert_eq!(s.ask(), Ask::Orb);
        assert_eq!(s.using(), None);
        let fire = s
            .item
            .mods
            .iter()
            .find(|m| m.id.as_deref() == Some("Fire1"))
            .unwrap();
        assert!(fire.crafted && !fire.fractured);
        assert!(
            s.log[0].starts_with("LesserEssenceOfFire: added "),
            "{}",
            s.log[0]
        );
        // One crafted mod at most; and only on a Magic item.
        let (def2, e2) = essence("LesserEssenceOfCold", false, &["Cold1"]);
        assert_eq!(
            s.use_essence(&def2, &e2, &coe, &data, &pool).unwrap_err(),
            "Needs a Magic item"
        );
        let (_, perfect) = essence("PerfectEssenceOfCold", true, &["Cold1"]);
        assert_eq!(
            s.essence_mods(&perfect, &coe, &data).unwrap_err(),
            "The item already has a crafted modifier"
        );
        // Undo takes it back.
        assert!(s.undo());
        assert_eq!((s.item.rarity, s.item.mods.len()), (Rarity::Magic, 1));
        assert!(s.used.is_empty());
        // A class the essence has nothing for.
        let (_, none) = essence("EssenceOfNothing", false, &[]);
        assert!(
            s.essence_mods(&none, &coe, &data)
                .unwrap_err()
                .starts_with("Can't be used on")
        );
    }

    #[test]
    fn a_perfect_essence_removes_from_its_side_when_full_then_adds() {
        let (data, coe, d, item) = omen_setup(&["Life1", "Str1", "Fire1", "Light1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut dice = Dice::new(6);
        let mut s = Session::new(item, data.bases[0].clone());
        let (def, e) = essence("PerfectEssenceOfCold", true, &["Cold1"]);
        s.use_essence(&def, &e, &coe, &data, &pool).unwrap();
        assert_eq!(s.ask(), Ask::Remove);
        // The suffixes are full: one of them goes.
        assert_eq!(s.pick_candidates(&data), [1, 2, 3]);
        assert!(s.pick_mod(0, &data, &pool).is_err());
        s.roll_mod(&data, &pool, &mut dice).unwrap();
        assert_eq!(s.ask(), Ask::Add);
        s.roll_add(&data, &pool, &d, &mut dice).unwrap();
        assert_eq!(s.ask(), Ask::Orb);
        let cold = s
            .item
            .mods
            .iter()
            .find(|m| m.id.as_deref() == Some("Cold1"))
            .unwrap();
        assert!(cold.crafted);
        assert_eq!(s.item.mods.len(), 4);
        // With room on the side, any mod can go.
        let (data, coe, _, item) = omen_setup(&["Life1", "Str1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut s = Session::new(item, data.bases[0].clone());
        s.use_essence(&def, &e, &coe, &data, &pool).unwrap();
        assert_eq!(s.pick_candidates(&data), [0, 1]);
    }

    #[test]
    fn crystallisation_picks_the_removed_side() {
        let (data, coe, _, item) = omen_setup(&["Life1", "Str1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut s = Session::new(item.clone(), data.bases[0].clone());
        let (def, e) = essence("PerfectEssenceOfCold", true, &["Cold1"]);
        s.toggle_omen(OmenKind::SinistralCrystallisation, &data);
        s.toggle_omen(OmenKind::DextralExaltation, &data);
        s.use_essence(&def, &e, &coe, &data, &pool).unwrap();
        assert_eq!(s.pick_candidates(&data), [0], "prefixes only");
        assert_eq!(
            s.omens,
            [OmenKind::DextralExaltation],
            "the Exalted Orb's waits"
        );
        assert!(s.log[0].starts_with("PerfectEssenceOfCold with Omen of SinistralCrystallisation"));
        // The suffixes full and the omen taking a prefix: no room is made.
        let (data, coe, _, item) = omen_setup(&["Life1", "Str1", "Fire1", "Light1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut s = Session::new(item, data.bases[0].clone());
        s.toggle_omen(OmenKind::SinistralCrystallisation, &data);
        assert_eq!(
            s.use_essence(&def, &e, &coe, &data, &pool).unwrap_err(),
            "No prefix modifier can be removed to make room"
        );
        assert_eq!(s.omens, [OmenKind::SinistralCrystallisation]);
    }

    #[test]
    fn a_corrupted_essence_with_two_mods_picks_first_and_breach_fractures() {
        let (data, coe, d, item) = omen_setup(&["Life1", "Str1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut dice = Dice::new(8);
        let mut s = Session::new(item, data.bases[0].clone());
        let (def, e) = essence("CorruptedEssenceAbyss", true, &["Mana1", "Cold1"]);
        s.use_essence(&def, &e, &coe, &data, &pool).unwrap();
        assert_eq!(s.ask(), Ask::Choose);
        let offered: Vec<&str> = s
            .addable(&data, &pool)
            .iter()
            .map(|e| e.m.id.as_str())
            .collect();
        assert_eq!(offered, ["Mana1", "Cold1"]);
        s.add(
            data.mod_by_id("Cold1").unwrap(),
            &data,
            &pool,
            &d,
            &mut dice,
        )
        .unwrap();
        assert_eq!(
            (s.ask(), s.item.mods.len()),
            (Ask::Remove, 2),
            "nothing added yet"
        );
        s.pick_mod(0, &data, &pool).unwrap();
        s.roll_add(&data, &pool, &d, &mut dice).unwrap();
        assert_eq!(mod_ids(&s), ["Str1", "Cold1"]);
        // Essence of the Breach: its mod is fractured too.
        let (data, coe, d, item) = omen_setup(&["Life1", "Str1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut s = Session::new(item, data.bases[0].clone());
        let (def, e) = essence("CorruptedEssenceBreach", true, &["Fire1"]);
        s.use_essence(&def, &e, &coe, &data, &pool).unwrap();
        s.roll_mod(&data, &pool, &mut dice).unwrap();
        s.roll_add(&data, &pool, &d, &mut dice).unwrap();
        let fire = s
            .item
            .mods
            .iter()
            .find(|m| m.id.as_deref() == Some("Fire1"))
            .unwrap();
        assert!(fire.crafted && fire.fractured);
    }

    /// The ring setup with a second tier of strength, and a Bloodforged
    /// suffix of level 65 that rings take from Rithva's vial.
    fn forging() -> (CraftData, CoeData, Descriptions) {
        let (mut data, mut coe, d) = setup();
        for (id, level) in [("Str2", 40), ("Blood1", 65)] {
            let mut m = data.mods[4].clone();
            assert_eq!(m.id, "Str1");
            m.id = id.into();
            m.name = id.into();
            m.level = level;
            if id == "Blood1" {
                m.families = vec!["Blood".into()];
            } else {
                coe.class_mods.get_mut(&1).unwrap().push((id.into(), 50));
            }
            data.mods.push(m);
        }
        coe.class_group.insert(1, 5);
        data.blood = forge::Blood::parse_pob(
            r#"["Blood1"] = { weightKey = { "ring", "default", }, weightVal = { 1, 0 }, modTags = { "conquerors_maraketh_mod" }, }"#,
            ["itemBases[\"Ring1\"] = {\n\ttags = { ring = true, },\n}"],
        );
        (data, coe, d)
    }

    fn material(id: &str) -> (CurrencyDef, Material) {
        let id = format!("Metadata/Items/Currency/ConquerorsReforge{id}");
        let m = Material::from_id(&id).unwrap();
        let name = m.mark.label();
        let text = String::new();
        (CurrencyDef { id, name, text }, m)
    }

    /// A rare ring with these of the setup's modifiers.
    fn rare(data: &CraftData, d: &Descriptions, ids: &[&str]) -> Session {
        let mut s = session(data);
        s.item.rarity = Rarity::Rare;
        for id in ids {
            s.item.add(data.mod_by_id(id).unwrap(), &[], d);
        }
        s
    }

    #[test]
    fn marks_become_fractured_modifiers_of_their_side_at_the_bench() {
        let (data, coe, d) = forging();
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut dice = Dice::new(3);
        let mut s = rare(&data, &d, &["Life1", "Str1", "Fire1"]);
        assert!(!s.can_reforge());
        let (greater, m) = material("Jewellery");
        s.use_material(&greater, m, &data, &coe, &pool).unwrap();
        assert_eq!(s.ask(), Ask::Mark);
        s.mark(1, &data, &pool).unwrap();
        assert_eq!(s.item.mods[1].lines, ["Greater Forgemark"]);
        // A second one: there is no limit to them.
        s.use_material(&greater, m, &data, &coe, &pool).unwrap();
        assert!(s.mark(1, &data, &pool).is_err(), "marked already");
        s.mark(0, &data, &pool).unwrap();
        assert_eq!(s.used, [("Greater Forgemark".to_owned(), 2)]);

        s.start_reforge(&data, &pool).unwrap();
        let ids = |s: &Session| -> Vec<String> {
            s.forge_offers(&data, &pool)
                .iter()
                .map(|e| e.m.id.clone())
                .collect()
        };
        // The marked prefix's place: any prefix, life again too.
        assert_eq!(ids(&s), ["Armour1", "Life1", "Mana1", "Rarity1"]);
        s.roll_forge(&data, &pool, &d, &mut dice).unwrap();
        // The suffix's: level 35 or more leaves out the low strength; fire
        // is on the item.
        assert_eq!(ids(&s), ["Cold1", "Light1", "Str2"]);
        let str2 = data.mod_by_id("Str2").unwrap();
        s.forge(str2, &data, &pool, &d, &mut dice).unwrap();
        assert_eq!(s.ask(), Ask::Orb);
        let fractured: Vec<bool> = s.item.mods.iter().map(|m| m.fractured).collect();
        assert_eq!(fractured, [true, false, true], "fire was never marked");
        // Reforged once: a fractured modifier refuses more marks.
        assert_eq!(
            s.material_refuses(m, &data, &coe, &pool).as_deref(),
            Some("The item already has a fractured modifier")
        );
        assert!(s.undo() && s.can_reforge(), "back to the marks");
    }

    #[test]
    fn a_bloodvial_marks_one_suffix_and_an_upgrade_keeps_its_modifier() {
        let (data, coe, d) = forging();
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut dice = Dice::new(5);
        let mut s = rare(&data, &d, &["Life1", "Str1", "Fire1"]);
        let (rithva, blood) = material("Maraketh");
        s.use_material(&rithva, blood, &data, &coe, &pool).unwrap();
        assert!(s.mark(0, &data, &pool).is_err(), "a prefix");
        s.mark(1, &data, &pool).unwrap();
        assert_eq!(
            s.material_refuses(blood, &data, &coe, &pool).as_deref(),
            Some("The item already has a Bloodmark")
        );
        s.start_reforge(&data, &pool).unwrap();
        assert_eq!(
            s.roll_forge(&data, &pool, &d, &mut dice).as_deref(),
            Some("Blood1")
        );
        assert!(
            s.item
                .mods
                .iter()
                .any(|m| m.fractured && m.name == "Blood1")
        );

        // Sevira's vial isn't for rings, and level 65 is needed.
        let (_, sevira) = material("VampireJewellery");
        let mut s = rare(&data, &d, &["Str1", "Fire1"]);
        assert_eq!(
            s.material_refuses(sevira, &data, &coe, &pool).as_deref(),
            Some("Can't be used on Rings")
        );
        s.item.item_level = 64;
        assert!(s.material_refuses(blood, &data, &coe, &pool).is_some());

        // An Upgrading Forgemark: only what has a higher tier, which it gets.
        s.item.item_level = 35;
        let (oil, up) = material("JewelleryModTier");
        s.use_material(&oil, up, &data, &coe, &pool).unwrap();
        assert!(s.mark(1, &data, &pool).is_err(), "fire has one tier");
        s.mark(0, &data, &pool).unwrap();
        assert_eq!(s.item.mods[0].id.as_deref(), Some("Str1"), "kept");
        s.start_reforge(&data, &pool).unwrap();
        assert_eq!(s.forge_offers(&data, &pool).len(), 1);
        s.roll_forge(&data, &pool, &d, &mut dice).unwrap();
        assert!(
            s.item
                .mods
                .iter()
                .any(|m| m.fractured && m.id.as_deref() == Some("Str2"))
        );
    }
}

#[cfg(test)]
mod corruption_and_desecration {
    use super::*;
    use crate::craft::coe::{BoneSlot, Lich};
    use crate::craft::orbs::Tier;
    use crate::craft::{CurrencyDef, StatRange};

    fn def(id: &str, name: &str) -> CurrencyDef {
        CurrencyDef {
            id: id.into(),
            name: name.into(),
            text: String::new(),
        }
    }

    fn extra(id: &str, affix: Affix, level: u32, family: &str, enchant: bool) -> ModDef {
        ModDef {
            id: id.into(),
            name: id.into(),
            affix,
            level,
            families: vec![family.into()],
            stats: vec![StatRange {
                id: format!("{family}_stat"),
                min: 1,
                max: 3,
            }],
            enchant,
        }
    }

    /// The omen setup with desecrated mods (one Ulaman's), corruption
    /// enchantments (one an Orb of Sacrifice upgrades), the Mark of the
    /// Abyssal Lord, and the ring's class a jewellery one.
    fn setup(ids: &[&str]) -> (CraftData, CoeData, Descriptions, CraftItem) {
        let (mut data, mut coe, d, item) = super::tests::omen_setup(ids);
        data.mods.extend([
            extra("AbyssUlamanPrefix", Affix::Prefix, 1, "Ulaman", false),
            extra("AbyssPlainSuffix", Affix::Suffix, 1, "AbyssSuffix", false),
            extra("AbyssHighPrefix", Affix::Prefix, 60, "AbyssHigh", false),
            extra("CorruptFire", Affix::Prefix, 1, "CorruptFire", true),
            extra("CorruptCold", Affix::Prefix, 1, "CorruptCold", true),
            extra("UpgradeFire", Affix::Prefix, 1, "CorruptFire", true),
            extra("EssenceAbyssSuffix", Affix::Suffix, 1, "AbyssMark", false),
        ]);
        let kinds = [
            (
                "AbyssUlamanPrefix",
                ModKind::Desecrated {
                    lich: Some(Lich::Ulaman),
                },
            ),
            ("AbyssPlainSuffix", ModKind::Desecrated { lich: None }),
            ("AbyssHighPrefix", ModKind::Desecrated { lich: None }),
            ("CorruptFire", ModKind::Corruption),
            ("CorruptCold", ModKind::Corruption),
        ];
        let list = coe.class_mods.get_mut(&1).unwrap();
        for (id, kind) in kinds {
            list.push((id.into(), 100));
            coe.mod_kinds.insert(id.into(), kind);
        }
        coe.class_group.insert(1, 5);
        coe.corruption_upgrades
            .insert("CorruptFire".into(), "UpgradeFire".into());
        (data, coe, d, item)
    }

    const FULL: [&str; 6] = ["Life1", "Mana1", "Armour1", "Str1", "Fire1", "Cold1"];

    fn collarbone() -> (CurrencyDef, Bone) {
        let bone = Bone {
            tier: abyss::BoneTier::Preserved,
            slot: BoneSlot::Collarbone,
        };
        (def(&bone.id(), "Preserved Collarbone"), bone)
    }

    #[test]
    fn a_vaal_orb_replaces_mods_as_chaos_orbs_then_corrupts() {
        let (data, coe, d, item) = setup(&["Life1", "Str1", "Fire1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut s = Session::new(item, data.bases[0].clone());
        let mut dice = Dice::new(9);
        let vaal = Orb::new(OrbKind::Vaal, Tier::Normal);
        // Architect's Orb takes only corrupted items.
        let architect = Orb::new(OrbKind::Architect, Tier::Normal);
        assert_eq!(
            s.item.refuses(architect, &data).as_deref(),
            Some("Needs a corrupted item")
        );
        s.use_orb(vaal, &data, &pool).unwrap();
        assert_eq!(s.ask(), Ask::Outcome);
        let outcomes = s.outcomes();
        assert_eq!(outcomes.len(), 6);
        // A ring holds no socket.
        assert!(
            s.pick_outcome(Outcome::Extra(Extra::Socket), &data, &coe, &pool, &mut dice)
                .is_err()
        );
        s.pick_outcome(Outcome::Reroll(2), &data, &coe, &pool, &mut dice)
            .unwrap();
        for _ in 0..2 {
            assert_eq!(s.ask(), Ask::Remove);
            s.roll_mod(&data, &pool, &mut dice).unwrap();
            assert_eq!(s.ask(), Ask::Add);
            s.roll_add(&data, &pool, &d, &mut dice).unwrap();
        }
        assert_eq!(s.ask(), Ask::Orb);
        assert!(s.item.corrupted);
        assert_eq!(s.item.mods.len(), 3);
        assert!(s.log[0].starts_with("Vaal Orb: 2 modifiers replaced; removed"));
        // Corrupted: no more Vaal Orbs, but Architect's Orb.
        assert!(s.use_orb(vaal, &data, &pool).is_err());
        s.use_orb(architect, &data, &pool).unwrap();
        assert_eq!(s.outcomes().len(), 2);
        s.pick_outcome(Outcome::Enchant, &data, &coe, &pool, &mut dice)
            .unwrap();
        assert_eq!(s.ask(), Ask::Enchant);
        assert_eq!(s.enchants(&data, &coe).len(), 2);
        s.roll_enchant(&data, &coe, &pool, &d, &mut dice).unwrap();
        assert_eq!((s.ask(), s.item.enchants.len()), (Ask::Orb, 1));
        // A second one is of another kind.
        let taken = s.item.enchants[0].id.clone().unwrap();
        assert!(!s.enchants(&data, &coe).iter().any(|e| e.m.id == taken));
        // Undo takes the whole orb back.
        assert!(s.undo());
        assert!(s.item.enchants.is_empty() && s.item.corrupted);
    }

    #[test]
    fn an_omen_of_corruption_always_changes_the_item_and_uniques_scale() {
        let (data, coe, _, mut item) = setup(&[]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        item.rarity = Rarity::Unique;
        item.unique_lines = crate::craft::uniques::parse_pob("[[\nX\nIron Ring\n(10-20)% more\n]]")
            [0]
        .lines
        .iter()
        .map(|l| crate::craft::uniques::Rolled {
            def: l.clone(),
            values: vec![100],
        })
        .collect();
        let mut s = Session::new(item, data.bases[0].clone());
        s.toggle_omen(OmenKind::Corruption, &data);
        s.use_orb(Orb::new(OrbKind::Vaal, Tier::Normal), &data, &pool)
            .unwrap();
        assert!(s.omens.is_empty(), "used up");
        let outcomes: Vec<Outcome> = s.outcomes().into_iter().map(|(o, _)| o).collect();
        assert_eq!(
            outcomes,
            [
                Outcome::Values,
                Outcome::Enchant,
                Outcome::Extra(Extra::Nothing)
            ]
        );
        let mut dice = Dice::new(1);
        s.pick_outcome(Outcome::Values, &data, &coe, &pool, &mut dice)
            .unwrap();
        assert!((78..=122).contains(&s.item.unique_lines[0].values[0]));
        assert!(s.item.corrupted);
    }

    #[test]
    fn a_bone_makes_room_on_a_full_item_then_the_reveal_offers_three() {
        let (data, coe, d, item) = setup(&FULL);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut s = Session::new(item, data.bases[0].clone());
        let mut dice = Dice::new(4);
        let (def, bone) = collarbone();
        // A rib isn't for rings; a gnawed bone takes level 64 at most.
        let rib = Bone {
            tier: abyss::BoneTier::Preserved,
            slot: BoneSlot::Rib,
        };
        assert_eq!(
            s.bone_refuses(rib, &coe).as_deref(),
            Some("Can't be used on Rings")
        );
        let gnawed = Bone {
            tier: abyss::BoneTier::Gnawed,
            ..bone
        };
        assert!(s.bone_refuses(gnawed, &coe).unwrap().contains("64"));
        s.use_bone(&def, bone, &data, &coe, &pool).unwrap();
        assert_eq!(s.ask(), Ask::Remove, "full: a mod goes first");
        let prefix = s
            .pick_candidates(&data)
            .into_iter()
            .find(|&i| s.item.mods[i].affix == Affix::Prefix)
            .unwrap();
        s.pick_mod(prefix, &data, &pool).unwrap();
        // Only the prefix side is free: no side to pick.
        assert_eq!(s.ask(), Ask::Orb);
        let veiled: Vec<&pool::ItemMod> = s.item.mods.iter().filter(|m| m.veil.is_some()).collect();
        assert_eq!(veiled.len(), 1);
        assert_eq!(veiled[0].affix, Affix::Prefix);
        assert!(s.bone_refuses(bone, &coe).unwrap().contains("desecrated"));
        // The reveal: desecrated and the base's own prefixes, none taken.
        assert!(s.can_reveal());
        s.start_reveal(&data, &coe).unwrap();
        assert_eq!(s.ask(), Ask::Reveal);
        let offered: Vec<String> = s
            .reveal_offers(&data)
            .iter()
            .map(|o| o.m.id.clone())
            .collect();
        assert!(offered.contains(&"AbyssUlamanPrefix".to_owned()));
        assert!(offered.contains(&"AbyssHighPrefix".to_owned()));
        assert!(!offered.iter().any(|id| id.contains("Suffix")));
        s.roll_reveal(&data, &mut dice).unwrap();
        assert_eq!(s.reveal_rolls_left(), 0);
        let options = s.reveal_offers(&data);
        assert!(!options.is_empty() && options.len() <= 3);
        assert!(options.iter().any(|o| o.desecrated));
        let pick = options[0].m;
        s.reveal(pick, &data, &pool, &d, &mut dice).unwrap();
        assert_eq!(s.ask(), Ask::Orb);
        let revealed = s
            .item
            .mods
            .iter()
            .find(|m| m.id.as_deref() == Some(pick.id.as_str()))
            .unwrap();
        assert!(revealed.desecrated && revealed.veil.is_none());
        assert!(!s.can_reveal());
        assert!(s.log.last().unwrap().contains("revealed"));
        assert!(!s.used.iter().any(|(n, _)| n.contains("Well")), "free");
    }

    #[test]
    fn necromancy_lords_and_echoes_shape_the_desecration() {
        let (data, coe, _, item) = setup(&["Life1", "Mana1", "Armour1", "Str1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut s = Session::new(item, data.bases[0].clone());
        let mut dice = Dice::new(2);
        let (def, bone) = collarbone();
        s.toggle_omen(OmenKind::SinistralNecromancy, &data);
        s.toggle_omen(OmenKind::Sovereign, &data);
        s.use_bone(&def, bone, &data, &coe, &pool).unwrap();
        // Prefixes are full: a prefix goes.
        assert_eq!(s.ask(), Ask::Remove);
        assert!(
            s.pick_candidates(&data)
                .iter()
                .all(|&i| s.item.mods[i].affix == Affix::Prefix)
        );
        s.roll_mod(&data, &pool, &mut dice).unwrap();
        assert_eq!(s.ask(), Ask::Orb);
        assert!(s.omens.is_empty());
        s.toggle_omen(OmenKind::AbyssalEchoes, &data);
        s.start_reveal(&data, &coe).unwrap();
        assert_eq!(s.reveal_rolls_left(), 2);
        s.roll_reveal(&data, &mut dice).unwrap();
        // The Sovereign's lord is always offered.
        assert!(
            s.reveal_offers(&data)
                .iter()
                .any(|o| o.m.id == "AbyssUlamanPrefix")
        );
        s.roll_reveal(&data, &mut dice).unwrap();
        assert!(s.roll_reveal(&data, &mut dice).is_err());
        assert!(s.reveal_offers(&data).len() <= 6);
        s.roll_reveal_pick(&data, &pool, &Descriptions::new(vec![]), &mut dice)
            .unwrap();
        assert_eq!(s.ask(), Ask::Orb);
    }

    #[test]
    fn a_free_choice_of_side_is_asked() {
        let (data, coe, _, item) = setup(&["Life1", "Str1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut s = Session::new(item, data.bases[0].clone());
        let (def, bone) = collarbone();
        s.use_bone(&def, bone, &data, &coe, &pool).unwrap();
        assert_eq!(s.ask(), Ask::Side);
        s.pick_side(Affix::Suffix, &data, &pool).unwrap();
        assert_eq!(s.ask(), Ask::Orb);
        assert!(
            s.item
                .mods
                .iter()
                .any(|m| m.veil.is_some() && m.affix == Affix::Suffix)
        );
    }

    #[test]
    fn putrefaction_veils_every_slot_and_corrupts() {
        let (data, coe, _, item) = setup(&["Life1", "Str1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut s = Session::new(item, data.bases[0].clone());
        let (def, bone) = collarbone();
        s.toggle_omen(OmenKind::Putrefaction, &data);
        s.use_bone(&def, bone, &data, &coe, &pool).unwrap();
        assert_eq!(s.ask(), Ask::Orb);
        assert_eq!(s.item.mods.len(), 6);
        assert!(s.item.mods.iter().all(|m| m.veil.is_some()));
        assert!(s.item.corrupted);
        // Revealed one at a time, corrupted or not.
        assert!(s.start_reveal(&data, &coe).is_ok());
    }

    #[test]
    fn the_mark_of_the_abyssal_lord_is_what_a_bone_replaces() {
        let (data, coe, _, mut item) = setup(&FULL);
        let d = Descriptions::new(vec![]);
        item.mods.retain(|m| m.id.as_deref() != Some("Cold1"));
        item.add(data.mod_by_id("EssenceAbyssSuffix").unwrap(), &[1], &d);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut s = Session::new(item, data.bases[0].clone());
        let (def, bone) = collarbone();
        s.use_bone(&def, bone, &data, &coe, &pool).unwrap();
        assert_eq!(s.ask(), Ask::Orb, "no removal asked");
        assert!(
            !s.item
                .mods
                .iter()
                .any(|m| m.id.as_deref() == Some("EssenceAbyssSuffix"))
        );
        let veiled = s.item.mods.iter().find(|m| m.veil.is_some()).unwrap();
        assert_eq!(veiled.affix, Affix::Suffix);
        assert_eq!(veiled.veil.unwrap().min_level, 32, "40% of level 80");
    }

    #[test]
    fn an_omen_of_light_removes_only_desecrated_mods() {
        let (data, coe, _, item) = setup(&["Life1", "Str1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut s = Session::new(item, data.bases[0].clone());
        let annul = Orb::new(OrbKind::Annulment, Tier::Normal);
        s.toggle_omen(OmenKind::Light, &data);
        assert_eq!(
            s.use_orb(annul, &data, &pool).unwrap_err(),
            "No desecrated modifier can be removed"
        );
        let (def, bone) = collarbone();
        s.use_bone(&def, bone, &data, &coe, &pool).unwrap();
        s.pick_side(Affix::Prefix, &data, &pool).unwrap();
        s.use_orb(annul, &data, &pool).unwrap();
        let can = s.pick_candidates(&data);
        assert_eq!(can.len(), 1);
        assert!(s.item.mods[can[0]].veil.is_some());
    }

    #[test]
    fn an_orb_of_sacrifice_upgrades_an_enchantment_and_removes_a_mod() {
        let (data, coe, d, item) = setup(&["Life1", "Str1"]);
        let pool = pool_of(&data, &coe, &data.bases[0]);
        let mut s = Session::new(item, data.bases[0].clone());
        let mut dice = Dice::new(3);
        let yaomac = def("Yaomac", "Yaomac's Orb of Sacrifice");
        let kamasa = def("Kamasa", "Kamasa's Orb of Sacrifice");
        assert!(
            s.sacrifice_refuses(BoneSlot::Jawbone, &coe)
                .unwrap()
                .contains("Can't be used")
        );
        assert!(
            s.sacrifice_refuses(BoneSlot::Collarbone, &coe)
                .unwrap()
                .contains("No corruption enchantment")
        );
        s.item.enchants.push(enchant_mod(
            data.mod_by_id("CorruptFire").unwrap(),
            &mut dice,
            &d,
        ));
        s.item.corrupted = true;
        assert!(
            s.use_sacrifice(
                &yaomac,
                BoneSlot::Jawbone,
                &data,
                &coe,
                &pool,
                &d,
                &mut dice
            )
            .is_err()
        );
        s.use_sacrifice(
            &kamasa,
            BoneSlot::Collarbone,
            &data,
            &coe,
            &pool,
            &d,
            &mut dice,
        )
        .unwrap();
        assert_eq!(s.item.enchants[0].id.as_deref(), Some("UpgradeFire"));
        assert_eq!(s.ask(), Ask::Remove);
        s.roll_mod(&data, &pool, &mut dice).unwrap();
        assert_eq!((s.ask(), s.item.mods.len()), (Ask::Orb, 1));
        assert_eq!(s.used, [("Kamasa's Orb of Sacrifice".to_owned(), 1)]);
    }
}
