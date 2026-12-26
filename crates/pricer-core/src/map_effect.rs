//! What a waystone's mods do to the character: "in this map, the biggest
//! physical hit you survive goes from 6,233 to 4,870".
//!
//! Ches's ask (2026-12-26): "take those modifiers and sort of like give the
//! player an idea of what it's going to do to affect their stats". He runs
//! even very juiced maps, and nobody outside GGG knows what a given monster
//! hits for, so this never says "run it" or "don't": it compares the
//! character in this map with the same character in a map without mods, and
//! says plainly which mods it has no number for.
//!
//! The work is split so that all of the game's rules are here, tested without
//! Path of Building:
//!
//! 1. [`Asked::new`] reads each mod into [`Knobs`], what PoB is to change.
//! 2. The helper (driver.lua's `map_effect`) works the build out once per set
//!    of knobs: a plain map, every mod at once, each mod alone. Each mod alone
//!    is what tells the few that hurt this character from the ones that only
//!    sound bad: an overcapped character shrugs penetration off no better than
//!    another, but one with little evasion won't notice accuracy.
//! 3. [`MapEffect::new`] puts the answers into words and numbers.
//!
//! What a "hit you survive" is: the size of a monster's hit in a plain map,
//! before any of the map's mods. So with "30% increased Monster Damage" it
//! falls by 23% though the character hasn't changed: the hit that lands for
//! 100 in a plain map lands for 130 here.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::item::ParsedItem;
use crate::pob::{CalcBuild, dps_number};
use crate::waystone::Check;

/// PoB's damage types, in the order [`Numbers::hits`] has them.
pub const TYPES: [&str; 5] = ["Physical", "Fire", "Cold", "Lightning", "Chaos"];

/// One modifier for PoB's own lists: the character's, or the enemy's.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PobMod {
    pub enemy: bool,
    pub name: &'static str,
    /// PoB's kinds: `BASE` adds, `INC` is increased, `MORE` is more.
    pub kind: &'static str,
    pub value: f64,
}

/// What one run changes in PoB.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Knobs {
    pub mods: Vec<PobMod>,
    /// "Monsters deal #% of Damage as Extra Fire", by PoB's type. Not a
    /// [`PobMod`]: PoB's enemy gains extra damage only from its physical part.
    pub extra: BTreeMap<&'static str, f64>,
    /// Penetration of elemental resistances, by type. PoB reads the enemy's
    /// from its Configuration options, not from mods.
    pub pen: BTreeMap<&'static str, f64>,
    /// How many times as much life the monsters have (1: as usual). Used
    /// here, not by PoB: its damage numbers don't depend on the enemy's life.
    #[serde(skip)]
    pub tougher: Tougher,
}

/// A multiple of the monsters' usual life.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tougher(pub f64);

impl Default for Tougher {
    fn default() -> Self {
        Tougher(1.0)
    }
}

impl Knobs {
    fn is_empty(&self) -> bool {
        *self == Knobs::default()
    }

    /// Whether PoB has anything to work out for it.
    fn for_pob(&self) -> bool {
        !self.mods.is_empty() || !self.extra.is_empty() || !self.pen.is_empty()
    }

    fn add(&mut self, other: &Knobs) {
        self.mods.extend(other.mods.iter().cloned());
        for (t, v) in &other.extra {
            *self.extra.entry(t).or_default() += v;
        }
        for (t, v) in &other.pen {
            *self.pen.entry(t).or_default() += v;
        }
        self.tougher.0 *= other.tougher.0;
    }

    fn player(mut self, name: &'static str, kind: &'static str, value: f64) -> Self {
        self.mods.push(PobMod {
            enemy: false,
            name,
            kind,
            value,
        });
        self
    }

    fn enemy(mut self, name: &'static str, kind: &'static str, value: f64) -> Self {
        self.mods.push(PobMod {
            enemy: true,
            name,
            kind,
            value,
        });
        self
    }
}

/// PoB's numbers for one run. None: PoB has none (or "without end", which
/// JSON can't carry: a damage type that can't hurt the character).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Numbers {
    /// The biggest hit survived, by [`TYPES`], without the extra damage of
    /// [`Knobs::extra`] (added in [`survived`]).
    pub hits: BTreeMap<String, f64>,
    /// PoB's Effective Hit Pool, told in a plain map's hits.
    pub ehp: Option<f64>,
    pub life_regen: Option<f64>,
    pub life_leech: Option<f64>,
    pub es_recharge: Option<f64>,
    pub dps: Option<f64>,
    /// The share of hits that crit, in percent.
    pub crit: Option<f64>,
    pub armour: Option<f64>,
    /// Resistance past its maximum, by element.
    pub over_cap: BTreeMap<String, f64>,
    /// The chance to avoid curses, in percent.
    pub curse_avoid: Option<f64>,
}

/// The helper's answer: a [`Numbers`] for each of [`Asked::runs`], in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub runs: Vec<Numbers>,
    #[serde(flatten)]
    pub build: CalcBuild,
}

