//! The rotations kept per build, a rotation, and what PoB is asked for it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::*;
use crate::pob::{CalcBuild, SkillAt};

/// Each build's rotations, by the build file's path (kept in the cache):
/// the one picked (what the window shows, and the support gem list ranks
/// by), and the build's others, by name.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub builds: BTreeMap<String, Rotation>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub others: BTreeMap<String, Vec<Rotation>>,
}

/// The name a rotation is shown by when it has none of its own.
pub const FIRST_NAME: &str = "Rotation";

impl Kept {
    /// The build's rotations' names: the picked one's first, then the
    /// others' in order.
    pub fn names(&self, key: &str) -> Vec<String> {
        let mut out = vec![
            self.builds
                .get(key)
                .map(Rotation::shown_name)
                .unwrap_or_else(|| FIRST_NAME.to_owned()),
        ];
        out.extend(
            self.others
                .get(key)
                .into_iter()
                .flatten()
                .map(Rotation::shown_name),
        );
        out
    }

    /// The build's rotation named `name`, else its picked one (`name`
    /// none, or one the build no longer has: renamed or removed in the
    /// Skill rotation window since it was picked elsewhere). The Next
    /// passives window asks by name (Ches, 2026-12-21: pick the rotation
    /// beside Rank by rather than only in the Skill rotation window), and
    /// falling back keeps it ranking by something rather than failing
    /// over a name that went away; the answer says which one was used.
    pub fn named(&self, key: &str, name: Option<&str>) -> Option<&Rotation> {
        let picked = self.builds.get(key);
        let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) else {
            return picked;
        };
        if picked.is_some_and(|r| r.shown_name() == name) {
            return picked;
        }
        self.others
            .get(key)
            .and_then(|list| list.iter().find(|r| r.shown_name() == name))
            .or(picked)
    }

    /// The build's rotations that have steps, in [`Kept::names`]' order
    /// (the picked one first). For lists that offer each as something to
    /// work out: one without steps has no DPS to aim at.
    pub fn with_steps(&self, key: &str) -> Vec<Rotation> {
        self.builds
            .get(key)
            .into_iter()
            .chain(self.others.get(key).into_iter().flatten())
            .filter(|r| !r.steps.is_empty())
            .cloned()
            .collect()
    }

    /// A name none of the build's rotations has: `base`, else `base 2`...
    pub fn fresh_name(&self, key: &str, base: &str) -> String {
        let names = self.names(key);
        if !names.iter().any(|n| n == base) {
            return base.to_owned();
        }
        (2..)
            .map(|i| format!("{base} {i}"))
            .find(|n| !names.contains(n))
            .unwrap_or_default()
    }

    /// The picked rotation goes to the others; `next` becomes the picked one.
    pub(super) fn put_aside(&mut self, key: &str, next: Rotation) {
        let mut now = self.builds.remove(key).unwrap_or_default();
        if now.name.is_empty() {
            now.name = FIRST_NAME.to_owned();
        }
        self.others.entry(key.to_owned()).or_default().push(now);
        self.builds.insert(key.to_owned(), next);
    }

    /// Picks the build's rotation named `name`: the one picked so far goes
    /// to the others. False if it has none by that name (or it's picked).
    pub fn pick(&mut self, key: &str, name: &str) -> bool {
        let Some(list) = self.others.get_mut(key) else {
            return false;
        };
        let Some(at) = list.iter().position(|r| r.shown_name() == name) else {
            return false;
        };
        let next = list.remove(at);
        self.put_aside(key, next);
        true
    }

    /// A new empty rotation for the build, picked; its name.
    pub fn add(&mut self, key: &str) -> String {
        let name = self.fresh_name(key, FIRST_NAME);
        self.put_aside(
            key,
            Rotation {
                name: name.clone(),
                ..Rotation::default()
            },
        );
        name
    }

    /// `rotation`, sent by someone else ([`Rotation::from_code`]), kept as
    /// one more of the build's and picked; its name (another one if a
    /// rotation here has it already). Nothing kept is ever written over: a
    /// friend's "Bossing" must not replace your own.
    pub fn add_pasted(&mut self, key: &str, mut rotation: Rotation) -> String {
        let base = match rotation.name.trim() {
            "" => FIRST_NAME.to_owned(),
            name => name.to_owned(),
        };
        // A build with nothing kept has no rotation to put aside. `names`
        // still gives it the one shown, empty, which would make the first
        // one pasted "Rotation 2" beside an empty "Rotation".
        if !self.builds.contains_key(key) && self.others.get(key).is_none_or(Vec::is_empty) {
            rotation.name = base;
            self.builds.insert(key.to_owned(), rotation.clone());
        } else {
            rotation.name = self.fresh_name(key, &base);
            self.put_aside(key, rotation.clone());
        }
        rotation.name
    }

    /// Sets how long the fight of the build's rotation `name` lasts
    /// ([`Rotation::fight`], [`Rotation::fight_timed`]), wherever it's
    /// kept, leaving which one is picked alone. False if there's none by
    /// that name.
    pub fn set_fight(&mut self, key: &str, name: &str, fight: FightLength) -> bool {
        let others = self.others.get_mut(key).into_iter().flatten();
        match self
            .builds
            .get_mut(key)
            .into_iter()
            .chain(others)
            .find(|r| r.shown_name() == name)
        {
            Some(r) => {
                r.set_fight_length(fight);
                true
            }
            None => false,
        }
    }

    /// Every rotation of the build's that follows the boss timer, at its
    /// averages ([`Rotation::follow_timer`]); whether any changed.
    pub fn follow_timer(&mut self, key: &str, averages: &crate::boss_times::Averages) -> bool {
        let others = self.others.get_mut(key).into_iter().flatten();
        let mut changed = false;
        for r in self.builds.get_mut(key).into_iter().chain(others) {
            changed |= r.follow_timer(averages);
        }
        changed
    }

    /// The picked rotation goes; the first of the others is picked instead
    /// (none left: nothing is kept for the build).
    pub fn remove_picked(&mut self, key: &str) {
        self.builds.remove(key);
        if let Some(list) = self.others.get_mut(key) {
            if !list.is_empty() {
                let next = list.remove(0);
                self.builds.insert(key.to_owned(), next);
            }
            if list.is_empty() {
                self.others.remove(key);
            }
        }
    }

    /// `rotation` kept as the build's picked one. One with no steps and no
    /// name of its own, and no others beside it, isn't kept at all.
    pub fn set_picked(&mut self, key: &str, rotation: &Rotation) {
        let alone = self.others.get(key).is_none_or(Vec::is_empty);
        if rotation.steps.is_empty() && rotation.name.is_empty() && alone {
            self.builds.remove(key);
        } else {
            self.builds.insert(key.to_owned(), rotation.clone());
        }
    }

    /// Kept rotations from their JSON. A step kept before steps could
    /// spread poison gets its skill's default (Pestilent Volley spreads to
    /// the pack); one kept since says for itself, `null` for none.
    pub fn read(text: &str) -> Option<Kept> {
        let mut v: serde_json::Value = serde_json::from_str(text).ok()?;
        if let Some(builds) = v.get_mut("builds").and_then(|b| b.as_object_mut()) {
            for rotation in builds.values_mut() {
                let Some(steps) = rotation.get_mut("steps").and_then(|s| s.as_array_mut()) else {
                    continue;
                };
                for step in steps.iter_mut().filter_map(|s| s.as_object_mut()) {
                    let spreads = step
                        .get("skill")
                        .and_then(|s| s.as_str())
                        .is_some_and(|s| SPREADS_NECROTIC.contains(&s));
                    if spreads && !step.contains_key("spread") {
                        step.insert("spread".into(), 0.into());
                    }
                }
            }
        }
        serde_json::from_value(v).ok()
    }
}

