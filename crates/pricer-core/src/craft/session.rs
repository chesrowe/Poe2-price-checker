//! One crafting session: the item, the orb being used and what it still
//! has to do, and the steps taken (to undo). The window shows it and calls
//! these; everything a click does is here, so it is tested without one.
//!
//! Where the game rolls, the person picks, or asks for a roll: an added
//! mod by Craft of Exile's estimated weights; a removed or fractured mod,
//! and a value in its range, evenly (the game says only "a random
//! modifier"; even odds are the usual assumption, and the window says so).

use super::coe::{CoeData, CoeEssence};
use super::desc::Descriptions;
use super::omens::{OmenKind, Rule};
use super::orbs::{CraftItem, Orb, OrbKind, Rarity, Step};
use super::pool::{self, Entry};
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
    omens: Vec<OmenKind>,
    used: Vec<(String, u32)>,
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
}

impl Session {
    pub fn new(item: CraftItem, base: BaseDef) -> Session {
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
            // Done as soon as they come up (`advance`).
            Some(Step::Become(_) | Step::Clear) => Ask::Orb,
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
            .filter(|o| o.orb() == Some(orb.kind))
            .collect();
        let rule = Rule::of(&omens);
        if let Some(why) = self.omen_refuses(rule, pool) {
            return Err(why);
        }
        self.undo.push(Before {
            item: self.item.clone(),
            omens: self.omens.clone(),
            used: self.used.clone(),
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
        self.omens.retain(|o| !omens.contains(o));
        let mut names = vec![what];
        names.extend(omens.iter().filter_map(|&o| omen_name(o, data)));
        for name in &names {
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
                .filter(|o| o.orb().is_none())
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
            omens: self.omens.clone(),
            used: self.used.clone(),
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
                }
                Some(_) => return,
                None => {
                    self.orb = None;
                    self.essence = None;
                    self.essence_use = None;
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
    pub fn chance(
        &mut self,
        unique: Option<&str>,
        data: &CraftData,
        pool: &[Entry],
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
        self.omens = before.omens;
        self.used = before.used;
        self.orb = None;
        self.essence = None;
        self.essence_use = None;
        self.rule = Rule::default();
        self.steps.clear();
        self.log.pop();
        true
    }

    /// Back to the item as it came (no omen active).
    pub fn reset(&mut self) {
        *self = Session::new(self.start.clone(), self.base.clone());
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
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
            },
            data.bases[0].clone(),
        )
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
        // Nothing to pick before the orb is used.
        assert!(s.chance(Some("Blackheart"), &data, &pool).is_err());
        s.use_orb(chance, &data, &pool).unwrap();
        assert_eq!(s.ask(), Ask::Chance);
        // Another base's unique isn't an outcome.
        assert!(s.chance(Some("Headhunter"), &data, &pool).is_err());
        s.chance(Some("Blackheart"), &data, &pool).unwrap();
        assert_eq!(s.ask(), Ask::Orb, "the orb is done");
        assert_eq!(
            (s.item.rarity, s.item.unique.as_deref()),
            (Rarity::Unique, Some("Blackheart"))
        );
        assert_eq!(s.log, ["Orb of Chance: became Blackheart"]);
        // A unique takes no more orbs here.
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
        s.chance(None, &data, &pool).unwrap();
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
        assert_eq!(orbs().len(), 20);
    }

    /// The setup with every omen named, the elemental resistances and life
    /// tagged, and a rare ring holding `ids`.
    fn omen_setup(ids: &[&str]) -> (CraftData, CoeData, Descriptions, CraftItem) {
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
}
