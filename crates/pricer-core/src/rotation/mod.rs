//! The skill rotation: skills used in a set order (Shroud, an Ambushing
//! Viper Strike, Pestilent Volley, Viper's Bite...), its damage per second
//! as a whole and what each step adds.
//!
//! Path of Building (in the `pob-calc` helper, op `rotation`) works out
//! each step's skill under that step's own settings (Ambushing, the enemy
//! Poisoned) and answers with [`StepNumbers`]: the time a use takes, the
//! cooldown, one use's hit damage and the ailments one use leaves. The
//! rotation is then played out here over time, [`simulate`]: steps wait
//! for their cooldowns, ailments tick and expire, the poison limit picks
//! the strongest, Necrotic Poison has no limit, Viper's Bite turns the
//! target's poisons Necrotic and refreshes them, and the Assassin's
//! poisons are re-inflicted as Necrotic when they expire. The damage per
//! second is over whole cycles once the ailments have built up.
//!
//! PoB's numbers are for one target. With a pack of enemies
//! ([`Rotation::pack`]), each step reaches some of them ([`Step::targets`]):
//! its hit and ailments land on each, Viper's Bite turns their poisons
//! Necrotic, and Pestilent Volley's gas spreads the main target's
//! strongest poison to the others as Necrotic ([`Step::spread`]). The
//! main target's damage is the single-target number; the pack's is beside
//! it. Pure: no I/O.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::pob::{CalcBuild, SkillAt};

/// PoB's Configuration settings a step is worked out under, by PoB's
/// name for them.
pub type Settings = BTreeMap<String, serde_json::Value>;

pub const AMBUSHING: &str = "conditionAmbushing";
pub const ENEMY_POISONED: &str = "conditionEnemyPoisoned";
pub const IN_STEALTH: &str = "conditionInStealth";
pub const STEALTH_BROKEN: &str = "conditionStealthBrokenRecently";
/// You've inflicted a Damaging Ailment in the past 8 seconds (the app's
/// `ailment_recently` patch: the Shadow's Weak Points): set by the
/// rotation whenever an ailment landed in the last 8 seconds.
pub const AILMENT_RECENTLY: &str = "conditionInflictedDamagingAilmentPast8Sec";
/// "Are your Poisons Necrotic (Viper's Bite)?": the app's `necrotic`
/// patch, which makes every poison Necrotic. The rotation plays Necrotic
/// out itself (Viper's Bite turns the poisons on the target), so it never
/// lets PoB make them all Necrotic: see [`MODELLED`].
pub const NECROTIC_ALL: &str = "necroticFromVipersBite";

/// "Darkness expended by the hit:" (the app's `darkness` patch): how much
/// Darkness an Ambushing use expends, each giving 2% more damage. Left
/// empty, PoB counts it all (30 and any Maximum Darkness), as though the
/// pool were always full; but Darkness has no regeneration of its own in
/// the game, only what something gives you (Conceal, Dark Fortune, Grim
/// Bargain), so the rotation keeps the pool ([`DarknessFacts`]) and sets
/// this on each Ambushing use to what it had.
pub const DARKNESS_EXPENDED: &str = "darknessExpended";

/// "Plague on the enemy (Plague Burst):" (the app's `plague` patch): the
/// Plague Plague Burst is worked out for. The driver works the burst out
/// at 20% of a normal monster's life (where Plague nearly always is by
/// the time an enemy dies: the cap) and divides it down to one Plague;
/// a rotation whose enemies have a life of their own
/// ([`Rotation::enemy_life`]) asks at 20% of that instead, so the enemy's
/// armour, which takes less from bigger hits, is the armour against a
/// burst of that size.
pub const PLAGUE_STORED: &str = "plagueStored";

/// PoB's "Is the enemy a Boss?" (None, Boss, Pinnacle; unset: Pinnacle).
/// A rotation whose enemies die sets it to None ([`Rotation::kills`]).
pub const ENEMY_IS_BOSS: &str = "enemyIsBoss";

/// How long [`AILMENT_RECENTLY`] lasts.
pub const AILMENT_RECENTLY_SECONDS: f64 = 8.0;

/// You've hit with a projectile attack lately (PoB's "Have you Hit with a
/// Proj. Att. Recently?"; Pursuit's "in the last eight seconds"): set by
/// the rotation for 8 seconds after a projectile attack step hits
/// (Pestilent Volley before Viper's Bite).
pub const HIT_PROJECTILE_RECENTLY: &str = "conditionHitProjectileRecently";
/// How long [`HIT_PROJECTILE_RECENTLY`] lasts.
pub const HIT_PROJECTILE_SECONDS: f64 = 8.0;

/// "Recently", in the game: the last 4 seconds.
pub const RECENTLY: f64 = 4.0;

/// You've dealt a Critical Hit in the last 4 seconds ([`RECENTLY`]): PoB's
/// "Have you Crit Recently?" (which also implies its "Have your Skills
/// Crit Recently?"). PoB has no play-out of it: it's a Configuration tick,
/// off unless ticked, so "if you haven't dealt a Critical Hit Recently"
/// (Moment of Truth: 40% increased Critical Damage Bonus) counted on
/// every hit of a build that never ticked it, however often it crits.
/// The optimizer then offered Moment of Truth as +21% rotation DPS on
/// Ches's Viper Strike build (2026-12-19), where it does next to nothing
/// in the game: a skill that crits on a fair share of its uses has
/// nearly always crit in the last 4 seconds. The rotation plays it out
/// from each use's crit chance ([`StepNumbers::crit_chance`]), as it does
/// [`AILMENT_RECENTLY`].
pub const CRIT_RECENTLY: &str = "conditionCritRecently";

/// The conditions a step can leave for the steps after it: PoB's setting
/// and how the window names it.
pub const EFFECT_CHOICES: &[(&str, &str)] = &[
    (IN_STEALTH, "in Stealth"),
    (AMBUSHING, "Ambushing"),
    (STEALTH_BROKEN, "Stealth broken recently"),
    ("conditionOpeningBlow", "Opening Blow"),
    ("conditionEnemyHindered", "enemy Hindered (slowed)"),
    ("conditionEnemyBlinded", "enemy Blinded"),
    ("conditionEnemyMaimed", "enemy Maimed"),
    ("conditionEnemyDazed", "enemy Dazed"),
    ("conditionEnemyIntimidated", "enemy Intimidated"),
    ("conditionEnemyArmourBroken", "enemy Armour Broken"),
    // PoB's "Is the enemy Critically Weak" (Find Weakness: a full-life
    // hit inflicts it, so the steps after the opener can be given it; the
    // critical_weakness patch makes PoB count it).
    ("conditionEnemyCriticalWeakness", "enemy Critically Weak"),
    ("conditionEnemyCursed", "enemy Cursed"),
    ("conditionEnemyStunned", "enemy Stunned"),
    ("conditionEnemyPinned", "enemy Pinned"),
    ("conditionHitRecently", "hit recently"),
    ("conditionCritRecently", "crit recently"),
    ("conditionUsedSkillRecently", "used a skill recently"),
];

/// The settings the rotation decides step by step itself: each step is
/// worked out with them off unless the step, or what an earlier step left,
/// turns them on. Without this a build whose Configuration has "Are you
/// Ambushing?" ticked (as an ambush build's sidebar would want) had every
/// step worked out as Ambushing (found by the build-math audit; Ches's build: 370 -> 540 rotation
/// DPS, with nothing on screen saying so), and "Necrotic (Viper's Bite)"
/// ticked made every poison Necrotic from the first hit. Conditions the
/// rotation doesn't play out (enemy Maimed, Cursed...) stay as the build
/// has them: a build may tick them because its gear always applies them.
pub const MODELLED: &[&str] = &[
    AMBUSHING,
    IN_STEALTH,
    STEALTH_BROKEN,
    AILMENT_RECENTLY,
    HIT_PROJECTILE_RECENTLY,
    NECROTIC_ALL,
    CRIT_RECENTLY,
];

/// A setting's name in the window ("enemy Hindered (slowed)"), PoB's own
/// name if it isn't one of [`EFFECT_CHOICES`].
pub fn setting_label(setting: &str) -> String {
    if setting == ENEMY_POISONED {
        return "enemy Poisoned".into();
    }
    if setting == AILMENT_RECENTLY {
        return "ailment inflicted in the past 8 s".into();
    }
    if setting == HIT_PROJECTILE_RECENTLY {
        return "hit with a projectile attack in the past 8 s".into();
    }
    EFFECT_CHOICES
        .iter()
        .find(|(s, _)| *s == setting)
        .map(|(_, l)| (*l).to_owned())
        .unwrap_or_else(|| setting.to_owned())
}

/// How long a condition a step leaves lasts.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lasts {
    /// Until the next attack (counted for it): Shroud's Stealth, Ambushing.
    NextAttack,
    /// This long from now.
    Seconds(f64),
    /// This long from the next attack on (Stealth broken recently).
    AfterNextAttack(f64),
}

impl Lasts {
    pub fn label(self) -> String {
        match self {
            Lasts::NextAttack => "until the next attack".into(),
            Lasts::Seconds(s) => format!("for {s} s"),
            Lasts::AfterNextAttack(s) => format!("for {s} s after the next attack"),
        }
    }
}

/// A condition a step leaves for the steps after it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub setting: String,
    pub lasts: Lasts,
}

impl Effect {
    pub fn label(&self) -> String {
        format!("{} {}", setting_label(&self.setting), self.lasts.label())
    }
}

/// What a skill leaves, as the game's text has it: Shroud puts you in
/// Stealth, and the next attack is Ambushing and breaks it.
pub fn default_effects(skill: &str) -> Vec<Effect> {
    let e = |setting: &str, lasts| Effect {
        setting: setting.into(),
        lasts,
    };
    if STEALTH_SKILLS.contains(&skill) {
        return vec![
            e(IN_STEALTH, Lasts::NextAttack),
            e(AMBUSHING, Lasts::NextAttack),
            e(STEALTH_BROKEN, Lasts::AfterNextAttack(RECENTLY)),
        ];
    }
    Vec::new()
}

/// Skills that turn the target's poisons Necrotic when they hit (their
/// gem text: "all regular Poison on the target is transformed into
/// Necrotic Poison and its duration is refreshed").
pub const TURNS_NECROTIC: &[&str] = &["Viper's Bite"];
/// Skills whose use spreads the main target's strongest poison to the
/// other enemies as Necrotic: Pestilent Volley's gas cloud (set to reach
/// the whole pack at first; the window can change it).
pub const SPREADS_NECROTIC: &[&str] = &["Pestilent Volley"];
/// The most enemies a pack can have.
pub const PACK_MAX: u32 = 50;
/// Skills that put you in Stealth: the next attack after one Ambushes
/// (Bloodstalker: the Assassin's First Blood)
/// ([`default_effects`]).
/// A weapon swap's time when PoB gives none: its base, 250 ms (the
/// game's base_weapon_swap_duration_ms, as PoB's CalcSetup has it).
pub const WEAPON_SWAP_SECONDS: f64 = 0.25;

pub const STEALTH_SKILLS: &[&str] = &["Shroud", "Bloodstalker"];

/// How a skill that a gem or support grants is used by itself, by the
/// skills of its own socket group (`by`).
#[derive(Debug, Clone, PartialEq)]
pub enum TriggerKind {
    /// An Ambushing use of `by` Empowers the next `attacks` melee attacks
    /// to trigger it on hit (Viper Strike's Virulent Burst: "Ambushing an
    /// enemy Empowers your next 3 Melee Attacks to Trigger Virulent Burst
    /// on Hit").
    AfterAmbush { attacks: u32 },
    /// A hit of `by` triggers it whenever its cooldown is up (Impaling
    /// Blade: "a gigantic sword periodically erupts on Hitting a target").
    OnHit,
    /// A use of `by` on a Poisoned target leaves a gas cloud that it acts
    /// in once every use time, for `seconds` (Cloud of Vipers: vipers
    /// bite in Pestilent Volley's gas cloud, which lasts 8 s).
    InCloud { seconds: f64 },
    /// A use of `by` that turns enough poison Necrotic on the target lures
    /// a serpent, which hits `hits` times (Viper's Bite: "Inflicting
    /// Necrotic Poison with total predicted damage of at least 10% of
    /// target's Ailment Threshold lures a serpent"; "The serpent deals
    /// damage when it emerges and again when its jaws slam shut"). The
    /// triggered step is `by`'s own skill at its serpent part
    /// ([`SERPENT_PARTS`]), reaching [`Rotation::serpent_targets`].
    Serpent { hits: u32 },
    /// An enemy that dies with Plague on it explodes (Bursting Plague's
    /// Plague Burst: "Triggered when an enemy Poisoned by a supported
    /// skill dies, dealing Physical damage around them based on the
    /// built-up Plague"). Only played out when the rotation's enemies die
    /// ([`Rotation::kills`]): an enemy that never dies never bursts.
    /// `by`'s poisons build the Plague ([`Play::plague_share`]).
    OnDeath,
}

impl TriggerKind {
    fn label(&self, by: &[String]) -> String {
        let by = by.join(" or ");
        match self {
            // Not the count: the ambushing skill's gem says how many
            // (StepNumbers::empowers), and `attacks` is only the fallback
            // (the label said "the 3 melee attacks" beside 4 uses, found
            // on Ches's PC, 2026-12-19).
            TriggerKind::AfterAmbush { .. } => {
                format!("triggered by the melee attacks an Ambushing {by} Empowers")
            }
            TriggerKind::OnHit => format!("triggered by {by}'s hits"),
            TriggerKind::InCloud { seconds } => {
                format!("triggered in {by}'s gas cloud, {seconds} s")
            }
            TriggerKind::Serpent { hits } => {
                format!("its serpent, lured when {by} turns enough poison Necrotic: {hits} hits")
            }
            TriggerKind::OnDeath => {
                format!("when an enemy dies with the Plague {by}'s poisons built up")
            }
        }
    }
}

/// Pestilent Volley's Gas Cloud lasts 8 s (the gem's
/// `base_skill_effect_duration`, 8000 ms).
pub const GAS_CLOUD_SECONDS: f64 = 8.0;
/// Viper Strike's "Ambushing an enemy Empowers your next 3 Melee Attacks"
/// (3 at every gem level).
pub const EMPOWERED_ATTACKS: u32 = 3;

/// Bursting Plague's skill, as PoB names it (the gem's second granted
/// effect, PlagueBurstPlayer).
pub const PLAGUE_BURST: &str = "Plague Burst";
/// Bursting Plague's own numbers, the same at every gem level (PoB's
/// Data/Skills/sup_dex.lua, and poe2db's page, read 2026-12-20): "Poison
/// from Supported Skills also adds 100% of Damage per Second to Enemy as
/// Plague, up to a maximum of 20% of Enemy's maximum Life". Used when the
/// driver's answer has no [`PlagueFacts`] (the plague patch off).
pub const PLAGUE_SHARE: f64 = 1.0;
pub const PLAGUE_CAP: f64 = 0.2;

/// Skills that lure a serpent ([`TriggerKind::Serpent`]) and the part of
/// the skill in PoB that is the serpent (PoB-PoE2 0.26's Viper's Bite has
/// two: 1 "Strike", 2 "Serpent"; the serpent's own numbers, 100% poison
/// chance, 50% more poison magnitude, poisons that stack without limit,
/// are on that part). A step of the skill itself is worked out as its
/// first part, the strike, whatever part the build has picked in PoB.
pub const SERPENT_PARTS: &[(&str, u32)] = &[("Viper's Bite", 2)];
/// The serpent hits twice: "The serpent deals damage when it emerges and
/// again when its jaws slam shut" (the gem's description). Its part in
/// PoB is one hit's numbers. Not yet checked against the game.
pub const SERPENT_HITS: u32 = 2;

/// The skills a rotation uses by themselves, by their name in PoB's list.
pub fn trigger_of(skill: &str) -> Option<TriggerKind> {
    match skill {
        "Virulent Burst" => Some(TriggerKind::AfterAmbush {
            attacks: EMPOWERED_ATTACKS,
        }),
        "Impaling Blade" => Some(TriggerKind::OnHit),
        s if s.starts_with("Cloud of Vipers") => Some(TriggerKind::InCloud {
            seconds: GAS_CLOUD_SECONDS,
        }),
        PLAGUE_BURST => Some(TriggerKind::OnDeath),
        _ => None,
    }
}

/// A step the rotation uses by itself, and what uses it.
#[derive(Debug, Clone, PartialEq)]
pub struct Triggered {
    /// Its place among the played steps.
    pub step: usize,
    /// The skills that trigger it (its socket group's).
    pub by: Vec<String>,
    pub kind: TriggerKind,
}

/// The steps PoB works out and the play-out uses: the rotation's, the
/// filler's (its place, if any), then those triggered by them.
#[derive(Debug, Clone, PartialEq)]
pub struct Played {
    pub steps: Vec<Step>,
    pub filler: Option<usize>,
    /// The filler used instead while the enemy isn't Poisoned
    /// ([`Rotation::filler_unpoisoned`]), its place.
    pub filler_unpoisoned: Option<usize>,
    pub triggered: Vec<Triggered>,
}

/// Whether the enemy counts as Poisoned for a step.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Poisoned {
    /// As the rotation has it when the step is used.
    #[default]
    Auto,
    Yes,
    No,
}

/// One step of a rotation, as the user sets it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    /// The skill, by its name in PoB's skill list.
    pub skill: String,
    /// PoB's skill part (from 1), for a skill that has parts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<u32>,
    /// Used this many times in a row.
    pub times: u32,
    /// The hit is always Ambushing (whatever came before).
    pub ambush: bool,
    pub poisoned: Poisoned,
    /// Turns the target's regular poisons Necrotic (Viper's Bite).
    pub necrotic: bool,
    /// Triggered by another skill (Virulent Burst): takes no time of its own.
    pub free: bool,
    /// How many enemies of the pack its hit and ailments reach, the main
    /// target first (0: the whole pack).
    #[serde(skip_serializing_if = "is_one")]
    pub targets: u32,
    /// Spreads the main target's strongest poison, as Necrotic, to this
    /// many other enemies (0: the rest of the pack). Always written, so a
    /// step kept before it existed can be told apart ([`Kept::read`]).
    pub spread: Option<u32>,
    /// Other PoB settings for this step, by PoB's name for them.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: Settings,
    /// What it leaves for the steps after it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
}

impl Default for Step {
    fn default() -> Step {
        Step {
            skill: String::new(),
            part: None,
            times: 1,
            ambush: false,
            poisoned: Poisoned::Auto,
            necrotic: false,
            free: false,
            targets: 1,
            spread: None,
            settings: BTreeMap::new(),
            effects: Vec::new(),
        }
    }
}

fn is_one(n: &u32) -> bool {
    *n == 1
}

/// "the whole pack" for 0, else the count.
fn enemies(n: u32, whole: &str) -> String {
    match n {
        0 => whole.to_owned(),
        1 => "1 enemy".to_owned(),
        n => format!("{n} enemies"),
    }
}

impl Step {
    /// A step for `skill`, set as the skill usually is: Viper's Bite turns
    /// poisons Necrotic; Shroud and Bloodstalker leave Stealth for the next attack
    /// ([`default_effects`]).
    pub fn new(skill: &str) -> Step {
        Step {
            skill: skill.to_owned(),
            necrotic: TURNS_NECROTIC.contains(&skill),
            spread: SPREADS_NECROTIC.contains(&skill).then_some(0),
            effects: default_effects(skill),
            ..Step::default()
        }
    }

    /// The step's own settings (before what earlier steps left).
    pub fn base_settings(&self) -> Settings {
        let mut base = self.settings.clone();
        if self.ambush {
            base.insert(AMBUSHING.into(), true.into());
        }
        base
    }

    /// The settings of one use: its own, those `active` (left by earlier
    /// steps, unless its own say otherwise), and whether the enemy is
    /// Poisoned (as `poisoned` says, for `Poisoned::Auto`).
    pub fn settings_with(&self, active: &[&str], poisoned: bool) -> Settings {
        let mut s = self.base_settings();
        for a in active {
            s.entry((*a).to_owned()).or_insert(true.into());
        }
        let p = match self.poisoned {
            Poisoned::Auto => poisoned,
            Poisoned::Yes => true,
            Poisoned::No => false,
        };
        s.insert(ENEMY_POISONED.into(), p.into());
        // Whatever the rotation decides itself is off unless set above, so
        // the build's own Configuration can't leak into a step.
        for m in MODELLED {
            s.entry((*m).to_owned()).or_insert(false.into());
        }
        s
    }

    /// The settings PoB first works the step out under, one set per
    /// variant: with `Poisoned::Auto`, the enemy not Poisoned and then
    /// Poisoned. (Conditions earlier steps leave are asked for once the
    /// rotation has been played out and shows them: [`RotationResult::missing`].)
    /// A Poisoned enemy was mostly poisoned lately: that variant has an
    /// ailment inflicted in the past 8 seconds too ([`AILMENT_RECENTLY`]).
    pub fn variants(&self) -> Vec<Settings> {
        let recent = [AILMENT_RECENTLY];
        match self.poisoned {
            Poisoned::Auto => vec![
                self.settings_with(&[], false),
                self.settings_with(&recent, true),
            ],
            Poisoned::Yes => vec![self.settings_with(&recent, true)],
            Poisoned::No => vec![self.settings_with(&[], false)],
        }
    }

    /// The step in a line: "Viper Strike (Ambushing) x2".
    pub fn label(&self) -> String {
        let mut s = self.skill.clone();
        let mut notes = Vec::new();
        if let Some(p) = self.part {
            notes.push(format!("part {p}"));
        }
        if self.ambush {
            notes.push("Ambushing".into());
        }
        match self.poisoned {
            Poisoned::Yes => notes.push("enemy Poisoned".into()),
            Poisoned::No => notes.push("enemy not Poisoned".into()),
            Poisoned::Auto => {}
        }
        if self.necrotic {
            notes.push("turns poison Necrotic".into());
        }
        if self.free {
            notes.push("triggered".into());
        }
        if self.targets != 1 {
            notes.push(format!(
                "reaches {}",
                enemies(self.targets, "the whole pack")
            ));
        }
        if let Some(n) = self.spread {
            notes.push(format!("spreads poison to {}", enemies(n, "the pack")));
        }
        if !self.effects.is_empty() && self.effects != default_effects(&self.skill) {
            let then: Vec<String> = self.effects.iter().map(Effect::label).collect();
            notes.push(format!("then {}", then.join(", ")));
        }
        if !notes.is_empty() {
            s = format!("{s} ({})", notes.join(", "));
        }
        if self.times > 1 {
            s = format!("{s} x{}", self.times);
        }
        s
    }
}

impl Step {
    /// A step from the command line: the skill's name, then `+` and
    /// any of `ambush`, `no-ambush`, `poisoned`, `not-poisoned`,
    /// `necrotic`, `no-necrotic`, `triggered`, `x<N>` (times in a row),
    /// `part<N>`, `then=<setting>/<next|N|afterN>` (a condition it leaves:
    /// until the next attack, N seconds, N seconds after the next
    /// attack), `no-effects`, `targets=<N|all>` (enemies of the pack it
    /// reaches), `spread=<N|all|none>` (enemies it spreads the main
    /// target's strongest poison to, as Necrotic). "Viper Strike+x2".
    pub fn parse(spec: &str) -> Result<Step, String> {
        let mut words = spec.split('+').map(str::trim);
        let skill = words.next().unwrap_or("");
        if skill.is_empty() {
            return Err(format!("{spec:?} names no skill"));
        }
        let mut step = Step::new(skill);
        for w in words {
            let lower = w.to_ascii_lowercase();
            match lower.as_str() {
                "ambush" | "ambushing" => step.ambush = true,
                "no-ambush" => step.ambush = false,
                "poisoned" => step.poisoned = Poisoned::Yes,
                "not-poisoned" => step.poisoned = Poisoned::No,
                "necrotic" => step.necrotic = true,
                "no-necrotic" => step.necrotic = false,
                "triggered" | "free" => step.free = true,
                "no-effects" => step.effects.clear(),
                _ if lower.starts_with("targets=") => {
                    step.targets =
                        count(&lower[8..]).ok_or_else(|| format!("{w:?}: targets=<N|all>"))?;
                }
                _ if lower.starts_with("spread=") => {
                    step.spread = match &lower[7..] {
                        "none" | "no" => None,
                        n => Some(count(n).ok_or_else(|| format!("{w:?}: spread=<N|all|none>"))?),
                    };
                }
                _ if lower.starts_with("then=") => {
                    let (setting, lasts) = w[5..].split_once('/').unwrap_or((&w[5..], "next"));
                    // Seconds are a finite number, 0 or more: Rust reads
                    // "inf" and "NaN" as numbers too, and a step lasting
                    // forever was kept as JSON `null`, which made the whole
                    // kept file unreadable, every build's rotations lost on
                    // the next save (audit 2026-12-18).
                    let seconds =
                        |s: &str| s.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0);
                    let lasts =
                        match lasts.trim() {
                            "next" => Lasts::NextAttack,
                            l if l.starts_with("after") => Lasts::AfterNextAttack(
                                seconds(&l[5..]).ok_or_else(|| format!("{w:?}: after<seconds>"))?,
                            ),
                            l => Lasts::Seconds(seconds(l).ok_or_else(|| {
                                format!("{w:?}: next, <seconds> or after<seconds>")
                            })?),
                        };
                    let setting = setting.trim();
                    let setting = EFFECT_CHOICES
                        .iter()
                        .find(|(s, l)| {
                            s.eq_ignore_ascii_case(setting) || l.eq_ignore_ascii_case(setting)
                        })
                        .map(|(s, _)| (*s).to_owned())
                        .unwrap_or_else(|| setting.to_owned());
                    step.effects.retain(|e| e.setting != setting);
                    step.effects.push(Effect { setting, lasts });
                }
                _ => {
                    if let Some(n) = lower.strip_prefix('x').and_then(|n| n.parse().ok()) {
                        step.times = n;
                    } else if let Some(n) = lower.strip_prefix("part").and_then(|n| n.parse().ok())
                    {
                        step.part = Some(n);
                    } else {
                        return Err(format!(
                            "{w:?} isn't one of ambush, no-ambush, poisoned, not-poisoned, necrotic, no-necrotic, triggered, x<N>, part<N>, then=<setting>/<next|N|afterN>, no-effects, targets=<N|all>, spread=<N|all|none>"
                        ));
                    }
                }
            }
        }
        if step.times == 0 {
            return Err(format!("{spec:?}: x0 uses it no times"));
        }
        Ok(step)
    }
}