/// A rotation: its steps, in order, repeated.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rotation {
    /// Its name, among the build's rotations (none: [`FIRST_NAME`]).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub steps: Vec<Step>,
    /// While a step waits for its cooldown: the skill of the step used
    /// meanwhile (none: the last step's).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filler: Option<String>,
    /// While a step waits for its cooldown and the enemy isn't Poisoned:
    /// the skill used instead of [`Rotation::filler`] (none: the filler
    /// whatever the poison). Ches plays it so (2026-12-19): "I exclusively
    /// use Viper's Bite on poisoned enemies, Viper Strike if they aren't"
    /// (Bite only turns poison that is there; without this, the Bite
    /// filler kept biting an enemy whose poisons had run out).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filler_unpoisoned: Option<String>,
    /// Wait out cooldowns, using nothing meanwhile.
    pub wait: bool,
    /// Enemies in the pack (0 or 1: one target).
    #[serde(skip_serializing_if = "is_le_one")]
    pub pack: u32,
    /// Where the pack's enemies stand ([`crate::pack_layout`]); none: the
    /// `pack` enemies on one spot, as every rotation was before the grid
    /// (2026-12-20). Set, it decides the pack's size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<Layout>,
    /// Leave out the skills the steps trigger by themselves (Virulent
    /// Burst, Impaling Blade, Cloud of Vipers: [`trigger_of`]).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_triggers: bool,
    /// How many enemies of the pack Viper's Bite's serpent reaches (0: the
    /// whole pack, as it hits in an area around the bitten enemy; its area
    /// grows by 5% for each enemy it kills there, up to 50%, which only
    /// makes it more likely to reach them all).
    #[serde(skip_serializing_if = "is_zero")]
    pub serpent_targets: u32,
    /// Viper's Bite lures its serpent only when the poison still to come
    /// on the target (Necrotic included, once the Bite has turned it)
    /// reaches 10% of the enemy's Ailment Threshold (the gem's "heavily
    /// Poisoned", by PoB's threshold for the Configuration's enemy). Off
    /// (the default): every Bite on a Poisoned target lures it. Ches
    /// (2026-12-20): in game his serpent comes on every Bite after a Viper
    /// Strike; PoB's threshold is the configured enemy's (a boss by
    /// default), far above the monsters of a pack, and his build sat right
    /// on that line, so a 3% weaker hit halved the pack's DPS in the
    /// optimizer (a respec "worth" +84% that was really under 1%).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub serpent_threshold: bool,
    /// The enemies die: each has [`Rotation::enemy_life`] and drops when
    /// the rotation's damage reaches it, and a fresh pack stands there
    /// once the whole pack is dead (mapping, one pack after another, with
    /// no walk between). Off (the default, and every rotation kept before
    /// 2026-12-20): the enemies never die, as a boss or a training dummy.
    /// Ches asked for it (2026-12-20) to see what Bursting Plague does for
    /// a pack, which only shows when enemies die: its Plague Burst goes
    /// off on a death and can kill the rest.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub kills: bool,
    /// Each enemy's life when they die. None: PoB's normal monster at the
    /// Configuration's enemy level ([`StepNumbers::enemy_life`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enemy_life: Option<f64>,
    /// One enemy of the pack is tougher: it has this many times the
    /// others' life (a rare among the pack, or the boss among its adds).
    /// None (the default, and every rotation kept before 2026-12-21):
    /// all alike. Only counts when the enemies die ([`Rotation::kills`]):
    /// without deaths life changes nothing.
    ///
    /// The tough one is the enemy nearest the player when a pack stands
    /// fresh ([`crate::pack_layout::main_target`]), the one struck first: on
    /// "Boss + adds" the boss. Ches asked (2026-12-21) "to set up a tanky
    /// rare or boss there also, so I can compare the skill rotation DPS on
    /// a pack vs single target": with it, a pack's normal monsters melt
    /// and the rare is left standing alone, which is how a rare pack
    /// plays. A multiple of the others' life rather than a life of its
    /// own, so it follows the life the others are given (PoB's, or
    /// typed): the game's rarity life multipliers aren't in PoB, and
    /// GGG doesn't publish them, so the player picks how tough.
    ///
    /// PoB still works every step out against one kind of enemy
    /// ([`Rotation::enemy`]; map monsters unless one is picked, as
    /// [`Rotation::kills`] asks), so damage "against Rare or Unique
    /// enemies" doesn't count on the tough one alone: it is tougher, not a
    /// different kind of enemy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tough: Option<f64>,
    /// What kind of enemy every step is worked out against. None (the
    /// default, and every rotation kept before 2026-12-22): whatever the
    /// build's Configuration says, or map monsters when the enemies die
    /// ([`Rotation::kills`]).
    ///
    /// Ches asked (2026-12-22), having taken Honed Blade ("50% increased
    /// Damage with Hits against Rare and Unique Enemies"), to see the
    /// passive tree's suggestions for single rare and unique enemies. His
    /// only rotation was a mapping one, whose enemies die, so every such
    /// passive counted for nothing. The choice belongs to the rotation
    /// rather than to the tree or the build's Configuration: a build is
    /// played against both, each with its own rotation, and everything
    /// that ranks by a rotation (Next passives, the tree's Power, the
    /// optimizer, support gems, the Trader) then follows the one picked,
    /// with the build's Configuration left alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enemy: Option<Enemy>,
    /// About how many seconds the boss lives: the damage per second is
    /// then what the rotation deals from the fight's first second to its
    /// end, over its time. None (the default, and every rotation kept
    /// before 2026-12-25): once everything has built up, as on a boss that
    /// lives for minutes.
    ///
    /// Ches's bosses "usually die within 10 seconds", and the long run
    /// overvalues whatever pays late: 7 passives for longer poisons read
    /// +12.8% there and were slower than his own tree in any fight under
    /// 13 s, most of the added poison still to come when the boss was
    /// dead. It's the rotation's, as the kind of enemy is, so everything
    /// that ranks by a rotation follows it. Damage over a set time rather
    /// than the time to a set life: nobody knows their bosses' life, but
    /// anyone can say how long they last.
    ///
    /// No part of it when the enemies die ([`Rotation::kills`]): each
    /// fresh pack is fought from the start there already.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fight: Option<f64>,
    /// The fight lasts as long as the player's own bosses do, by the boss
    /// timer ([`crate::boss_times`]): [`Rotation::follow_timer`] keeps
    /// [`Rotation::fight`] at their average, so everything that reads the
    /// length needs to know nothing of the timer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fight_timed: bool,
    /// The traps set before the boss wakes ([`Opener`] says why it's apart
    /// from the steps). None (the default, and every rotation kept before
    /// 2026-12-26): none are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opener: Option<Opener>,
}