/// What can only be said in words, or needs the character's numbers.
#[derive(Debug, Clone, PartialEq)]
enum Note {
    Text(String),
    /// Curses: how strong the map's are isn't on the waystone or anywhere
    /// GGG publishes, so they get no number.
    Curse(&'static str),
    ElementalWeakness,
    ArmourBreak,
}

/// One mod, read.
#[derive(Debug, Clone, Default, PartialEq)]
struct Reading {
    knobs: Knobs,
    notes: Vec<Note>,
}

/// A waystone's mods, read, and what to ask PoB about them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Asked {
    /// As [`Check::rows`].
    rows: Vec<Reading>,
    /// The "Monster Effectiveness: +45%" property.
    effectiveness: Option<f64>,
    all: Knobs,
    /// Which run each row is, if any.
    row_runs: Vec<Option<usize>>,
    armour_run: Option<usize>,
    /// The first: a map without mods. The second: every mod at once.
    pub runs: Vec<Knobs>,
}

impl Asked {
    pub fn new(item: &ParsedItem, check: &Check) -> Asked {
        let rows: Vec<Reading> = check
            .rows
            .iter()
            .map(|row| {
                let mut reading = Reading::default();
                for (template, line) in row.templates.iter().zip(row.text.split(" / ")) {
                    let values: Vec<f64> = crate::numbers::numbers(line)
                        .iter()
                        .map(|n| n.value)
                        .collect();
                    let one = read(template, &values);
                    reading.knobs.add(&one.knobs);
                    reading.notes.extend(one.notes);
                }
                reading
            })
            .collect();
        let effectiveness = effectiveness(&item.copied);
        let mut all = Knobs::default();
        for r in &rows {
            all.add(&r.knobs);
        }
        // "For every 2% increased Effectiveness, Monsters gain 2% more
        // Toughness" (poe2db and vaal.tools, read 2026-12-26). Neither says
        // it adds damage, so none is counted.
        all.tougher.0 *= 1.0 + effectiveness.unwrap_or(0.0) / 100.0;
        let mut runs = vec![Knobs::default(), all.clone()];
        let row_runs = rows
            .iter()
            .map(|r| {
                r.knobs.for_pob().then(|| {
                    runs.push(r.knobs.clone());
                    runs.len() - 1
                })
            })
            .collect();
        // Armour broken whole is the worst that mod comes to, not how a
        // fight starts, so it is a run of its own and not in the total.
        let armour_run = rows
            .iter()
            .any(|r| r.notes.contains(&Note::ArmourBreak))
            .then(|| {
                runs.push(Knobs::default().player("Armour", "MORE", -100.0));
                runs.len() - 1
            });
        Asked {
            rows,
            effectiveness,
            all,
            row_runs,
            armour_run,
            runs,
        }
    }

    /// Whether any mod is of a kind that says something to the character
    /// (a waystone without mods, or with only loot on it, has nothing).
    pub fn is_empty(&self) -> bool {
        self.effectiveness.is_none()
            && self
                .rows
                .iter()
                .all(|r| r.knobs.is_empty() && r.notes.is_empty())
    }
}

/// The waystone's "Monster Effectiveness: +45% (augmented)".
fn effectiveness(copied: &str) -> Option<f64> {
    copied.lines().find_map(|l| {
        let rest = l.trim().strip_prefix("Monster Effectiveness:")?;
        crate::numbers::numbers(rest).first().map(|n| n.value)
    })
}