/// A count of enemies: a number, or `all` (0).
fn count(s: &str) -> Option<u32> {
    match s.trim() {
        "all" | "pack" => Some(0),
        n => n.parse().ok().filter(|n| *n <= PACK_MAX),
    }
}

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
    fn put_aside(&mut self, key: &str, next: Rotation) {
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
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn is_le_one(n: &u32) -> bool {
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

    /// Enemies in the pack, at least 1.
    pub fn pack(&self) -> u32 {
        self.pack.clamp(1, PACK_MAX)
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

    /// Step `at` as a filler.
    fn filler_from(&self, at: usize) -> Option<Step> {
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
                    TriggerKind::AfterAmbush { .. } | TriggerKind::OnDeath => 0,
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
            // itself when a Bite turns enough poison (TriggerKind::Serpent).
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
                    ..Step::default()
                });
                triggered.push(Triggered {
                    step: steps.len() - 1,
                    by: vec![(*skill).to_owned()],
                    kind: TriggerKind::Serpent { hits: SERPENT_HITS },
                });
            }
        }
        // Enemies that die are a map's packs, not a boss: PoB works every
        // step out against a non-boss enemy (its "Is the enemy a Boss?"
        // left unset is a Pinnacle boss: more resistance, less damage
        // taken). Found on Ches's build (2026-12-20): his pack of 5 took
        // 8.31 s against PoB's default, 2.91 s against map monsters. A
        // step that sets it itself keeps its own.
        if self.kills {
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

    fn asks_for(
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
                    SERPENT_PARTS
                        .iter()
                        .any(|(s, _)| *s == step.skill)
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

/// An ailment one use of a skill leaves, as PoB has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AilmentNumbers {
    /// `Poison`, `Bleed` or `Ignite`.
    pub kind: String,
    /// How many one use inflicts, on average (hits, chance to hit and to
    /// inflict counted).
    pub per_use: f64,
    /// Each one's damage per second, as PoB has it for the skill used
    /// over and over: past the limit, PoB shifts each one's roll (and
    /// crit chance) towards the top, as only the strongest of the
    /// overlapping ones count (CalcOffence's ailmentRollAverage). So this
    /// is the strongest of [`AilmentNumbers::stacks`] overlapping ones.
    pub each_dps: f64,
    /// One application's own damage per second, at the average roll (PoB's
    /// applicationVal: `<kind>UnmitigatedDamage` / duration x `EffMult`).
    /// What an ailment that always counts deals (Necrotic, turned or
    /// re-inflicted); none from an older helper: `each_dps` is used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub single_dps: Option<f64>,
    /// How many PoB has overlapping when the skill is used over and over
    /// (its `<kind>StackPotential` x the limit): the overlap `each_dps` is
    /// the strongest of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stacks: Option<f64>,
    /// Seconds each lasts.
    pub duration: f64,
    /// How many can affect the target at once (the strongest count);
    /// none: no limit (Necrotic Poison).
    #[serde(default)]
    pub limit: Option<f64>,
    #[serde(default)]
    pub necrotic: Option<bool>,
    /// A gas cloud's Necrotic Poison (Poison Trap's cloud): "a target has
    /// one Necrotic Poison from gas clouds at a time", so a new one takes
    /// the place of the one there (Pestilent Volley's spread is one too).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gas: Option<bool>,
    /// Seconds the cloud lasts: an enemy in it keeps the poison up that
    /// long, the last one then running its own duration out. Assumed: the
    /// enemy stays in the cloud (a boss on the trap, a pack around it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud: Option<f64>,
}

/// Non-Necrotic Poison re-inflicted as Necrotic when it expires (the
/// Assassin's).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Reinflict {
    /// From 0 to 1.
    pub chance: f64,
    pub seconds: f64,
}

/// Glory (the app's `glory` patch to PoB): what a step's skill needs and
/// builds, and what one use of it does that builds Glory for any Glory
/// skill. PoB has no Glory; the patch reads the skills' Glory stats.
///
/// Why the rotation counts it itself rather than taking PoB's (patched)
/// speed: a Glory skill's Glory comes from the OTHER steps too (Zerphi's
/// Infamy from Life any skill spends; a Banner from every attack hit),
/// which PoB, working out one skill at a time, can't see.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GloryFacts {
    /// Glory the skill needs before it can be used (none: not a Glory skill).
    pub required: Option<f64>,
    /// Glory a use spends on average (less than `required` with a chance
    /// not to spend it).
    pub spent: Option<f64>,
    /// Glory per event as a share of the hit enemy's Power (0.5: half):
    /// by source (`attack_hit`, `hit`, `chaos_hit`, `elemental_hit`,
    /// `ignite`...).
    #[serde(deserialize_with = "crate::passives::map_or_empty_list")]
    pub power_share: BTreeMap<String, f64>,
    /// Glory per event, flat (`ignite`, `shock`...).
    #[serde(deserialize_with = "crate::passives::map_or_empty_list")]
    pub flat: BTreeMap<String, f64>,
    /// Glory as a share of something spent or gained (`life`: 0.05 is 5%
    /// of the Life spent on skills).
    #[serde(deserialize_with = "crate::passives::map_or_empty_list")]
    pub share: BTreeMap<String, f64>,
    /// Sources the rotation can't count (heavy stuns, armour breaks,
    /// kills...): the skill is then played as always having its Glory,
    /// as PoB has it, rather than never.
    pub not_modelled: Vec<String>,
    /// One use: the kinds of hit it deals (`hit`, `attack_hit`,
    /// `chaos_hit`, `elemental_hit`), the Life it spends, the ignites and
    /// shocks it inflicts per hit (0 to 1), and the main enemy's Power.
    pub hits: Vec<String>,
    pub life_spent: f64,
    pub ignites: f64,
    pub shocks: f64,
    pub enemy_power: f64,
}

impl GloryFacts {
    /// The Glory it needs, if the rotation plays its Glory out.
    fn needs(&self) -> Option<f64> {
        self.required
            .filter(|r| *r > 0.0 && self.not_modelled.is_empty())
    }

    /// Glory this skill gains from one use of a skill doing `by`: from the
    /// Life it spends, and from one enemy of Power `power` it hits.
    fn gain_from_life(&self, by: &GloryFacts) -> f64 {
        self.share.get("life").copied().unwrap_or(0.0) * by.life_spent.max(0.0)
    }
    fn gain_from_enemy(&self, by: &GloryFacts, power: f64) -> f64 {
        let mut g = 0.0;
        for kind in &by.hits {
            g += self.power_share.get(kind).copied().unwrap_or(0.0) * power;
        }
        // Ailments only land on a hit: `by.hits` empty means none.
        if !by.hits.is_empty() {
            g += by.ignites
                * (self.power_share.get("ignite").copied().unwrap_or(0.0) * power
                    + self.flat.get("ignite").copied().unwrap_or(0.0));
            g += by.shocks * self.flat.get("shock").copied().unwrap_or(0.0);
        }
        g
    }
}

/// Darkness (the app's `darkness` patch): the build's pool, how it fills,
/// and what a step's skill does with it. None from a helper without the
/// patch (or with it off): PoB's own number stands then (every ambush
/// expends a full pool).
///
/// The game's rules (keyword popup "Darkness", poe2db, 2026-12-20):
/// "Ambushing Attacks expend all of your Darkness to deal 2% more damage
/// per Darkness expended"; 30 maximum by default; there is no
/// regeneration of its own, only what passives, gems and items give.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DarknessFacts {
    /// Maximum Darkness (30 plus "+N to Maximum Darkness").
    pub max: f64,
    /// Darkness regenerated per second (Dark Fortune: "Regenerate 3
    /// Darkness per second").
    pub regen: f64,
    /// Darkness regenerated per second while you've dealt a Critical Hit
    /// recently (Grim Bargain's buff: 180 a minute).
    pub regen_crit: f64,
    /// Darkness gained when this skill puts you in Stealth (Conceal: 10;
    /// Domhan Bodach's "Gain (10-15) Darkness when you enter Stealth").
    pub on_stealth: f64,
    /// Dark Torture: the Darkness this melee attack spends, when you have
    /// it, to count as Attacking from Stealth (30). None: it can't.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
}

/// A Glory skill gains Glory from the same monster at most once every
/// half second (poe2db's Monster Power page, 2026-12-18).
const GLORY_PER_ENEMY_SECONDS: f64 = 0.5;
/// The Power of the pack's other enemies: normal monsters. Only the main
/// target's Power is the build's (its Configuration: a boss 20, a rare 5).
const PACK_ENEMY_POWER: f64 = 1.0;

/// PoB's numbers for one step's skill under one variant's settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StepNumbers {
    pub name: Option<String>,
    /// Seconds one use takes (attack or cast time, before any cooldown).
    pub use_time: Option<f64>,
    pub cooldown: Option<f64>,
    /// One use's hit damage (every hit of it, chance to hit counted).
    pub hit: Option<f64>,
    pub mana_cost: Option<f64>,
    pub ailments: Vec<AilmentNumbers>,
    pub reinflict: Option<Reinflict>,
    /// "Cannot inflict non-Necrotic Poison on targets already inflicted
    /// with non-Necrotic Poison".
    pub one_regular_poison: bool,
    /// A melee skill (it can be Empowered: [`TriggerKind::AfterAmbush`]).
    pub melee: bool,
    /// A projectile attack: its hits count for [`HIT_PROJECTILE_RECENTLY`].
    pub projectile: bool,
    /// Its Glory (the `glory` patch); none with the patch off.
    pub glory: Option<GloryFacts>,
    /// The melee attacks an Ambushing use Empowers to trigger Virulent
    /// Burst (Viper Strike's gem stat, by its level: 3, 4 from gem level
    /// 10, 5 from 20; the app's `vipers` patch maps it). None: the
    /// trigger's own count ([`EMPOWERED_ATTACKS`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub empowers: Option<f64>,
    /// The Necrotic Poison damage still to come that one use has to
    /// inflict (turning poisons Necrotic) to lure its serpent: the gem's
    /// share (10%) of the enemy's Ailment Threshold, as PoB has it (by the
    /// enemy's level). None: any poison turned lures it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub serpent_threshold: Option<f64>,
    /// The Impales one use leaves on each enemy it reaches (Ethereal
    /// Knives, Impaling Blade...). PoB-PoE2 0.26 has no Impale of its own
    /// (its code is PoE1's, turned off): the driver works these out from
    /// the skill's stats and the hit's physical damage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub impales: Option<ImpaleNumbers>,
    /// An attack hit that can Extract Impales: "Attack Hits against
    /// Impaled targets Extract" one each, "Hits that can inflict Impale
    /// cannot Extract it" (so never a step with `impales`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub attack_hit: bool,
    /// Impales an attack hit Extracts on average, past one ("N% Surpassing
    /// chance to extract an additional Impale": 1 + N/100; the impale
    /// patch's lines). None: one, the game's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extracts: Option<f64>,
    /// An attack that doesn't break Stealth (Ethereal Knives: "Using this
    /// Skill from Stealth does not break Stealth"; PoB's skill type
    /// DoesNotBreakStealth): what lasts "until the next attack" (Shroud's
    /// Stealth, Ambushing) lasts past it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub keeps_stealth: bool,
    /// Uses the skill stores against its cooldown (PoB's StoredUses:
    /// Shrapnel Trap 4, Poison Trap 3): that many can be used in a row,
    /// and they come back one at a time, a cooldown each. None: one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stored_uses: Option<f64>,
    /// The weapon set PoB worked the skill out with (its group's set): a
    /// step in another set than the one before swaps weapons first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon_set: Option<f64>,
    /// Seconds a weapon swap takes (PoB's WeaponSwapSpeed: 0.25 s base).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swap_time: Option<f64>,
    /// A thrown trap: thrown without breaking Stealth, and set off only
    /// once Stealth ends ("Traps cannot be triggered while you are in
    /// Stealth"): its hit and ailments land then. Its numbers are the
    /// throw's time and cooldown with the damage of what it sets off (the
    /// driver puts the two of PoB's skills together).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub trap: bool,
    /// The chance one use deals a Critical Hit to the main target (PoB's
    /// CritChance, as a share, times its chance to hit): what plays out
    /// "Have you Crit Recently?" ([`CRIT_RECENTLY`]). None: it can't crit
    /// (no hit), or an answer from before the app read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crit_chance: Option<f64>,
    /// Darkness: the build's pool and this skill's use of it
    /// ([`DarknessFacts`]). None: the darkness patch is off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub darkness: Option<DarknessFacts>,
    /// Bursting Plague on this skill: how its poisons build Plague on the
    /// enemies they're on ([`PlagueFacts`], the plague patch). None: the
    /// skill isn't supported by it (or the patch is off, when the
    /// rotation goes by the socket group and [`PLAGUE_SHARE`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plague: Option<PlagueFacts>,
    /// Plague Burst's damage for each point of Plague on the enemy that
    /// died: PoB's average hit (crits, the build's physical and area
    /// modifiers, the enemy's armour) worked out at one Plague and divided
    /// down ([`PLAGUE_BURST`]'s step only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plague_burst: Option<f64>,
    /// A normal monster's life at the Configuration's enemy level (PoB's
    /// monster life table): the life the rotation's enemies have when they
    /// die ([`Rotation::kills`]) and no life is given. The build's, the
    /// same on every step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enemy_life: Option<f64>,
}

/// Bursting Plague on a skill, as PoB's gem data has it (the plague
/// patch maps the support's stats).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlagueFacts {
    /// The share of the skill's poisons' damage per second the enemy
    /// gains as Plague: 1 is 100%. "Poisoned enemies gain Plague over
    /// time": each second a poison of the skill is on an enemy, the
    /// enemy gains this share of that poison's damage per second.
    pub share: f64,
    /// The most Plague an enemy can have, as a share of its maximum Life
    /// (0.2 is 20%).
    pub cap: f64,
}

/// The Impales one use of a skill leaves on an enemy.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImpaleNumbers {
    /// How many land on each enemy reached, on average (every knife that
    /// hits, times the Impales a hit inflicts, chance counted).
    pub per_use: f64,
    /// Each one's stored damage: 30% of the Impaling hit's physical damage
    /// before mitigation, times the skill's Impale magnitude (Ethereal
    /// Knives: 100% more).
    pub magnitude: f64,
    /// Spectral Impales (Ethereal Knives from Stealth): Extracting one
    /// adds its damage as Chaos and "causes an explosion dealing
    /// unscalable Chaos damage equal to 60% of the stored damage to the
    /// target and all other targets within 1.5 metres".
    pub spectral: bool,
    /// The most Impales the skill's user can have on an enemy, when lines
    /// raise it ("You can apply +N Maximum Impales on targets"). None: the
    /// game's [`IMPALE_LIMIT`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<f64>,
}

/// The most Impales an enemy can have at once (the game's default; PoB's
/// `ImpaleMaximumStacks`).
pub const IMPALE_LIMIT: f64 = 20.0;
/// A Spectral Impale's explosion, as a share of its stored damage (PoB's
/// `SpectralImpaleAoEDamagePercentage`).
pub const SPECTRAL_EXPLOSION: f64 = 0.6;
/// Extracting an Impale from a Poisoned enemy erupts for this share of
/// its stored damage on it and every enemy within 1.5 m (PoB's
/// `PoisonImpaleAoEDamagePercentage`).
pub const POISON_ERUPTION: f64 = 0.2;

/// PoB's answer for one step: its numbers for each variant asked.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StepAnswer {
    pub variants: Vec<StepNumbers>,
    /// The settings each variant was asked under (filled in by the app,
    /// from what it asked).
    pub asked: Vec<Settings>,
}

impl StepAnswer {
    /// The numbers for these settings, if PoB has worked them out.
    fn under(&self, settings: &Settings) -> Option<&StepNumbers> {
        self.asked
            .iter()
            .position(|a| a == settings)
            .and_then(|i| self.variants.get(i))
    }

    /// The numbers for these settings, else those of the worked-out
    /// settings closest to them: the fewest settings that differ (one
    /// missing from either side counts as differing), the first asked on a
    /// tie. Until the skill rotation audit (2026-12-18) a use under
    /// settings not yet worked out took the step's first numbers (the
    /// enemy not Poisoned, nothing Ambushing) whatever they were: between
    /// rounds that steered the play-out wrong, and the optimizer, which
    /// works every try out under the settings asked once, counted an
    /// Ambushing step as a plain one whenever a try changed what it was
    /// used under. Panics only on an answer with no numbers, which
    /// [`simulate_with`] refuses first.
    fn closest(&self, settings: &Settings) -> &StepNumbers {
        if let Some(n) = self.under(settings) {
            return n;
        }
        let differ = |asked: &Settings| {
            let theirs = asked
                .iter()
                .filter(|(k, v)| settings.get(*k) != Some(*v))
                .count();
            let ours = settings.keys().filter(|k| !asked.contains_key(*k)).count();
            theirs + ours
        };
        self.asked
            .iter()
            .zip(&self.variants)
            .min_by_key(|(asked, _)| differ(asked))
            .map(|(_, n)| n)
            .unwrap_or(&self.variants[0])
    }
}

/// Adds PoB's answer to `asks` to what is known (`known[i]` for step i).
pub fn learn(known: &mut Vec<StepAnswer>, asks: &[StepAsk], answers: Vec<StepAnswer>) {
    known.resize_with(asks.len(), StepAnswer::default);
    for ((k, ask), answer) in known.iter_mut().zip(asks).zip(answers) {
        for (settings, numbers) in ask.variants.iter().zip(answer.variants) {
            if k.under(settings).is_none() {
                k.asked.push(settings.clone());
                k.variants.push(numbers);
            }
        }
    }
}

/// The helper's answer to the `rotation` op.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RotationAnswer {
    #[serde(flatten)]
    pub build: CalcBuild,
    #[serde(default)]
    pub steps: Vec<StepAnswer>,
    /// Settings a step named that this PoB doesn't have (a patch off).
    #[serde(default)]
    pub unknown_settings: Vec<String>,
    /// Every skill, with its parts if it has several.
    #[serde(default)]
    pub skill_parts: Vec<SkillParts>,
}

/// A skill of the build and its parts (Viper's Bite in a later PoB:
/// Strike, Serpent), if it has several.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkillParts {
    pub name: String,
    #[serde(default)]
    pub parts: Vec<String>,
}

/// A rotation worked out: the build's skills (for picking steps), and the
/// outcome, or why there is none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RotationWorked {
    pub build: CalcBuild,
    pub result: Option<RotationResult>,
    pub problem: Option<String>,
    /// Each step's skill used alone, by the same timeline: on the main
    /// target, and on the pack.
    pub alone: Vec<(String, f64, f64)>,
    pub unknown_settings: Vec<String>,
    pub skill_parts: Vec<SkillParts>,
    /// PoB's numbers for each step played (the rotation's, the filler's,
    /// the triggered ones), as the play-out used them. Only in the
    /// command line's `--json`: with them and the rotation, a play-out can
    /// be run again anywhere (a test, a machine without PoB), which is how
    /// a wrong count of a triggered step is traced without the build's PoB
    /// at hand (added 2026-12-19, chasing the serpent's count in Shroud
    /// cycles). Left out of the window's state, so empty by default.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub numbers: Vec<StepAnswer>,
}

impl RotationWorked {
    /// No outcome: only the build's skills, and why.
    pub fn without(build: CalcBuild, problem: Option<String>) -> RotationWorked {
        RotationWorked {
            build,
            result: None,
            problem,
            alone: Vec::new(),
            unknown_settings: Vec::new(),
            skill_parts: Vec::new(),
            numbers: Vec::new(),
        }
    }

    /// What PoB has worked out for `rotation`'s steps (`known`, see
    /// [`learn`]), played out; `last` is PoB's last answer (the build's
    /// facts after it).
    pub fn from_known(
        rotation: &Rotation,
        known: &[StepAnswer],
        last: RotationAnswer,
        unknown_settings: Vec<String>,
    ) -> RotationWorked {
        let played = rotation.played_with(&last.build);
        let mut worked = RotationWorked::without(last.build, None);
        worked.unknown_settings = unknown_settings;
        worked.skill_parts = last.skill_parts;
        match simulate_rotation(rotation, &played, known) {
            Ok(mut r) => {
                // PoB's rounds ran out before every setting a step was used
                // under was worked out. Said here, so the window says it
                // too (only the command line did, until the skill rotation
                // audit, 2026-12-18).
                if !r.missing.is_empty() {
                    r.notes.push(format!(
                        "{} step setting{} weren't worked out by Path of Building in time: those uses count the closest settings' numbers.",
                        r.missing.len(),
                        if r.missing.len() == 1 { "" } else { "s" }
                    ));
                }
                worked.result = Some(r);
                worked.alone = alone(&played.steps, known, rotation.pack());
                worked.numbers = known.to_vec();
            }
            Err(e) => worked.problem = Some(e),
        }
        worked
    }

    /// The parts of the skill `name`, if it has several.
    pub fn parts_of(&self, name: &str) -> &[String] {
        self.skill_parts
            .iter()
            .find(|s| s.name == name)
            .map(|s| s.parts.as_slice())
            .unwrap_or(&[])
    }
}

/// What one step came to over the measured cycles.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StepResult {
    pub label: String,
    /// The skill PoB worked out (its display name).
    pub name: String,
    /// Seconds per use (0 for a triggered step).
    pub use_time: f64,
    pub cooldown: Option<f64>,
    /// Hit damage per use, for the variant used most.
    pub hit: f64,
    /// Damage per second the step's hits deal, over the rotation.
    pub hit_dps: f64,
    /// Damage per second its ailments deal (re-inflicted ones counted to
    /// the step that first inflicted them).
    pub ailment_dps: f64,
    /// It was used with the enemy Poisoned (`Auto`), of its uses.
    pub poisoned_share: f64,
    /// Uses a cycle (fillers counted).
    pub uses_per_cycle: f64,
    /// Damage per second it deals to the whole pack (hits and ailments).
    pub pack_dps: f64,
    /// The conditions it was used under most (what earlier steps left,
    /// its own, the enemy Poisoned), by their names.
    pub conditions: Vec<String>,
}

/// The rotation's outcome.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RotationResult {
    /// Damage per second once ailments have built up, on the main target.
    pub dps: f64,
    /// Enemies in the pack.
    pub pack: u32,
    /// Damage per second to the whole pack (as `dps` with one enemy).
    pub pack_dps: f64,
    /// Over the first cycle alone (the ramp up).
    pub first_cycle_dps: f64,
    pub cycle_seconds: f64,
    /// Seconds a cycle waits for cooldowns.
    pub waiting: f64,
    pub hit_dps: f64,
    /// By ailment: `Poison`, `Necrotic Poison`, `Bleed`, `Ignite`.
    pub ailment_dps: BTreeMap<String, f64>,
    pub steps: Vec<StepResult>,
    /// Poisons on the target at the end of a cycle: regular, Necrotic.
    pub poisons_at_end: (f64, f64),
    pub notes: Vec<String>,
    /// Settings a step was used under that PoB hasn't worked out yet (by
    /// step): the play-out used the step's first numbers for them.
    pub missing: Vec<(usize, Settings)>,
    /// When the enemies die ([`Rotation::kills`]): how fast they do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kills: Option<Kills>,
}

/// How fast a rotation whose enemies die kills them, over the same
/// stretch the DPS is measured over.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kills {
    /// Each enemy's life.
    pub life: f64,
    /// Enemies killed a second.
    pub killed_per_second: f64,
    /// Seconds to kill a whole pack (none: no enemy died).
    pub pack_seconds: Option<f64>,
    /// Plague Bursts a pack (none: no enemy died).
    pub bursts_per_pack: Option<f64>,
}

/// An ailment on the target.
#[derive(Debug, Clone)]
struct Instance {
    kind: String,
    /// How many (averages make fractions).
    weight: f64,
    /// PoB's damage per second for one, as the strongest of `pob_stacks`
    /// overlapping ([`AilmentNumbers::each_dps`]).
    each_dps: f64,
    /// One application's own, at the average roll
    /// ([`AilmentNumbers::single_dps`]; `each_dps` if PoB had none).
    single_dps: f64,
    /// The overlap PoB's `each_dps` is for (0: none known, `each_dps` is
    /// one application's).
    pob_stacks: f64,
    duration: f64,
    ends: f64,
    necrotic: bool,
    /// The step that inflicted it.
    source: usize,
    reinflict: Option<Reinflict>,
    /// Spread by a gas cloud (one at a time on a target).
    gas: bool,
}

/// Impales on an enemy, by the step that inflicted them.
#[derive(Debug, Clone)]
struct Impale {
    /// How many (averages make fractions).
    weight: f64,
    magnitude: f64,
    spectral: bool,
    source: usize,
}

/// The target: its ailments, and the limit on each kind.
#[derive(Default)]
struct Target {
    on: Vec<Instance>,
    /// Its Impales, the strongest first. They're taken as lasting until
    /// Extracted: the game's text gives Impale no duration of its own.
    impales: Vec<Impale>,
    limits: BTreeMap<String, f64>,
    /// Damage dealt, by source step and by ailment name.
    by_step: Vec<f64>,
    by_kind: BTreeMap<String, f64>,
    /// Its life, when the rotation's enemies die ([`Rotation::kills`]);
    /// none: it never dies.
    life: Option<f64>,
    /// All the damage it has taken (hits and ailments), against `life`.
    taken: f64,
    /// When it died (it takes nothing more from then on).
    died: Option<f64>,
    /// Its Plague (Bursting Plague), and the share of each step's poisons'
    /// damage per second that builds it (0: a step without the support),
    /// up to `plague_cap` of its life.
    plague: f64,
    plague_share: Vec<f64>,
    plague_cap: f64,
    /// What it had taken (by step, by ailment) when it became the main
    /// target, after the one before it died: only what it takes as the
    /// main target counts as the main target's ([`Play::mark`]).
    main_base: Vec<f64>,
    main_kinds_base: BTreeMap<String, f64>,
}

fn kind_name(i: &Instance) -> String {
    if i.necrotic {
        format!("Necrotic {}", i.kind)
    } else {
        i.kind.clone()
    }
}

/// How far up its roll range the strongest of `n` overlapping ailments
/// is, with `limit` of them counted (PoB's ailmentRollAverage, as a share):
/// the middle unless more overlap than count.
fn roll_up(n: f64, limit: f64) -> f64 {
    if n > limit && limit.is_finite() {
        (n - (limit - 1.0) / 2.0) / (n + 1.0)
    } else {
        0.5
    }
}

/// `i`'s damage per second as one of the `n` overlapping that `limit`
/// counts the strongest of ([`Target::rates`]); PoB's number is for its
/// `pob_stacks` overlapping under the limit `pob_limit` (the same, but
/// for a gas cloud's spread: the single strongest of the overlap).
fn strongest_of(i: &Instance, n: f64, limit: f64, pob_limit: f64) -> f64 {
    let pob = roll_up(i.pob_stacks, pob_limit) - 0.5;
    if pob <= 1e-9 {
        // PoB's number is one application's (no overlap past the limit
        // when used over and over): nothing to move along.
        return i.each_dps;
    }
    let here = roll_up(n, limit) - 0.5;
    (i.single_dps + (i.each_dps - i.single_dps) * here / pob).max(0.0)
}

impl Target {
    /// Each instance's share of its weight that deals damage now: all of a
    /// Necrotic one; the strongest of the rest, up to the limit.
    fn counted(&self) -> Vec<f64> {
        let mut share = vec![0.0; self.on.len()];
        let mut order: Vec<usize> = (0..self.on.len()).collect();
        order.sort_by(|&a, &b| self.on[b].each_dps.total_cmp(&self.on[a].each_dps));
        let mut used: BTreeMap<&str, f64> = BTreeMap::new();
        for i in order {
            let inst = &self.on[i];
            if inst.necrotic {
                share[i] = inst.weight;
                continue;
            }
            let limit = self
                .limits
                .get(&inst.kind)
                .copied()
                .unwrap_or(f64::INFINITY);
            let u = used.entry(inst.kind.as_str()).or_insert(0.0);
            let take = inst.weight.min((limit - *u).max(0.0));
            *u += take;
            share[i] = take;
        }
        share
    }