/// The least and the most seconds [`Rotation::fight`] can be: under the
/// least hardly one use lands, and by the most the damage is within a few
/// percent of the long run's.
pub const FIGHT_RANGE: (f64, f64) = (3.0, 120.0);

/// What [`Rotation::fight`] starts at when it's turned on: a guess, to
/// change (Ches's own bosses' time).
pub const FIGHT_START: f64 = 10.0;

/// How long the player's bosses last ([`Rotation::fight`]), and whether
/// that is the boss timer's average ([`Rotation::fight_timed`]). One value,
/// since every place that sets the one has to say the other.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FightLength {
    pub seconds: Option<f64>,
    pub timed: bool,
}

impl FightLength {
    /// The timer's `average`, as a rotation takes it: whole seconds, within
    /// what a fight can be.
    pub fn of(average: &crate::boss_times::Average) -> FightLength {
        FightLength {
            seconds: Some(average.seconds.round().clamp(FIGHT_RANGE.0, FIGHT_RANGE.1)),
            timed: true,
        }
    }
}

/// The kinds of enemy a rotation can be worked out against
/// ([`Rotation::enemy`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Enemy {
    /// A map's normal monster.
    Normal,
    /// A rare: a normal monster's resistances and armour in PoB (it has
    /// no numbers of its own for rares), but one "against Rare or Unique
    /// Enemies" counts on.
    Rare,
    /// A unique: PoB's "Standard Boss" (campaign and map bosses), at the
    /// character's own level, with 30% elemental resistances.
    Boss,
    /// PoB's "Guardian/Pinnacle Boss": level 82 whatever the character's,
    /// 50% elemental resistances, more armour. It's also what PoB takes
    /// when nothing is picked in the Configuration, which undersells a
    /// character still levelling: hence [`Enemy::Boss`] beside it.
    Pinnacle,
}