/// What a mod line (its template, `#` for each number) does.
///
/// Every threatening line `stats.ndjson` has for waystones is here, or falls
/// to the last arm; lines about loot and more monsters say nothing.
fn read(template: &str, values: &[f64]) -> Reading {
    let v = values.first().copied().unwrap_or(0.0);
    let k = Knobs::default;
    let knobs = |knobs: Knobs| Reading {
        knobs,
        notes: Vec::new(),
    };
    let note = |text: String| Reading {
        knobs: Knobs::default(),
        notes: vec![Note::Text(text)],
    };
    let only = |n: Note| Reading {
        knobs: Knobs::default(),
        notes: vec![n],
    };
    let extra = |t: &'static str| {
        knobs(Knobs {
            extra: BTreeMap::from([(t, v)]),
            ..Knobs::default()
        })
    };
    let pen = |types: &[&'static str]| {
        knobs(Knobs {
            pen: types.iter().map(|t| (*t, v)).collect(),
            ..Knobs::default()
        })
    };
    let tougher = |times: f64| {
        knobs(Knobs {
            tougher: Tougher(times),
            ..Knobs::default()
        })
    };
    // The monsters' own "increased damage" (a rare's mods) would add up with
    // the map's and make it count for a little less; a plain monster is
    // assumed, as everywhere here.
    match template {
        "#% increased Monster Damage" => knobs(k().enemy("Damage", "INC", v)),
        "Monsters deal #% of Damage as Extra Fire" => extra("Fire"),
        "Monsters deal #% of Damage as Extra Cold" => extra("Cold"),
        "Monsters deal #% of Damage as Extra Lightning" => extra("Lightning"),
        "Monsters deal #% of Damage as Extra Chaos" => extra("Chaos"),
        "Monster Damage Penetrates #% Elemental Resistances" => pen(&["Fire", "Cold", "Lightning"]),
        "Monster Damage penetrates #% of Fire Resistance" => pen(&["Fire"]),
        "Monster Damage penetrates #% of Cold Resistance" => pen(&["Cold"]),
        "Monster Damage penetrates #% of Lightning Resistance" => pen(&["Lightning"]),
        "Monsters have #% increased Critical Hit Chance" => {
            knobs(k().enemy("CritChance", "INC", v))
        }
        "#% to Monster Critical Damage Bonus" | "Monsters have #% Critical Damage Bonus" => {
            knobs(k().enemy("CritMultiplier", "BASE", v))
        }
        "Monsters have #% increased Accuracy Rating" => knobs(k().enemy("Accuracy", "INC", v)),
        "#% maximum Player Resistances" => knobs(
            k().player("ElementalResistMax", "BASE", v)
                .player("ChaosResistMax", "BASE", v),
        ),
        "Players have #% less Recovery Rate of Life and Energy Shield" => {
            knobs(k().player("LifeRecoveryRate", "MORE", -v).player(
                "EnergyShieldRecoveryRate",
                "MORE",
                -v,
            ))
        }
        "Players have #% more Recovery Rate of Life, Mana and Energy Shield" => knobs(
            k().player("LifeRecoveryRate", "MORE", v)
                .player("ManaRecoveryRate", "MORE", v)
                .player("EnergyShieldRecoveryRate", "MORE", v),
        ),
        "Players have #% less Recovery Rate of Life, Mana and Energy Shield" => knobs(
            k().player("LifeRecoveryRate", "MORE", -v)
                .player("ManaRecoveryRate", "MORE", -v)
                .player("EnergyShieldRecoveryRate", "MORE", -v),
        ),
        "Players have #% less maximum Life and Energy Shield" => knobs(
            k().player("Life", "MORE", -v)
                .player("EnergyShield", "MORE", -v),
        ),
        "Players have #% less Armour, Evasion and Energy Shield" => knobs(
            k().player("Armour", "MORE", -v)
                .player("Evasion", "MORE", -v)
                .player("EnergyShield", "MORE", -v),
        ),
        "Players have #% more maximum Life and Energy Shield" => knobs(
            k().player("Life", "MORE", v)
                .player("EnergyShield", "MORE", v),
        ),
        "Players have #% more Armour, Evasion and Energy Shield" => knobs(
            k().player("Armour", "MORE", v)
                .player("Evasion", "MORE", v)
                .player("EnergyShield", "MORE", v),
        ),
        "Players have #% more Cooldown Recovery Rate" => {
            knobs(k().player("CooldownRecovery", "MORE", v))
        }
        "Players have #% less Cooldown Recovery Rate" => {
            knobs(k().player("CooldownRecovery", "MORE", -v))
        }
        // As PoB's own "Delirious Effect" option has it: at 100%, monsters
        // take 80% less damage and deal 30% increased.
        "Players in Area are #% Delirious" => knobs(
            k().enemy("DamageTaken", "MORE", -0.8 * v)
                .enemy("Damage", "INC", 0.3 * v),
        ),
        "#% Monster Elemental Resistances" => knobs(k().enemy("ElementalResist", "BASE", v)),
        "#% less effect of Curses on Monsters" => knobs(k().enemy("CurseEffectOnSelf", "MORE", -v)),
        "Monsters take #% reduced Extra Damage from Critical Hits" => {
            knobs(k().enemy("SelfCritMultiplier", "INC", -v))
        }
        "#% more Monster Life" => tougher(1.0 + v / 100.0),
        // No damage for 3 seconds in 10: the same kill takes 10/7 as long.
        "Players and their Minions deal no damage for # out of every # seconds" => {
            match (values.first(), values.get(1)) {
                (Some(off), Some(every)) if *off < *every => tougher(every / (every - off)),
                _ => Reading::default(),
            }
        }
        "Monsters Break Armour equal to #% of Physical Damage dealt" => only(Note::ArmourBreak),
        "Players are Cursed with Elemental Weakness"
        | "Players are periodically Cursed with Elemental Weakness" => {
            only(Note::ElementalWeakness)
        }
        "Players are Cursed with Temporal Chains"
        | "Players are periodically Cursed with Temporal Chains" => {
            only(Note::Curse("while cursed you move and act slower"))
        }
        "Players are Cursed with Enfeeble" | "Players are periodically Cursed with Enfeeble" => {
            only(Note::Curse("while cursed you deal less damage"))
        }
        "Monsters have #% increased Attack, Cast and Movement Speed" => note(format!(
            "each hit is as big as before, but they come up to {v:.0}% more often"
        )),
        "#% increased Monster Attack Speed" => {
            note(format!("attacks come up to {v:.0}% more often, no bigger"))
        }
        "#% increased Monster Cast Speed" => {
            note(format!("spells come up to {v:.0}% more often, no bigger"))
        }
        "#% increased Monster Movement Speed" => note("harder to get away from".into()),
        "Monsters fire # additional Projectiles" => {
            note("each projectile is as big as before; up close, more of them can hit you".into())
        }
        "Monsters have #% increased Area of Effect" => {
            note("slams and blasts are harder to step out of".into())
        }
        "Players have #% less Movement and Skill Speed for each time they've used a Skill Recently" => {
            note(format!(
                "each skill you use slows you by {v:.0}% for a while"
            ))
        }
        "Players gain #% reduced Flask Charges" => {
            note(format!("flasks refill {v:.0}% slower from kills"))
        }
        "Area has patches of Shocked Ground" => {
            note("standing in it, you take more damage from everything".into())
        }
        "Area has patches of Chilled Ground" => note("standing in it, you are slowed".into()),
        "Area has patches of Ignited Ground" => note("standing in it, you burn".into()),
        "Area has patches of Mana Siphoning Ground" => note("standing in it, you lose mana".into()),
        "Monsters have #% chance to Poison on Hit" => {
            note("hits leave chaos damage over time that isn't in the numbers".into())
        }
        "Monsters have #% chance to inflict Bleeding on Hit" => {
            note("hits leave physical damage over time that isn't in the numbers".into())
        }
        "Monster have #% increased Elemental Ailment Application"
        | "Monsters inflict #% increased Flammability Magnitude"
        | "Monsters have #% increased Freeze Buildup"
        | "Monsters have #% increased Shock Chance" => {
            note("you are frozen, shocked or ignited more easily".into())
        }
        "Monsters have #% increased Stun Buildup" => note("you are stunned more easily".into()),
        "Monsters have #% chance to steal Power, Frenzy and Endurance charges on Hit" => {
            note("matters only if you use charges".into())
        }
        "Monsters inflict # Grasping Vine on Hit" | "Monsters inflict # Grasping Vines on Hit" => {
            note("hits slow you, then root you".into())
        }
        "Monsters are Armoured" => {
            note("your physical hits do less; the waystone doesn't say how much".into())
        }
        "Monsters are Evasive" => {
            note("your attacks miss more; the waystone doesn't say how much".into())
        }
        "Monsters gain #% of maximum Life as Extra maximum Energy Shield" => note(format!(
            "monsters have energy shield on top, {v:.0}% of their life"
        )),
        "Monsters have #% increased Ailment Threshold" => {
            note("harder to freeze, shock and electrocute".into())
        }
        "Monsters have #% increased Stun Threshold" => note("harder to stun".into()),
        "Monsters have #% increased Armour, Evasion and Energy Shield" => {
            note("monsters take a little longer to kill".into())
        }
        "Rare Monsters have # additional Modifier"
        | "Rare Monsters have # additional Modifiers"
        | "Unique Monsters have # additional Rare Modifier"
        | "Unique Monsters have # additional Rare Modifiers" => {
            note("tougher, deadlier ones; what each rolls can't be known".into())
        }
        // Anything else that is about how monsters or the player fight: said
        // to be left out, never quietly dropped.
        t if t.starts_with("Monsters ") || t.starts_with("Players ") => {
            note("no number for this one".into())
        }
        _ => Reading::default(),
    }
}