    /// Each instance's damage per second for one of it, now. One that
    /// always counts (Necrotic: turned, re-inflicted, spread) is one
    /// application at the average roll. One the limit picks from is the
    /// strongest of those overlapping, as PoB has it: PoB shifts the roll
    /// towards the top by how many overlap ("only top applications
    /// apply", CalcOffence's ailmentRollAverage: (n - (limit - 1) / 2) /
    /// (n + 1) of the way up past the limit, the middle at or under it).
    /// PoB's number is for the skill used over and over (`pob_stacks`
    /// overlapping); the overlap here is what the rotation plays out, so
    /// the number is moved along that same line from one application
    /// (the middle) to PoB's (its overlap). The damage is linear in the
    /// roll, so this is PoB's own rule at the rotation's overlap. Until the
    /// skill rotation audit (2026-12-18) every instance counted PoB's
    /// strongest-of-the-overlap number, Necrotic ones too, all of which
    /// count: about 1.5x too much for each of Ches's Necrotic poisons.
    ///
    /// The overlap is counted per step that inflicted them (since
    /// 2026-12-20): PoB's top-shifted roll is for one skill's own
    /// applications overlapping, and a weaker poison from another skill
    /// never becomes the strongest, so it can't push this one's roll up.
    /// Counting every poison of the kind let Cloud of Vipers' rare 373/s
    /// poison count as a second roll of Viper Strike's 11,445/s one on
    /// Ches's build (Atsak's Sight read +31% on packs, about +2% real).
    fn rates(&self) -> Vec<f64> {
        let mut overlap: BTreeMap<(&str, usize), f64> = BTreeMap::new();
        for i in self.on.iter().filter(|i| !i.necrotic) {
            *overlap.entry((i.kind.as_str(), i.source)).or_insert(0.0) += i.weight;
        }
        self.on
            .iter()
            .map(|i| {
                if i.necrotic {
                    return i.single_dps;
                }
                let limit = self.limits.get(&i.kind).copied().unwrap_or(f64::INFINITY);
                let n = overlap
                    .get(&(i.kind.as_str(), i.source))
                    .copied()
                    .unwrap_or(0.0);
                strongest_of(i, n, limit, limit)
            })
            .collect()
    }

    fn regular_poison(&self) -> f64 {
        self.on
            .iter()
            .filter(|i| i.kind == "Poison" && !i.necrotic)
            .map(|i| i.weight)
            .sum()
    }

    /// Whether the enemy counts as Poisoned now: more likely than not.
    /// Weights are averages (a 10% chance leaves a tenth of a poison), so
    /// each instance is taken as its chance of being there, and the enemy
    /// is Poisoned when at least one more likely than not is. Until the
    /// skill rotation audit (2026-12-18) any trace counted: one use of a
    /// 10% poison chance made every later use "on a Poisoned enemy". The
    /// same "more likely than not" flips [`Play::ailment_lately`].
    fn poisoned(&mut self, now: f64) -> bool {
        self.expire(now);
        let none: f64 = self
            .on
            .iter()
            .filter(|i| i.kind == "Poison")
            .map(|i| 1.0 - i.weight.clamp(0.0, 1.0))
            .product();
        1.0 - none >= 0.5
    }

    /// Ailments that have run out by `now` go, some coming back as
    /// Necrotic (from when each ran out).
    fn expire(&mut self, now: f64) {
        let mut back = Vec::new();
        self.on.retain(|i| {
            if i.ends > now + 1e-12 {
                return true;
            }
            if let (false, "Poison", Some(r)) = (i.necrotic, i.kind.as_str(), i.reinflict) {
                back.push(Instance {
                    weight: i.weight * r.chance,
                    duration: r.seconds,
                    ends: i.ends + r.seconds,
                    necrotic: true,
                    reinflict: None,
                    ..i.clone()
                });
            }
            false
        });
        let any = !back.is_empty();
        self.on.extend(back.into_iter().filter(|i| i.weight > 1e-9));
        if any {
            // One re-inflicted can itself have run out already.
            self.expire(now);
        }
    }

    /// Time passes from `now` to `until`: ailments deal damage, expire,
    /// and are re-inflicted.
    fn pass(&mut self, mut now: f64, until: f64) {
        // A dead enemy deals itself no more damage; it's taken off the
        // pack when the play-out next looks (Play::resolve_deaths).
        if self.died.is_some() {
            return;
        }
        self.expire(now);
        while now < until {
            let next = self
                .on
                .iter()
                .map(|i| i.ends)
                .filter(|&e| e > now && e < until)
                .fold(until, f64::min);
            let share = self.counted();
            let rates = self.rates();
            let mut dt = next - now;
            // An enemy that dies part way: its ailments deal damage only
            // until then. The rates hold over the slice (nothing runs out
            // in it), so the moment its life runs out is exact.
            let total: f64 = rates.iter().zip(&share).map(|(r, s)| r * s).sum();
            let mut dies = false;
            if let Some(life) = self.life
                && total > 0.0
                && self.taken + total * dt >= life
            {
                dt = ((life - self.taken) / total).clamp(0.0, dt);
                dies = true;
            }
            for ((inst, s), rate) in self.on.iter().zip(share).zip(rates) {
                let dealt = rate * s * dt;
                if dealt > 0.0 {
                    self.by_step[inst.source] += dealt;
                    *self.by_kind.entry(kind_name(inst)).or_insert(0.0) += dealt;
                    self.taken += dealt;
                    // "Poisoned enemies gain Plague over time": each
                    // second, the supported skill's poison adds its share
                    // of its damage per second, as the damage it deals
                    // (Necrotic ones too: a poison the supported skill
                    // inflicted stays its poison when Viper's Bite turns
                    // it, and so do Lethal Venom's re-inflicted ones;
                    // assumed, not checked in game). Its damage counted
                    // here is after the enemy's resistance, as PoB's
                    // poison DPS is: the game's text says "Damage per
                    // Second", which the tooltip shows the same way.
                    if inst.kind == "Poison" {
                        let s = self.plague_share.get(inst.source).copied().unwrap_or(0.0);
                        self.plague += dealt * s;
                    }
                }
            }
            if let Some(life) = self.life {
                self.plague = self.plague.min(self.plague_cap * life);
            }
            if dies {
                self.died = Some(now + dt);
                return;
            }
            now = next;
            self.expire(now);
        }
    }

    /// A hit of `damage` lands on it now: it dies if its life runs out.
    fn take_hit(&mut self, damage: f64, now: f64) {
        if self.died.is_some() || damage <= 0.0 {
            return;
        }
        self.taken += damage;
        if self.life.is_some_and(|l| self.taken >= l) {
            self.died = Some(now);
        }
    }

    /// A use's ailments land on the target at `now`: the chance that at
    /// least one did (each ailment's average per use taken as its chance,
    /// so 1 for a use that surely lands one).
    fn inflict(&mut self, numbers: &StepNumbers, source: usize, now: f64) -> f64 {
        self.expire(now);
        let mut missed = 1.0;
        for a in &numbers.ailments {
            if a.per_use <= 0.0 || a.each_dps <= 0.0 || a.duration <= 0.0 {
                continue;
            }
            let necrotic = a.kind == "Poison" && a.necrotic == Some(true);
            let mut weight = a.per_use;
            if !necrotic {
                if let Some(limit) = a.limit {
                    self.limits.insert(a.kind.clone(), limit);
                }
                // Only while none is on the target: one use's first hit
                // lands it, the rest can't.
                if a.kind == "Poison" && numbers.one_regular_poison {
                    weight = weight.min(1.0) * (1.0 - self.regular_poison().min(1.0));
                }
            }
            missed *= 1.0 - weight.clamp(0.0, 1.0);
            let gas = necrotic && a.gas == Some(true);
            if gas && weight > 1e-9 {
                // One from gas clouds at a time: the new one replaces it.
                self.on.retain(|i| !i.gas);
            }
            let duration = if gas {
                a.duration + a.cloud.filter(|c| c.is_finite() && *c > 0.0).unwrap_or(0.0)
            } else {
                a.duration
            };
            if weight > 1e-9 {
                self.on.push(Instance {
                    kind: a.kind.clone(),
                    weight,
                    each_dps: a.each_dps,
                    single_dps: a.single_dps.filter(|d| *d > 0.0).unwrap_or(a.each_dps),
                    pob_stacks: a.stacks.unwrap_or(0.0),
                    duration,
                    ends: now + duration,
                    necrotic,
                    source,
                    // A gas poison isn't re-inflicted (Lethal Venom's 50%
                    // chance is for a Necrotic Poison ending: a gas one
                    // would only take a cloud's slot again).
                    reinflict: if gas { None } else { numbers.reinflict },
                    gas,
                });
            }
        }
        1.0 - missed
    }

    /// A use leaves its Impales; past the limit ([`IMPALE_LIMIT`], or the
    /// use's own when lines raise it) the weakest go.
    fn impale(&mut self, n: &ImpaleNumbers, source: usize) {
        if n.per_use <= 1e-12 || n.magnitude <= 0.0 {
            return;
        }
        self.impales.push(Impale {
            weight: n.per_use,
            magnitude: n.magnitude,
            spectral: n.spectral,
            source,
        });
        self.impales
            .sort_by(|a, b| b.magnitude.total_cmp(&a.magnitude));
        // The newest use's limit stands for the user's: one build's
        // Impales, so every use has the same, the lines being global.
        let mut room = n.limit.unwrap_or(IMPALE_LIMIT).max(1.0);
        for i in &mut self.impales {
            i.weight = i.weight.min(room);
            room -= i.weight;
        }
        self.impales.retain(|i| i.weight > 1e-12);
    }

    /// `hits` attack hits Extract one Impale each, the strongest first
    /// ("Each extraction removes one, prioritizing stronger ones"): what
    /// came off, as Impales of the weight taken.
    fn extract(&mut self, hits: f64) -> Vec<Impale> {
        let mut left = hits;
        let mut out = Vec::new();
        for i in &mut self.impales {
            if left <= 1e-12 {
                break;
            }
            let take = i.weight.min(left);
            left -= take;
            i.weight -= take;
            out.push(Impale {
                weight: take,
                ..i.clone()
            });
        }
        self.impales.retain(|i| i.weight > 1e-12);
        out
    }

    /// The target's regular poisons become Necrotic, refreshed. Returns
    /// the damage those turned have still to deal (each at one
    /// application's rate, as a Necrotic one counts: [`Target::rates`],
    /// over its refreshed duration): the "total predicted damage" of the
    /// Necrotic Poison inflicted, which Viper's Bite's serpent asks for.
    fn turn_necrotic(&mut self, now: f64) -> f64 {
        let mut predicted = 0.0;
        for i in &mut self.on {
            if i.kind == "Poison" && !i.necrotic {
                i.necrotic = true;
                i.ends = now + i.duration;
                predicted += i.single_dps * i.weight * i.duration;
            }
        }
        predicted
    }
}

/// The running totals at a cycle's end.
struct Mark {
    hits: Vec<f64>,
    pack_hits: Vec<f64>,
    pack_ailments: Vec<f64>,
    ailments: Vec<f64>,
    kinds: BTreeMap<String, f64>,
    uses: Vec<u32>,
    poisoned: Vec<u32>,
    waited: f64,
    /// Enemies killed so far, with the share of its life each one still
    /// standing has lost (so a window's count isn't off by the enemy
    /// half dead at either end), and Plague Bursts gone off.
    killed: f64,
    bursts: u64,
}

fn use_time(n: &StepNumbers, step: &Step) -> f64 {
    if step.free {
        0.0
    } else {
        n.use_time
            .filter(|t| t.is_finite() && *t > 0.0)
            .unwrap_or(0.0)
    }
}

/// A condition a step left, while it lasts.
#[derive(Debug, Clone)]
struct Left {
    setting: String,
    /// Until this time (infinite: until the next attack).
    ends: f64,
    /// Not yet on: this long from the next attack.
    after_attack: Option<f64>,
    /// The use that left it (it doesn't count as its own next attack).
    by_use: u64,
}

/// The rotation being played out.
struct Play<'a> {
    steps: &'a [Step],
    numbers: &'a [StepAnswer],
    /// The pack: the main target first.
    enemies: Vec<Target>,
    /// Hit damage on the main target, and on the whole pack.
    hits: Vec<f64>,
    pack_hits: Vec<f64>,
    uses: Vec<u32>,
    poisoned_uses: Vec<u32>,
    /// When each of a skill's stored uses is up (one for most skills):
    /// the skill is ready when the soonest is.
    ready: BTreeMap<String, Vec<f64>>,
    /// The weapon set in hand (None until the first step that says).
    weapon_set: Option<u32>,
    /// Seconds spent swapping weapons, and the swap time seen.
    swapping: f64,
    swap_time: Option<f64>,
    /// Traps thrown in Stealth, waiting for it to end to go off (step).
    set_traps: Vec<usize>,
    now: f64,
    waited: f64,
    /// Conditions earlier steps left.
    left: Vec<Left>,
    uses_made: u64,
    /// Settings asked for that PoB hasn't worked out.
    missing: Vec<(usize, Settings)>,
    /// Each step's uses by their settings.
    used_under: Vec<BTreeMap<String, (u32, Settings)>>,
    /// The steps used by themselves, and for each, the Empowered attacks
    /// left ([`TriggerKind::AfterAmbush`]).
    triggered: &'a [Triggered],
    empowered: Vec<u32>,
    /// Each use that may have landed an ailment on the main target: when,
    /// and the chance it did. Kept as chances, not "landed or not", because
    /// a 40% poison chance used twice a second surely lands one every few
    /// seconds though no single use does (the build-math audit: such a skill never
    /// counted as having inflicted an ailment lately, so PoB never worked
    /// it out under the Shadow's Weak Points).
    ailments_landed: Vec<(f64, f64)>,
    /// When a projectile attack last hit.
    last_projectile_hit: f64,
    /// The main target's hits of the last 4 seconds that could crit: when,
    /// and each one's chance to have crit ([`Play::crit_lately`]).
    crits_landed: Vec<(f64, f64)>,
    /// Each Glory skill (by its step key) the rotation plays out: what it
    /// needs and builds, and the Glory it has now.
    glory_skills: BTreeMap<String, GloryFacts>,
    glory: BTreeMap<String, f64>,
    /// When each Glory skill last gained Glory from each enemy (the half
    /// second rule).
    glory_from_enemy: BTreeMap<(String, usize), f64>,
    /// Each step's uses left out for want of Glory.
    skipped: Vec<u32>,
    /// Triggered uses to come, at their time (step, when): a gas cloud's
    /// vipers bite over the cloud's whole duration ([`Play::pass`]).
    later: Vec<(f64, usize)>,
    /// The filler used instead while the main target isn't Poisoned.
    filler_unpoisoned: Option<usize>,
    /// The build's Darkness (any step's facts: the pool and its
    /// regeneration are the build's, the same on every step), none with
    /// the darkness patch off; the Darkness you have now, and when it was
    /// last brought up to date by its regeneration.
    darkness_build: Option<DarknessFacts>,
    darkness: f64,
    darkness_at: f64,
    /// The enemies' life when they die ([`Rotation::kills`]); none: they
    /// never do.
    life: Option<f64>,
    /// Enemies in a fresh pack.
    pack_size: usize,
    /// Each step's share of its poisons' damage that builds Plague, and
    /// the cap on Plague as a share of life ([`PlagueFacts`]).
    plague_share: Vec<f64>,
    plague_cap: f64,
    /// Plague Burst's step, if the build has Bursting Plague on a step's
    /// skill ([`TriggerKind::OnDeath`]).
    burst: Option<usize>,
    /// What the enemies that died had taken from their ailments (by step;
    /// the main targets' by step and by ailment), kept for the totals
    /// once they're off the pack.
    dead_by_step: Vec<f64>,
    dead_main_by_step: Vec<f64>,
    dead_main_kinds: BTreeMap<String, f64>,
    killed: u64,
    bursts: u64,
}

