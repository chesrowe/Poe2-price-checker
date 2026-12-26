//! Steps: what each does, its settings, the skills that turn, spread and
//! trigger, and how a step is read from the command line.

use std::collections::BTreeMap;

use super::opening::OPENING_BLOW;
use serde::{Deserialize, Serialize};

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

/// PoB's "Rage:": how much you have, 1% more attack damage each. Empty, PoB
/// counts none. The rotation keeps what its warcries grant ([`RageFacts`])
/// and sets this on each use that deals damage.
pub const RAGE: &str = "multiplierRage";

/// "Which trap set off by breaking Stealth:" (the app's `trap_order`
/// patch): 1, 2 or 3. Careful Planning, Prospero's Pact and Devastating
/// Devices each give the first three traps something of their own. The
/// rotation sets it on each trap that goes off as Stealth breaks
/// ([`super::mechanics`]'s `traps`) and on nothing else: left out, none of
/// their lines count.
pub const TRAP_ORDER: &str = "stealthTrapOrder";
/// The places [`TRAP_ORDER`] has lines for; a fourth trap gets nothing.
pub const TRAP_ORDER_MAX: usize = 3;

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
/// [`Rotation::enemy`] picks it for the whole rotation.
pub const ENEMY_IS_BOSS: &str = "enemyIsBoss";
/// PoB's "Is the enemy Rare?": what "against Rare or Unique Enemies"
/// modifiers ask, besides a boss. PoB shows the tick only to builds that
/// cull, but reads it for any build, so it's set here by name
/// ([`Enemy::Rare`]).
pub const ENEMY_IS_RARE: &str = "conditionEnemyRareOrUnique";
/// PoB's "# of nearby Rare or Unique Enemies": the enemy fought is one
/// when it's rare or a boss, for modifiers that ask for one near you.
pub const RARES_NEARBY: &str = "multiplierNearbyRareOrUniqueEnemies";

/// PoB's "Distance to enemy:", 10 to a metre; 2 metres when it's left
/// empty. One number for the whole build, where a rotation moves about:
/// Ches throws Ethereal Knives from range and then stabs (2026-12-25). At 2
/// metres Longshot II on the knives counted for nothing; at 7, Close Combat
/// II on Viper Strike did. So a step can have its own ([`Step::distance`]).
pub const ENEMY_DISTANCE: &str = "enemyDistance";
/// The distances a step can be given, in metres. Never 0: PoB reads a count
/// of 0 as a box left empty, so "touching the enemy" would be worked out at
/// its 2 metres. Up to well past 12, where its accuracy penalty stops
/// growing.
pub const DISTANCE_RANGE: (f64, f64) = (0.1, 20.0);

/// How long [`AILMENT_RECENTLY`] lasts.
pub const AILMENT_RECENTLY_SECONDS: f64 = 8.0;

/// Your Hits have Extracted an Impale in the past 8 seconds (the app's
/// `impale` patch: the Shadow's Weak Points, whose other half is
/// [`AILMENT_RECENTLY`]). PoB has no Impale to Extract, so only the
/// rotation can tell ([`super::mechanics`]'s `impale`).
pub const IMPALE_EXTRACTED: &str = "conditionImpaleExtractedPast8Sec";
/// How long [`IMPALE_EXTRACTED`] lasts.
pub const IMPALE_EXTRACTED_SECONDS: f64 = 8.0;

/// How many Impales are on the enemy hit (the app's `impale` patch: PoB has
/// none). Festering Wounds asks ("1% increased Magnitude of Poison you
/// inflict per Impale on target"), and Blighted Barbs for its Curses; until
/// 2026-12-26 both counted none in a rotation, for fear of the extra
/// calculations. With the look-ups listened to (driver.lua `heard`), only a
/// build with such a line pays for them.
pub const IMPALES_ON_ENEMY: &str = "impalesOnEnemyPatched";

/// [`IMPALES_ON_ENEMY`] for `count` Impales: to the nearest 10. Each number
/// told is a PoB calculation of its own for every change tried, and a
/// rotation that Extracts one a hit passes through all twenty: 0, 10 and 20
/// are at most 5 off, 5% increased Poison Magnitude among a build's
/// hundreds.
pub fn impales_told(count: f64) -> i64 {
    ((count / 10.0).round() * 10.0) as i64
}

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