impl Enemy {
    pub const ALL: [Enemy; 4] = [Enemy::Normal, Enemy::Rare, Enemy::Boss, Enemy::Pinnacle];

    /// How the Skill rotation window names it.
    pub fn label(self) -> &'static str {
        match self {
            Enemy::Normal => "Normal monster",
            Enemy::Rare => "Rare monster",
            Enemy::Boss => "Boss (unique)",
            Enemy::Pinnacle => "Pinnacle boss",
        }
    }

    /// Its name on the command line (and in the kept file).
    pub fn parse(s: &str) -> Option<Enemy> {
        match s.trim().to_ascii_lowercase().as_str() {
            "normal" => Some(Enemy::Normal),
            "rare" => Some(Enemy::Rare),
            "boss" | "unique" => Some(Enemy::Boss),
            "pinnacle" => Some(Enemy::Pinnacle),
            _ => None,
        }
    }

    /// PoB's settings for it. Each kind says both what it is and what it
    /// isn't, so nothing ticked in the build's Configuration leaks in.
    fn settings(self) -> [(&'static str, serde_json::Value); 3] {
        let boss = match self {
            Enemy::Normal | Enemy::Rare => "None",
            Enemy::Boss => "Boss",
            Enemy::Pinnacle => "Pinnacle",
        };
        let special = self != Enemy::Normal;
        [
            (ENEMY_IS_BOSS, boss.into()),
            (ENEMY_IS_RARE, special.into()),
            (RARES_NEARBY, u32::from(special).into()),
        ]
    }
}