/// The biggest hit of `kind` survived with the map's extra damage on it,
/// in the monster's own hit before that extra.
///
/// A physical hit of 1 with 30% as extra cold is 1 physical and 0.3 cold.
/// Each part takes its share of what the character can take of that type:
/// they die when the shares come to 1. Exact but for armour, which stops a
/// little more of a smaller physical part, so this errs on the safe side.
fn survived(run: &Numbers, knobs: &Knobs, kind: &str) -> Option<f64> {
    let share = |t: &str| match run.hits.get(t) {
        Some(most) if *most > 0.0 => 1.0 / most,
        // Nothing survived of it.
        Some(_) => f64::INFINITY,
        // Can't be hurt by it.
        None => 0.0,
    };
    let taken = share(kind)
        + knobs
            .extra
            .iter()
            .map(|(t, pct)| pct / 100.0 * share(t))
            .sum::<f64>();
    (taken > 0.0).then_some(1.0 / taken)
}

/// One number, in a plain map and in this one.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    pub label: String,
    pub before: String,
    pub after: String,
    /// `-22%`.
    pub change: String,
    pub worse: bool,
}

/// What one of the waystone's mods does.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RowEffect {
    /// "every hit you can take -22%", then what has no number, in words.
    pub text: String,
    /// One of the few that hurt this character most.
    pub hurts: bool,
}