/// How many Poisons you've inflicted in the last 4 seconds ([`RECENTLY`]):
/// PoB's "# of Poisons applied Recently:". PoB counts none unless it's
/// typed in, so Escalating Toxins ("10% increased Poison Duration for each
/// Poison you have inflicted Recently, up to a maximum of 100%") was worth
/// nothing to the passive suggestions, the tree's tooltips and the
/// optimizer, where setting 10 by hand gave Ches's Bossing rotation about
/// +63% (2026-12-23). The rotation counts them use by use
/// ([`super::mechanics`]'s `recently`).
pub const POISONS_RECENTLY: &str = "multiplierPoisonAppliedRecently";
/// The most [`POISONS_RECENTLY`] PoB is told. Escalating Toxins is the only
/// thing in the game that asks (every passive, item, gem and stat text of
/// PoB 0.27 searched), and it stops at 100%, 10 Poisons. A rotation lands
/// 17 and more, a different number on most uses, and each number is a PoB
/// calculation of its own that would answer the same. Raise it if a patch
/// brings a line that counts further.
pub const POISONS_RECENTLY_MAX: f64 = 10.0;
/// [`POISONS_RECENTLY`] is told to the nearest 2: at most 10% increased
/// duration off on a use, for half the calculations (every passive tried
/// is worked out under each number a step is used with). A steady rotation
/// mostly sits at the maximum, where it is exact.
pub const POISONS_RECENTLY_STEP: f64 = 2.0;

/// How many Poisons are on the enemy hit: PoB's "# of Poisons on enemy".
/// PoB has no play-out of it and counts none unless it's typed in, so
/// Arakaali's Lust ("more damage the more Poisons are on the target": 8%
/// each, up to 40%) was worth nothing in the rotation, the gem suggestions
/// and the optimizer, and Ches was told to drop it at a cost of 27% of
/// their boss DPS (2026-12-24). The other way round, "Magnitude of Poison
/// you inflict on targets that are not Poisoned" counted on every use,
/// since PoB asks this count, not [`ENEMY_POISONED`]. The rotation knows
/// the Poisons on the main target ([`poisons_told`]).
pub const POISONS_ON_ENEMY: &str = "multiplierPoisonOnEnemy";

/// [`POISONS_ON_ENEMY`] for `count` Poisons (an average, so fractions) on
/// an enemy that is or isn't Poisoned.
///
/// Kept in step with [`ENEMY_POISONED`], whichever way that was decided
/// (played out, or said by hand): none on an enemy that isn't Poisoned, at
/// least one on one that is, or the two would contradict each other in the
/// same calculation.
///
/// Exact up to 5, where Arakaali's Lust stops; past it 5 or 10, whichever
/// is nearer. Every number told is a PoB calculation of its own, for each
/// change the optimizer tries, and Necrotic Poisons have no limit, so a
/// rotation reaches a dozen different counts. Only Acidic Concoction (PoB
/// 0.27) counts past 5.
pub fn poisons_told(count: f64, poisoned: bool) -> i64 {
    if !poisoned {
        return 0;
    }
    let n = count.round().max(1.0);
    if n <= 5.0 {
        n as i64
    } else {
        ((n / 5.0).round() * 5.0).min(10.0) as i64
    }
}

/// The Combo a use expends: PoB's "Combo". PoB counts none unless it's
/// typed in, so Culmination ("3% / 4% more Damage per Combo expended") was
/// worth nothing to a rotation (2026-12-24). Built use by use by the
/// [`super::mechanics`]'s `combo`.
pub const COMBO: &str = "multiplierCombo";
/// The most Combo a skill holds (both Culminations' text).
pub const COMBO_MAX: u32 = 10;
/// "Skills lose all Combo if they do not gain any Combo for 6 seconds"
/// (PoB's BaseComboStacksDecayDelayMs too).
pub const COMBO_SECONDS: f64 = 6.0;

/// PoB's "Enemy has Parry Debuff": Parried enemies take 50% more Attack
/// Damage (more with Parried Debuff Magnitude) and can't Evade. Unlike the
/// other conditions a step leaves, it is kept per enemy
/// ([`Target::parried`]): an Engage touches one or two of a pack, and the
/// bonus is too big to give to all of them.
pub const PARRIED: &str = "parryActive";
/// "Is the enemy Intimidated?": 10% increased damage taken.
pub const INTIMIDATED: &str = "conditionEnemyIntimidated";
/// The warcry Intimidate, and how long it Intimidates (the gem's
/// `warcry_intimidate_for_ms`).
pub const INTIMIDATE: &str = "Intimidate";
pub const INTIMIDATE_SECONDS: f64 = 8.0;