pub(super) fn is_zero(n: &u32) -> bool {
    *n == 0
}

pub(super) fn is_le_one(n: &u32) -> bool {
    *n <= 1
}

/// What the helper is sent for one step: where the skill is and the
/// settings of each variant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StepAsk {
    pub group: u32,
    pub active: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<u32>,
    pub variants: Vec<Settings>,
}

impl Rotation {
    /// Its name, or [`FIRST_NAME`].
    pub fn shown_name(&self) -> String {
        if self.name.trim().is_empty() {
            FIRST_NAME.to_owned()
        } else {
            self.name.clone()
        }
    }

    /// The life the rotation gives its enemies, when they die and it
    /// gives one (none: PoB's, from its answer).
    pub fn life_given(&self) -> Option<f64> {
        self.enemy_life
            .filter(|l| self.kills && l.is_finite() && *l > 0.0)
    }

    /// How long the fight lasts ([`Rotation::fight`]), when the enemies
    /// don't die and it's given a length.
    pub fn fight_given(&self) -> Option<f64> {
        self.fight
            .filter(|s| !self.kills && s.is_finite())
            .map(|s| s.clamp(FIGHT_RANGE.0, FIGHT_RANGE.1))
    }

    /// The fight's length and whose it is, as the window sets them.
    pub fn fight_length(&self) -> FightLength {
        FightLength {
            seconds: self.fight,
            timed: self.fight_timed,
        }
    }

    pub fn set_fight_length(&mut self, length: FightLength) {
        self.fight = length.seconds;
        self.fight_timed = length.timed;
    }

    /// Which of the boss timer's averages is this rotation's: the pinnacle
    /// bosses' only for one set to fight them.
    pub fn boss_kind(&self) -> crate::boss_times::Kind {
        match self.enemy {
            Some(Enemy::Pinnacle) => crate::boss_times::Kind::Pinnacle,
            _ => crate::boss_times::Kind::Map,
        }
    }

    /// Takes the boss timer's average as the fight's length, when it
    /// follows it; whether the length changed.
    ///
    /// Not at every kill: each change has PoB work everything out again,
    /// and makes a long search one for another fight. So the length is a
    /// whole number of seconds, and moves only once the average is a
    /// second or more away from it.
    pub fn follow_timer(&mut self, averages: &crate::boss_times::Averages) -> bool {
        let Some(average) = averages.of(self.boss_kind()).filter(|a| a.enough()) else {
            return false;
        };
        if !self.fight_timed || self.kills {
            return false;
        }
        let now = FightLength::of(&average);
        // (`now` too: an average outside the range is never near.)
        let near = |f: f64| Some(f) == now.seconds || (f - average.seconds).abs() < 1.0;
        if self.fight.is_some_and(near) {
            return false;
        }
        self.set_fight_length(now);
        true
    }

    /// How many times the others' life the tough enemy has
    /// ([`Rotation::tough`]), when the enemies die and one is tougher
    /// (more than 1 times: 1 is no different).
    pub fn tough_given(&self) -> Option<f64> {
        self.tough
            .filter(|t| self.kills && t.is_finite() && *t > 1.0)
    }

    /// Enemies in the pack, at least 1.
    pub fn pack(&self) -> u32 {
        match self.layout {
            Some(l) => (l.count() as u32).clamp(1, PACK_MAX),
            None => self.pack.clamp(1, PACK_MAX),
        }
    }