impl Play<'_> {
    /// Whether an ailment was inflicted on the main target in the past
    /// 8 seconds: more likely than not, over every use in that time. The
    /// condition is on or off for a use (PoB is asked for one or the
    /// other), so "more likely than not" is where it flips, as it was when
    /// one use had to land half an ailment on average.
    fn ailment_lately(&self, now: f64) -> bool {
        let missed: f64 = self
            .ailments_landed
            .iter()
            .filter(|(at, _)| now - at <= AILMENT_RECENTLY_SECONDS)
            .map(|(_, chance)| 1.0 - chance)
            .product();
        1.0 - missed >= 0.5
    }

    /// Whether you've dealt a Critical Hit in the last 4 seconds ([`CRIT_RECENTLY`]):
    /// more likely than not, over every use that hit the main target in
    /// that time, as [`Play::ailment_lately`]. A blend of the two answers
    /// by the chance would be closer for a build near the middle, but PoB
    /// is asked for the condition on or off, and every other condition the
    /// rotation plays out flips the same way; what matters most is that a
    /// build that crits often isn't credited "haven't crit recently" all
    /// the time, nor one that never crits "have".
    fn crit_lately(&self, now: f64) -> bool {
        let missed: f64 = self
            .crits_landed
            .iter()
            .filter(|(at, _)| now - at <= RECENTLY)
            .map(|(_, chance)| 1.0 - chance)
            .product();
        1.0 - missed >= 0.5
    }

    /// The conditions on now.
    fn active(&self) -> Vec<&str> {
        self.left
            .iter()
            .filter(|l| l.after_attack.is_none() && l.ends > self.now + 1e-12)
            .map(|l| l.setting.as_str())
            .collect()
    }

    /// After a use of `step`: an attack ends what lasts until it and
    /// starts what lasts from it (unless it keeps Stealth: `keeps`); then
    /// the step's own conditions.
    fn after_use(&mut self, step: &Step, at: f64, keeps: bool) {
        let this = self.uses_made;
        if !step.free && !keeps {
            self.left.retain_mut(|l| {
                if l.by_use == this {
                    return true;
                }
                if let Some(d) = l.after_attack.take() {
                    l.ends = at + d;
                    return true;
                }
                l.ends.is_finite()
            });
        }
        self.left
            .retain(|l| l.after_attack.is_some() || l.ends > at + 1e-12);
        for e in &step.effects {
            self.left.retain(|l| l.setting != e.setting);
            let (ends, after_attack) = match e.lasts {
                Lasts::NextAttack => (f64::INFINITY, None),
                Lasts::Seconds(d) => (at + d, None),
                Lasts::AfterNextAttack(d) => (f64::INFINITY, Some(d)),
            };
            self.left.push(Left {
                setting: e.setting.clone(),
                ends,
                after_attack,
                by_use: this,
            });
        }
    }

    /// Darkness regenerates up to `now` (Dark Fortune's always; Grim
    /// Bargain's while you've crit recently, taken as it is at `now` for
    /// the whole time since the last use: uses are a second or less apart).
    fn regen_darkness(&mut self, now: f64) {
        let Some(b) = &self.darkness_build else {
            return;
        };
        let dt = (now - self.darkness_at).max(0.0);
        self.darkness_at = now;
        let mut rate = b.regen.max(0.0);
        if b.regen_crit > 0.0 && self.crit_lately(now) {
            rate += b.regen_crit;
        }
        self.darkness = (self.darkness + rate * dt).min(b.max.max(0.0));
    }

    /// A use of step `i` under `settings` and the Darkness: a Dark Torture
    /// attack not already Ambushing spends its cost, when you have it, to
    /// count as Attacking from Stealth (Ambushing); an Ambushing use
    /// expends all the Darkness you have, which PoB is told
    /// ([`DARKNESS_EXPENDED`]). Nothing with the darkness patch off.
    ///
    /// Taken as the game's text reads, not yet checked in the game
    /// (2026-12-20): Dark Torture's 30 are part of the Darkness the ambush
    /// expends (its "30% less effect of Darkness" would mean nothing at the
    /// default 30 maximum otherwise), and its Ambush counts as any other
    /// (Viper Strike's Empowered attacks too). A triggered use (Virulent
    /// Burst) spends nothing: it is told what is there.
    fn spend_darkness(&mut self, i: usize, settings: &mut Settings) {
        let Some(b) = &self.darkness_build else {
            return;
        };
        let max = b.max.max(0.0);
        let step = &self.steps[i];
        let ambushing = |s: &Settings| s.get(AMBUSHING) == Some(&serde_json::Value::Bool(true));
        // The step's own facts: Dark Torture is a support on its skill, the
        // same whatever the settings, so the first variant says.
        let cost = self.numbers[i]
            .variants
            .first()
            .and_then(|v| v.darkness.as_ref())
            .and_then(|d| d.cost)
            .filter(|c| *c > 0.0);
        if !ambushing(settings)
            && !step.free
            && let Some(c) = cost
            && self.darkness + 1e-9 >= c
        {
            settings.insert(AMBUSHING.into(), true.into());
        }
        if !ambushing(settings) {
            return;
        }
        let expended = self.darkness.clamp(0.0, max);
        if !step.free {
            self.darkness = 0.0;
        }
        settings.insert(
            DARKNESS_EXPENDED.into(),
            darkness_setting(expended, max).into(),
        );
    }

    /// Whether step `i`'s skill lacks the Glory to be used now.
    fn glory_short(&self, i: usize) -> bool {
        let key = step_key(&self.steps[i]);
        match self.glory_skills.get(&key).and_then(|g| g.needs()) {
            Some(need) => self.glory.get(&key).copied().unwrap_or(0.0) + 1e-9 < need,
            None => false,
        }
    }

    /// A use of step `i` (numbers `n`, reaching `reach` enemies, now): its
    /// own skill spends its Glory, then what the use does feeds every
    /// Glory skill (its own too: Meginord's Pride builds from the
    /// supported skill's own hits). A pool never goes past what its skill
    /// needs (the game's maximum Glory; "maximum Glory is double" lines
    /// aren't counted).
    fn spend_and_build_glory(&mut self, i: usize, n: &StepNumbers, reach: usize, now: f64) {
        if self.glory_skills.is_empty() {
            return;
        }
        let own = step_key(&self.steps[i]);
        if let Some(g) = self.glory_skills.get(&own) {
            let spent = g.spent.or(g.required).unwrap_or(0.0);
            let pool = self.glory.entry(own).or_insert(0.0);
            *pool = (*pool - spent).max(0.0);
        }
        let Some(by) = n.glory.as_ref() else { return };
        let keys: Vec<String> = self.glory_skills.keys().cloned().collect();
        for key in keys {
            let g = &self.glory_skills[&key];
            let need = g.needs().unwrap_or(0.0);
            let mut gain = g.gain_from_life(by);
            for k in 0..reach {
                let power = if k == 0 {
                    by.enemy_power.max(0.0)
                } else {
                    PACK_ENEMY_POWER
                };
                let from = g.gain_from_enemy(by, power);
                if from <= 0.0 {
                    continue;
                }
                let last = self.glory_from_enemy.get(&(key.clone(), k)).copied();
                if last.is_none_or(|at| now - at >= GLORY_PER_ENEMY_SECONDS - 1e-9) {
                    gain += from;
                    self.glory_from_enemy.insert((key.clone(), k), now);
                }
            }
            let pool = self.glory.entry(key).or_insert(0.0);
            *pool = (*pool + gain).min(need);
        }
    }

    /// A use of step `i` (numbers `n`) on the first `reach` enemies: it
    /// leaves its Impales on each, or, an attack hit that can't Impale,
    /// Extracts one from each (or [`StepNumbers::extracts`], when lines
    /// add more: "Hits that can inflict Impale cannot Extract it"). One hit a use: a dual wielding strike's second hand
    /// isn't counted. An Extracted Impale's stored damage is dealt to its
    /// enemy, and is counted to the step that Impaled (what the Impale is
    /// worth is that skill's), as hit damage: it is added to the
    /// Extracting hit. A Spectral one explodes for 60% of it on that enemy
    /// and every other one in reach of 1.5 m; on a Poisoned enemy every
    /// Extraction erupts for 20% the same way. The pack is taken as
    /// standing within those 1.5 m, as for the serpent. The stored damage
    /// is "unscalable" and counted as it is: the enemy's armour and
    /// resistances aren't taken off.
    fn impale_or_extract(&mut self, i: usize, n: &StepNumbers, reach: usize, now: f64) {
        if let Some(imp) = &n.impales {
            for e in &mut self.enemies[..reach] {
                e.impale(imp, i);
            }
            return;
        }
        if !n.attack_hit {
            return;
        }
        let pack = self.enemies.len();
        for k in 0..reach {
            let poisoned = self.enemies[k].poisoned(now);
            for got in self.enemies[k].extract(n.extracts.unwrap_or(1.0)) {
                let own = got.magnitude * got.weight;
                let mut splash = 0.0;
                if got.spectral {
                    splash += SPECTRAL_EXPLOSION * own;
                }
                if poisoned {
                    splash += POISON_ERUPTION * own;
                }
                // The main target takes its own Impale's damage when it is
                // the one Extracted from, and every splash.
                let main = if k == 0 { own } else { 0.0 } + splash;
                self.hits[got.source] += main;
                self.pack_hits[got.source] += own + splash * pack as f64;
                // When the enemies die: the one Extracted from takes its
                // own, every one the splash.
                self.enemies[k].take_hit(own, now);
                if splash > 0.0 {
                    for e in &mut self.enemies {
                        e.take_hit(splash, now);
                    }
                }
            }
        }
    }

    fn ready_at(&self, i: usize) -> f64 {
        self.ready
            .get(&step_key(&self.steps[i]))
            .and_then(|uses| uses.iter().copied().reduce(f64::min))
            .unwrap_or(0.0)
    }

    /// Time passes from `from` to `until`: the enemies' ailments tick,
    /// and the uses scheduled meanwhile ([`Play::later`]: a gas cloud's
    /// vipers) happen in turn, each at its own time. `self.now` is the
    /// same after as before: the callers move it on.
    fn pass(&mut self, from: f64, until: f64) {
        let mut at = from;
        // The earliest use due before `until` (one due exactly then
        // happens in the pass after, from `until` on).
        while let Some(k) = (0..self.later.len())
            .filter(|&k| self.later[k].0 < until)
            .min_by(|&a, &b| self.later[a].0.total_cmp(&self.later[b].0))
        {
            let (when, step) = self.later.remove(k);
            let when = when.max(at);
            for e in &mut self.enemies {
                e.pass(at, when);
            }
            at = when;
            let was = self.now;
            self.now = when;
            // A triggered step: it takes no time.
            self.resolve_deaths(when);
            self.use_step(step);
            self.now = was;
        }
        for e in &mut self.enemies {
            e.pass(at, until);
        }
        self.resolve_deaths(until);
    }

    /// A fresh enemy, at full life with nothing on it.
    fn new_target(&self) -> Target {
        Target {
            by_step: vec![0.0; self.steps.len()],
            main_base: vec![0.0; self.steps.len()],
            life: self.life,
            plague_share: self.plague_share.clone(),
            plague_cap: self.plague_cap,
            ..Target::default()
        }
    }

    /// The enemies that have died go off the pack, each bursting with its
    /// Plague (Plague Burst, when its cooldown is up), which can kill
    /// more; the next enemy becomes the main target; a pack all dead is
    /// followed by a fresh one. Deaths are looked for after each use lands
    /// and at the end of each stretch of time ([`Play::pass`]): an enemy
    /// its ailments kill part way through a use bursts at the end of that
    /// use (a fraction of a second late, the same for every rotation).
    fn resolve_deaths(&mut self, now: f64) {
        if self.life.is_none() {
            return;
        }
        while let Some(k) = self.enemies.iter().position(|e| e.died.is_some()) {
            let dead = self.enemies.remove(k);
            self.killed += 1;
            for (t, d) in self.dead_by_step.iter_mut().zip(&dead.by_step) {
                *t += d;
            }
            if k == 0 {
                for (j, (t, d)) in self
                    .dead_main_by_step
                    .iter_mut()
                    .zip(&dead.by_step)
                    .enumerate()
                {
                    *t += d - dead.main_base.get(j).copied().unwrap_or(0.0);
                }
                for (kind, d) in &dead.by_kind {
                    let b = dead.main_kinds_base.get(kind).copied().unwrap_or(0.0);
                    *self.dead_main_kinds.entry(kind.clone()).or_insert(0.0) += d - b;
                }
                // The next enemy is the main target from now: what it
                // took before counts only for the pack.
                if let Some(next) = self.enemies.first_mut() {
                    next.main_base = next.by_step.clone();
                    next.main_kinds_base = next.by_kind.clone();
                }
            }
            self.burst_from(&dead, now);
        }
        if self.enemies.is_empty() {
            self.enemies = (0..self.pack_size).map(|_| self.new_target()).collect();
        }
    }

    /// Plague Burst from an enemy that died with Plague: physical damage
    /// equal to its Plague (PoB's hit for one Plague, times it) on every
    /// enemy around it, the rest of the pack. It has a 0.1 s cooldown and
    /// one stored use (PoB's numbers for it), so enemies that die at the
    /// same moment don't all burst.
    fn burst_from(&mut self, dead: &Target, now: f64) {
        let Some(b) = self.burst else {
            return;
        };
        if dead.plague <= 0.0 || self.ready_at(b) > now + 1e-9 {
            return;
        }
        let n = &self.numbers[b].variants[0];
        let per = n.plague_burst.unwrap_or(0.0).max(0.0);
        let damage = dead.plague * per;
        self.uses[b] += 1;
        self.bursts += 1;
        if let Some(cd) = n.cooldown.filter(|c| *c > 0.0) {
            self.spend_use(&self.steps[b], n, cd, now);
        }
        if damage <= 0.0 {
            return;
        }
        let reach = self.reach(self.steps[b].targets);
        let mut hit = 0;
        for e in self.enemies[..reach].iter_mut() {
            if e.died.is_none() {
                e.take_hit(damage, now);
                hit += 1;
            }
        }
        if hit > 0 {
            // The main target is the first of the rest: the dead one is
            // off the pack already.
            self.hits[b] += damage;
            self.pack_hits[b] += damage * hit as f64;
        }
    }

    /// How many enemies `n` (0: the whole pack) comes to.
    fn reach(&self, n: u32) -> usize {
        match n as usize {
            0 => self.enemies.len(),
            n => n.min(self.enemies.len()),
        }
    }

    fn wait_until(&mut self, at: f64) {
        if at > self.now {
            self.pass(self.now, at);
            self.waited += at - self.now;
            self.now = at;
        }
    }

    /// Step `i` is used now.
    fn use_step(&mut self, i: usize) {
        let step = &self.steps[i];
        // A step in the other weapon set: the weapons are swapped first
        // (a triggered step is used with whatever is in hand). The swap's
        // time passes like a use's, the enemies' ailments ticking on.
        if !step.free {
            self.swap_for(i);
        }
        let answer = &self.numbers[i];
        let now = self.now;
        self.uses_made += 1;
        self.regen_darkness(now);
        let (settings, poisoned) = self.settings_for(i, now);
        let ambushing = settings.get(AMBUSHING) == Some(&serde_json::Value::Bool(true));
        let n = answer.closest(&settings);
        let key = serde_json::to_string(&settings).unwrap_or_default();
        self.used_under[i].entry(key).or_insert((0, settings)).0 += 1;
        if poisoned {
            self.poisoned_uses[i] += 1;
        }
        self.uses[i] += 1;
        // A trap thrown in Stealth waits: "Traps cannot be triggered
        // while you are in Stealth". It goes off when Stealth ends (see
        // after_use), under the settings then (no longer Ambushing).
        let in_stealth = self.active().contains(&IN_STEALTH);
        let held = n.trap && !step.free && in_stealth;
        let mut turned = 0.0;
        let mut early = false;
        if held {
            self.set_traps.push(i);
        } else {
            (turned, early) = self.land(i, n, now);
            self.resolve_deaths(now);
        }
        if let Some(cd) = n.cooldown.filter(|c| *c > 0.0) {
            self.spend_use(step, n, cd, now);
        }
        // A skill that puts you in Stealth (it leaves "in Stealth" for the
        // next attack: Shroud, Bloodstalker) gains its Darkness as it does
        // (Conceal), for the ambush after it to expend.
        if step.effects.iter().any(|e| e.setting == IN_STEALTH)
            && let (Some(b), Some(d)) = (&self.darkness_build, &n.darkness)
        {
            self.darkness = (self.darkness + d.on_stealth.max(0.0)).min(b.max.max(0.0));
        }
        let t = use_time(n, step);
        self.after_use(step, now, n.keeps_stealth);
        if !held {
            self.trigger(i, n, ambushing, poisoned, turned, early);
            self.resolve_deaths(now);
        }
        // This use ended Stealth: the traps thrown in it go off, after
        // its own hit (an ambushing Viper Strike lands first).
        if !self.set_traps.is_empty() && !self.active().contains(&IN_STEALTH) {
            self.set_off_traps();
        }
        self.pass(now, now + t);
        self.now += t;
    }

    /// The settings step `i` is used under now (what earlier steps left,
    /// an ailment lately, a projectile hit lately, the main target
    /// Poisoned), noted as missing if PoB hasn't worked them out; and
    /// whether the main target is Poisoned.
    fn settings_for(&mut self, i: usize, now: f64) -> (Settings, bool) {
        let step = &self.steps[i];
        let poisoned = self.enemies[0].poisoned(now);
        let mut active = self.active();
        if self.ailment_lately(now) {
            active.push(AILMENT_RECENTLY);
        }
        if now - self.last_projectile_hit <= HIT_PROJECTILE_SECONDS {
            active.push(HIT_PROJECTILE_RECENTLY);
        }
        if self.crit_lately(now) {
            active.push(CRIT_RECENTLY);
        }
        let mut settings = step.settings_with(&active, poisoned);
        self.spend_darkness(i, &mut settings);
        if self.numbers[i].under(&settings).is_none()
            && !self
                .missing
                .iter()
                .any(|(at, s)| *at == i && *s == settings)
        {
            self.missing.push((i, settings.clone()));
        }
        (settings, poisoned)
    }

    /// What a use of step `i` does to the enemies at `now`: its hit, the
    /// poison spread, its ailments, poison turned Necrotic, Impales, Glory.
    /// Returns the Necrotic Poison damage turned on the main target and
    /// whether its Empowered burst was already used ([`Play::trigger`]).
    fn land(&mut self, i: usize, n: &StepNumbers, now: f64) -> (f64, bool) {
        let step = &self.steps[i];
        // A trap goes off in an area (Shrapnel Trap's shards 1.8 m, Poison
        // Trap's cloud 1.6 m and growing): the whole pack, unless the step
        // says how many it reaches (targets=N above one).
        let reach = if n.trap && step.targets == 1 {
            self.enemies.len()
        } else {
            self.reach(step.targets)
        };
        let hit = n.hit.unwrap_or(0.0).max(0.0);
        if n.projectile && hit > 0.0 {
            self.last_projectile_hit = now;
        }
        // A use that hits can crit: its chance counts for "crit recently"
        // on the uses after it (triggered ones too: a Virulent Burst or a
        // serpent's crit is yours as much as the attack's). Only the last
        // 4 seconds' are kept.
        if let Some(c) = n.crit_chance.filter(|c| hit > 0.0 && *c > 0.0) {
            self.crits_landed.push((now, c.min(1.0)));
        }
        self.crits_landed.retain(|(at, _)| now - at <= RECENTLY);
        self.hits[i] += hit;
        self.pack_hits[i] += hit * reach as f64;
        // The gas spreads what the main target has before this use's own.
        if let Some(to) = step.spread {
            self.spread(i, to, now);
        }
        // A use that turns poison Necrotic and is Empowered: its Virulent
        // Burst lands with its hit, before the turn, so the Bite turns
        // the burst's regular poison with the rest. Played after the
        // turn (until 2026-12-19), the burst's weak poison stayed on the
        // target, Lethal Venom's one-regular-poison rule refused the next
        // Viper Strike's, and the Bite after it turned too little to lure
        // the serpent: 2 of 4 Bites in a Shroud cycle, where Ches sees
        // every Bite after a Viper Strike bring it in game. Only for a
        // turning use: a Viper Strike's own poison lands first, and its
        // burst's (weaker) is the one refused, as before.
        let early = step.necrotic && !step.free;
        if early {
            self.fire_empowered(n);
        }
        // The burst may have killed some of the pack (when enemies die):
        // what's left is what this use reaches.
        let reach = reach.min(self.enemies.len());
        // The Necrotic Poison damage this use turned on the main target
        // (the one it stabs): what lures Viper's Bite's serpent.
        let mut turned = 0.0;
        for (k, e) in self.enemies[..reach].iter_mut().enumerate() {
            // An enemy that died earlier in this use (its own hit, a
            // burst) takes nothing more.
            if e.died.is_some() {
                continue;
            }
            e.take_hit(hit, now);
            let chance = e.inflict(n, i, now);
            if k == 0 && chance > 1e-9 {
                self.ailments_landed.push((now, chance));
            }
            if step.necrotic {
                let t = e.turn_necrotic(now);
                if k == 0 {
                    turned = t;
                }
            }
        }
        self.impale_or_extract(i, n, reach, now);
        self.spend_and_build_glory(i, n, reach, now);
        // Only the last 8 seconds' uses count (a long play-out would keep
        // thousands otherwise).
        self.ailments_landed
            .retain(|(at, _)| now - at <= AILMENT_RECENTLY_SECONDS);
        (turned, early)
    }

    /// The traps thrown in Stealth go off now that it has ended: each
    /// lands under the settings now, and what it triggers comes with it.
    fn set_off_traps(&mut self) {
        let now = self.now;
        for i in std::mem::take(&mut self.set_traps) {
            let (settings, poisoned) = self.settings_for(i, now);
            let n = self.numbers[i].closest(&settings);
            let (turned, early) = self.land(i, n, now);
            self.resolve_deaths(now);
            self.trigger(i, n, false, poisoned, turned, early);
            self.resolve_deaths(now);
        }
    }

    /// One of the stored uses of `step`'s skill is spent at `now`: the
    /// soonest up goes, and its cooldown starts once the uses already
    /// coming back are back (they come back one at a time, as PoE2's
    /// cooldowns with stored uses do: four Shrapnel Traps thrown at once
    /// are all back 4 cooldowns later, not one).
    fn spend_use(&mut self, step: &Step, n: &StepNumbers, cd: f64, now: f64) {
        let stored = n
            .stored_uses
            .filter(|u| u.is_finite() && *u >= 1.0)
            .map_or(1, |u| (u.round() as usize).min(20));
        let uses = self
            .ready
            .entry(step_key(step))
            .or_insert_with(|| vec![0.0; stored]);
        uses.resize(stored, 0.0);
        if let Some(k) = uses
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(b.1))
            .map(|(k, _)| k)
        {
            uses.remove(k);
        }
        let from = uses.iter().copied().fold(now, f64::max);
        uses.push(from + cd);
    }

    /// Before step `i` (not triggered): if its skill is worked out with
    /// the other weapon set than the one in hand, the weapons are swapped,
    /// which takes PoB's weapon swap time.
    fn swap_for(&mut self, i: usize) {
        let Some(n) = self.numbers[i].variants.first() else {
            return;
        };
        let Some(set) = n
            .weapon_set
            .filter(|s| s.is_finite() && *s >= 1.0)
            .map(|s| s.round() as u32)
        else {
            return;
        };
        if self.weapon_set.is_some_and(|w| w != set) {
            let t = n
                .swap_time
                .filter(|t| t.is_finite() && *t >= 0.0)
                .unwrap_or(WEAPON_SWAP_SECONDS);
            self.swap_time = Some(t);
            let now = self.now;
            self.pass(now, now + t);
            self.now += t;
            self.swapping += t;
        }
        self.weapon_set = Some(set);
    }

    /// A melee use spends one Empowered attack of each Ambush trigger
    /// that has some left, and its burst is used now. Called by a use that
    /// turns poison Necrotic before the turn (see [`Play::use_step`]); the
    /// rest spend theirs in [`Play::trigger`]. The ambushing use itself
    /// isn't Empowered: it sets the count, in [`Play::trigger`].
    fn fire_empowered(&mut self, n: &StepNumbers) {
        if !n.melee {
            return;
        }
        let mut fire = Vec::new();
        for (k, t) in self.triggered.iter().enumerate() {
            if matches!(t.kind, TriggerKind::AfterAmbush { .. }) && self.empowered[k] > 0 {
                self.empowered[k] -= 1;
                fire.push(t.step);
            }
        }
        for step in fire {
            self.use_step(step);
        }
    }

    /// What a use of step `i` triggers, used at once: Empowered attacks
    /// after an Ambush, hits when a cooldown is up, a gas cloud's uses, a
    /// serpent lured by the `turned` Necrotic Poison damage. `empowered`:
    /// this use's Empowered burst has already been used
    /// ([`Play::fire_empowered`]).
    fn trigger(
        &mut self,
        i: usize,
        n: &StepNumbers,
        ambushing: bool,
        poisoned: bool,
        turned: f64,
        empowered: bool,
    ) {
        let triggered = self.triggered;
        if triggered.iter().any(|t| t.step == i) {
            return;
        }
        let skill = &self.steps[i].skill;
        let hits = n.hit.unwrap_or(0.0) > 0.0;
        let mut fire = Vec::new();
        for (k, t) in triggered.iter().enumerate() {
            let by = t.by.contains(skill);
            match &t.kind {
                TriggerKind::AfterAmbush { attacks } => {
                    if !empowered && n.melee && !self.steps[i].free && self.empowered[k] > 0 {
                        self.empowered[k] -= 1;
                        fire.push((t.step, 1));
                    }
                    if by && ambushing {
                        // The ambushing skill's own count, from its gem's
                        // level (PoB, through the `vipers` patch): 3, 4
                        // from gem level 10, 5 from 20. Until 2026-12-19
                        // always 3, where Ches saw 4 in game.
                        self.empowered[k] = n
                            .empowers
                            .filter(|e| e.is_finite() && *e >= 0.0)
                            .map(|e| e.round() as u32)
                            .unwrap_or(*attacks);
                    }
                }
                TriggerKind::OnHit => {
                    if by && hits && self.ready_at(t.step) <= self.now + 1e-12 {
                        fire.push((t.step, 1));
                    }
                }
                TriggerKind::InCloud { seconds } => {
                    let every = self.numbers[t.step]
                        .variants
                        .first()
                        .and_then(|v| v.use_time)
                        .filter(|u| u.is_finite() && *u > 0.0);
                    if let (true, true, Some(every)) = (by, poisoned, every) {
                        // One bite every use time while the cloud lasts, the
                        // first as it forms. Scheduled, not all used now:
                        // until the skill rotation audit (2026-12-18) the
                        // cloud's 16 bites all landed the moment the Volley
                        // did, so their poisons overlapped and ran out
                        // together, and the poison limit counted one of
                        // them for its duration instead of one after
                        // another for the cloud's 8 s.
                        let times = (seconds / every).round() as u32;
                        for b in 0..times {
                            self.later.push((self.now + b as f64 * every, t.step));
                        }
                    }
                }
                TriggerKind::Serpent { hits } => {
                    // Only a use that turns poison: the gem's "Inflicting
                    // Necrotic Poison with total predicted damage of at
                    // least 10% of target's Ailment Threshold lures a
                    // serpent". Turning nothing (no regular poison on the
                    // target) lures none, whatever the threshold. The
                    // weights are averages, so a poison that is there
                    // half the time counts half: the serpent comes when
                    // what is expected to be turned reaches the threshold.
                    let threshold = n.serpent_threshold.unwrap_or(0.0).max(0.0);
                    if by && self.steps[i].necrotic && turned > 1e-9 && turned >= threshold {
                        fire.push((t.step, *hits));
                    }
                }
                // Not by a use: by a death (Play::resolve_deaths).
                TriggerKind::OnDeath => {}
            }
        }
        for (step, times) in fire {
            for _ in 0..times {
                self.use_step(step);
            }
        }
    }

    /// Step `i` comes next: while its cooldown runs, the filler step is
    /// used (if it takes time and is itself ready), else the time waits.
    fn next(&mut self, i: usize, filler: Option<usize>) {
        self.until_ready(i, filler);
        // Still short of Glory (nothing filled it): the step is left out
        // this time, as a player can't use it, and the rotation goes on.
        if self.glory_short(i) {
            self.skipped[i] += 1;
            return;
        }
        self.use_step(i);
    }

    /// The filler to use now while step `i` waits: the one for an enemy
    /// that isn't Poisoned if there is one and the enemy isn't, else the
    /// filler; one that is step `i`'s own skill, or takes no time, isn't.
    fn filler_now(&mut self, i: usize, filler: Option<usize>) -> Option<usize> {
        let unpoisoned = match self.filler_unpoisoned {
            Some(u) if !self.enemies[0].poisoned(self.now) => Some(u),
            _ => None,
        };
        [unpoisoned, filler].into_iter().flatten().find(|&f| {
            f != i
                && step_key(&self.steps[f]) != step_key(&self.steps[i])
                && use_time(&self.numbers[f].variants[0], &self.steps[f]) > 0.0
        })
    }

    /// The time until step `i` is ready passes: filled, or waited.
    fn until_ready(&mut self, i: usize, filler: Option<usize>) {
        // The filler also builds Glory for a step short of it, but only
        // while it does (it may build none) and at most so many uses: a
        // step whose Glory never comes is then left out (see next).
        let mut fills = 0;
        // "Ready" within a nanosecond: times are sums of floats, so a
        // cooldown an exact multiple of the filler's use time (6 s, ten
        // 0.6 s uses) came out a hair short and an eleventh use went in
        // (audit 2026-12-18). A real gap is never that small.
        const TICK: f64 = 1e-9;
        while (self.ready_at(i) > self.now + TICK || self.glory_short(i)) && fills < 1000 {
            // Picked again before every use: the poison on the enemy
            // decides between the two fillers, and it comes and goes.
            let Some(f) = self.filler_now(i, filler) else {
                break;
            };
            if self.glory_short(f) {
                break;
            }
            // The filler's own cooldown runs: wait for it if it is up
            // before step i is, then fill again (until the skill rotation
            // audit, 2026-12-18, the rest of step i's cooldown was waited
            // out whole). Up no sooner: step i comes first.
            let filler_ready = self.ready_at(f);
            if filler_ready > self.now + TICK {
                if filler_ready + TICK < self.ready_at(i) {
                    self.wait_until(filler_ready);
                    continue;
                }
                break;
            }
            let before = self.now;
            let key = step_key(&self.steps[i]);
            let had = self.glory.get(&key).copied().unwrap_or(0.0);
            let waiting = self.ready_at(i) > self.now;
            self.use_step(f);
            fills += 1;
            // Under the settings it was used with, it took no time (PoB
            // had none for them): it fills nothing, the rest is waited out.
            if self.now <= before {
                break;
            }
            // Used only for Glory, and it built none: stop.
            if !waiting && self.glory.get(&key).copied().unwrap_or(0.0) <= had + 1e-12 {
                break;
            }
        }
        let at = self.ready_at(i);
        // A hair's wait (float rounding, as above) isn't a wait.
        if at > self.now + 1e-9 {
            self.wait_until(at);
        }
    }

    /// The main target's strongest regular poison spreads to `to` other
    /// enemies (0: the rest of the pack) as a Necrotic Poison of its own,
    /// at full duration; counted to step `source`. As the game's text has
    /// it: a Necrotic Poison doesn't spread, and a target has one Necrotic
    /// Poison from gas clouds at a time (a new one replaces it).
    fn spread(&mut self, source: usize, to: u32, now: f64) {
        self.enemies[0].expire(now);
        let Some(strongest) = self.enemies[0]
            .on
            .iter()
            .filter(|i| i.kind == "Poison" && !i.necrotic && i.weight > 1e-9)
            .max_by(|a, b| a.each_dps.total_cmp(&b.each_dps))
            .cloned()
        else {
            return;
        };
        // The strongest of the main target's overlapping poisons, as one:
        // PoB's top-shifted number at the overlap there, one counted
        // (Target::rates). It counts whole on the others (Necrotic). Only
        // its own step's poisons overlap it: another skill's weaker poison
        // doesn't roll it up (see Target::rates).
        let overlap: f64 = self.enemies[0]
            .on
            .iter()
            .filter(|i| i.kind == "Poison" && !i.necrotic && i.source == strongest.source)
            .map(|i| i.weight)
            .sum();
        let limit = self.enemies[0]
            .limits
            .get("Poison")
            .copied()
            .unwrap_or(f64::INFINITY);
        let dps = strongest_of(&strongest, overlap, 1.0, limit);
        let others = self.enemies.len() - 1;
        let to = match to as usize {
            0 => others,
            n => n.min(others),
        };
        for e in &mut self.enemies[1..=to] {
            e.expire(now);
            e.on.retain(|i| !i.gas);
            e.on.push(Instance {
                weight: strongest.weight.min(1.0),
                ends: now + strongest.duration,
                each_dps: dps,
                single_dps: dps,
                pob_stacks: 0.0,
                necrotic: true,
                source,
                reinflict: None,
                gas: true,
                ..strongest.clone()
            });
        }
    }

    fn mark(&self) -> Mark {
        let mut pack_ailments = self.dead_by_step.clone();
        for e in &self.enemies {
            for (t, d) in pack_ailments.iter_mut().zip(&e.by_step) {
                *t += d;
            }
        }
        // The main target's: the main targets' that died, and what the
        // one now has taken since it became the main target (all of it,
        // when the enemies never die).
        let mut ailments = self.dead_main_by_step.clone();
        let mut kinds = self.dead_main_kinds.clone();
        if let Some(main) = self.enemies.first() {
            for (k, (t, d)) in ailments.iter_mut().zip(&main.by_step).enumerate() {
                *t += d - main.main_base.get(k).copied().unwrap_or(0.0);
            }
            for (kind, d) in &main.by_kind {
                let b = main.main_kinds_base.get(kind).copied().unwrap_or(0.0);
                *kinds.entry(kind.clone()).or_insert(0.0) += d - b;
            }
        }
        Mark {
            hits: self.hits.clone(),
            pack_hits: self.pack_hits.clone(),
            pack_ailments,
            ailments,
            kinds,
            uses: self.uses.clone(),
            poisoned: self.poisoned_uses.clone(),
            waited: self.waited,
            killed: self.killed as f64
                + self
                    .enemies
                    .iter()
                    .filter_map(|e| e.life.map(|l| (e.taken / l).clamp(0.0, 1.0)))
                    .sum::<f64>(),
            bursts: self.bursts,
        }
    }
}

/// Plays the rotation out: `numbers[i]` is PoB's answer for step `i`
/// (one variant, or with `Poisoned::Auto` the enemy not Poisoned then
/// Poisoned). The cycle is the first `cycle` steps; while one waits for
/// its cooldown, step `filler` (one of the cycle, or one after it) is
/// used over and over (none: the time waits). `pack` enemies stand in
/// reach (at least 1).
pub fn simulate(
    steps: &[Step],
    numbers: &[StepAnswer],
    cycle: usize,
    filler: Option<usize>,
    pack: u32,
) -> Result<RotationResult, String> {
    simulate_with(steps, numbers, cycle, filler, pack, &[])
}

/// [`simulate`], with the steps `triggered` used by themselves (each one
/// of `steps`, after the cycle and the filler).
pub fn simulate_with(
    steps: &[Step],
    numbers: &[StepAnswer],
    cycle: usize,
    filler: Option<usize>,
    pack: u32,
    triggered: &[Triggered],
) -> Result<RotationResult, String> {
    simulate_fillers(steps, numbers, cycle, filler, None, pack, triggered)
}

/// [`simulate_with`], with step `filler_unpoisoned` used instead of the
/// filler while the main target isn't Poisoned ([`Played`] has both).
pub fn simulate_fillers(
    steps: &[Step],
    numbers: &[StepAnswer],
    cycle: usize,
    filler: Option<usize>,
    filler_unpoisoned: Option<usize>,
    pack: u32,
    triggered: &[Triggered],
) -> Result<RotationResult, String> {
    simulate_all(
        steps,
        numbers,
        cycle,
        filler,
        filler_unpoisoned,
        pack,
        triggered,
        None,
    )
}

/// `rotation` played out ([`Rotation::played_with`] gives `played`) with
/// PoB's numbers `known`: its pack, and its enemies dying when it says
/// so ([`Rotation::kills`]), at its own life or PoB's.
pub fn simulate_rotation(
    rotation: &Rotation,
    played: &Played,
    known: &[StepAnswer],
) -> Result<RotationResult, String> {
    let life = if rotation.kills {
        let life = rotation.life_given().or_else(|| {
            known
                .iter()
                .flat_map(|a| &a.variants)
                .find_map(|v| v.enemy_life)
                .filter(|l| l.is_finite() && *l > 0.0)
        });
        Some(life.ok_or(
            "the enemies die, but no life is given for them and Path of Building has none",
        )?)
    } else {
        None
    };
    simulate_all(
        &played.steps,
        known,
        rotation.steps.len(),
        played.filler,
        played.filler_unpoisoned,
        rotation.pack(),
        &played.triggered,
        life,
    )
}