/// The whole answer, as the panel shows it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MapEffect {
    /// The skill the killing time is of.
    pub skill: Option<String>,
    /// Always the biggest hits and the hit pool; the rest when they change.
    pub lines: Vec<Line>,
    /// How many times as long a kill takes, in words ("43% longer").
    pub kill: Option<String>,
    /// As [`Check::rows`].
    pub rows: Vec<RowEffect>,
}

/// A mod is said to hurt from this much off a hit survived, or the hit pool.
const HURTS: f64 = 10.0;
/// Recovery lost counts for less: it matters between hits, not to them.
const RECOVERY_WEIGHT: f64 = 0.4;
/// At most so many are called out, or the marks would say nothing.
const FEW: usize = 3;

/// A change in percent; None when there's nothing to compare.
fn change(before: Option<f64>, after: Option<f64>) -> Option<f64> {
    let (b, a) = (before?, after?);
    (b > 0.0).then_some((a / b - 1.0) * 100.0)
}

/// `-22%`, `+43%`; None when it rounds to nothing.
fn pct(v: f64) -> Option<String> {
    let r = v.round();
    (r != 0.0).then(|| format!("{r:+.0}%"))
}

/// Physical, elemental (one, when all three are the same) and chaos.
fn hit_groups(sides: &[(&Numbers, &Knobs)]) -> Vec<(&'static str, &'static str)> {
    let same = sides.iter().all(|(n, k)| {
        let of = |t| survived(n, k, t).unwrap_or(0.0).round();
        of("Fire") == of("Cold") && of("Cold") == of("Lightning")
    });
    if same {
        vec![
            ("physical", "Physical"),
            ("elemental", "Fire"),
            ("chaos", "Chaos"),
        ]
    } else {
        vec![
            ("physical", "Physical"),
            ("fire", "Fire"),
            ("cold", "Cold"),
            ("lightning", "Lightning"),
            ("chaos", "Chaos"),
        ]
    }
}

/// Reads one of a run's numbers.
type Of = fn(&Numbers) -> Option<f64>;

const RECOVERY: [(&str, Of); 3] = [
    ("life regeneration", |n| n.life_regen),
    ("life leech", |n| n.life_leech),
    ("energy shield recharge", |n| n.es_recharge),
];

/// How many times as long a kill takes: tougher monsters, less damage.
fn kill_time(plain: &Numbers, run: &Numbers, knobs: &Knobs) -> f64 {
    let slower = match (plain.dps, run.dps) {
        (Some(b), Some(a)) if a > 0.0 && b > 0.0 => b / a,
        _ => 1.0,
    };
    slower * knobs.tougher.0
}

fn longer(times: f64) -> Option<String> {
    let v = ((times - 1.0) * 100.0).round();
    match v {
        v if v > 0.0 => Some(format!("{v:.0}% longer")),
        v if v < 0.0 => Some(format!("{:.0}% less time", -v)),
        _ => None,
    }
}

