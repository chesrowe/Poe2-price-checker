//! One crafting session: the item, the orb being used and what it still
//! has to do, and the steps taken (to undo). The window shows it and calls
//! these; everything a click does is here, so it is tested without one.
//!
//! Where the game rolls, the person picks, or asks for a roll: an added
//! mod by Craft of Exile's estimated weights; a removed or fractured mod,
//! and a value in its range, evenly (the game says only "a random
//! modifier"; even odds are the usual assumption, and the window says so).

use super::coe::CoeData;
use super::desc::Descriptions;
use super::orbs::{CraftItem, Orb, OrbKind, Rarity, Step};
use super::pool::{self, Entry};
use super::{BaseDef, CraftData, ModDef};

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
}

#[derive(Debug, Clone)]
pub struct Session {
    pub item: CraftItem,
    pub base: BaseDef,
    /// The orb in use and the steps it still has to do.
    pub orb: Option<Orb>,
    steps: Vec<Step>,
    /// The item before each orb, to undo.
    undo: Vec<CraftItem>,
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
            steps: Vec::new(),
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
            // Done as soon as they come up (`advance`).
            Some(Step::Become(_) | Step::Clear) => Ask::Orb,
        }
    }

    /// Uses `orb`, unless the item refuses it (why, then).
    pub fn use_orb(&mut self, orb: Orb, data: &CraftData, pool: &[Entry]) -> Result<(), String> {
        if self.orb.is_some() {
            return Err("Finish the orb in use first".into());
        }
        if let Some(why) = self.item.refuses(orb, data) {
            return Err(why);
        }
        self.undo.push(self.item.clone());
        self.orb = Some(orb);
        self.steps = orb.steps();
        let name = orb.name();
        match self.used.iter_mut().find(|(n, _)| *n == name) {
            Some((_, count)) => *count += 1,
            None => self.used.push((name.clone(), 1)),
        }
        self.log.push(name);
        self.advance(data, pool);
        Ok(())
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
                Some(_) => return,
                None => {
                    self.orb = None;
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

    /// The mods the current Add step can add.
    pub fn addable<'a>(&self, data: &CraftData, pool: &[Entry<'a>]) -> Vec<Entry<'a>> {
        match self.orb {
            Some(orb) => self.item.addable(pool, data, orb),
            None => Vec::new(),
        }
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
        if self.ask() != Ask::Add {
            return Err("No mod is being added".into());
        }
        if !self.addable(data, pool).iter().any(|e| e.m.id == m.id) {
            return Err(format!("{} can't be added now", m.name));
        }
        let values: Vec<i64> = m.stats.iter().map(|s| dice.roll(s.min, s.max)).collect();
        self.item.add(m, &values, d);
        let added = self
            .item
            .mods
            .iter()
            .find(|x| x.id.as_deref() == Some(m.id.as_str()))
            .map(described)
            .unwrap_or_else(|| m.name.clone());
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
        let choices = self.item.removable();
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

    /// Takes back the last orb (or the one in use).
    pub fn undo(&mut self) -> bool {
        let Some(before) = self.undo.pop() else {
            return false;
        };
        self.item = before;
        self.orb = None;
        self.steps.clear();
        if let Some(name) = self.log.pop() {
            let orb = name.split(':').next().unwrap_or(&name).to_owned();
            if let Some(at) = self.used.iter().position(|(n, _)| *n == orb) {
                self.used[at].1 -= 1;
                if self.used[at].1 == 0 {
                    self.used.remove(at);
                }
            }
        }
        true
    }

    /// Back to the item as it came.
    pub fn reset(&mut self) {
        *self = Session::new(self.start.clone(), self.base.clone());
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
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
    }
}

/// The pool of the session's base, for the window to keep beside it.
pub fn pool_of<'a>(data: &'a CraftData, coe: &CoeData, base: &BaseDef) -> Vec<Entry<'a>> {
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
            },
            data.bases[0].clone(),
        )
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
        assert_eq!(orbs().len(), 19);
    }
}