/// [`simulate_fillers`], the enemies dying at `life` each (none: never).
#[allow(clippy::too_many_arguments)]
fn simulate_all(
    steps: &[Step],
    numbers: &[StepAnswer],
    cycle: usize,
    filler: Option<usize>,
    filler_unpoisoned: Option<usize>,
    pack: u32,
    triggered: &[Triggered],
    life: Option<f64>,
) -> Result<RotationResult, String> {
    let triggered: Vec<Triggered> = triggered
        .iter()
        .filter(|t| t.step >= cycle && t.step < steps.len())
        .cloned()
        .collect();
    let triggered = triggered.as_slice();
    let pack = pack.clamp(1, PACK_MAX) as usize;
    let cycle = cycle.min(steps.len());
    if cycle == 0 {
        return Err("the rotation has no steps".into());
    }
    if steps.len() != numbers.len() {
        return Err("Path of Building answered for other steps".into());
    }
    for (step, answer) in steps.iter().zip(numbers) {
        if answer.variants.is_empty() {
            return Err(format!(
                "Path of Building has no numbers for {}",
                step.skill
            ));
        }
    }
    let filler = filler.filter(|&f| f < steps.len());
    let filler_unpoisoned = filler_unpoisoned.filter(|&f| f < steps.len());
    let cycle_busy: f64 = steps[..cycle]
        .iter()
        .zip(numbers)
        .map(|(s, a)| use_time(&a.variants[0], s) * s.times.max(1) as f64)
        .sum();
    let cooldown_max = numbers
        .iter()
        .filter_map(|a| a.variants[0].cooldown)
        .fold(0.0, f64::max);
    if cycle_busy <= 0.0 && cooldown_max <= 0.0 {
        return Err("every step is triggered: the rotation takes no time".into());
    }

    // Bursting Plague: Plague Burst's step, and the steps whose poisons
    // build Plague. The driver's facts say which skills the support is on
    // (the plague patch); without them (the patch off), the skills of the
    // burst's own socket group (its `by`) at the gem's 100%.
    let burst = triggered
        .iter()
        .find(|t| t.kind == TriggerKind::OnDeath)
        .map(|t| t.step);
    let plague_share: Vec<f64> = steps
        .iter()
        .zip(numbers)
        .map(|(step, answer)| {
            if burst.is_none() {
                return 0.0;
            }
            match answer.variants.iter().find_map(|v| v.plague.as_ref()) {
                Some(p) => p.share.max(0.0),
                None if triggered
                    .iter()
                    .any(|t| t.kind == TriggerKind::OnDeath && t.by.contains(&step.skill)) =>
                {
                    PLAGUE_SHARE
                }
                None => 0.0,
            }
        })
        .collect();
    let plague_cap = numbers
        .iter()
        .flat_map(|a| &a.variants)
        .find_map(|v| v.plague.as_ref().map(|p| p.cap))
        .filter(|c| c.is_finite() && *c >= 0.0)
        .unwrap_or(PLAGUE_CAP);
    let life = life.filter(|l| l.is_finite() && *l > 0.0);
    let mut play = Play {
        steps,
        numbers,
        enemies: Vec::new(),
        hits: vec![0.0; steps.len()],
        pack_hits: vec![0.0; steps.len()],
        uses: vec![0; steps.len()],
        poisoned_uses: vec![0; steps.len()],
        ready: BTreeMap::new(),
        weapon_set: None,
        swapping: 0.0,
        swap_time: None,
        set_traps: Vec::new(),
        now: 0.0,
        waited: 0.0,
        left: Vec::new(),
        uses_made: 0,
        missing: Vec::new(),
        used_under: vec![BTreeMap::new(); steps.len()],
        triggered,
        empowered: vec![0; triggered.len()],
        ailments_landed: Vec::new(),
        last_projectile_hit: f64::NEG_INFINITY,
        crits_landed: Vec::new(),
        glory_skills: glory_skills(steps, numbers),
        glory: BTreeMap::new(),
        glory_from_enemy: BTreeMap::new(),
        skipped: vec![0; steps.len()],
        later: Vec::new(),
        filler_unpoisoned,
        darkness_build: numbers
            .iter()
            .find_map(|a| a.variants.iter().find_map(|v| v.darkness.clone())),
        // You start with none: Darkness is only ever gained. (It decays
        // after 30 seconds without a gain; a rotation that gains any
        // gains it more often than that, and one that gains none has
        // none to lose, so the decay isn't played out.)
        darkness: 0.0,
        darkness_at: 0.0,
        life,
        pack_size: pack,
        plague_share,
        plague_cap,
        burst,
        dead_by_step: vec![0.0; steps.len()],
        dead_main_by_step: vec![0.0; steps.len()],
        dead_main_kinds: BTreeMap::new(),
        killed: 0,
        bursts: 0,
    };
    play.enemies = (0..pack).map(|_| play.new_target()).collect();
    // Cycles: until the ailments have long settled (a minute and a half,
    // and at least 6), measured over the second half.
    let mut cycle_starts = vec![0.0];
    let mut marks: Vec<Mark> = vec![play.mark()];
    let mut first_cycle_damage = 0.0;
    let mut end_poisons = (0.0, 0.0);
    let mut cycles = 0;
    // A cycle starts when its first step is used: the wait for that
    // step's cooldown (or the filler) belongs to the cycle before.
    while (cycles < 6 || play.now < 90.0) && cycles < 1000 {
        let cycle_began = play.now;
        for (i, step) in steps[..cycle].iter().enumerate() {
            for _ in 0..step.times.max(1) {
                play.next(i, filler);
            }
        }
        play.until_ready(0, filler);
        // Every step that takes time was left out for want of Glory:
        // nothing more can happen (the span check below says so).
        if play.now <= cycle_began {
            cycles += 1;
            cycle_starts.push(play.now);
            marks.push(play.mark());
            break;
        }
        cycles += 1;
        cycle_starts.push(play.now);
        marks.push(play.mark());
        if cycles == 1 {
            first_cycle_damage =
                play.hits.iter().sum::<f64>() + play.mark().ailments.iter().sum::<f64>();
        }
        end_poisons = play.enemies[0]
            .on
            .iter()
            .filter(|i| i.kind == "Poison")
            .fold((0.0, 0.0), |(r, n), i| {
                if i.necrotic {
                    (r, n + i.weight)
                } else {
                    (r + i.weight, n)
                }
            });
    }
    let from = cycles / 2;
    let span = cycle_starts[cycles] - cycle_starts[from];
    if span <= 0.0 {
        return Err("the rotation takes no time".into());
    }
    let Mark {
        hits: h1,
        pack_hits: ph1,
        pack_ailments: pa1,
        ailments: a1,
        kinds: k1,
        uses: u1,
        poisoned: p1,
        waited: w1,
        killed: kill1,
        bursts: b1,
    } = &marks[cycles];
    let Mark {
        hits: h0,
        pack_hits: ph0,
        pack_ailments: pa0,
        ailments: a0,
        kinds: k0,
        uses: u0,
        poisoned: p0,
        waited: w0,
        killed: kill0,
        bursts: b0,
    } = &marks[from];
    let measured = (cycles - from) as f64;
    let mut result = RotationResult {
        pack: pack as u32,
        cycle_seconds: span / measured,
        waiting: (w1 - w0) / measured,
        first_cycle_dps: first_cycle_damage / cycle_starts[1].max(1e-9),
        poisons_at_end: end_poisons,
        ..RotationResult::default()
    };
    for (kind, total) in k1 {
        let d = (total - k0.get(kind).copied().unwrap_or(0.0)) / span;
        if d > 1e-9 {
            result.ailment_dps.insert(kind.clone(), d);
        }
    }
    for (i, (step, answer)) in steps.iter().zip(numbers).enumerate() {
        let used = (u1[i] - u0[i]).max(1);
        let share = (p1[i] - p0[i]) as f64 / used as f64;
        let (most, mut conditions) = match play.used_under[i].values().max_by_key(|(n, _)| *n) {
            Some((_, settings)) => (
                answer.closest(settings),
                settings
                    .iter()
                    .filter(|(_, v)| **v == serde_json::Value::Bool(true))
                    .map(|(k, _)| setting_label(k))
                    .collect::<Vec<_>>(),
            ),
            None => (&answer.variants[0], Vec::new()),
        };
        conditions.extend(darkness_notes(&play.used_under[i]));
        if i >= cycle && u1[i] == u0[i] {
            continue;
        }
        let by_itself = triggered.iter().find(|t| t.step == i);
        let r = StepResult {
            label: match by_itself {
                Some(t) => format!("{} ({})", step.skill, t.kind.label(&t.by)),
                None if Some(i) == filler_unpoisoned => format!(
                    "{}, while a cooldown runs and the enemy isn't Poisoned",
                    step.label()
                ),
                None if i >= cycle => format!("{}, while a cooldown runs", step.label()),
                None => step.label(),
            },
            name: most.name.clone().unwrap_or_else(|| step.skill.clone()),
            use_time: use_time(most, step),
            cooldown: most.cooldown,
            // Plague Burst's own numbers have no hit (its damage is of the
            // Plague on each enemy that died): its average burst instead.
            hit: if Some(i) == burst && u1[i] > u0[i] {
                (h1[i] - h0[i]) / (u1[i] - u0[i]) as f64
            } else {
                most.hit.unwrap_or(0.0)
            },
            hit_dps: (h1[i] - h0[i]) / span,
            ailment_dps: (a1[i] - a0[i]) / span,
            poisoned_share: share,
            uses_per_cycle: (u1[i] - u0[i]) as f64 / measured,
            pack_dps: (ph1[i] - ph0[i] + pa1[i] - pa0[i]) / span,
            conditions,
        };
        result.hit_dps += r.hit_dps;
        result.pack_dps += r.pack_dps;
        result.steps.push(r);
    }
    result.dps = result.hit_dps + result.ailment_dps.values().sum::<f64>();
    if let Some(life) = play.life {
        let killed = kill1 - kill0;
        let packs = killed / pack as f64;
        result.kills = Some(Kills {
            life,
            killed_per_second: killed / span,
            pack_seconds: (packs > 0.0).then(|| span / packs),
            bursts_per_pack: (packs > 0.0).then(|| (b1 - b0) as f64 / packs),
        });
        if killed <= 0.0 {
            result.notes.push(format!(
                "No enemy died in {span:.0} s: each has {} life.",
                crate::pob::dps_number(life)
            ));
        }
    } else if burst.is_some_and(|b| play.plague_share.iter().any(|s| *s > 0.0) && b < steps.len()) {
        result.notes.push(
            "Plague Burst goes off only when an enemy dies: tick \"Enemies die\" to count it."
                .into(),
        );
    }
    result.missing = std::mem::take(&mut play.missing);
    if result.waiting > 0.05 {
        result.notes.push(format!(
            "Each cycle waits {:.1} s for a cooldown: a step to use meanwhile would add damage.",
            result.waiting
        ));
    }
    // Swapping weapons is counted in each cycle's time: said, as nothing
    // else on the result shows it.
    if let Some(t) = play.swap_time.filter(|_| play.swapping > 1e-9) {
        result.notes.push(format!(
            "Swapping weapons ({t:.2} s each time, Path of Building's weapon swap speed) takes {:.2} s of each cycle.",
            play.swapping / cycles as f64
        ));
    }
    if steps
        .iter()
        .zip(numbers)
        .any(|(s, a)| !s.free && a.variants.iter().any(|v| v.trap))
    {
        result.notes.push(
            "Traps are thrown without breaking Stealth and go off once it ends (the game's \"Traps cannot be triggered while you are in Stealth\"); out of Stealth they go off as they land, the enemy standing on them.".into(),
        );
    }
    for (i, step) in steps.iter().enumerate() {
        let skipped = play.skipped[i];
        if skipped > 0 {
            let need = play
                .glory_skills
                .get(&step_key(step))
                .and_then(|g| g.needs())
                .unwrap_or(0.0);
            let tried = skipped + play.uses[i];
            // Never used: nothing builds its Glory (Zerphi's Infamy on a
            // Mana skill); else not as fast as the rotation would use it.
            let why = if play.uses[i] == 0 {
                "nothing in the rotation builds it"
            } else {
                "the rotation doesn't build it that fast"
            };
            result.notes.push(format!(
                "{} was left out {skipped} of {tried} times: it needs {need:.0} Glory and {why}.",
                step.skill
            ));
        }
    }
    for (step, answer) in steps.iter().zip(numbers) {
        let g = answer.variants[0].glory.as_ref();
        if let Some(g) =
            g.filter(|g| g.required.is_some_and(|r| r > 0.0) && !g.not_modelled.is_empty())
        {
            let what = g.not_modelled.join(", ").replace('_', " ");
            result.notes.push(format!(
                "{} builds its Glory from {what}, which the rotation doesn't count: it's used as if its Glory were always there.",
                step.skill
            ));
        }
    }
    if pack == 1 {
        result.pack_dps = result.dps;
    }
    for (step, answer) in steps.iter().zip(numbers) {
        let n = &answer.variants[0];
        if !step.free
            && n.hit.unwrap_or(0.0) <= 0.0
            && n.ailments.is_empty()
            && n.impales.is_none()
            && n.cooldown.is_none()
        {
            result.notes.push(format!(
                "Path of Building has no damage for {}: it only takes time here.",
                step.skill
            ));
        }
    }
    Ok(result)
}

/// The rotation's Glory skills (each step's skill that needs Glory, by
/// its step key: steps of one skill share one pool, as they share a
/// cooldown). Read from each step's first variant: a skill's Glory stats
/// don't change with the step's settings.
/// What a step's uses did with Darkness, for its conditions: how often it
/// Ambushed when that wasn't most of the time (a Dark Torture strike
/// Ambushing once in a while doesn't show among the conditions it was
/// used under most), and the Darkness its ambushes expended on average.
/// Over the whole play-out, the first cycles too. Nothing when no use
/// was told the Darkness (the darkness patch off).
fn darkness_notes(used: &BTreeMap<String, (u32, Settings)>) -> Vec<String> {
    let (mut uses, mut ambushes, mut told, mut expended) = (0u32, 0u32, 0u32, 0.0);
    for (n, s) in used.values() {
        uses += n;
        if s.get(AMBUSHING) == Some(&serde_json::Value::Bool(true)) {
            ambushes += n;
            if let Some(d) = s.get(DARKNESS_EXPENDED).and_then(|v| v.as_f64()) {
                told += n;
                expended += d * *n as f64;
            }
        }
    }
    let mut notes = Vec::new();
    if told == 0 {
        return notes;
    }
    if ambushes * 2 <= uses {
        notes.push(format!(
            "Ambushing on {:.0}% of uses",
            100.0 * ambushes as f64 / uses as f64
        ));
    }
    notes.push(format!(
        "{:.0} Darkness expended an ambush",
        expended / told as f64
    ));
    notes
}

/// The Darkness expended, as PoB is asked for it: a whole pool when it
/// is full (the maximum, whatever it is: 30, 37 with a Phantom Kris),
/// else to the nearest 5. Rounded so a few settings cover a rotation: each
/// one is a separate PoB calculation, the rounds of asks are capped (four),
/// and regeneration fills the pool to a different fraction every use. Off
/// by at most 2.5 Darkness: 5% more damage on that one Ambushing hit.
fn darkness_setting(expended: f64, max: f64) -> i64 {
    if expended >= max - 1e-6 {
        return max.round() as i64;
    }
    ((expended / 5.0).round() * 5.0).min(max) as i64
}

fn glory_skills(steps: &[Step], numbers: &[StepAnswer]) -> BTreeMap<String, GloryFacts> {
    let mut out = BTreeMap::new();
    for (step, answer) in steps.iter().zip(numbers) {
        if let Some(g) = answer.variants.first().and_then(|v| v.glory.as_ref())
            && g.needs().is_some()
        {
            out.entry(step_key(step)).or_insert_with(|| g.clone());
        }
    }
    out
}

/// Steps of one skill share its cooldown.
fn step_key(step: &Step) -> String {
    step.skill.clone()
}