impl MapEffect {
    /// Err: the answer isn't one to this ask.
    pub fn new(asked: &Asked, answer: &Answer) -> Result<MapEffect, String> {
        if answer.runs.len() != asked.runs.len() || asked.runs.len() < 2 {
            return Err(format!(
                "asked for {} runs, got {}",
                asked.runs.len(),
                answer.runs.len()
            ));
        }
        let none = Knobs::default();
        let (plain, here) = (&answer.runs[0], &answer.runs[1]);
        let mut lines = Vec::new();
        let mut line = |label: String, before: Option<f64>, after: Option<f64>, always: bool| {
            // Not hurt by it at all, on either side: nothing to say.
            if before.is_none() && after.is_none() {
                return;
            }
            let moved = change(before, after);
            let text = moved.and_then(pct);
            if text.is_none() && !always {
                return;
            }
            let number = |v: Option<f64>| v.map_or("no limit".to_owned(), dps_number);
            lines.push(Line {
                label,
                before: number(before),
                after: number(after),
                change: text.unwrap_or_else(|| "same".into()),
                worse: moved.is_some_and(|m| m < 0.0),
            });
        };
        for (name, t) in hit_groups(&[(plain, &none), (here, &asked.all)]) {
            line(
                format!("Biggest {name} hit you survive"),
                survived(plain, &none, t),
                survived(here, &asked.all, t),
                true,
            );
        }
        line("Effective hit pool".into(), plain.ehp, here.ehp, true);
        for (name, of) in RECOVERY {
            let mut label = format!("{name} a second");
            label[..1].make_ascii_uppercase();
            line(label, of(plain), of(here), false);
        }
        // The share of hits that crit rises, which is for the worse.
        if let (Some(b), Some(a)) = (plain.crit, here.crit)
            && a - b >= 0.5
        {
            lines.push(Line {
                label: "Monster hits that crit".into(),
                before: format!("{b:.0}%"),
                after: format!("{a:.0}%"),
                // Words, not a percentage: a percentage of a percentage
                // (5% to 19% is "+280%") reads as something it isn't.
                change: "more often".into(),
                worse: true,
            });
        }

        let mut severity = Vec::new();
        let mut rows: Vec<RowEffect> = Vec::new();
        for (i, (row, run)) in asked.rows.iter().zip(&asked.row_runs).enumerate() {
            let alone = run.map_or(plain, |r| &answer.runs[r]);
            let mut said = Vec::new();
            let mut worst: f64 = 0.0;
            let hits: Vec<(&str, f64)> = hit_groups(&[(plain, &none), (alone, &row.knobs)])
                .into_iter()
                .filter_map(|(name, t)| {
                    let v = change(survived(plain, &none, t), survived(alone, &row.knobs, t))?;
                    Some((name, v))
                })
                .collect();
            worst = hits.iter().fold(worst, |w, (_, v)| w.max(-v));
            let moved: Vec<(&str, String)> = hits
                .iter()
                .filter_map(|(name, v)| Some((*name, pct(*v)?)))
                .collect();
            if moved.len() == hits.len()
                && moved.len() > 1
                && moved.iter().all(|(_, p)| *p == moved[0].1)
            {
                said.push(format!("every hit you can take {}", moved[0].1));
            } else if !moved.is_empty() {
                // No colon of its own: the panel puts "Hurts you: " before it.
                let each: Vec<String> = moved
                    .iter()
                    .map(|(name, p)| format!("{name} {p}"))
                    .collect();
                said.push(match moved.as_slice() {
                    [(name, p)] => format!("{name} hits you can take {p}"),
                    _ => format!("{} on the hits you can take", each.join(", ")),
                });
            }
            if let Some(v) = change(plain.ehp, alone.ehp) {
                worst = worst.max(-v);
                // Beside the hits it repeats them; alone (crits, accuracy)
                // it is the number.
                if moved.is_empty()
                    && let Some(p) = pct(v)
                {
                    said.push(format!("effective hit pool {p}"));
                }
            }
            for (name, of) in RECOVERY {
                if let Some(v) = change(of(plain), of(alone)) {
                    worst = worst.max(-v * RECOVERY_WEIGHT);
                    if let Some(p) = pct(v) {
                        said.push(format!("{name} {p}"));
                    }
                }
            }
            if let Some(l) = longer(kill_time(plain, alone, &row.knobs)) {
                said.push(format!("kills take {l}"));
            }
            if said.is_empty() && !row.knobs.is_empty() {
                let recovery = row
                    .knobs
                    .mods
                    .iter()
                    .any(|m| m.name.ends_with("RecoveryRate"));
                let has_some = RECOVERY
                    .iter()
                    .any(|(_, of)| of(plain).is_some_and(|v| v > 0.0));
                said.push(if recovery && !has_some {
                    // Only these three are asked of PoB, so "changes nothing"
                    // would say more than is known (a flask heals too).
                    "you have no regeneration, leech or recharge for it to slow; flasks aren't \
                     counted"
                        .into()
                } else {
                    "changes nothing for you".into()
                });
            }
            for n in &row.notes {
                let text = note_text(n, asked, answer);
                // A hybrid's two lines can say the same.
                if !said.contains(&text) {
                    said.push(text);
                }
            }
            severity.push((i, worst));
            rows.push(RowEffect {
                text: said.join(", "),
                hurts: false,
            });
        }
        severity.retain(|(_, w)| *w >= HURTS);
        severity.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (i, _) in severity.into_iter().take(FEW) {
            rows[i].hurts = true;
        }
        Ok(MapEffect {
            skill: answer.build.skill.clone(),
            lines,
            kill: longer(kill_time(plain, here, &asked.all)),
            rows,
        })
    }
}