    /// Where the enemies stand: the layout picked, or for a rotation
    /// without one (kept before the grid, or set by pack size alone) its
    /// pack on one spot, so its numbers stay as they were.
    pub fn layout(&self) -> Layout {
        self.layout.unwrap_or_else(|| Layout::from_pack(self.pack))
    }

    /// The step used while another waits for its cooldown, as its own
    /// step: the named step's skill (none: the last step's), used once at
    /// a time, never Ambushing, leaving no conditions of its own (a filler
    /// Shroud would make every next step Ambush). What the skill does on
    /// every use stays: Viper's Bite still turns poisons Necrotic and
    /// Pestilent Volley still leaves its gas (the filler dropped the
    /// spread until the skill rotation audit, 2026-12-18, so a Volley
    /// filler spread nothing). None if told to wait.
    pub fn filler_step(&self) -> Option<Step> {
        if self.wait {
            return None;
        }
        let at = match &self.filler {
            Some(name) => self.steps.iter().position(|s| s.skill == *name),
            None => self.steps.iter().rposition(|s| !s.free),
        }?;
        self.filler_from(at)
    }

    /// The filler used while the enemy isn't Poisoned, as its own step
    /// (as [`Rotation::filler_step`]); none if unset, told to wait, or the
    /// same skill as the filler.
    pub fn filler_unpoisoned_step(&self) -> Option<Step> {
        let name = self.filler_unpoisoned.as_ref()?;
        let filler = self.filler_step()?;
        if filler.skill == *name {
            return None;
        }
        let at = self.steps.iter().position(|s| s.skill == *name)?;
        self.filler_from(at)
    }

    /// Clears a filler no step uses any more (its step was removed, or
    /// given another skill): the last step's skill fills then. Left named,
    /// it would be nothing to use, so the rotation would wait while the
    /// window said it didn't.
    pub fn forget_gone_fillers(&mut self) {
        let steps = &self.steps;
        let gone = |name: &String| !steps.iter().any(|s| s.skill == *name);
        self.filler.take_if(|n| gone(n));
        self.filler_unpoisoned.take_if(|n| gone(n));
    }

    /// Step `at` as a filler.
    pub(super) fn filler_from(&self, at: usize) -> Option<Step> {
        let mut filler = Step {
            times: 1,
            ambush: false,
            free: false,
            effects: Vec::new(),
            ..self.steps[at].clone()
        };
        // "Never Ambushing" holds for a step whose own settings tick it too.
        filler.settings.remove(AMBUSHING);
        Some(filler)
    }

    /// The distance of the first step `which` picks: what a skill that
    /// step sets off is worked out at. The first, as a set-off skill is one
    /// step however many set it off; the same skill used from two distances
    /// in one rotation is rare, and its own steps still have their own.
    fn distance_of(&self, which: impl Fn(&Step) -> bool) -> Option<f64> {
        self.steps
            .iter()
            .find(|s| which(s))
            .and_then(|s| s.distance)
    }

    /// The steps PoB works out: the rotation's, then the filler's (its
    /// place in the list, if any), then the one used instead while the
    /// enemy isn't Poisoned (it comes right after the filler's).
    pub fn played(&self) -> (Vec<Step>, Option<usize>) {
        let mut steps = self.steps.clone();
        let filler = self.filler_step().map(|f| {
            steps.push(f);
            steps.len() - 1
        });
        if let Some(u) = self.filler_unpoisoned_step() {
            steps.push(u);
        }
        (steps, filler)
    }