/// Each step's skill used alone, over and over: its damage per second as
/// the same timeline has it, to set beside the rotation's.
pub fn alone(steps: &[Step], numbers: &[StepAnswer], pack: u32) -> Vec<(String, f64, f64)> {
    let mut out: Vec<(String, f64, f64)> = Vec::new();
    for (step, answer) in steps.iter().zip(numbers) {
        if step.free || out.iter().any(|(s, _, _)| *s == step.skill) {
            continue;
        }
        // Not every use can Ambush: alone, it's used out of Stealth, and
        // leaves nothing for itself.
        if step.ambush {
            continue;
        }
        let one = Step {
            times: 1,
            effects: Vec::new(),
            ..step.clone()
        };
        if let Ok(r) = simulate(
            std::slice::from_ref(&one),
            std::slice::from_ref(answer),
            1,
            None,
            pack,
        ) {
            out.push((step.skill.clone(), r.dps, r.pack_dps));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(use_time: f64, hit: f64, ailments: Vec<AilmentNumbers>) -> StepNumbers {
        StepNumbers {
            name: None,
            use_time: Some(use_time),
            cooldown: None,
            hit: Some(hit),
            mana_cost: None,
            ailments,
            reinflict: None,
            one_regular_poison: false,
            melee: false,
            projectile: false,
            glory: None,
            empowers: None,
            serpent_threshold: None,
            impales: None,
            attack_hit: false,
            extracts: None,
            keeps_stealth: false,
            stored_uses: None,
            weapon_set: None,
            swap_time: None,
            trap: false,
            crit_chance: None,
            darkness: None,
            plague: None,
            plague_burst: None,
            enemy_life: None,
        }
    }

    /// A step's numbers with Glory: what it needs (0: not a Glory skill),
    /// the share of Life spent it turns into Glory, the share of an
    /// enemy's Power per attack hit, and what one use does.
    fn glory(
        use_time: f64,
        hit: f64,
        required: f64,
        life_share: f64,
        attack_hit_share: f64,
        life_spent: f64,
    ) -> StepNumbers {
        let mut share = BTreeMap::new();
        if life_share > 0.0 {
            share.insert("life".to_string(), life_share);
        }
        let mut power_share = BTreeMap::new();
        if attack_hit_share > 0.0 {
            power_share.insert("attack_hit".to_string(), attack_hit_share);
        }
        StepNumbers {
            glory: Some(GloryFacts {
                required: (required > 0.0).then_some(required),
                spent: (required > 0.0).then_some(required),
                share,
                power_share,
                hits: vec!["hit".into(), "attack_hit".into()],
                life_spent,
                enemy_power: 20.0,
                ..GloryFacts::default()
            }),
            ..numbers(use_time, hit, Vec::new())
        }
    }

    /// Zerphi's Infamy on a skill (50 Glory, 5% of Life spent) beside a
    /// skill that costs Mana: nothing builds its Glory, so it's never used
    /// (Ches's Viper Strike, 2026-12-18), and the rotation says why.
    #[test]
    fn a_glory_skill_nothing_feeds_is_left_out() {
        let steps = [step("Mana skill"), step("Zerphi skill")];
        let n = [
            one(glory(1.0, 100.0, 0.0, 0.0, 0.0, 0.0)),
            one(glory(1.0, 1000.0, 50.0, 0.05, 0.0, 0.0)),
        ];
        let r = sim(&steps, &n, None).unwrap();
        assert!(close(r.dps, 100.0), "{}", r.dps);
        assert!(
            r.notes
                .iter()
                .any(|n| n.contains("Zerphi skill was left out")),
            "{:?}",
            r.notes
        );
    }

    /// A step spending 200 Life a use feeds 10 Glory to the 50 the Glory
    /// skill needs: it's used once every 5 cycles.
    #[test]
    fn life_spent_by_another_step_builds_glory() {
        let steps = [step("Blood skill"), step("Zerphi skill")];
        let n = [
            one(glory(1.0, 100.0, 0.0, 0.0, 0.0, 200.0)),
            one(glory(1.0, 1000.0, 50.0, 0.05, 0.0, 0.0)),
        ];
        let r = sim(&steps, &n, None).unwrap();
        let per = |name: &str| {
            r.steps
                .iter()
                .find(|s| s.label.starts_with(name))
                .map(|s| s.uses_per_cycle)
                .unwrap_or(0.0)
        };
        let ratio = per("Zerphi skill") / per("Blood skill");
        assert!((ratio - 0.2).abs() < 0.02, "{ratio}");
    }

    /// Meginord's Pride (30 Glory, half the enemy's Power per attack hit)
    /// builds from every attack hit, its own skill's too: against a boss
    /// (Power 20) another attack's hit and its own give 10 each. A use
    /// leaves 10 (30 spent, its own hit back), the next cycle's attack
    /// makes 20 (left out), the one after 30: used every other cycle.
    /// Each enemy feeds it at most once every half
    /// second: an attack taking 0.1 s gives far less than one taking 1 s.
    #[test]
    fn attack_hits_build_glory_by_the_enemys_power_at_most_twice_a_second() {
        let steps = [step("Attack"), step("Meginord skill")];
        let n = [
            one(glory(1.0, 100.0, 0.0, 0.0, 0.0, 0.0)),
            one(glory(1.0, 1000.0, 30.0, 0.0, 0.5, 0.0)),
        ];
        let r = sim(&steps, &n, None).unwrap();
        let uses = r
            .steps
            .iter()
            .find(|s| s.label.starts_with("Meginord skill"))
            .unwrap()
            .uses_per_cycle;
        assert!((uses - 0.5).abs() < 0.05, "{uses}");
        // The fast attack: three in 0.3 s give 10, not 30.
        let steps = [
            Step {
                times: 3,
                ..step("Attack")
            },
            step("Meginord skill"),
        ];
        let n = [
            one(glory(0.1, 100.0, 0.0, 0.0, 0.0, 0.0)),
            one(glory(1.0, 1000.0, 30.0, 0.0, 0.5, 0.0)),
        ];
        let fast = sim(&steps, &n, None).unwrap();
        let uses = fast
            .steps
            .iter()
            .find(|s| s.label.starts_with("Meginord skill"))
            .unwrap()
            .uses_per_cycle;
        assert!(uses < 0.9, "{uses}");
    }

    /// Hammer of the Gods builds Glory from heavy stuns, which the
    /// rotation can't count: it's played as PoB has it (always ready),
    /// not left out, and the rotation says so.
    #[test]
    fn a_glory_skill_whose_sources_cant_be_counted_is_always_ready() {
        let steps = [step("Attack"), step("Hammer")];
        let mut hammer = glory(1.0, 1000.0, 20.0, 0.0, 0.0, 0.0);
        if let Some(g) = hammer.glory.as_mut() {
            g.not_modelled = vec!["heavy_stun".into()];
        }
        let n = [one(glory(1.0, 100.0, 0.0, 0.0, 0.0, 0.0)), one(hammer)];
        let r = sim(&steps, &n, None).unwrap();
        assert!(close(r.dps, 550.0), "{}", r.dps);
        assert!(
            r.notes.iter().any(|n| n.contains("heavy stun")),
            "{:?}",
            r.notes
        );
    }

    fn poison(per_use: f64, each_dps: f64, duration: f64, limit: Option<f64>) -> AilmentNumbers {
        AilmentNumbers {
            kind: "Poison".into(),
            per_use,
            each_dps,
            single_dps: None,
            stacks: None,
            duration,
            limit,
            necrotic: None,
            gas: None,
            cloud: None,
        }
    }

    fn sim(
        steps: &[Step],
        numbers: &[StepAnswer],
        filler: Option<usize>,
    ) -> Result<RotationResult, String> {
        simulate(steps, numbers, steps.len(), filler, 1)
    }

    fn one(n: StepNumbers) -> StepAnswer {
        StepAnswer {
            variants: vec![n],
            asked: Vec::new(),
        }
    }

    fn step(skill: &str) -> Step {
        Step {
            skill: skill.into(),
            poisoned: Poisoned::No,
            ..Step::default()
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-6 * b.abs().max(1.0)
    }

    #[test]
    fn one_target_steps_leave_the_pack_alone() {
        let steps = [step("A")];
        let n = [one(numbers(1.0, 100.0, vec![poison(1.0, 50.0, 2.0, None)]))];
        let single = simulate(&steps, &n, 1, None, 1).unwrap();
        let pack = simulate(&steps, &n, 1, None, 5).unwrap();
        assert!(close(pack.dps, single.dps));
        assert!(close(pack.pack_dps, single.dps));
        assert_eq!(pack.pack, 5);
        assert!(close(single.pack_dps, single.dps));
    }

    #[test]
    fn a_step_reaching_the_pack_deals_its_damage_to_each() {
        let steps = [Step {
            targets: 0,
            ..step("A")
        }];
        let n = [one(numbers(1.0, 100.0, vec![poison(1.0, 50.0, 2.0, None)]))];
        let r = simulate(&steps, &n, 1, None, 4).unwrap();
        // 100 hit + 2 stacks of 50 (no limit) a second, on each of 4.
        assert!(close(r.dps, 200.0), "{}", r.dps);
        assert!(close(r.pack_dps, 800.0), "{}", r.pack_dps);
        let three = simulate(
            &[Step {
                targets: 3,
                ..step("A")
            }],
            &n,
            1,
            None,
            4,
        )
        .unwrap();
        assert!(close(three.pack_dps, 600.0), "{}", three.pack_dps);
    }

    #[test]
    fn a_spread_puts_the_strongest_poison_on_the_others_as_necrotic() {
        // A poisons the main target (1 s, 10 s poison of 30/s); B spreads it.
        let steps = [
            step("A"),
            Step {
                spread: Some(0),
                ..step("B")
            },
        ];
        let n = [
            one(numbers(1.0, 0.0, vec![poison(1.0, 30.0, 10.0, Some(1.0))])),
            one(numbers(1.0, 0.0, vec![])),
        ];
        let r = simulate(&steps, &n, 2, None, 3).unwrap();
        // Main target: one poison held at the limit (30/s). The other two:
        // one Necrotic copy from the gas at a time, 30/s each.
        assert!(close(r.dps, 30.0), "{}", r.dps);
        assert!(close(r.pack_dps, 90.0), "{}", r.pack_dps);
        // Counted to the step that spread it.
        assert!(close(r.steps[1].pack_dps, 60.0), "{}", r.steps[1].pack_dps);
        let two = simulate(
            &[
                steps[0].clone(),
                Step {
                    spread: Some(1),
                    ..step("B")
                },
            ],
            &n,
            2,
            None,
            3,
        )
        .unwrap();
        assert!(close(two.pack_dps, 60.0), "{}", two.pack_dps);
        // A Necrotic poison doesn't spread: after a step turns it, nothing.
        let turned = simulate(
            &[
                steps[0].clone(),
                Step {
                    necrotic: true,
                    ..step("C")
                },
                steps[1].clone(),
            ],
            &[n[0].clone(), one(numbers(1.0, 0.0, vec![])), n[1].clone()],
            3,
            None,
            3,
        )
        .unwrap();
        assert!(
            close(turned.steps[2].pack_dps, 0.0),
            "{}",
            turned.steps[2].pack_dps
        );
    }

    /// A weak poison from another skill on the main target doesn't make
    /// the strongest poison a gas cloud spreads any stronger (found on
    /// Ches's build, 2026-12-20: with Atsak's Sight, Cloud of Vipers' rare
    /// Ambushing poison of 373/s counted as a second roll of Viper
    /// Strike's 11,445/s, and Pestilent Volley's spread rose 1.55x). PoB's
    /// top-shifted roll is for one skill's own applications overlapping: a
    /// poison that never beats the strongest doesn't move its roll.
    #[test]
    fn a_weak_poison_from_another_skill_doesnt_roll_the_spread_up() {
        // A: a poison of 50/s on average, 100/s as the strongest of 3
        // overlapping (PoB's number), limit 1, 10 s; used once a cycle.
        let mut strong = poison(1.0, 100.0, 10.0, Some(1.0));
        strong.single_dps = Some(50.0);
        strong.stacks = Some(3.0);
        let mut weak = poison(1.0, 1.0, 10.0, Some(1.0));
        weak.single_dps = Some(1.0);
        weak.stacks = Some(1.0);
        let spread = Step {
            spread: Some(0),
            ..step("B")
        };
        let run = |with_weak: bool| {
            let second = if with_weak {
                one(numbers(1.0, 0.0, vec![weak.clone()]))
            } else {
                one(numbers(1.0, 0.0, vec![]))
            };
            simulate(
                &[step("A"), step("W"), spread.clone()],
                &[
                    one(numbers(1.0, 0.0, vec![strong.clone()])),
                    second,
                    one(numbers(1.0, 0.0, vec![])),
                ],
                3,
                None,
                3,
            )
            .unwrap()
        };
        let (alone, with_weak) = (run(false), run(true));
        assert!(
            close(with_weak.steps[2].pack_dps, alone.steps[2].pack_dps),
            "spread {} -> {}",
            alone.steps[2].pack_dps,
            with_weak.steps[2].pack_dps
        );
        // Nor A's own poison on the main target.
        assert!(
            close(with_weak.steps[0].ailment_dps, alone.steps[0].ailment_dps),
            "A {} -> {}",
            alone.steps[0].ailment_dps,
            with_weak.steps[0].ailment_dps
        );
    }

    #[test]
    fn pack_settings_read_from_the_command_line() {
        let s = Step::parse("Pestilent Volley+targets=all+spread=2").unwrap();
        assert_eq!((s.targets, s.spread), (0, Some(2)));
        assert_eq!(
            s.label(),
            "Pestilent Volley (reaches the whole pack, spreads poison to 2 enemies)"
        );
        assert_eq!(Step::parse("Pestilent Volley").unwrap().spread, Some(0));
        assert_eq!(
            Step::parse("Pestilent Volley+spread=none").unwrap().spread,
            None
        );
        assert!(Step::parse("A+targets=many").is_err());
        let r = Rotation::default();
        assert_eq!(r.pack(), 1);
    }

    #[test]
    fn rotations_kept_before_the_pack_spread_as_their_skill_does() {
        let old =
            r#"{"builds":{"b":{"steps":[{"skill":"Pestilent Volley"},{"skill":"Viper Strike"}]}}}"#;
        let kept = Kept::read(old).unwrap();
        let steps = &kept.builds["b"].steps;
        assert_eq!((steps[0].spread, steps[1].spread), (Some(0), None));
        // Kept since: none stays none.
        let mut r = kept.builds["b"].clone();
        r.steps[0].spread = None;
        let text = serde_json::to_string(&Kept {
            builds: [("b".to_owned(), r)].into(),
            ..Kept::default()
        })
        .unwrap();
        assert_eq!(Kept::read(&text).unwrap().builds["b"].steps[0].spread, None);
    }

    #[test]
    fn a_build_keeps_several_named_rotations_one_picked() {
        let mut kept = Kept::default();
        let key = "b";
        // A rotation kept before names: shown as the first.
        kept.set_picked(
            key,
            &Rotation {
                steps: vec![Step::new("Viper Strike")],
                ..Rotation::default()
            },
        );
        assert_eq!(kept.names(key), vec!["Rotation"]);
        assert_eq!(kept.add(key), "Rotation 2");
        assert_eq!(kept.names(key), vec!["Rotation 2", "Rotation"]);
        assert!(kept.builds[key].steps.is_empty());
        // Renamed and given steps.
        let mut boss = kept.builds[key].clone();
        boss.name = "Bossing".into();
        boss.steps = vec![Step::new("Shroud")];
        kept.set_picked(key, &boss);
        assert!(kept.pick(key, "Rotation"));
        assert_eq!(kept.names(key), vec!["Rotation", "Bossing"]);
        assert_eq!(kept.builds[key].steps[0].skill, "Viper Strike");
        assert!(!kept.pick(key, "Nothing"));
        // Kept and read back.
        let again = Kept::read(&serde_json::to_string(&kept).unwrap()).unwrap();
        assert_eq!(again, kept);
        // Removing the picked one picks the next.
        kept.remove_picked(key);
        assert_eq!(kept.names(key), vec!["Bossing"]);
        assert!(kept.others.is_empty());
        kept.remove_picked(key);
        assert!(kept.builds.is_empty());
        // An empty, unnamed rotation alone isn't kept.
        kept.set_picked(key, &Rotation::default());
        assert!(kept.builds.is_empty());
    }

    #[test]
    fn one_hit_skill_alone_is_hit_over_time() {
        let r = sim(&[step("A")], &[one(numbers(0.5, 100.0, vec![]))], None).unwrap();
        assert!(close(r.dps, 200.0), "{}", r.dps);
        assert!(close(r.cycle_seconds, 0.5));
        assert!(close(r.first_cycle_dps, 200.0));
    }

    #[test]
    fn cooldown_makes_the_cycle_wait() {
        let mut a = numbers(0.5, 100.0, vec![]);
        a.cooldown = Some(2.0);
        let r = sim(
            &[step("A"), step("B")],
            &[one(a.clone()), one(numbers(0.5, 10.0, vec![]))],
            None,
        )
        .unwrap();
        assert!(close(r.cycle_seconds, 2.0), "{}", r.cycle_seconds);
        assert!(close(r.waiting, 1.0), "{}", r.waiting);
        assert!(close(r.dps, 55.0), "{}", r.dps);
        assert!(r.notes.iter().any(|n| n.contains("waits")));
    }

    #[test]
    fn a_filler_fills_the_cooldown() {
        // A (2 s cooldown) then B; B is used again while A cools down.
        let mut a = numbers(0.5, 100.0, vec![]);
        a.cooldown = Some(2.0);
        let b = numbers(0.5, 10.0, vec![]);
        let r = sim(&[step("A"), step("B")], &[one(a), one(b)], Some(1)).unwrap();
        assert!(close(r.cycle_seconds, 2.0), "{}", r.cycle_seconds);
        assert!(close(r.waiting, 0.0), "{}", r.waiting);
        assert!(
            close(r.steps[1].uses_per_cycle, 3.0),
            "{}",
            r.steps[1].uses_per_cycle
        );
        assert!(close(r.dps, (100.0 + 30.0) / 2.0), "{}", r.dps);
        // The rotation's own filler: the last step, unless told to wait.
        let mut rot = Rotation {
            steps: vec![step("A"), step("B")],
            ..Rotation::default()
        };
        assert_eq!(rot.filler_step().unwrap().skill, "B");
        rot.steps[0].ambush = true;
        rot.steps[0].effects = default_effects("Shroud");
        rot.filler = Some("A".into());
        let f = rot.filler_step().unwrap();
        assert!(f.skill == "A" && !f.ambush && f.effects.is_empty());
        let (played, at) = rot.played();
        assert_eq!((played.len(), at), (3, Some(2)));
        rot.wait = true;
        assert_eq!(rot.filler_step(), None);
        assert_eq!(rot.played().1, None);
    }

    /// Audit (2026-12-18): a cooldown an exact multiple of the filler's
    /// use time (6 s, 0.6 s uses) left the step "not ready" by a float's
    /// rounding after ten fills, so an eleventh went in: a 6.375 s cycle.
    #[test]
    fn a_cooldown_a_multiple_of_the_fillers_time_takes_no_extra_use() {
        let mut a = numbers(0.6, 100.0, vec![]);
        a.cooldown = Some(6.0);
        let b = numbers(0.6, 10.0, vec![]);
        let r = sim(&[step("A"), step("B")], &[one(a), one(b)], Some(1)).unwrap();
        assert!(close(r.cycle_seconds, 6.0), "{}", r.cycle_seconds);
        assert!(close(r.waiting, 0.0), "{}", r.waiting);
    }

    /// A filler whose numbers under the settings it's used with take no
    /// time (PoB had no use time for that variant) fills nothing: the
    /// cooldown is waited out. Before, the filler was used over and over
    /// at the same instant, and the rotation never ended (the PoB helper's
    /// thread hung). Seventh audit, finding 2.
    #[test]
    fn a_filler_that_takes_no_time_under_its_settings_doesnt_hang() {
        let mut a = numbers(0.5, 100.0, vec![poison(1.0, 10.0, 10.0, None)]);
        a.cooldown = Some(2.0);
        // B: half a second with the enemy not Poisoned, no use time when
        // Poisoned (which A sees to).
        let mut b = step("B");
        b.poisoned = Poisoned::Auto;
        let mut timeless = numbers(0.5, 1.0, vec![]);
        timeless.use_time = None;
        let answer = StepAnswer {
            variants: vec![numbers(0.5, 1.0, vec![]), timeless],
            asked: b.variants(),
        };
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(sim(&[step("A"), b], &[one(a), answer], Some(1)));
        });
        let r = rx
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("the rotation ends")
            .unwrap();
        assert!(close(r.cycle_seconds, 2.0), "{}", r.cycle_seconds);
    }

    #[test]
    fn a_filler_after_the_cycle_has_its_own_row() {
        let mut a = numbers(0.5, 100.0, vec![]);
        a.cooldown = Some(2.0);
        let steps = [step("A"), step("B"), step("B")];
        let answers = [
            one(a),
            one(numbers(0.5, 10.0, vec![])),
            one(numbers(0.5, 4.0, vec![])),
        ];
        let r = simulate(&steps, &answers, 2, Some(2), 1).unwrap();
        assert_eq!(r.steps.len(), 3);
        assert!(r.steps[2].label.ends_with("while a cooldown runs"));
        assert!(
            close(r.steps[2].uses_per_cycle, 2.0),
            "{}",
            r.steps[2].uses_per_cycle
        );
        assert!(close(r.dps, (100.0 + 10.0 + 8.0) / 2.0), "{}", r.dps);
    }

    #[test]
    fn poison_limit_keeps_the_strongest() {
        // A strong poison (100/s, 4 s), then a weak one (10/s) used for
        // the rest of the 4 s cycle: with a limit of 1 only the strong one
        // counts while it lasts.
        let strong = numbers(1.0, 0.0, vec![poison(1.0, 100.0, 4.0, Some(1.0))]);
        let weak = numbers(1.0, 0.0, vec![poison(1.0, 10.0, 4.0, Some(1.0))]);
        let mut w = step("W");
        w.times = 3;
        let r = sim(&[step("S"), w], &[one(strong), one(weak)], None).unwrap();
        assert!(close(r.cycle_seconds, 4.0));
        // The strong poison covers the whole cycle.
        assert!(close(r.dps, 100.0), "{}", r.dps);
        assert!(close(r.steps[0].ailment_dps, 100.0));
        assert!(
            close(r.steps[1].ailment_dps, 0.0),
            "{}",
            r.steps[1].ailment_dps
        );
    }

    #[test]
    fn necrotic_poisons_have_no_limit() {
        let mut p = poison(1.0, 10.0, 4.0, None);
        p.necrotic = Some(true);
        let r = sim(&[step("A")], &[one(numbers(1.0, 0.0, vec![p]))], None).unwrap();
        // 4 stacks of 10/s once built up.
        assert!(close(r.dps, 40.0), "{}", r.dps);
        assert!(close(r.ailment_dps["Necrotic Poison"], 40.0));
        assert!(r.first_cycle_dps < r.dps);
    }

    #[test]
    fn turning_necrotic_lifts_the_limit_and_refreshes() {
        // A poisons (limit 1, 2 s); B, 1 s later, turns it Necrotic and
        // refreshes it: each cycle of 2 s adds a poison that lasts 1 + 2 s.
        let a = numbers(1.0, 0.0, vec![poison(1.0, 10.0, 2.0, Some(1.0))]);
        let b = numbers(1.0, 0.0, vec![]);
        let mut bite = step("Viper's Bite");
        bite.necrotic = true;
        let r = sim(&[step("A"), bite], &[one(a.clone()), one(b.clone())], None).unwrap();
        // 3 s of 10/s per 2 s cycle.
        assert!(close(r.dps, 15.0), "{}", r.dps);
        assert!(r.ailment_dps.contains_key("Necrotic Poison"));
        // Without the turn: 2 s of 10/s per 2 s.
        let r = sim(&[step("A"), step("B")], &[one(a), one(b)], None).unwrap();
        assert!(close(r.dps, 10.0), "{}", r.dps);
    }

    #[test]
    fn expired_poison_comes_back_as_necrotic() {
        let mut a = numbers(10.0, 0.0, vec![poison(1.0, 10.0, 2.0, Some(1.0))]);
        a.reinflict = Some(Reinflict {
            chance: 0.5,
            seconds: 4.0,
        });
        let r = sim(&[step("A")], &[one(a)], None).unwrap();
        // Per 10 s: 2 s at 10/s, then half a poison for 4 s at 10/s.
        assert!(close(r.dps, (20.0 + 20.0) / 10.0), "{}", r.dps);
    }

    #[test]
    fn one_regular_poison_blocks_a_second() {
        let mut a = numbers(1.0, 0.0, vec![poison(1.0, 10.0, 3.0, Some(1.0))]);
        a.one_regular_poison = true;
        // Used every second, but a new poison lands only once the last is
        // gone: still 10/s, and the uses that land are every third.
        let r = sim(&[step("A")], &[one(a)], None).unwrap();
        assert!(close(r.dps, 10.0), "{}", r.dps);
    }

    #[test]
    fn auto_poisoned_picks_the_poisoned_numbers() {
        let a = numbers(1.0, 0.0, vec![poison(1.0, 10.0, 5.0, Some(1.0))]);
        let mut s = step("B");
        s.poisoned = Poisoned::Auto;
        let b = StepAnswer {
            variants: vec![numbers(1.0, 10.0, vec![]), numbers(1.0, 50.0, vec![])],
            asked: s.variants(),
        };
        let r = sim(&[step("A"), s], &[one(a), b], None).unwrap();
        assert!(close(r.steps[1].hit, 50.0));
        assert!(close(r.steps[1].poisoned_share, 1.0));
        assert!(close(r.hit_dps, 25.0), "{}", r.hit_dps);
    }

    #[test]
    fn triggered_steps_take_no_time() {
        let mut t = step("T");
        t.free = true;
        let r = sim(
            &[step("A"), t],
            &[
                one(numbers(1.0, 10.0, vec![])),
                one(numbers(1.0, 5.0, vec![])),
            ],
            None,
        )
        .unwrap();
        assert!(close(r.cycle_seconds, 1.0));
        assert!(close(r.dps, 15.0));
    }

    #[test]
    fn new_steps_follow_the_skill() {
        let shroud = Step::new("Shroud");
        assert!(!shroud.ambush);
        assert_eq!(shroud.effects, default_effects("Shroud"));
        assert_eq!(shroud.label(), "Shroud");
        assert_eq!(Step::new("Bloodstalker").effects, default_effects("Shroud"));
        let strike = Step::new("Viper Strike");
        assert!(!strike.ambush && strike.effects.is_empty());
        let bite = Step::new("Viper's Bite");
        assert!(bite.necrotic && !bite.ambush);
        let v = strike.variants();
        assert_eq!(v.len(), 2);
        assert_eq!(v[1][ENEMY_POISONED], serde_json::Value::Bool(true));
        // Off, said outright: not left to the build's own Configuration.
        assert_eq!(v[0][AMBUSHING], serde_json::Value::Bool(false));
    }

    /// Numbers for a step under each settings, by which conditions are on.
    fn by_conditions(
        base: f64,
        more: &[(&str, f64)],
        step: &Step,
        actives: &[&[&str]],
    ) -> StepAnswer {
        let mut a = StepAnswer::default();
        for act in actives {
            for poisoned in [false, true] {
                let settings = step.settings_with(act, poisoned);
                let hit = base
                    + more
                        .iter()
                        .filter(|(c, _)| act.contains(c))
                        .map(|(_, m)| m)
                        .sum::<f64>();
                a.asked.push(settings);
                a.variants.push(numbers(1.0, hit, vec![]));
            }
        }
        a
    }

    #[test]
    fn conditions_follow_from_step_to_step() {
        // Shroud (stealth until the next attack, Stealth broken for 4 s
        // after it), then A twice, then B: A's first use Ambushes, its
        // second doesn't; B sees Stealth broken recently and the enemy
        // Hindered A left for 1.5 s.
        let shroud = Step {
            poisoned: Poisoned::No,
            ..Step::new("Shroud")
        };
        let mut a = step("A");
        a.times = 2;
        a.effects = vec![Effect {
            setting: "conditionEnemyHindered".into(),
            lasts: Lasts::Seconds(1.5),
        }];
        let b = step("B");
        let all: &[&[&str]] = &[
            &[],
            &[IN_STEALTH, AMBUSHING],
            &[STEALTH_BROKEN, "conditionEnemyHindered"],
            &[STEALTH_BROKEN],
        ];
        let answers = [
            by_conditions(0.0, &[], &shroud, all),
            by_conditions(
                10.0,
                &[
                    (AMBUSHING, 100.0),
                    (STEALTH_BROKEN, 1.0),
                    ("conditionEnemyHindered", 1000.0),
                ],
                &a,
                all,
            ),
            by_conditions(
                5.0,
                &[(STEALTH_BROKEN, 50.0), ("conditionEnemyHindered", 500.0)],
                &b,
                all,
            ),
        ];
        let r = sim(&[shroud, a, b], &answers, None).unwrap();
        assert!(r.missing.is_empty(), "{:?}", r.missing);
        // Shroud at 0; A Ambushes at 1 (110); A at 2 sees Stealth broken
        // and the Hindered its first use left (1,011); B at 3: Stealth
        // broken, Hindered from A's second use until 3.5 (555). 4 s a cycle.
        assert!(close(r.cycle_seconds, 4.0));
        assert!(
            close(r.steps[1].hit_dps, (110.0 + 1011.0) / 4.0),
            "{}",
            r.steps[1].hit_dps
        );
        assert!(
            close(r.steps[2].hit_dps, 555.0 / 4.0),
            "{}",
            r.steps[2].hit_dps
        );
        assert!(
            r.steps[2]
                .conditions
                .contains(&"Stealth broken recently".to_owned())
        );
        // Settings PoB hasn't worked out are asked for.
        let answers = [
            by_conditions(0.0, &[], &Step::new("Shroud"), &[&[]]),
            by_conditions(10.0, &[], &step("A"), &[&[]]),
        ];
        let r = sim(
            &[
                Step {
                    poisoned: Poisoned::No,
                    ..Step::new("Shroud")
                },
                step("A"),
            ],
            &answers,
            None,
        )
        .unwrap();
        assert!(
            r.missing
                .iter()
                .any(|(i, s)| *i == 1 && s.get(AMBUSHING) == Some(&true.into())),
            "{:?}",
            r.missing
        );
    }

    #[test]
    fn steps_read_from_the_command_line() {
        let strike = Step::parse("Viper Strike + x2 + not-poisoned + ambush").unwrap();
        assert!(strike.ambush);
        assert_eq!(strike.times, 2);
        assert_eq!(strike.poisoned, Poisoned::No);
        let bite = Step::parse("Viper's Bite+no-necrotic+part2+triggered").unwrap();
        assert!(!bite.necrotic && bite.free);
        assert_eq!(bite.part, Some(2));
        assert!(Step::parse("Viper Strike+fast").is_err());
        assert!(Step::parse("+x2").is_err());
        assert!(Step::parse("A+x0").is_err());
        let volley = Step::parse("Pestilent Volley+then=enemy Hindered (slowed)/3").unwrap();
        assert_eq!(
            volley.effects,
            vec![Effect {
                setting: "conditionEnemyHindered".into(),
                lasts: Lasts::Seconds(3.0)
            }]
        );
        let shroud = Step::parse("Shroud+no-effects+then=conditionOpeningBlow/next").unwrap();
        assert_eq!(shroud.effects.len(), 1);
        assert_eq!(shroud.effects[0].lasts, Lasts::NextAttack);
        assert!(Step::parse("A+then=x/soon").is_err());
        // Audit (2026-12-18): "inf" and "NaN" read as numbers, and a step
        // lasting forever was kept as `null`, which made the whole kept
        // file unreadable (every build's rotations lost on the next save).
        for bad in ["inf", "NaN", "-3", "afterinf", "after-1"] {
            assert!(Step::parse(&format!("A+then=x/{bad}")).is_err(), "{bad}");
        }
        assert!(Step::parse("A+then=x/0").is_ok());
    }

    #[test]
    fn alone_sets_each_skill_beside() {
        let steps = [step("A"), step("B")];
        let answers = [
            one(numbers(0.5, 10.0, vec![])),
            one(numbers(1.0, 30.0, vec![])),
        ];
        let a = alone(&steps, &answers, 1);
        assert_eq!(a.len(), 2);
        assert!(close(a[0].1, 20.0) && close(a[1].1, 30.0));
    }

    fn melee(use_time: f64, hit: f64, ailments: Vec<AilmentNumbers>) -> StepNumbers {
        StepNumbers {
            melee: true,
            ..numbers(use_time, hit, ailments)
        }
    }

    fn triggered(skill: &str) -> Step {
        Step {
            free: true,
            ..step(skill)
        }
    }

    // Enemies that die (Rotation::kills) and Bursting Plague's Plague
    // Burst (Ches asked 2026-12-20: what the support does for a pack).

    /// Step A reaching `targets` (0: the whole pack) with a hit, and a
    /// poison on each enemy it reaches; Bursting Plague on it or not.
    fn plague_step(targets: u32, hit: f64, poison_dps: f64, plague: bool) -> (Step, StepAnswer) {
        let mut n = numbers(1.0, hit, vec![]);
        if poison_dps > 0.0 {
            n.ailments.push(poison(1.0, poison_dps, 10.0, None));
        }
        if plague {
            n.plague = Some(PlagueFacts {
                share: 1.0,
                cap: 0.2,
            });
        }
        (
            Step {
                targets,
                ..step("A")
            },
            one(n),
        )
    }

    /// Plague Burst's step: `per` damage for each Plague, PoB's 0.1 s
    /// cooldown.
    fn burst_step(per: f64) -> (Step, StepAnswer, Triggered) {
        let mut n = numbers(0.0, 0.0, vec![]);
        n.hit = None;
        n.cooldown = Some(0.1);
        n.plague_burst = Some(per);
        (
            Step {
                free: true,
                targets: 0,
                ..step(PLAGUE_BURST)
            },
            one(n),
            Triggered {
                step: 1,
                by: vec!["A".into()],
                kind: TriggerKind::OnDeath,
            },
        )
    }

    fn kills_of(
        steps: &[Step],
        answers: &[StepAnswer],
        pack: u32,
        triggered: &[Triggered],
        life: f64,
    ) -> RotationResult {
        simulate_all(steps, answers, 1, None, None, pack, triggered, Some(life)).unwrap()
    }

    #[test]
    fn enemies_that_die_are_followed_by_a_fresh_pack() {
        // 100 a second on each of 2 enemies of 250 life: both die on the
        // third hit, a pack every 3 s, and the next pack is hit on.
        let (a, n) = plague_step(0, 100.0, 0.0, false);
        let r = kills_of(&[a], &[n], 2, &[], 250.0);
        let k = r.kills.expect("kills");
        assert!(close(k.pack_seconds.unwrap(), 3.0), "{:?}", k);
        assert!(close(k.killed_per_second, 2.0 / 3.0), "{:?}", k);
        assert_eq!(k.bursts_per_pack, Some(0.0));
        // The DPS is still every hit's: the fresh packs take them.
        assert!(close(r.pack_dps, 200.0), "{}", r.pack_dps);
        // Enemies that never die: no kills.
        let (a, n) = plague_step(0, 100.0, 0.0, false);
        assert!(simulate(&[a], &[n], 1, None, 2).unwrap().kills.is_none());
    }

    #[test]
    fn a_poison_kills_part_way_and_the_dead_take_no_more() {
        // One enemy of 150 life: 100 hit then a 100/s poison. The hit and
        // half a second of poison kill it; the next enemy is hit at 1 s.
        let (a, n) = plague_step(1, 100.0, 100.0, false);
        let r = kills_of(&[a], &[n], 1, &[], 150.0);
        let k = r.kills.unwrap();
        assert!(close(k.pack_seconds.unwrap(), 1.0), "{:?}", k);
        // Half a second of poison a use, not the second a use it lasts.
        let poison = r.ailment_dps.values().sum::<f64>();
        assert!(close(poison, 50.0), "{}", poison);
    }

    #[test]
    fn plague_burst_hits_the_rest_of_the_pack_when_a_plagued_enemy_dies() {
        // A hits the main target only (100) and poisons it (100/s): it
        // builds Plague, at most 20% of 1000 life. Each death bursts for
        // its Plague on the rest, which then die sooner.
        let (a, n) = plague_step(1, 100.0, 100.0, true);
        let (b, bn, t) = burst_step(1.0);
        let with = kills_of(
            &[a.clone(), b.clone()],
            &[n.clone(), bn.clone()],
            3,
            std::slice::from_ref(&t),
            1000.0,
        );
        let k = with.kills.clone().unwrap();
        assert!(k.bursts_per_pack.unwrap() > 0.9, "{:?}", k);
        let burst = with
            .steps
            .iter()
            .find(|s| s.name == PLAGUE_BURST)
            .expect("burst row");
        assert!(burst.label.contains("dies"), "{}", burst.label);
        // Every burst is of a full 200 Plague, on each enemy left.
        assert!(burst.pack_dps > 0.0);
        // Without the support on A: no Plague, no burst, slower.
        let (a0, n0) = plague_step(1, 100.0, 100.0, false);
        let without = kills_of(&[a0, b], &[n0, bn], 3, &[], 1000.0);
        let k0 = without.kills.unwrap();
        assert_eq!(k0.bursts_per_pack, Some(0.0));
        assert!(
            k.pack_seconds.unwrap() < k0.pack_seconds.unwrap(),
            "{:?} vs {:?}",
            k,
            k0
        );
    }

    #[test]
    fn plague_is_capped_at_its_share_of_life() {
        // A huge poison: Plague stops at 20% of 1000. Two enemies, the
        // main one poisoned, so each burst hits the one other for 200.
        let (a, n) = plague_step(1, 0.0, 10_000.0, true);
        let (b, bn, t) = burst_step(1.0);
        let r = kills_of(&[a, b], &[n, bn], 2, &[t], 1000.0);
        let burst = r.steps.iter().find(|s| s.name == PLAGUE_BURST).unwrap();
        let k = r.kills.unwrap();
        // Each pack: the first death bursts on the other for a full 200
        // (not the 10,000 a second the poison deals); the second's has no
        // one left to hit.
        // (Counted over a window that starts and ends mid-pack: near.)
        let near = |a: f64, b: f64| (a - b).abs() <= 0.02 * b;
        assert!(near(k.bursts_per_pack.unwrap(), 2.0), "{:?}", k);
        let packs_per_second = k.killed_per_second / 2.0;
        assert!(
            near(burst.pack_dps, packs_per_second * 200.0),
            "{} vs {}",
            burst.pack_dps,
            packs_per_second * 200.0
        );
    }

    #[test]
    fn an_enemy_killed_without_plague_doesnt_burst() {
        // The support is on A, but A only hits: no poison, no Plague.
        let (a, n) = plague_step(0, 600.0, 0.0, true);
        let (b, bn, t) = burst_step(1.0);
        let r = kills_of(&[a, b], &[n, bn], 3, &[t], 1000.0);
        assert_eq!(r.kills.unwrap().bursts_per_pack, Some(0.0));
    }

    #[test]
    fn plague_burst_without_kills_says_how_to_count_it() {
        let (a, n) = plague_step(1, 100.0, 100.0, true);
        let (b, bn, t) = burst_step(1.0);
        let r = simulate_with(&[a, b], &[n, bn], 1, None, 3, &[t]).unwrap();
        assert!(r.kills.is_none());
        assert!(
            r.notes.iter().any(|n| n.contains("Enemies die")),
            "{:?}",
            r.notes
        );
    }

    #[test]
    fn bursting_plague_in_a_group_triggers_plague_burst_on_death() {
        let build = calc_build(&[("Viper Strike", 1, 1), (PLAGUE_BURST, 1, 2)]);
        let mut rotation = Rotation {
            steps: vec![step("Viper Strike")],
            pack: 5,
            ..Rotation::default()
        };
        let played = rotation.played_with(&build);
        let t = played
            .triggered
            .iter()
            .find(|t| t.kind == TriggerKind::OnDeath)
            .expect("burst");
        assert_eq!(played.steps[t.step].skill, PLAGUE_BURST);
        assert_eq!(t.by, vec!["Viper Strike".to_owned()]);
        assert_eq!(played.steps[t.step].targets, 0);
        // PoB works it out at its own normal monster's life...
        assert!(!played.steps[t.step].settings.contains_key(PLAGUE_STORED));
        // ...or at the rotation's, when the enemies die at one it gives.
        rotation.kills = true;
        rotation.enemy_life = Some(5000.0);
        let played = rotation.played_with(&build);
        let t = played
            .triggered
            .iter()
            .find(|t| t.kind == TriggerKind::OnDeath)
            .unwrap();
        assert_eq!(
            played.steps[t.step].settings[PLAGUE_STORED],
            serde_json::json!(1000.0)
        );
        // Enemies that die are map monsters, not a boss, on every step.
        for s in &played.steps {
            assert_eq!(
                s.settings[ENEMY_IS_BOSS],
                serde_json::json!("None"),
                "{}",
                s.skill
            );
        }
        rotation.kills = false;
        let played = rotation.played_with(&build);
        assert!(
            played
                .steps
                .iter()
                .all(|s| !s.settings.contains_key(ENEMY_IS_BOSS))
        );
    }

    #[test]
    fn a_rotation_whose_enemies_die_takes_pobs_life_unless_given() {
        let rotation = Rotation {
            steps: vec![step("A")],
            kills: true,
            ..Rotation::default()
        };
        let played = rotation.played_with(&CalcBuild::default());
        let mut n = numbers(1.0, 100.0, vec![]);
        n.enemy_life = Some(300.0);
        let all = vec![one(n.clone()); played.steps.len()];
        let r = simulate_rotation(&rotation, &played, &all).unwrap();
        assert!(close(r.kills.unwrap().life, 300.0));
        let given = Rotation {
            enemy_life: Some(200.0),
            ..rotation.clone()
        };
        let r = simulate_rotation(&given, &played, &all).unwrap();
        let k = r.kills.unwrap();
        assert!(close(k.life, 200.0));
        assert!(close(k.pack_seconds.unwrap(), 2.0), "{:?}", k);
        // No life anywhere: said, not guessed.
        let none = vec![one(numbers(1.0, 1.0, vec![])); played.steps.len()];
        assert!(simulate_rotation(&rotation, &played, &none).is_err());
        // Kept rotations from before read as enemies that never die.
        let old: Rotation = serde_json::from_str(r#"{"steps":[]}"#).unwrap();
        assert!(!old.kills && old.enemy_life.is_none());
    }

    fn calc_build(skills: &[(&str, u32, u32)]) -> CalcBuild {
        CalcBuild {
            skills: skills
                .iter()
                .map(|(name, group, active)| crate::pob::CalcSkill {
                    name: (*name).into(),
                    at: SkillAt {
                        group: *group,
                        active: *active,
                    },
                })
                .collect(),
            ..CalcBuild::default()
        }
    }

    #[test]
    fn an_ambush_empowers_the_next_melee_attacks_to_trigger_virulent_burst() {
        // Shroud, an Ambushing Viper Strike, Viper's Bite twice: the three
        // melee attacks after the ambush (Bite, Bite, the next cycle's
        // Viper Strike) each trigger Virulent Burst.
        let steps = [
            Step::new("Shroud"),
            step("Viper Strike"),
            step("Viper's Bite"),
            step("Viper's Bite"),
            triggered("Virulent Burst"),
        ];
        let answers = [
            one(numbers(1.0, 0.0, vec![])),
            one(melee(1.0, 10.0, vec![])),
            one(melee(1.0, 10.0, vec![])),
            one(melee(1.0, 10.0, vec![])),
            one(numbers(0.5, 6.0, vec![])),
        ];
        let by = vec!["Viper Strike".to_owned()];
        let trig = [Triggered {
            step: 4,
            by,
            kind: TriggerKind::AfterAmbush { attacks: 3 },
        }];
        let r = simulate_with(&steps, &answers, 4, None, 1, &trig).unwrap();
        let burst = r.steps.iter().find(|s| s.name == "Virulent Burst").unwrap();
        assert!(close(burst.uses_per_cycle, 3.0), "{}", burst.uses_per_cycle);
        assert!(burst.label.contains("triggered"), "{}", burst.label);
        // The count is the gem's, not written into the label.
        assert!(!burst.label.contains('3'), "{}", burst.label);
        // 4 s a cycle: 30 from the three attacks, 18 from the bursts.
        assert!(close(r.dps, 48.0 / 4.0), "{}", r.dps);
        // Without an ambush, nothing is empowered.
        let r = simulate_with(
            &steps[1..],
            &answers[1..],
            3,
            None,
            1,
            &[Triggered {
                step: 3,
                by: vec!["Viper Strike".into()],
                kind: TriggerKind::AfterAmbush { attacks: 3 },
            }],
        )
        .unwrap();
        assert!(r.steps.iter().all(|s| s.name != "Virulent Burst"));
    }

    #[test]
    fn a_hit_triggers_a_skill_whenever_its_cooldown_is_up() {
        // Viper's Bite every second; Impaling Blade (5 s cooldown) on its hits.
        let mut blade = numbers(0.6, 50.0, vec![]);
        blade.cooldown = Some(5.0);
        let steps = [step("Viper's Bite"), triggered("Impaling Blade")];
        let answers = [one(melee(1.0, 10.0, vec![])), one(blade)];
        let trig = [Triggered {
            step: 1,
            by: vec!["Viper's Bite".into()],
            kind: TriggerKind::OnHit,
        }];
        let r = simulate_with(&steps, &answers, 1, None, 1, &trig).unwrap();
        assert!(close(r.dps, 10.0 + 50.0 / 5.0), "{}", r.dps);
    }

    #[test]
    fn a_cloud_on_a_poisoned_target_lets_its_vipers_bite_while_it_lasts() {
        // A poisons (10 s), then the Volley makes a cloud of 8 s; its
        // vipers bite every 0.5 s for 4 each: 64 a 2 s cycle.
        let steps = [
            step("A"),
            Step {
                poisoned: Poisoned::Auto,
                ..step("Pestilent Volley")
            },
            triggered("Cloud of Vipers (Attack)"),
        ];
        let answers = [
            one(numbers(1.0, 0.0, vec![poison(1.0, 10.0, 10.0, Some(1.0))])),
            one(numbers(1.0, 0.0, vec![])),
            one(numbers(0.5, 4.0, vec![])),
        ];
        let trig = [Triggered {
            step: 2,
            by: vec!["Pestilent Volley".into()],
            kind: TriggerKind::InCloud { seconds: 8.0 },
        }];
        let r = simulate_with(&steps, &answers, 2, None, 1, &trig).unwrap();
        let vipers = r
            .steps
            .iter()
            .find(|s| s.name.starts_with("Cloud"))
            .unwrap();
        assert!(close(vipers.hit_dps, 64.0 / 2.0), "{}", vipers.hit_dps);
        // No poison, no cloud.
        let r = simulate_with(
            &steps[1..],
            &answers[1..],
            1,
            None,
            1,
            &[Triggered {
                step: 1,
                by: vec!["Pestilent Volley".into()],
                kind: TriggerKind::InCloud { seconds: 8.0 },
            }],
        )
        .unwrap();
        assert!(r.steps.iter().all(|s| !s.name.starts_with("Cloud")));
    }

    #[test]
    fn the_skills_a_rotation_triggers_come_from_the_build() {
        let build = calc_build(&[
            ("Viper's Bite", 2, 1),
            ("Impaling Blade", 2, 2),
            ("Pestilent Volley", 3, 1),
            ("Cloud of Vipers (Attack)", 3, 2),
            ("Viper Strike", 5, 1),
            ("Virulent Burst", 5, 2),
            ("Shroud", 6, 1),
        ]);
        let rot = Rotation {
            steps: vec![
                Step::new("Shroud"),
                Step::new("Viper Strike"),
                Step::new("Viper's Bite"),
            ],
            ..Rotation::default()
        };
        let p = rot.played_with(&build);
        // The filler (Viper's Bite), then what the steps trigger; the
        // Volley isn't in the rotation, so its vipers aren't either.
        let names: Vec<&str> = p.steps.iter().map(|s| s.skill.as_str()).collect();
        assert_eq!(
            names,
            [
                "Shroud",
                "Viper Strike",
                "Viper's Bite",
                "Viper's Bite",
                "Impaling Blade",
                "Virulent Burst",
                "Viper's Bite"
            ]
        );
        assert!(p.steps[4].free && p.steps[5].free && p.steps[6].free);
        // The last: Viper's Bite's serpent (its own part).
        assert_eq!(p.steps[6].part, Some(2));
        // Virulent Burst explodes in an area: the whole pack; Impaling
        // Blade's single strike one enemy.
        assert_eq!((p.steps[4].targets, p.steps[5].targets), (1, 0));
        assert_eq!(p.triggered.len(), 3);
        assert_eq!(p.triggered[0].by, ["Viper's Bite"]);
        assert_eq!(p.triggered[1].kind, TriggerKind::AfterAmbush { attacks: 3 });
        // A triggered skill the user made a step of isn't added again.
        let mut own = rot.clone();
        own.steps.push(Step {
            free: true,
            ..Step::new("Virulent Burst")
        });
        assert_eq!(
            own.played_with(&build).triggered.len(),
            2,
            "Impaling Blade and the serpent"
        );
        // Turned off: none.
        let off = Rotation {
            no_triggers: true,
            ..rot
        };
        assert!(off.played_with(&build).triggered.is_empty());
        // The helper is asked about each.
        assert_eq!(off.asks(&build).unwrap().len(), 4);
    }

    #[test]
    fn hits_after_an_ailment_count_as_inflicted_in_the_past_8_seconds() {
        // A poisons (1 s, 3 s poison); B then hits under the condition.
        let steps = [step("A"), step("B")];
        let answers = [
            one(numbers(1.0, 0.0, vec![poison(1.0, 10.0, 3.0, Some(1.0))])),
            one(numbers(1.0, 5.0, vec![])),
        ];
        let r = sim(&steps, &answers, None).unwrap();
        assert!(
            r.steps[1].conditions.iter().any(|c| c.contains("past 8")),
            "{:?}",
            r.steps[1].conditions
        );
        assert!(
            r.missing
                .iter()
                .any(|(at, s)| *at == 1 && s.get(AILMENT_RECENTLY) == Some(&true.into()))
        );
    }

    /// (build-math audit) A skill that poisons on 40% of its hits, twice a second,
    /// lands about 6 poisons every 8 seconds, so its hits are always
    /// "after a Damaging Ailment inflicted in the past 8 seconds" (the
    /// Shadow's Weak Points). The play-out used to count an ailment as landed only
    /// when one use's average is half a poison or more, so the condition
    /// never came on, and PoB never worked the skill out under it.
    #[test]
    fn poisons_on_a_chance_under_half_still_count_as_inflicted_lately() {
        let steps = [step("A")];
        let answers = [one(numbers(
            0.5,
            10.0,
            vec![poison(0.4, 10.0, 2.0, Some(1.0))],
        ))];
        let r = sim(&steps, &answers, None).unwrap();
        assert!(
            r.steps[0].conditions.iter().any(|c| c.contains("past 8")),
            "never under the condition: {:?}; missing {:?}",
            r.steps[0].conditions,
            r.missing
        );
    }

    /// (Ches, 2026-12-19: "Why is it telling me Moment of Truth will give
    /// me 11k dps?") PoB has no play-out of "Have you Crit Recently?": it
    /// is a Configuration tick, off by default, so "40% increased Critical
    /// Damage Bonus if you haven't dealt a Critical Hit Recently" (Moment
    /// of Truth) counted on every hit of a skill that crits most uses,
    /// and the optimizer offered it as +21% rotation DPS. The rotation
    /// plays it out instead, as it does an ailment inflicted lately: a
    /// skill critting on half its uses, twice a second, has almost surely
    /// crit in the last 4 seconds, so its uses are worked out with the
    /// condition on.
    #[test]
    fn hits_after_likely_crits_count_as_crit_recently() {
        let steps = [step("A")];
        let crit = "conditionCritRecently";
        let mut answer = by_conditions(100.0, &[(crit, -90.0)], &steps[0], &[&[], &[crit]]);
        for n in &mut answer.variants {
            n.use_time = Some(0.5);
            n.crit_chance = Some(0.5);
        }
        let r = sim(&steps, &[answer], None).unwrap();
        assert!(
            r.steps[0].conditions.contains(&"crit recently".to_owned()),
            "never under the condition: {:?}; missing {:?}",
            r.steps[0].conditions,
            r.missing
        );
        // The steady state is the crit-recently numbers (10 a hit, twice a
        // second), the first use's 100 aside.
        assert!(r.steps[0].hit_dps < 25.0, "{}", r.steps[0].hit_dps);
    }

    /// The other side: a step that can't crit is worked out with "crit
    /// recently" off, said outright, even when the build's Configuration
    /// has it ticked (as with Ambushing: the build's tick can't leak into
    /// a step the rotation plays out itself).
    #[test]
    fn steps_that_cant_crit_never_count_as_crit_recently() {
        let a = step("A");
        let v = a.variants();
        assert_eq!(
            v[0].get("conditionCritRecently"),
            Some(&serde_json::Value::Bool(false)),
            "{:?}",
            v[0]
        );
    }

    /// A rare crit (5% a use, one use a second: about 19% to have crit in
    /// any 4 seconds) leaves "haven't crit recently" mostly true: off.
    #[test]
    fn rare_crits_dont_count_as_crit_recently() {
        let steps = [step("A")];
        let crit = "conditionCritRecently";
        let mut answer = by_conditions(100.0, &[(crit, -90.0)], &steps[0], &[&[], &[crit]]);
        for n in &mut answer.variants {
            n.crit_chance = Some(0.05);
        }
        let r = sim(&steps, &[answer], None).unwrap();
        assert!(
            !r.steps[0].conditions.contains(&"crit recently".to_owned()),
            "{:?}",
            r.steps[0].conditions
        );
        assert!(close(r.steps[0].hit_dps, 100.0), "{}", r.steps[0].hit_dps);
    }

    #[test]
    fn hits_after_a_projectile_attack_count_as_hit_with_one_recently() {
        // A, a projectile attack, hits; B then hits under the condition
        // (Pursuit on Viper's Bite after Pestilent Volley). C after B
        // without A: no projectile hit counted from a melee one.
        let mut a = numbers(1.0, 5.0, vec![]);
        a.projectile = true;
        let steps = [step("A"), step("B")];
        let answers = [one(a), one(numbers(1.0, 5.0, vec![]))];
        let r = sim(&steps, &answers, None).unwrap();
        assert!(
            r.missing
                .iter()
                .any(|(at, s)| *at == 1 && s.get(HIT_PROJECTILE_RECENTLY) == Some(&true.into())),
            "{:?}",
            r.missing
        );
        let plain = [
            one(numbers(1.0, 5.0, vec![])),
            one(numbers(1.0, 5.0, vec![])),
        ];
        let r = sim(&steps, &plain, None).unwrap();
        assert!(
            r.missing
                .iter()
                .all(|(_, s)| s.get(HIT_PROJECTILE_RECENTLY) != Some(&true.into()))
        );
    }

    // The skill rotation audit (Ches asked, 2026-12-18): each test below
    // failed before its fix.

    /// PoB's poison DPS for a skill used over and over is the strongest of
    /// the poisons overlapping then (its roll shifted towards the top),
    /// which is right for the one the limit counts while the skill is used
    /// that often. A poison that always counts (turned Necrotic, or
    /// re-inflicted) is one application at the average roll, and a skill
    /// used less often overlaps fewer: each counted the top-shifted number
    /// (Ches's Viper Strike: about 1.5x for every Necrotic poison).
    #[test]
    fn poisons_that_all_count_deal_one_applications_damage() {
        // PoB: 3 overlapping (used every 0.5 s, 1.5 s each), the strongest
        // of them 150 a second; one on its own 100.
        let mut p = poison(1.0, 150.0, 1.5, Some(1.0));
        p.single_dps = Some(100.0);
        p.stacks = Some(3.0);
        let every = |t: f64| one(numbers(t, 0.0, vec![p.clone()]));
        // Used as PoB assumes, the limit counting the strongest: PoB's own.
        let r = sim(&[step("A")], &[every(0.5)], None).unwrap();
        assert!(close(r.dps, 150.0), "{}", r.dps);
        // Each turned Necrotic as it lands: all three count, each one
        // application (not 3 x 150).
        let turned = Step {
            necrotic: true,
            ..step("A")
        };
        let r = sim(&[turned], &[every(0.5)], None).unwrap();
        assert!(close(r.dps, 300.0), "{}", r.dps);
        // Used every 1.5 s: never more than one on, so no stronger than one.
        let r = sim(&[step("A")], &[every(1.5)], None).unwrap();
        assert!(close(r.dps, 100.0), "{}", r.dps);
    }

    /// A 10% poison chance leaves a tenth of a poison on average: the enemy
    /// is not "Poisoned" for every use after the first, as it was (any
    /// trace counted). More likely than not, as for an ailment inflicted
    /// lately.
    #[test]
    fn a_rarely_poisoned_enemy_isnt_counted_as_poisoned() {
        let mut s = step("A");
        s.poisoned = Poisoned::Auto;
        let p = vec![poison(0.1, 10.0, 2.0, Some(1.0))];
        let answer = StepAnswer {
            variants: vec![numbers(1.0, 10.0, p.clone()), numbers(1.0, 1000.0, p)],
            asked: s.variants(),
        };
        let r = sim(&[s], &[answer], None).unwrap();
        assert!(
            r.steps[0].poisoned_share < 0.01,
            "{}",
            r.steps[0].poisoned_share
        );
        assert!(close(r.hit_dps, 10.0), "{}", r.hit_dps);
    }

    /// Cloud of Vipers' vipers bite once every use time while the cloud
    /// lasts, not all at once when the Volley lands: with a poison limit
    /// of 1, eight bites at once counted one poison for its 1 s, where
    /// eight a second apart keep one on the whole 8 s.
    #[test]
    fn a_clouds_vipers_bite_over_its_whole_duration() {
        let steps = [
            Step {
                poisoned: Poisoned::Auto,
                ..step("Pestilent Volley")
            },
            triggered("Cloud of Vipers (Attack)"),
        ];
        // The Volley keeps the enemy Poisoned (a weak poison of 100 s).
        let answers = [
            one(numbers(
                8.0,
                0.0,
                vec![poison(1.0, 0.001, 100.0, Some(1.0))],
            )),
            one(numbers(1.0, 0.0, vec![poison(1.0, 100.0, 1.0, Some(1.0))])),
        ];
        let trig = [Triggered {
            step: 1,
            by: vec!["Pestilent Volley".into()],
            kind: TriggerKind::InCloud { seconds: 8.0 },
        }];
        let r = simulate_with(&steps, &answers, 1, None, 1, &trig).unwrap();
        let vipers = r
            .steps
            .iter()
            .find(|s| s.name.starts_with("Cloud"))
            .unwrap();
        assert!(
            close(vipers.uses_per_cycle, 8.0),
            "{}",
            vipers.uses_per_cycle
        );
        assert!(vipers.ailment_dps > 99.0, "{}", vipers.ailment_dps);
    }

    /// Pestilent Volley used while a cooldown runs still leaves its gas:
    /// the filler kept the step's skill but dropped its spread.
    #[test]
    fn a_pestilent_volley_filler_spreads_its_gas_too() {
        let rot = Rotation {
            steps: vec![Step::new("Viper Strike"), Step::new("Pestilent Volley")],
            filler: Some("Pestilent Volley".into()),
            ..Rotation::default()
        };
        assert_eq!(rot.filler_step().unwrap().spread, Some(0));
    }

    /// A filler with a cooldown of its own is used again once that is up,
    /// rather than the rest of the other step's cooldown waited out.
    #[test]
    fn a_filler_with_a_cooldown_is_used_again_when_ready() {
        let a = StepNumbers {
            cooldown: Some(5.0),
            ..numbers(1.0, 0.0, vec![])
        };
        let b = StepNumbers {
            cooldown: Some(1.0),
            ..numbers(0.5, 10.0, vec![])
        };
        let r = simulate(&[step("A"), step("B")], &[one(a), one(b)], 1, Some(1), 1).unwrap();
        assert!(close(r.cycle_seconds, 5.0), "{}", r.cycle_seconds);
        let filler = r.steps.iter().find(|s| s.label.starts_with("B")).unwrap();
        // B at 1, 2, 3 and 4 s (not only at 1 s, then a wait to 5).
        assert!(
            close(filler.uses_per_cycle, 4.0),
            "{}",
            filler.uses_per_cycle
        );
    }

    /// A use under settings PoB hasn't worked out yet takes the numbers of
    /// the settings closest to them, not the step's first (the Ambushing
    /// Viper Strike counted as a plain one): the optimizer works every try
    /// out under the settings asked once, so this is its answer too.
    #[test]
    fn settings_not_worked_out_take_the_closest_numbers() {
        let mut shroud = Step::new("Shroud");
        shroud.effects.push(Effect {
            setting: "conditionEnemyBlinded".into(),
            lasts: Lasts::NextAttack,
        });
        let mut strike = step("Viper Strike");
        strike.poisoned = Poisoned::Auto;
        let strike_answer = StepAnswer {
            variants: vec![
                numbers(1.0, 10.0, vec![]),
                numbers(1.0, 20.0, vec![]),
                numbers(1.0, 100.0, vec![]),
            ],
            asked: vec![
                strike.settings_with(&[], false),
                strike.settings_with(&[AILMENT_RECENTLY], true),
                strike.settings_with(&[AMBUSHING, IN_STEALTH], false),
            ],
        };
        let r = sim(
            &[shroud, strike],
            &[one(numbers(1.0, 0.0, vec![])), strike_answer],
            None,
        )
        .unwrap();
        // Ambushing, in Stealth, the enemy Blinded: not worked out, the
        // Ambushing numbers are closest.
        assert!(!r.missing.is_empty());
        assert!(close(r.steps[1].hit, 100.0), "{}", r.steps[1].hit);
    }

    /// Settings PoB never worked out (its rounds ran out) say so in the
    /// window too, not only on the command line.
    #[test]
    fn a_rotation_with_settings_not_worked_out_notes_it() {
        let build = calc_build(&[("A", 1, 1)]);
        let rot = Rotation {
            steps: vec![step("A")],
            ..Rotation::default()
        };
        let answer = StepAnswer {
            variants: vec![numbers(1.0, 10.0, vec![])],
            asked: vec![Settings::new()],
        };
        let worked = RotationWorked::from_known(
            &rot,
            &[answer.clone(), answer],
            RotationAnswer {
                build,
                steps: Vec::new(),
                unknown_settings: Vec::new(),
                skill_parts: Vec::new(),
            },
            Vec::new(),
        );
        let r = worked.result.unwrap();
        assert!(!r.missing.is_empty());
        assert!(
            r.notes.iter().any(|n| n.contains("worked out")),
            "{:?}",
            r.notes
        );
    }

    /// Ches plays Viper's Bite only on a Poisoned enemy, Viper Strike when
    /// it isn't (2026-12-19): while a cooldown runs, the filler for an
    /// unpoisoned enemy takes over whenever the poison has run out.
    #[test]
    fn the_filler_for_an_unpoisoned_enemy_poisons_it_again() {
        let a = StepNumbers {
            cooldown: Some(5.0),
            ..numbers(1.0, 0.0, vec![poison(1.0, 10.0, 1.5, Some(1.0))])
        };
        let bite = Step {
            necrotic: true,
            ..step("Viper's Bite")
        };
        let steps = [step("A"), bite, step("Viper Strike")];
        let answers = [
            one(a),
            one(numbers(1.0, 5.0, vec![])),
            one(numbers(1.0, 7.0, vec![poison(1.0, 10.0, 1.5, Some(1.0))])),
        ];
        let rows = |r: &RotationResult| {
            let uses = |start: &str| {
                r.steps
                    .iter()
                    .filter(|s| s.label.starts_with(start))
                    .map(|s| s.uses_per_cycle)
                    .sum::<f64>()
            };
            (uses("Viper's Bite"), uses("Viper Strike"))
        };
        // Bite alone: bites at 1, 2, 3 and 4 s, the poison gone from 2.5 s.
        let r = simulate_fillers(&steps, &answers, 1, Some(1), None, 1, &[]).unwrap();
        assert_eq!(rows(&r), (4.0, 0.0));
        // A poisons to 1.5 s; Bite at 1 s turns it and refreshes it to
        // 2.5 s; Bite at 2 s; at 3 s it has run out: Viper Strike; Bite at 4 s.
        let r = simulate_fillers(&steps, &answers, 1, Some(1), Some(2), 1, &[]).unwrap();
        assert_eq!(rows(&r), (3.0, 1.0));
        let strike = r
            .steps
            .iter()
            .find(|s| s.label.starts_with("Viper Strike"))
            .unwrap();
        assert!(strike.label.contains("isn't Poisoned"), "{}", strike.label);
    }

    /// The rotation keeps the second filler, and plays it after the first.
    #[test]
    fn a_rotation_names_its_filler_for_an_unpoisoned_enemy() {
        let build = calc_build(&[
            ("Shroud", 1, 1),
            ("Viper Strike", 2, 1),
            ("Viper's Bite", 3, 1),
        ]);
        let mut rot = Rotation {
            steps: vec![
                Step::new("Shroud"),
                Step::new("Viper Strike"),
                Step::new("Viper's Bite"),
            ],
            filler_unpoisoned: Some("Viper Strike".into()),
            ..Rotation::default()
        };
        let p = rot.played_with(&build);
        assert_eq!(p.filler, Some(3));
        assert_eq!(p.filler_unpoisoned, Some(4));
        assert_eq!(p.steps[3].skill, "Viper's Bite");
        assert_eq!(p.steps[4].skill, "Viper Strike");
        assert!(!p.steps[4].ambush);
        let text = serde_json::to_string(&rot).unwrap();
        assert!(text.contains("filler_unpoisoned"));
        assert_eq!(serde_json::from_str::<Rotation>(&text).unwrap(), rot);
        // The same skill as the filler, or waiting: no second filler.
        rot.filler_unpoisoned = Some("Viper's Bite".into());
        assert_eq!(rot.played_with(&build).filler_unpoisoned, None);
        rot.filler_unpoisoned = Some("Viper Strike".into());
        rot.wait = true;
        assert_eq!(rot.played_with(&build).filler_unpoisoned, None);
    }

    /// Viper Strike's gem says how many melee attacks an Ambush Empowers:
    /// 3 at gem levels 1 to 9, 4 from 10, 5 from 20 (PoB's skill data,
    /// `viper_strike_on_first_hit_from_stealth_empower_the_next_X_...`).
    /// Ches saw a 4 over the skill in game (2026-12-19) while the
    /// rotation always counted 3: the count PoB reads from the gem wins.
    #[test]
    fn an_ambush_empowers_as_many_attacks_as_the_gem_says() {
        let steps = [
            Step::new("Shroud"),
            step("Viper Strike"),
            Step {
                times: 4,
                ..step("Viper's Bite")
            },
            triggered("Virulent Burst"),
        ];
        let strike = StepNumbers {
            empowers: Some(4.0),
            ..melee(1.0, 10.0, vec![])
        };
        let answers = [
            one(numbers(1.0, 0.0, vec![])),
            one(strike),
            one(melee(1.0, 10.0, vec![])),
            one(numbers(0.5, 6.0, vec![])),
        ];
        let trig = [Triggered {
            step: 3,
            by: vec!["Viper Strike".into()],
            kind: TriggerKind::AfterAmbush {
                attacks: EMPOWERED_ATTACKS,
            },
        }];
        let r = simulate_with(&steps, &answers, 3, None, 1, &trig).unwrap();
        let burst = r.steps.iter().find(|s| s.name == "Virulent Burst").unwrap();
        assert!(close(burst.uses_per_cycle, 4.0), "{}", burst.uses_per_cycle);
    }

    /// The numbers of Viper's Bite's serpent: a hit of 5 and one Necrotic
    /// Poison of 6 a second for 2 s per hit.
    fn serpent_numbers() -> StepNumbers {
        StepNumbers {
            name: Some("Viper's Bite".into()),
            ..numbers(
                1.0,
                5.0,
                vec![AilmentNumbers {
                    necrotic: Some(true),
                    limit: None,
                    ..poison(1.0, 6.0, 2.0, None)
                }],
            )
        }
    }

    /// A poisons (10 a second for 4 s, one at a time), then Viper's Bite
    /// turns it Necrotic: 40 damage to come, past the 20 the serpent asks
    /// for, so the serpent comes and hits twice ("deals damage when it
    /// emerges and again when its jaws slam shut"), each hit leaving a
    /// Necrotic Poison. PoB has the serpent as Viper's Bite's second part
    /// but nothing uses it: until now the rotation left it out, so a Bite
    /// rotation lost to Viper Strike alone, the other way round from what
    /// Ches finds in game (2026-12-19).
    #[test]
    fn a_bite_that_turns_enough_poison_lures_the_serpent() {
        let bite = StepNumbers {
            serpent_threshold: Some(20.0),
            ..melee(1.0, 0.0, vec![])
        };
        let steps = [
            step("A"),
            Step {
                necrotic: true,
                ..step("Viper's Bite")
            },
            Step {
                part: Some(2),
                targets: 0,
                ..triggered("Viper's Bite")
            },
        ];
        let answers = [
            one(numbers(1.0, 0.0, vec![poison(1.0, 10.0, 4.0, Some(1.0))])),
            one(bite.clone()),
            one(serpent_numbers()),
        ];
        let trig = [Triggered {
            step: 2,
            by: vec!["Viper's Bite".into()],
            kind: TriggerKind::Serpent { hits: SERPENT_HITS },
        }];
        let r = simulate_with(&steps, &answers, 2, None, 1, &trig).unwrap();
        let serpent = r
            .steps
            .iter()
            .find(|s| s.label.contains("serpent"))
            .expect("the serpent is played");
        // Two hits of 5 and two poisons of 6 x 2 s each, every 2 s cycle.
        assert!(
            close(serpent.uses_per_cycle, 2.0),
            "{}",
            serpent.uses_per_cycle
        );
        assert!(close(serpent.hit_dps, 10.0 / 2.0), "{}", serpent.hit_dps);
        assert!(
            close(serpent.ailment_dps, 24.0 / 2.0),
            "{}",
            serpent.ailment_dps
        );
        // Its area: on a pack of 3, both hits land on all three.
        let pack = simulate_with(&steps, &answers, 2, None, 3, &trig).unwrap();
        let s = pack
            .steps
            .iter()
            .find(|s| s.label.contains("serpent"))
            .unwrap();
        assert!(
            close(s.pack_dps, 3.0 * (10.0 + 24.0) / 2.0),
            "{}",
            s.pack_dps
        );
        // Too little poison turned: no serpent.
        let mut weak = answers.clone();
        weak[1] = one(StepNumbers {
            serpent_threshold: Some(50.0),
            ..bite
        });
        let r = simulate_with(&steps, &weak, 2, None, 1, &trig).unwrap();
        assert!(r.steps.iter().all(|s| !s.label.contains("serpent")));
    }

    /// An Empowered Viper's Bite: its Virulent Burst lands with the
    /// Bite's hit, and the Bite turns every regular poison on the target,
    /// the burst's too. Until 2026-12-19 the burst came after the turn:
    /// its weak regular poison stayed, Lethal Venom's one-regular-poison
    /// rule refused the next Viper Strike's strong one, and the Bite after
    /// turned only the burst's, too little for the serpent. So only 2 of
    /// the 4 Bites in Ches's Shroud cycle lured it, where in game (Ches,
    /// 2026-12-19) every Bite after a Viper Strike does.
    #[test]
    fn an_empowered_bite_turns_its_own_bursts_poison_too() {
        let steps = [
            Step::new("Shroud"),
            Step {
                ambush: true,
                ..step("Viper Strike")
            },
            Step {
                necrotic: true,
                ..step("Viper's Bite")
            },
            step("Viper Strike"),
            Step {
                necrotic: true,
                ..step("Viper's Bite")
            },
            step("Viper Strike"),
            Step {
                necrotic: true,
                ..step("Viper's Bite")
            },
            triggered("Virulent Burst"),
            Step {
                part: Some(2),
                targets: 0,
                ..triggered("Viper's Bite")
            },
        ];
        // Viper Strike: 300 a second for 2 s (600 to come); the burst's:
        // 100 a second (200); the serpent asks for 400.
        let strike = StepNumbers {
            empowers: Some(4.0),
            one_regular_poison: true,
            ..melee(0.8, 0.0, vec![poison(1.0, 300.0, 2.0, Some(1.0))])
        };
        let bite = StepNumbers {
            serpent_threshold: Some(400.0),
            one_regular_poison: true,
            ..melee(0.8, 0.0, vec![])
        };
        let burst = StepNumbers {
            one_regular_poison: true,
            ..numbers(0.5, 0.0, vec![poison(1.0, 100.0, 2.0, Some(1.0))])
        };
        let shroud = StepNumbers {
            cooldown: Some(4.0),
            ..numbers(0.5, 0.0, vec![])
        };
        let answers = [
            one(shroud),
            one(strike.clone()),
            one(bite.clone()),
            one(strike.clone()),
            one(bite.clone()),
            one(strike),
            one(bite),
            one(burst),
            one(serpent_numbers()),
        ];
        let trig = [
            Triggered {
                step: 7,
                by: vec!["Viper Strike".into()],
                kind: TriggerKind::AfterAmbush {
                    attacks: EMPOWERED_ATTACKS,
                },
            },
            Triggered {
                step: 8,
                by: vec!["Viper's Bite".into()],
                kind: TriggerKind::Serpent { hits: SERPENT_HITS },
            },
        ];
        let r = simulate_with(&steps, &answers, 7, None, 1, &trig).unwrap();
        let serpent = r
            .steps
            .iter()
            .find(|s| s.label.contains("serpent"))
            .expect("the serpent is played");
        // Every one of the 3 Bites lures it: 2 hits each.
        assert!(
            close(serpent.uses_per_cycle, 6.0),
            "{}",
            serpent.uses_per_cycle
        );
        // Each Viper Strike after the first Bite lands its poison.
        assert!(r.steps[3].ailment_dps > 0.0, "{}", r.steps[3].ailment_dps);
        assert!(r.steps[5].ailment_dps > 0.0, "{}", r.steps[5].ailment_dps);
    }

    /// A skill with stored uses (Shrapnel Trap: 4 against a 3 s
    /// cooldown) is used that many times in a row, and they come back one
    /// at a time: four thrown at once are all back 4 cooldowns later.
    #[test]
    fn stored_uses_go_in_a_row_and_come_back_one_at_a_time() {
        let trap = StepNumbers {
            cooldown: Some(3.0),
            stored_uses: Some(4.0),
            ..numbers(0.5, 10.0, vec![])
        };
        let steps = [
            Step {
                times: 4,
                ..step("Trap")
            },
            step("B"),
        ];
        let answers = [one(trap.clone()), one(numbers(5.0, 0.0, vec![]))];
        // Four throws (2 s), B (5 s), then the uses come back at 3, 6, 9
        // and 12 s after the first throw: a cycle every 12 s.
        let r = simulate(&steps, &answers, 2, None, 1).unwrap();
        assert!(close(r.cycle_seconds, 12.0), "{}", r.cycle_seconds);
        assert!(close(r.steps[0].uses_per_cycle, 4.0));
        // With one use: a throw every 3 s, then B: 9.5 + 5 s.
        let one_use = [
            one(StepNumbers {
                stored_uses: None,
                ..trap
            }),
            answers[1].clone(),
        ];
        let r = simulate(&steps, &one_use, 2, None, 1).unwrap();
        assert!(close(r.cycle_seconds, 14.5), "{}", r.cycle_seconds);
    }

    /// Steps in two weapon sets: each change of set swaps weapons first,
    /// which takes PoB's weapon swap time, and the result says so.
    #[test]
    fn a_step_in_the_other_weapon_set_swaps_weapons_first() {
        let set = |s: f64| StepNumbers {
            weapon_set: Some(s),
            swap_time: Some(0.25),
            ..numbers(1.0, 10.0, vec![])
        };
        let steps = [step("A"), step("B")];
        let r = simulate(&steps, &[one(set(1.0)), one(set(2.0))], 2, None, 1).unwrap();
        // Two uses of 1 s and two swaps of 0.25 s a cycle.
        assert!(close(r.cycle_seconds, 2.5), "{}", r.cycle_seconds);
        assert!(
            r.notes.iter().any(|n| n.contains("Swapping weapons")),
            "{:?}",
            r.notes
        );
        // Both in one set: no swap.
        let r = simulate(&steps, &[one(set(1.0)), one(set(1.0))], 2, None, 1).unwrap();
        assert!(close(r.cycle_seconds, 2.0), "{}", r.cycle_seconds);
        assert!(!r.notes.iter().any(|n| n.contains("Swapping weapons")));
    }

    /// A trap thrown in Stealth goes off only once Stealth ends ("Traps
    /// cannot be triggered while you are in Stealth"), and throwing it
    /// doesn't end Stealth: Shroud, the trap, then Viper Strike ambushes,
    /// and the trap's poison comes after Viper Strike's. With Lethal
    /// Venom (one regular poison), the trap's weaker poison is the one
    /// refused, where landing first it would refuse Viper Strike's.
    #[test]
    fn a_trap_thrown_in_stealth_goes_off_when_stealth_ends() {
        let steps = [
            Step::new("Shroud"),
            step("Trap"),
            Step {
                ambush: true,
                ..step("Viper Strike")
            },
        ];
        let trap = StepNumbers {
            trap: true,
            keeps_stealth: true,
            one_regular_poison: true,
            ..numbers(0.5, 5.0, vec![poison(1.0, 10.0, 2.0, Some(1.0))])
        };
        let strike = StepNumbers {
            one_regular_poison: true,
            ..melee(1.0, 20.0, vec![poison(1.0, 100.0, 2.0, Some(1.0))])
        };
        let answers = [
            one(numbers(0.5, 0.0, vec![])),
            one(trap.clone()),
            one(strike),
        ];
        let r = simulate(&steps, &answers, 3, None, 1).unwrap();
        // Viper Strike ambushed: the trap kept Stealth.
        assert!(
            r.steps[2].conditions.contains(&"Ambushing".to_owned()),
            "{:?}",
            r.steps[2].conditions
        );
        // Its poison landed; the trap's, after it, was refused.
        assert!(r.steps[2].ailment_dps > 50.0, "{}", r.steps[2].ailment_dps);
        assert!(r.steps[1].ailment_dps < 1e-9, "{}", r.steps[1].ailment_dps);
        // The trap's hit still counts.
        assert!(r.steps[1].hit_dps > 0.0);
        // Not a trap: it lands as thrown, and its poison refuses Viper
        // Strike's.
        let mut plain = answers.clone();
        plain[1] = one(StepNumbers {
            trap: false,
            ..trap
        });
        let r = simulate(&steps, &plain, 3, None, 1).unwrap();
        assert!(r.steps[1].ailment_dps > 0.0, "{}", r.steps[1].ailment_dps);
        assert!(r.steps[2].ailment_dps < 1e-9, "{}", r.steps[2].ailment_dps);
    }

    /// A trap's gas cloud (Poison Trap) keeps one Necrotic Poison on the
    /// enemy while the cloud lasts, the last one then running out: "a
    /// target has one Necrotic Poison from gas clouds at a time", so a
    /// second cloud replaces it rather than adding one.
    #[test]
    fn a_gas_clouds_poison_is_one_at_a_time_and_lasts_the_cloud() {
        let gas = AilmentNumbers {
            necrotic: Some(true),
            limit: None,
            gas: Some(true),
            cloud: Some(8.0),
            ..poison(1.0, 10.0, 2.0, None)
        };
        let trap = numbers(1.0, 0.0, vec![gas]);
        // Thrown every 20 s: 10 a second for 8 + 2 s, then nothing.
        let r = simulate(
            &[step("Trap"), step("Wait")],
            &[one(trap.clone()), one(numbers(19.0, 0.0, vec![]))],
            2,
            None,
            1,
        )
        .unwrap();
        assert!(close(r.dps, 10.0 * 10.0 / 20.0), "{}", r.dps);
        // Thrown every second: still one at a time, 10 a second.
        let r = simulate(&[step("Trap")], &[one(trap.clone())], 1, None, 1).unwrap();
        assert!(close(r.dps, 10.0), "{}", r.dps);
        // A trap goes off in an area: the cloud reaches the whole pack.
        let thrown = StepNumbers { trap: true, ..trap };
        let r = simulate(&[step("Trap")], &[one(thrown)], 1, None, 3).unwrap();
        assert!(close(r.pack_dps, 30.0), "{}", r.pack_dps);
    }

    /// A rotation with Viper's Bite plays its serpent: the Bite worked out
    /// as its Strike part, the serpent as its Serpent part, used by itself
    /// and reaching what the rotation says (the whole pack unless told).
    #[test]
    fn a_rotation_with_vipers_bite_has_its_serpent() {
        let build = calc_build(&[("Viper Strike", 1, 1), ("Viper's Bite", 2, 1)]);
        let rot = Rotation {
            steps: vec![Step::new("Viper Strike"), Step::new("Viper's Bite")],
            ..Rotation::default()
        };
        let p = rot.played_with(&build);
        let serpent = p
            .triggered
            .iter()
            .find(|t| matches!(t.kind, TriggerKind::Serpent { .. }))
            .expect("the serpent is played");
        let s = &p.steps[serpent.step];
        assert_eq!(
            (s.skill.as_str(), s.part, s.free),
            ("Viper's Bite", Some(2), true)
        );
        assert_eq!(s.targets, 0);
        assert_eq!(serpent.by, ["Viper's Bite"]);
        let asks = rot.asks(&build).unwrap();
        assert_eq!(asks[1].part, Some(1), "the Bite itself is its Strike");
        assert_eq!(asks[serpent.step].part, Some(2));
        // Told to reach 2 enemies; told to leave triggers out: none.
        let two = Rotation {
            serpent_targets: 2,
            ..rot.clone()
        };
        let p = two.played_with(&build);
        let t = p
            .triggered
            .iter()
            .find(|t| matches!(t.kind, TriggerKind::Serpent { .. }))
            .unwrap();
        assert_eq!(p.steps[t.step].targets, 2);
        let off = Rotation {
            no_triggers: true,
            ..rot
        };
        assert!(off.played_with(&build).triggered.is_empty());
    }

    /// Ethereal Knives' Impales: an attack step that leaves 3 Impales of
    /// 30 each per use, then a step whose attack hit Extracts one (Viper's
    /// Bite): 30 a Bite, counted to the knives. PoB-PoE2 0.26 has no
    /// Impale at all (Ches's 6 Impale nodes counted 0, 2026-12-17).
    #[test]
    fn an_attack_hit_extracts_one_impale_a_hit() {
        let knives = StepNumbers {
            impales: Some(ImpaleNumbers {
                per_use: 3.0,
                magnitude: 30.0,
                spectral: false,
                limit: None,
            }),
            ..numbers(1.0, 0.0, vec![])
        };
        let bite = StepNumbers {
            attack_hit: true,
            ..numbers(1.0, 10.0, vec![])
        };
        let steps = [step("Ethereal Knives"), step("Viper's Bite")];
        let r = sim(&steps, &[one(knives.clone()), one(bite.clone())], None).unwrap();
        let k = r
            .steps
            .iter()
            .find(|s| s.label.starts_with("Ethereal"))
            .unwrap();
        // One Bite a 2 s cycle extracts one Impale of 30.
        assert!(close(k.hit_dps, 30.0 / 2.0), "{}", k.hit_dps);
        // Three Bites a cycle extract three, never more than were left.
        let steps = [
            step("Ethereal Knives"),
            Step {
                times: 5,
                ..step("Viper's Bite")
            },
        ];
        let r = sim(&steps, &[one(knives.clone()), one(bite)], None).unwrap();
        let k = r
            .steps
            .iter()
            .find(|s| s.label.starts_with("Ethereal"))
            .unwrap();
        assert!(close(k.hit_dps, 90.0 / 6.0), "{}", k.hit_dps);
        // A hit that can Impale can't Extract: knives alone deal nothing.
        let r = sim(&[step("Ethereal Knives")], &[one(knives)], None).unwrap();
        assert!(close(r.dps, 0.0), "{}", r.dps);
    }

    /// At most 20 Impales on an enemy; each Extraction takes the strongest.
    #[test]
    fn impales_stop_at_twenty_and_the_strongest_goes_first() {
        let mut t = Target::default();
        t.impale(
            &ImpaleNumbers {
                per_use: 15.0,
                magnitude: 10.0,
                spectral: false,
                limit: None,
            },
            0,
        );
        t.impale(
            &ImpaleNumbers {
                per_use: 15.0,
                magnitude: 50.0,
                spectral: false,
                limit: None,
            },
            1,
        );
        assert!(close(t.impales.iter().map(|i| i.weight).sum::<f64>(), 20.0));
        let got = t.extract(1.0);
        assert_eq!(got.len(), 1);
        assert!(close(got[0].magnitude, 50.0) && got[0].source == 1);
    }

    /// "You can apply +N Maximum Impales on targets" raises the limit;
    /// "N% Surpassing chance to extract an additional Impale" makes each
    /// attack hit Extract 1 + N/100 on average (the impale patch's lines,
    /// found unread by the PoB gap scan, 2026-12-19).
    #[test]
    fn impale_lines_raise_the_limit_and_extract_more() {
        let mut t = Target::default();
        t.impale(
            &ImpaleNumbers {
                per_use: 30.0,
                magnitude: 10.0,
                spectral: false,
                limit: Some(25.0),
            },
            0,
        );
        assert!(close(t.impales.iter().map(|i| i.weight).sum::<f64>(), 25.0));
        let knives = StepNumbers {
            impales: Some(ImpaleNumbers {
                per_use: 3.0,
                magnitude: 30.0,
                spectral: false,
                limit: None,
            }),
            ..numbers(1.0, 0.0, vec![])
        };
        let bite = StepNumbers {
            attack_hit: true,
            extracts: Some(1.5),
            ..numbers(1.0, 10.0, vec![])
        };
        let steps = [step("Ethereal Knives"), step("Viper's Bite")];
        let r = sim(&steps, &[one(knives), one(bite)], None).unwrap();
        let k = r
            .steps
            .iter()
            .find(|s| s.label.starts_with("Ethereal"))
            .unwrap();
        // One Bite a 2 s cycle extracts 1.5 Impales of 30 (was 1).
        assert!(close(k.hit_dps, 45.0 / 2.0), "{}", k.hit_dps);
    }

    /// Spectral Impales explode for 60% on the enemy and the pack; any
    /// Impale Extracted from a Poisoned enemy erupts for 20% on them all.
    #[test]
    fn spectral_impales_explode_and_poisoned_ones_erupt_on_the_pack() {
        let knives = StepNumbers {
            impales: Some(ImpaleNumbers {
                per_use: 1.0,
                magnitude: 100.0,
                spectral: true,
                limit: None,
            }),
            ..numbers(1.0, 0.0, vec![])
        };
        let bite = StepNumbers {
            attack_hit: true,
            ..numbers(1.0, 0.0, vec![])
        };
        let steps = [step("Ethereal Knives"), step("Viper's Bite")];
        let answers = [one(knives), one(bite)];
        // One target: 100 + 60 a 2 s cycle.
        let r = sim(&steps, &answers, None).unwrap();
        assert!(close(r.dps, 160.0 / 2.0), "{}", r.dps);
        // A pack of 3, the Bite on the main target: the explosion's 60 on
        // each of the three.
        let r = simulate(&steps, &answers, 2, None, 3).unwrap();
        assert!(
            close(r.pack_dps, (100.0 + 3.0 * 60.0) / 2.0),
            "{}",
            r.pack_dps
        );
        // Poisoned: the eruption adds 20 on each.
        let poisoner = StepNumbers {
            impales: Some(ImpaleNumbers {
                per_use: 1.0,
                magnitude: 100.0,
                spectral: false,
                limit: None,
            }),
            ..numbers(1.0, 0.0, vec![poison(1.0, 0.0001, 10.0, Some(1.0))])
        };
        let answers = [one(poisoner), answers[1].clone()];
        let r = simulate(&steps, &answers, 2, None, 3).unwrap();
        assert!(
            close(r.pack_dps, (100.0 + 3.0 * 20.0) / 2.0 + 0.0001),
            "{}",
            r.pack_dps
        );
    }

    /// Ethereal Knives "Using this Skill from Stealth does not break
    /// Stealth" (PoB's skill type DoesNotBreakStealth): Shroud, the
    /// knives, then Viper Strike still Ambushes from Stealth. Until
    /// 2026-12-19 any attack ended what Shroud left "until the next
    /// attack", so the strike after the knives counted Stealth as broken
    /// (found on Ches's PC: its poison 3,987 -> 3,492).
    #[test]
    fn an_attack_that_keeps_stealth_leaves_the_next_one_ambushing() {
        let knives = StepNumbers {
            keeps_stealth: true,
            ..numbers(1.0, 0.0, vec![])
        };
        let steps = [
            Step {
                poisoned: Poisoned::No,
                ..Step::new("Shroud")
            },
            step("Ethereal Knives"),
            step("Viper Strike"),
        ];
        let answers = [
            one(numbers(1.0, 0.0, vec![])),
            one(knives),
            one(numbers(1.0, 10.0, vec![])),
        ];
        let r = sim(&steps, &answers, None).unwrap();
        let strike = r
            .steps
            .iter()
            .find(|s| s.label.starts_with("Viper Strike"))
            .unwrap();
        assert!(
            strike.conditions.contains(&"in Stealth".to_owned())
                && strike.conditions.contains(&"Ambushing".to_owned()),
            "{:?}",
            strike.conditions
        );
    }

    // Darkness (Ches asked 2026-12-20: Dark Torture and Conceal). An
    // Ambushing attack expends all the Darkness you have; you only have
    // what something gave you (Conceal on entering Stealth, Dark
    // Fortune's or Grim Bargain's regeneration), so the rotation keeps
    // the pool and tells PoB how much each ambush expended.

    /// Darkness facts as the darkness patch reports them.
    fn dark(max: f64, regen: f64, on_stealth: f64, cost: Option<f64>) -> DarknessFacts {
        DarknessFacts {
            max,
            regen,
            regen_crit: 0.0,
            on_stealth,
            cost,
        }
    }

    /// A step's answer under each of `list`'s settings: the hit for it.
    fn answer_for(list: Vec<(Settings, StepNumbers)>) -> StepAnswer {
        let mut a = StepAnswer::default();
        for (s, n) in list {
            a.asked.push(s);
            a.variants.push(n);
        }
        a
    }

    /// `step`'s settings with these on, and the Darkness expended.
    fn with_darkness(step: &Step, active: &[&str], expended: Option<i64>) -> Settings {
        let mut s = step.settings_with(active, false);
        if let Some(d) = expended {
            s.insert(DARKNESS_EXPENDED.into(), d.into());
        }
        s
    }

    /// Shroud leaving Stealth and Ambushing for the next attack (nothing
    /// after it, to keep the settings few), gaining `conceal` Darkness.
    fn dark_shroud(conceal: f64) -> (Step, StepAnswer) {
        let shroud = Step {
            effects: vec![
                Effect {
                    setting: IN_STEALTH.into(),
                    lasts: Lasts::NextAttack,
                },
                Effect {
                    setting: AMBUSHING.into(),
                    lasts: Lasts::NextAttack,
                },
            ],
            ..step("Shroud")
        };
        let mut n = numbers(1.0, 0.0, vec![]);
        n.darkness = Some(dark(30.0, 0.0, conceal, None));
        let a = answer_for(vec![(shroud.settings_with(&[], false), n)]);
        (shroud, a)
    }

    /// An attack: 10 a hit, 100 Ambushing with no Darkness, and 2 more
    /// per Darkness expended (as PoB's 2% more would, on a 100 hit).
    fn dark_attack(name: &str, facts: DarknessFacts, expended: &[i64]) -> (Step, StepAnswer) {
        let a = step(name);
        let mut n = melee(1.0, 10.0, vec![]);
        n.darkness = Some(facts);
        let mut list = vec![(with_darkness(&a, &[], None), n.clone())];
        for &d in expended {
            let mut amb = n.clone();
            amb.hit = Some(100.0 + 2.0 * d as f64);
            list.push((with_darkness(&a, &[AMBUSHING], Some(d)), amb.clone()));
            list.push((with_darkness(&a, &[IN_STEALTH, AMBUSHING], Some(d)), amb));
        }
        (a, answer_for(list))
    }

    #[test]
    fn an_ambush_expends_only_the_darkness_you_have() {
        // No Conceal, nothing that regenerates it: the ambush expends
        // none (PoB on its own would give it all 30: 60% more).
        let (shroud, sa) = dark_shroud(0.0);
        let (a, aa) = dark_attack("A", dark(30.0, 0.0, 0.0, None), &[0, 10, 30]);
        let r = sim(
            &[shroud.clone(), a.clone()],
            &[sa.clone(), aa.clone()],
            None,
        )
        .unwrap();
        assert!(r.missing.iter().all(|(i, _)| *i != 1), "{:?}", r.missing);
        assert!(
            close(r.steps[1].hit_dps, 100.0 / 2.0),
            "{}",
            r.steps[1].hit_dps
        );
        // Conceal: 10 Darkness each time Shroud puts you in Stealth, all
        // of it expended by the ambush right after.
        let (shroud, sa) = dark_shroud(10.0);
        let r = sim(&[shroud, a], &[sa, aa], None).unwrap();
        assert!(
            close(r.steps[1].hit_dps, 120.0 / 2.0),
            "{}",
            r.steps[1].hit_dps
        );
    }

    #[test]
    fn dark_torture_spends_darkness_to_ambush() {
        // 15 Darkness a second, a 1 s melee attack with Dark Torture (30
        // Darkness): every other use has the 30 and Ambushes, expending
        // it. (The measured span needn't hold a whole number of pairs:
        // between one more plain use and one more ambush.)
        let (a, aa) = dark_attack("A", dark(30.0, 15.0, 0.0, Some(30.0)), &[30]);
        let r = sim(&[a], &[aa], None).unwrap();
        assert!(r.missing.is_empty(), "{:?}", r.missing);
        assert!(r.dps > 80.0 && r.dps < 90.0, "{}", r.dps);
        // Shown with the step: half its uses Ambush, each expending 30.
        assert!(
            r.steps[0]
                .conditions
                .iter()
                .any(|c| c.starts_with("Ambushing on 4") || c.starts_with("Ambushing on 5"))
                && r.steps[0]
                    .conditions
                    .contains(&"30 Darkness expended an ambush".to_owned()),
            "{:?}",
            r.steps[0].conditions
        );
        // Without the cost's worth of Darkness, never.
        let (a, aa) = dark_attack("A", dark(30.0, 0.0, 0.0, Some(30.0)), &[30]);
        let r = sim(&[a], &[aa], None).unwrap();
        assert!(close(r.dps, 10.0), "{}", r.dps);
    }

    #[test]
    fn dark_torture_needs_its_whole_cost() {
        // Conceal's 10 a Shroud, but the Shroud's own ambush expends it
        // all: Dark Torture never has 30, and the strikes after it don't
        // Ambush.
        let (shroud, sa) = dark_shroud(10.0);
        let (mut a, aa) = dark_attack("A", dark(30.0, 0.0, 0.0, Some(30.0)), &[10, 30]);
        a.times = 3;
        let r = sim(&[shroud, a], &[sa, aa], None).unwrap();
        assert!(
            close(r.steps[1].hit_dps, (120.0 + 10.0 + 10.0) / 4.0),
            "{}",
            r.steps[1].hit_dps
        );
    }
}