fn note_text(note: &Note, asked: &Asked, answer: &Answer) -> String {
    let plain = &answer.runs[0];
    let immune = plain.curse_avoid.is_some_and(|c| c >= 100.0);
    match note {
        Note::Text(t) => t.clone(),
        Note::Curse(_) | Note::ElementalWeakness if immune => "you can't be cursed".into(),
        Note::Curse(t) => format!("{t} (how much isn't on the waystone)"),
        // Resistance past the cap is lost to the curse first, so it is what
        // tells one character from another here.
        Note::ElementalWeakness => {
            let spare = ["Fire", "Cold", "Lightning"]
                .map(|t| (t, plain.over_cap.get(t).copied().unwrap_or(0.0).round()));
            if spare.iter().all(|(_, v)| *v <= 0.0) {
                return "while cursed your elemental resistances are lower, and you have none to \
                        spare past the cap"
                    .into();
            }
            let each = spare.map(|(t, v)| format!("{v:.0}% {}", t.to_lowercase()));
            format!(
                "while cursed your elemental resistances are lower; past the cap you have {} to \
                 lose first",
                each.join(", ")
            )
        }
        Note::ArmourBreak => {
            let none = Knobs::default();
            let broken = asked.armour_run.map(|r| &answer.runs[r]);
            let fell = broken.and_then(|b| {
                change(
                    survived(plain, &none, "Physical"),
                    survived(b, &none, "Physical"),
                )
            });
            match fell.and_then(pct) {
                Some(p) => format!("with your armour all broken, physical hits you can take {p}"),
                None => "you have no armour worth breaking".into(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(mods: &[&str], property: &str) -> Asked {
        let text = format!(
            "Item Class: Waystones\nRarity: Rare\nDesolate Route\nWaystone (Tier 15)\n--------\n\
             Revives Available: 0\n{property}--------\nItem Level: 80\n--------\n{}\n",
            mods.iter()
                .map(|m| format!("{{ Prefix Modifier \"X\" (Tier: 1) }}\n{m}\n"))
                .collect::<String>()
        );
        let item = crate::parse(&text).unwrap();
        let check = crate::waystone::check(&item, &[], &[]).unwrap();
        assert_eq!(check.rows.len(), mods.len(), "{check:?}");
        Asked::new(&item, &check)
    }

    fn plain() -> Numbers {
        Numbers {
            hits: [
                ("Physical", 5000.0),
                ("Fire", 20000.0),
                ("Cold", 20000.0),
                ("Lightning", 20000.0),
                ("Chaos", 10000.0),
            ]
            .map(|(t, v)| (t.to_owned(), v))
            .into(),
            ehp: Some(30000.0),
            dps: Some(100.0),
            life_regen: Some(200.0),
            armour: Some(1000.0),
            ..Numbers::default()
        }
    }

    fn effect(asked: &Asked, runs: Vec<Numbers>) -> MapEffect {
        let answer = Answer {
            runs,
            build: CalcBuild::default(),
        };
        MapEffect::new(asked, &answer).unwrap()
    }

    fn line<'a>(e: &'a MapEffect, label: &str) -> &'a Line {
        e.lines
            .iter()
            .find(|l| l.label.contains(label))
            .unwrap_or_else(|| panic!("no {label} in {e:?}"))
    }

    /// 5,000 physical with 50% as extra chaos: 1/5000 + 0.5/10000 a point.
    #[test]
    fn extra_damage_takes_its_share_of_what_you_survive() {
        let a = asked(&["Monsters deal 50% of Damage as Extra Chaos"], "");
        assert_eq!(a.runs[1].extra["Chaos"], 50.0);
        let e = effect(&a, vec![plain(); a.runs.len()]);
        assert_eq!(line(&e, "physical").after, "4,000");
        assert_eq!(line(&e, "physical").change, "-20%");
        assert_eq!(line(&e, "elemental").after, "10,000");
        assert!(e.rows[0].hurts);
        assert!(e.rows[0].text.contains("elemental -50%"));
    }

    /// Chaos Inoculation: the extra chaos is nothing to that character.
    #[test]
    fn extra_damage_that_cant_hurt_changes_nothing() {
        let a = asked(&["Monsters deal 50% of Damage as Extra Chaos"], "");
        let mut immune = plain();
        immune.hits.remove("Chaos");
        let e = effect(&a, vec![immune; a.runs.len()]);
        assert_eq!(e.rows[0].text, "changes nothing for you");
        assert!(!e.rows[0].hurts);
        assert!(e.lines.iter().all(|l| !l.label.contains("chaos")));
    }

    /// A character with no recovery to slow isn't told the mod is harmless,
    /// and one whose elements differ reads each in words of its own.
    #[test]
    fn notes_say_what_is_and_isnt_known() {
        let a = asked(
            &[
                "Players have 40% less Recovery Rate of Life and Energy Shield",
                "Players are periodically Cursed with Elemental Weakness",
                "Monster Damage penetrates 15% of Cold Resistance",
            ],
            "",
        );
        let none = Numbers {
            life_regen: None,
            ..plain()
        };
        let mut colder = none.clone();
        colder.hits.insert("Cold".into(), 15000.0);
        let mut runs = vec![none; a.runs.len()];
        *runs.last_mut().unwrap() = colder;
        let e = effect(&a, runs.clone());
        assert!(e.rows[0].text.contains("flasks aren't counted"), "{e:?}");
        assert!(
            e.rows[1].text.ends_with("none to spare past the cap"),
            "{e:?}"
        );
        assert_eq!(e.rows[2].text, "cold hits you can take -25%");
        runs[0].over_cap.insert("Fire".into(), 12.0);
        let e = effect(&a, runs);
        assert!(
            e.rows[1]
                .text
                .ends_with("you have 12% fire, 0% cold, 0% lightning to lose first"),
            "{e:?}"
        );
    }

    #[test]
    fn tougher_monsters_and_less_damage_make_kills_longer() {
        let a = asked(
            &[
                "20% more Monster Life",
                "Players and their Minions deal no damage for 3 out of every 10 seconds",
                "+40% Monster Elemental Resistances",
            ],
            "Monster Effectiveness: +50% (augmented)\n",
        );
        let weaker = Numbers {
            dps: Some(80.0),
            ..plain()
        };
        // Plain, all, and the resistances alone: life needs no run.
        assert_eq!(a.runs.len(), 3);
        let e = effect(&a, vec![plain(), weaker.clone(), weaker]);
        // 1.2 * 10/7 * 1.5 / 0.8
        assert_eq!(e.kill.as_deref(), Some("221% longer"));
        assert_eq!(e.rows[0].text, "kills take 20% longer");
        assert_eq!(e.rows[1].text, "kills take 43% longer");
        assert_eq!(e.rows[2].text, "kills take 25% longer");
        assert!(e.rows.iter().all(|r| !r.hurts), "none of it hurts you");
    }

    /// Only the few worst are called out, and only past the threshold.
    #[test]
    fn the_worst_few_are_called_out() {
        let a = asked(
            &[
                "Monsters have 200% increased Critical Hit Chance",
                "30% increased Monster Damage",
                "Monsters have 40% increased Accuracy Rating",
                "-10% maximum Player Resistances",
                "Monster Damage Penetrates 15% Elemental Resistances",
            ],
            "",
        );
        assert_eq!(a.runs.len(), 7);
        assert_eq!(a.runs[6].pen["Cold"], 15.0);
        let ehp = |v: f64| Numbers {
            ehp: Some(v),
            ..plain()
        };
        let e = effect(
            &a,
            vec![
                plain(),
                ehp(10000.0),
                ehp(24000.0),
                ehp(23000.0),
                ehp(29000.0),
                ehp(20000.0),
                ehp(26000.0),
            ],
        );
        let hurts: Vec<bool> = e.rows.iter().map(|r| r.hurts).collect();
        assert_eq!(hurts, [true, true, false, true, false]);
        assert_eq!(e.rows[0].text, "effective hit pool -20%");
    }

    /// What has no number says so, with the character's own part of it.
    #[test]
    fn mods_without_a_number_are_said_in_words() {
        let a = asked(
            &[
                "Players are periodically Cursed with Elemental Weakness",
                "Monsters Break Armour equal to 36% of Physical Damage dealt",
                "Monsters do something new",
                "Area contains 12 additional packs of Undead",
            ],
            "",
        );
        // Plain, all, armour broken.
        assert_eq!(a.runs.len(), 3);
        let mut base = plain();
        base.over_cap.insert("Cold".into(), 12.0);
        let mut broken = plain();
        broken.hits.insert("Physical".into(), 4000.0);
        let e = effect(&a, vec![base.clone(), base.clone(), broken.clone()]);
        assert!(e.rows[0].text.contains("12% cold"), "{}", e.rows[0].text);
        assert!(e.rows[1].text.ends_with("-20%"), "{}", e.rows[1].text);
        assert_eq!(e.rows[2].text, "no number for this one");
        assert_eq!(e.rows[3].text, "");
        base.curse_avoid = Some(100.0);
        let e = effect(&a, vec![base.clone(), base, broken]);
        assert_eq!(e.rows[0].text, "you can't be cursed");
    }

    #[test]
    fn a_waystone_with_only_loot_has_nothing_to_ask() {
        assert!(asked(&["Area contains 12 additional packs of Undead"], "").is_empty());
        assert!(!asked(&["Monsters are Armoured"], "").is_empty());
    }

    /// Each line this reads is worded as the game writes it (the stat
    /// list's matchers), so a typo here can't leave a mod out unseen.
    #[test]
    fn every_line_read_is_one_the_stat_list_has() {
        let list = include_str!("../../../data/en/stats.ndjson");
        let source = include_str!("map_effect.rs");
        let body = &source[source.find("match template {").unwrap()..];
        let body = &body[..body.find("t if t.starts_with").unwrap()];
        // The first is in `ee2_rare_map.txt`, copied from the game; the
        // list has the second with its 3 and 10 as words, not numbers.
        let elsewhere = [
            "#% to Monster Critical Damage Bonus",
            "Players and their Minions deal no damage for # out of every # seconds",
        ];
        let starts = ["Monster", "Players", "Area has", "#%", "Rare M", "Unique M"];
        let mut seen = 0;
        for quoted in body.split('"').skip(1).step_by(2) {
            if !starts.iter().any(|s| quoted.starts_with(s)) || elsewhere.contains(&quoted) {
                continue;
            }
            seen += 1;
            assert!(
                list.contains(&format!("\"string\": \"{quoted}\"")),
                "{quoted:?} isn't in stats.ndjson"
            );
        }
        assert!(seen > 45, "only {seen} lines found");
    }

    #[test]
    fn a_wrong_number_of_runs_is_refused() {
        let a = asked(&["30% increased Monster Damage"], "");
        let answer = Answer {
            runs: vec![plain()],
            build: CalcBuild::default(),
        };
        assert!(MapEffect::new(&a, &answer).is_err());
    }
}