    /// [`Rotation::played`], then the skills of the build that the steps
    /// trigger by themselves ([`trigger_of`]): each one whose socket
    /// group has a step's skill, unless a step uses it already (or the
    /// rotation leaves them out).
    pub fn played_with(&self, build: &CalcBuild) -> Played {
        let (mut steps, filler) = self.played();
        let filler_unpoisoned = filler.filter(|&f| f + 1 < steps.len()).map(|f| f + 1);
        let mut triggered = Vec::new();
        if !self.no_triggers {
            for s in &build.skills {
                let Some(kind) = trigger_of(&s.name) else {
                    continue;
                };
                if self.steps.iter().any(|x| x.skill == s.name) {
                    continue;
                }
                let by: Vec<String> = build
                    .skills
                    .iter()
                    .filter(|o| o.at.group == s.at.group && o.at != s.at)
                    .filter(|o| trigger_of(&o.name).is_none())
                    // Only a warcry Empowers attacks to trigger its
                    // shockwave: PoB gives other skills the same name.
                    .filter(|o| {
                        !matches!(kind, TriggerKind::AfterWarcry { .. }) || o.name == INTIMIDATE
                    })
                    .filter(|o| self.steps.iter().any(|x| x.skill == o.name))
                    .map(|o| o.name.clone())
                    .collect();
                if by.is_empty()
                    || triggered
                        .iter()
                        .any(|t: &Triggered| steps[t.step].skill == s.name)
                {
                    continue;
                }
                // Virulent Burst "explodes in an area" (1.5 m) around the
                // enemy an Empowered attack hits, poisoning everything it
                // hits: the whole pack, as the serpent. Until 2026-12-19 it
                // reached one enemy, so a pack of 10 got barely more of its
                // poison than one target (found on Ches's PC).
                // Plague Burst too: it "deals Physical damage around" the
                // enemy that died (1.8 m, up to twice the area at full
                // Plague), and a pack stands close.
                let targets = match kind {
                    TriggerKind::AfterAmbush { .. }
                    | TriggerKind::AfterWarcry { .. }
                    | TriggerKind::OnDeath => 0,
                    _ => 1,
                };
                let mut settings = Settings::new();
                if let (TriggerKind::OnDeath, Some(life)) = (&kind, self.life_given()) {
                    settings.insert(
                        PLAGUE_STORED.to_owned(),
                        serde_json::json!((PLAGUE_CAP * life).round().max(1.0)),
                    );
                }
                steps.push(Step {
                    skill: s.name.clone(),
                    free: true,
                    targets,
                    // You stand where the skill that set it off was used.
                    distance: self.distance_of(|x| by.contains(&x.skill)),
                    settings,
                    ..Step::default()
                });
                triggered.push(Triggered {
                    step: steps.len() - 1,
                    by,
                    kind,
                });
            }
        }
        if !self.no_triggers {
            // Viper's Bite's serpent: its own part of the skill, used by
            // itself when a Bite stabs a heavily Poisoned target
            // (TriggerKind::Serpent).
            // PoB has the part but nothing in PoB uses it, so a rotation
            // without it had Viper's Bite only turning poison, and Viper
            // Strike alone beat every Bite rotation, where Ches finds the
            // opposite in game (2026-12-19).
            for (skill, part) in SERPENT_PARTS {
                let lures = self
                    .steps
                    .iter()
                    .any(|s| s.skill == *skill && s.necrotic && s.part != Some(*part));
                let own = self
                    .steps
                    .iter()
                    .any(|s| s.skill == *skill && s.part == Some(*part));
                if !lures || own || build.skill_named(skill).is_none() {
                    continue;
                }
                steps.push(Step {
                    skill: (*skill).to_owned(),
                    part: Some(*part),
                    free: true,
                    targets: self.serpent_targets,
                    distance: self.distance_of(|x| x.skill == *skill && x.necrotic),
                    ..Step::default()
                });
                triggered.push(Triggered {
                    step: steps.len() - 1,
                    by: vec![(*skill).to_owned()],
                    kind: TriggerKind::Serpent {
                        hits: SERPENT_HITS,
                        threshold: self.serpent_threshold,
                    },
                });
            }
        }
        // The other parts of a step's own hit (Gladiator's Prowess's
        // explosion, Cyclone's blood waves): left out when a step of the
        // rotation is that part already (added by hand).
        if !self.no_triggers {
            for (skill, part, kind) in OWN_PARTS {
                let used = |at: Option<u32>| {
                    self.steps
                        .iter()
                        .find(|s| s.skill == *skill && s.part.unwrap_or(1) == at.unwrap_or(1))
                };
                let Some(own) = used(None) else {
                    continue;
                };
                if used(Some(*part)).is_some() || build.skill_named(skill).is_none() {
                    continue;
                }
                steps.push(Step {
                    skill: (*skill).to_owned(),
                    part: Some(*part),
                    free: true,
                    // On a layout its own radius decides.
                    targets: own.targets,
                    distance: own.distance,
                    ..Step::default()
                });
                triggered.push(Triggered {
                    step: steps.len() - 1,
                    by: vec![(*skill).to_owned()],
                    kind: kind.clone(),
                });
            }
        }
        // The traps set before the boss wakes: `free`, as their throwing
        // is over when the fight begins (and so is the swap to their weapon
        // set). One the build no longer has is left out rather than failing
        // the whole rotation: the steps don't need it, and the optimizer
        // tries builds without it.
        //
        // The steps are in the list's order whatever order they're thrown
        // in: PoB's answers are kept by step, and the same ones then serve
        // for every order compared ([`Rotation::openers_by_first`]).
        let mut at = Vec::new();
        let given = self.opener_given();
        for skill in THROWN_TRAPS {
            let count = given.map_or(0, |o| o.count(skill));
            if count == 0 || build.skill_named(skill).is_none() {
                continue;
            }
            steps.push(Step {
                skill: (*skill).to_owned(),
                free: true,
                ..Step::default()
            });
            at.push((*skill, steps.len() - 1));
        }
        let counts: Vec<(usize, u32)> = given
            .iter()
            .flat_map(|o| &o.traps)
            .filter_map(|t| {
                let (_, step) = at.iter().find(|(skill, _)| *skill == t.skill)?;
                Some((*step, t.count))
            })
            .collect();
        // Enemies that die are a map's packs, not a boss: PoB works every
        // step out against a non-boss enemy (its "Is the enemy a Boss?"
        // left unset is a Pinnacle boss: more resistance, less damage
        // taken). Found on Ches's build (2026-12-20): his pack of 5 took
        // 8.31 s against PoB's default, 2.91 s against map monsters. A
        // step that sets it itself keeps its own.
        // A kind of enemy picked for the rotation wins over that guess: a
        // rare or a boss can die too.
        if let Some(enemy) = self.enemy {
            for step in &mut steps {
                for (setting, value) in enemy.settings() {
                    step.settings.entry(setting.to_owned()).or_insert(value);
                }
            }
        } else if self.kills {
            for step in &mut steps {
                step.settings
                    .entry(ENEMY_IS_BOSS.to_owned())
                    .or_insert_with(|| serde_json::json!("None"));
            }
        }
        Played {
            steps,
            filler,
            filler_unpoisoned,
            triggered,
            opener: in_turn(&counts),
        }
    }