/// The conditions a step can leave for the steps after it: PoB's setting
/// and how the window names it.
pub const EFFECT_CHOICES: &[(&str, &str)] = &[
    (IN_STEALTH, "in Stealth"),
    (AMBUSHING, "Ambushing"),
    (STEALTH_BROKEN, "Stealth broken recently"),
    (OPENING_BLOW, "Opening Blow"),
    (PARRIED, "enemy Parried"),
    ("conditionEnemyHindered", "enemy Hindered (slowed)"),
    ("conditionEnemyBlinded", "enemy Blinded"),
    ("conditionEnemyMaimed", "enemy Maimed"),
    ("conditionEnemyDazed", "enemy Dazed"),
    (INTIMIDATED, "enemy Intimidated"),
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
    IMPALE_EXTRACTED,
    HIT_PROJECTILE_RECENTLY,
    NECROTIC_ALL,
    CRIT_RECENTLY,
    // Ticked in the Configuration it would count on every hit; the
    // rotation goes by each enemy's life (the `opening` module).
    OPENING_BLOW,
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
    if setting == IMPALE_EXTRACTED {
        return "Impale Extracted in the past 8 s".into();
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
    if skill == INTIMIDATE {
        return vec![e(INTIMIDATED, Lasts::Seconds(INTIMIDATE_SECONDS))];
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
/// A weapon swap's time when PoB gives none: its base, 250 ms (the
/// game's base_weapon_swap_duration_ms, as PoB's CalcSetup has it).
pub const WEAPON_SWAP_SECONDS: f64 = 0.25;

/// Skills that put you in Stealth: the next attack after one Ambushes
/// (Bloodstalker: the Assassin's First Blood)
/// ([`default_effects`]).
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
    /// A use of `by` (one that turns poison Necrotic) on a heavily Poisoned
    /// target lures a serpent, which hits `hits` times (Viper's Bite:
    /// "Targets that are heavily Poisoned are highlighted, and stabbing one
    /// of these targets will lure a massive serpent"; its tooltip:
    /// "Predicted Poison damage to lure serpent: 10% Ailment Threshold":
    /// all the poison on the target counts, Necrotic too, Ches
    /// 2026-12-21); "The serpent deals
    /// damage when it emerges and again when its jaws slam shut"). The
    /// triggered step is `by`'s own skill at its serpent part
    /// ([`SERPENT_PARTS`]), reaching [`Rotation::serpent_targets`].
    /// `threshold`: the Ailment Threshold counts
    /// ([`Rotation::serpent_threshold`]); otherwise any poison on the
    /// target lures it.
    Serpent { hits: u32, threshold: bool },
    /// A use of `by` (a warcry) Empowers the next `attacks` melee attacks
    /// to trigger it on hit (Intimidate: "Empowering subsequent Melee
    /// Attacks to Trigger a damaging shockwave on Hit").
    AfterWarcry { attacks: u32 },
    /// Another part of `by`'s own hit, `times` a use: Gladiator's
    /// Prowess's blood explosion and Sand Disks ([`OWN_PARTS`]).
    OnUse { what: &'static str, times: u32 },
    /// Another part of `by`'s hit on a Parried enemy: Engage's explosion.
    OnParried,
    /// What `by` sends out for its first seconds when channelled from a
    /// stance (Cyclone): one every `every` seconds (none: its own time in
    /// PoB), each hitting `hits` times.
    InStance {
        what: &'static str,
        every: Option<f64>,
        hits: u32,
    },
    /// An enemy that dies with Plague on it explodes (Bursting Plague's
    /// Plague Burst: "Triggered when an enemy Poisoned by a supported
    /// skill dies, dealing Physical damage around them based on the
    /// built-up Plague"). Only played out when the rotation's enemies die
    /// ([`Rotation::kills`]): an enemy that never dies never bursts.
    /// `by`'s poisons build the Plague ([`Play::plague_share`]).
    OnDeath,
}

impl TriggerKind {
    pub(super) fn label(&self, by: &[String]) -> String {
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
            TriggerKind::Serpent { hits, threshold } => {
                let how = if *threshold { "heavily " } else { "" };
                format!("its serpent, lured when {by} stabs a {how}Poisoned target: {hits} hits")
            }
            TriggerKind::AfterWarcry { .. } => {
                format!("triggered by the melee attacks {by} Empowers")
            }
            // The row starts with the skill's name: "Cyclone (its blood
            // waves, ...)".
            TriggerKind::OnUse { what, .. } => format!("its {what}"),
            TriggerKind::OnParried => "its explosion, on a Parried enemy".to_owned(),
            TriggerKind::InStance { what, .. } => {
                format!("its {what}, for the first seconds from Blood and Sand Stance")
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

/// Skills that put you in Blood and Sand Stance (with a Frenzy Charge to
/// consume, which the rotation takes them to have).
pub const STANCE_SKILLS: &[&str] = &["Gladiator's Prowess"];
/// A disk hits every 0.15 s for 1.2 s, 8 times if the enemy stayed in it,
/// which is what PoB counts. But it flies off (0.6 m wide, growing), so an
/// enemy beside you is in it for part of that. How long hasn't been
/// measured in game: 3 is a guess on the low side.
pub const SAND_DISK_HITS: u32 = 3;
/// Cyclone sends out a sand disk this often, whatever the attack speed
/// (the gem's `cyclone_sand_coating_disk_frequency_ms`; only the blood
/// waves' rate scales with it, by the gem's text).
pub const SAND_DISK_EVERY: f64 = 0.333;

/// The parts of a skill in PoB that come with its own use, and when: PoB
/// works one part of a skill out at a time and adds none of them up. A
/// step of the skill itself is its first part (as [`SERPENT_PARTS`]).
pub const OWN_PARTS: &[(&str, u32, TriggerKind)] = &[
    ("Engage", 2, TriggerKind::OnParried),
    // One explosion on the enemy hit; three disks thrown three ways, one
    // of which passes through it.
    (
        "Gladiator's Prowess",
        2,
        TriggerKind::OnUse {
            what: "blood explosion",
            times: 1,
        },
    ),
    (
        "Gladiator's Prowess",
        3,
        TriggerKind::OnUse {
            what: "sand disks",
            times: SAND_DISK_HITS,
        },
    ),
    (
        "Cyclone",
        2,
        TriggerKind::InStance {
            what: "sand disks",
            every: Some(SAND_DISK_EVERY),
            hits: SAND_DISK_HITS,
        },
    ),
    (
        "Cyclone",
        3,
        TriggerKind::InStance {
            what: "blood waves",
            every: None,
            hits: 1,
        },
    ),
];
/// Skills that spin around you, hitting everything beside you. PoB gives
/// no radius for them (their reach is the weapon's), so a new step
/// reaches the whole pack rather than one enemy.
pub const SPINS: &[&str] = &["Cyclone", "Gladiator's Prowess"];

/// Intimidate's skill for its Empowered attacks, as PoB names it.
pub const SHOCKWAVE: &str = "Shockwave";
/// The attacks an Intimidate Empowers: one for each 10 Power of the enemies
/// around (at most 50 counted). A boss has 20; a map pack of normal
/// monsters comes to 1 or 2 as well.
pub const SHOCKWAVE_ATTACKS: u32 = 2;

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
        SHOCKWAVE => Some(TriggerKind::AfterWarcry {
            attacks: SHOCKWAVE_ATTACKS,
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
    /// The traps set before the boss wakes ([`Opener`]), each one's place,
    /// in the order they're thrown.
    pub opener: Vec<usize>,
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
    /// How far the enemy is when it's used, in metres (none: as the build's
    /// Configuration has it, as every step was before steps had one). Left
    /// out when it isn't set, so a rotation without one is kept and shared
    /// exactly as before, and an app that doesn't know distances can still
    /// paste it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance: Option<f64>,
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
            distance: None,
            settings: BTreeMap::new(),
            effects: Vec::new(),
        }
    }
}

pub(super) fn is_one(n: &u32) -> bool {
    *n == 1
}

/// "the whole pack" for 0, else the count.
pub(super) fn enemies(n: u32, whole: &str) -> String {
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
            targets: if SPINS.contains(&skill) { 0 } else { 1 },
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
        if let Some(metres) = self.distance {
            // A whole number of PoB's tenths of a metre, as typing it in
            // PoB would give.
            let tenths = (metres * 10.0).round() as i64;
            base.insert(ENEMY_DISTANCE.into(), tenths.into());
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
        // Those the rotation decides that are numbers, not ticks: none
        // until the play-out counts some (and a number typed in the
        // Configuration mustn't leak in either). A Poisoned enemy has at
        // least one Poison on it ([`poisons_told`]), whichever way "Poisoned"
        // was decided just above.
        let poisoned = s.get(ENEMY_POISONED) == Some(&serde_json::Value::Bool(true));
        s.entry(POISONS_ON_ENEMY.to_owned())
            .or_insert(poisons_told(0.0, poisoned).into());
        s.entry(POISONS_RECENTLY.to_owned()).or_insert(0.into());
        s.entry(COMBO.to_owned()).or_insert(0.into());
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
        if let Some(d) = self.distance {
            notes.push(format!("from {d} m"));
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

    /// What the step's settings do, in one line for its card in the Skill
    /// rotation window while the settings are folded away: "Always
    /// Ambushing · leaves in Stealth until the next attack". Ches asked
    /// (2026-12-21) for every screen to be as readable as it can be, and
    /// the window showed every setting of every step at once (four rows a
    /// step), which pushed the result off the screen. Folded, a card still
    /// has to say what's set, or a step that Ambushes looks the same as one
    /// that doesn't; so this names only what a step does beyond a plain
    /// use, unlike [`Step::label`], which leaves out what the skill does by
    /// default (Shroud's Stealth) because the command line reads it back.
    ///
    /// `pack`: the enemies the step can reach by count (1 on a layout,
    /// where each step's area decides; then reach and spread aren't shown,
    /// as the window doesn't offer them either). Empty when nothing is set.
    pub fn summary(&self, pack: u32) -> String {
        let mut notes: Vec<String> = Vec::new();
        if self.ambush {
            notes.push("Always Ambushing".into());
        }
        match self.poisoned {
            Poisoned::Yes => notes.push("enemy always Poisoned".into()),
            Poisoned::No => notes.push("enemy never Poisoned".into()),
            Poisoned::Auto => {}
        }
        if self.necrotic {
            notes.push("turns poison Necrotic".into());
        }
        if self.free {
            notes.push("triggered (takes no time)".into());
        }
        if let Some(d) = self.distance {
            notes.push(format!("from {d} m away"));
        }
        if pack > 1 {
            if self.targets != 1 {
                notes.push(format!(
                    "reaches {}",
                    enemies(self.targets, "the whole pack")
                ));
            }
            if let Some(n) = self.spread {
                notes.push(format!(
                    "spreads poison to {}",
                    enemies(n, "the rest of the pack")
                ));
            }
        }
        if !self.effects.is_empty() {
            let then: Vec<String> = self.effects.iter().map(Effect::label).collect();
            notes.push(format!("leaves {}", then.join(", ")));
        }
        let line = notes.join(" · ");
        // Capitalised as a sentence on its own ("Turns poison Necrotic"),
        // without touching a name that already starts with a capital.
        let mut chars = line.chars();
        match chars.next() {
            Some(first) => first.to_uppercase().chain(chars).collect(),
            None => line,
        }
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
    /// target's strongest poison to, as Necrotic), `distance=<metres>` (how
    /// far the enemy is). "Viper Strike+x2".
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
                _ if lower.starts_with("distance=") => {
                    // "7", "7m" or "7.5". Out of range or not a number is
                    // refused: an infinite one would be kept as `null`.
                    let metres = lower[9..].trim_end_matches('m').trim().parse::<f64>().ok();
                    let (least, most) = DISTANCE_RANGE;
                    let metres = metres.filter(|m| (least..=most).contains(m));
                    step.distance = Some(metres.ok_or_else(|| {
                        format!("{w:?}: distance=<metres>, from {least} to {most}")
                    })?);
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
                            "{w:?} isn't one of ambush, no-ambush, poisoned, not-poisoned, necrotic, no-necrotic, triggered, x<N>, part<N>, then=<setting>/<next|N|afterN>, no-effects, targets=<N|all>, spread=<N|all|none>, distance=<metres>"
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
pub(super) fn count(s: &str) -> Option<u32> {
    match s.trim() {
        "all" | "pack" => Some(0),
        n => n.parse().ok().filter(|n| *n <= PACK_MAX),
    }
}