    /// The helper's request for each step, the skills found by name in
    /// the build; an error names a skill the build doesn't have.
    pub fn asks(&self, build: &CalcBuild) -> Result<Vec<StepAsk>, String> {
        self.asks_for(build, |_, step| step.variants())
    }

    /// The helper's request for the settings the last play-out was
    /// missing ([`RotationResult::missing`]); steps with none ask nothing.
    pub fn more_asks(
        &self,
        build: &CalcBuild,
        missing: &[(usize, Settings)],
    ) -> Result<Vec<StepAsk>, String> {
        self.asks_for(build, |i, _| {
            missing
                .iter()
                .filter(|(at, _)| *at == i)
                .map(|(_, s)| s.clone())
                .collect()
        })
    }

    pub(super) fn asks_for(
        &self,
        build: &CalcBuild,
        variants: impl Fn(usize, &Step) -> Vec<Settings>,
    ) -> Result<Vec<StepAsk>, String> {
        self.played_with(build)
            .steps
            .iter()
            .enumerate()
            .map(|(i, step)| {
                let at: SkillAt = build
                    .skill_named(&step.skill)
                    .ok_or_else(|| format!("the build has no skill {:?}", step.skill))?;
                // A skill with a serpent part is worked out as its strike
                // (part 1) unless the step names a part: the build's own
                // pick in PoB may be the serpent, which would count the
                // serpent's hit and poison as every Bite's.
                let part = step.part.or_else(|| {
                    (SERPENT_PARTS.iter().any(|(s, _)| *s == step.skill)
                        || OWN_PARTS.iter().any(|(s, _, _)| *s == step.skill))
                    .then_some(1)
                });
                Ok(StepAsk {
                    group: at.group,
                    active: at.active,
                    part,
                    variants: variants(i, step),
                })
            })
            .collect()
    }
}
