//! PoB's numbers for each step (hits, ailments, Glory, Darkness, Impale,
//! Plague), and what is known of them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::*;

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
    /// Damage per second each point of the hit's own damage is worth to it
    /// (`single_dps` over the hit's pre-mitigation damage it is worked out
    /// from): what damage added to the hit after PoB's numbers, an
    /// Extracted Impale's, brings this ailment ([`Target::inflict`]). None:
    /// not a Poison, or an answer from before the app read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_damage: Option<f64>,
    /// What each Withered on the enemy past those PoB counted adds, as a
    /// share of these numbers (0.03: 3%): the 5% "increased Damage over
    /// Time taken" of one over the sum it adds to. None: nothing in the
    /// build Withers, or the count was typed in and stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub withered: Option<f64>,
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
    pub(super) fn needs(&self) -> Option<f64> {
        self.required
            .filter(|r| *r > 0.0 && self.not_modelled.is_empty())
    }

    /// Glory this skill gains from one use of a skill doing `by`: from the
    /// Life it spends, and from one enemy of Power `power` it hits.
    pub(super) fn gain_from_life(&self, by: &GloryFacts) -> f64 {
        self.share.get("life").copied().unwrap_or(0.0) * by.life_spent.max(0.0)
    }
    pub(super) fn gain_from_enemy(&self, by: &GloryFacts, power: f64) -> f64 {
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

/// Rage: the build's maximum and how it is lost, and what a use of the
/// step's skill grants. None: the build has no Rage at all, or the app's
/// `rage` patch is off.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RageFacts {
    /// Maximum Rage (30 and what the build adds).
    pub max: f64,
    /// Rage lost a second once it starts to run out (5).
    pub loss: f64,
    /// Seconds without gaining any before it does (4).
    pub delay: f64,
    /// Rage was typed in the Configuration: that number stands.
    pub typed: bool,
    /// Rage a use grants for each 5 Power of the enemies in its area
    /// (Raging Cry: 4). 0: a skill that grants none this way.
    pub per_5_power: f64,
    /// The Power of the enemy the numbers are for, by its rarity: 1, 5
    /// for a rare one, 20 for a boss.
    pub enemy_power: f64,
    /// What the Power counted is multiplied by (Echoing Cry: half).
    pub power_times: f64,
    /// The Power counted, where it is set outright.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_set: Option<f64>,
}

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
    /// A skill with Combo rules of its own (Tempest Bell, a Combo Finisher
    /// support: it can't be used short of a set Combo), which the rotation
    /// doesn't play out: the Configuration's Combo stands for it
    /// ([`COMBO`]). Culmination's isn't one: that the rotation counts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_combo: bool,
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
    /// It leaves a storm that hits by itself ([`StormNumbers`]): the other
    /// numbers here (hit, ailments, what it Extracts) are one of its hits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storm: Option<StormNumbers>,
    /// Withered: what the build puts on enemies and how many PoB counted
    /// in these numbers ([`WitheredNumbers`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub withered: Option<WitheredNumbers>,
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
    /// How many traps the thrower can have lying at once (PoB's
    /// ActiveTrapLimit, with the set it's thrown from: 7 and what adds to
    /// it). None: not a trap, or an answer from before the app read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trap_limit: Option<f64>,
    /// How many times more a trap goes off on average, for its chance to
    /// Rearm (0.4 for 40%). Already in its hit and ailments: here to tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trap_rearm: Option<f64>,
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
    /// Rage: the build's, and what this skill's use grants ([`RageFacts`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rage: Option<RageFacts>,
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
    /// The radius of the skill's area in metres, as PoB works it out
    /// (`AreaOfEffectRadiusMetres`: the game's units / 10, after the
    /// build's area modifiers, and under this variant's settings:
    /// Pestilent Volley's is 1 m wider on a Poisoned target). None for a
    /// skill without an area (a strike that hits only its target). On a
    /// pack layout ([`crate::pack_layout`]) the step reaches the enemies
    /// within it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    /// Herald of Plague's reach in metres: "killing a Poisoned enemy
    /// spreads its Poison to other nearby enemies" (PoB's
    /// `PoisonProlifRange`, which PoB itself never uses). The build's, the
    /// same on every step; none without the Herald.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poison_spread_on_kill: Option<f64>,
    /// How many enemies the Herald spreads each poison to (patch 1.0.1:
    /// 3 to 7 by the gem's level). None: PoB's data is from before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poison_spread_targets: Option<f64>,
    /// The skill's own effect duration in seconds (PoB's `Duration`):
    /// how long Whispers of the Damned links the enemies it reaches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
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
    /// How much stronger each is for the Necrotic Poisons on the enemy as
    /// it is inflicted (Necrosectomy). None: the build has no such line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub necrotic: Option<PerCount>,
    /// The same for the Impales Extracted in the past 8 seconds
    /// (Torturer's Thrill).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extracted: Option<PerCount>,
}

/// "15% increased Impale Magnitude per Necrotic Poison on target, up to a
/// maximum of 45%" (Necrosectomy), or "4% ... per Impale you have extracted
/// in the past 8 seconds, up to 40%" (Torturer's Thrill), as stored damage
/// added to [`ImpaleNumbers::magnitude`]. Worked out by the driver, since it is an
/// "increased" that adds to the build's others before the skill's "more";
/// left as two amounts rather than told to PoB as a count, because the
/// count is each enemy's own and moves on nearly every use, and every count
/// told to PoB is a calculation of its own ([`POISONS_ON_ENEMY`]).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PerCount {
    /// For one of what is counted.
    pub each: f64,
    /// At most.
    pub most: f64,
}

impl PerCount {
    pub(super) fn of(&self, count: f64) -> f64 {
        (self.each * count).min(self.most)
    }
}

/// What a build does with Withered, for the rotation to build it up on each
/// enemy (the `withered` patch; [`super::mechanics`]'s `withered`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WitheredNumbers {
    /// The Withered PoB had on the enemy as it worked these numbers out
    /// (what the aura keeps up, at most 10).
    pub told: f64,
    /// Withering Presence's. None: the build hasn't got it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aura: Option<WitherAura>,
    /// Hits one use lands on each enemy, on average.
    pub hits: f64,
    /// The chance each Withers (Blighted Blade's, while it counts), and
    /// what each Necrotic Poison on the enemy adds (Instilled Venom).
    pub chance: f64,
    pub chance_per_necrotic: f64,
    /// Seconds a hit's Withered lasts, unless "Withered you inflict has
    /// infinite Duration" (Cospri's Will).
    pub seconds: f64,
    pub endless: bool,
}

/// An aura that Withers each enemy near you every so often.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WitherAura {
    /// Seconds between two.
    pub every: f64,
    /// Seconds each lasts, unless `endless`. (Two fields, as JSON has no
    /// infinity.)
    pub seconds: f64,
    pub endless: bool,
}

/// A storm a skill leaves where it was used (Batwing Brume's bats), which
/// goes on hitting while other skills are used ([`super::mechanics`]'s
/// `storm`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StormNumbers {
    /// Seconds between its hits, and how long it lasts.
    pub every: f64,
    pub seconds: f64,
    /// How many can stand at once: one more ends the oldest.
    pub limit: f64,
    /// How much longer it lasts used from Stealth (0.5: 50% more).
    pub from_stealth: f64,
}

/// The most Withered on an enemy.
pub const WITHERED_LIMIT: f64 = 10.0;

/// The most Impales an enemy can have at once (the game's default; PoB's
/// `ImpaleMaximumStacks`).
pub const IMPALE_LIMIT: f64 = 20.0;
/// A Spectral Impale's explosion, as a share of its stored damage (PoB's
/// `SpectralImpaleAoEDamagePercentage`).
pub const SPECTRAL_EXPLOSION: f64 = 0.6;
/// How much more Poison deals to an enemy for each Festering Wound on it
/// ("Poison has 2% more Effect on targets per Festering Wound they have";
/// PoB's `FesteringWoundsPoisonMagnitude`, which PoB never uses). The
/// eruption of an Impale Extracted from a Poisoned enemy leaves one on
/// every enemy it hits.
pub const WOUND_POISON: f64 = 0.02;
/// The most Festering Wounds on an enemy.
pub const WOUND_LIMIT: f64 = 20.0;
/// Seconds a Festering Wound lasts (8 since the game's 1.0.0B, 4 before).
pub const WOUND_SECONDS: f64 = 8.0;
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
    pub(super) fn under(&self, settings: &Settings) -> Option<&StepNumbers> {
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
    /// used under.
    ///
    /// Two numbers for one setting (the Poisons inflicted recently, the
    /// Darkness expended) aren't a different condition, only nearer or
    /// further: they decide between answers alike in everything else, the
    /// nearest first. Counted as conditions, 8 Poisons were as far from 10
    /// as from none, and a use could take an answer with the right count
    /// but not Ambushing. Panics only on an answer with no numbers, which
    /// [`simulate_with`] refuses first.
    pub(super) fn closest(&self, settings: &Settings) -> &StepNumbers {
        if let Some(n) = self.under(settings) {
            return n;
        }
        let differ = |asked: &Settings| {
            let (mut conditions, mut apart) = (0usize, 0.0);
            for (k, theirs) in asked {
                match settings.get(k) {
                    Some(ours) if ours == theirs => {}
                    Some(ours) => match (ours.as_f64(), theirs.as_f64()) {
                        (Some(a), Some(b)) => apart += (a - b).abs(),
                        _ => conditions += 1,
                    },
                    None => conditions += 1,
                }
            }
            conditions += settings.keys().filter(|k| !asked.contains_key(*k)).count();
            (conditions, apart)
        };
        self.asked
            .iter()
            .zip(&self.variants)
            .map(|(asked, n)| (differ(asked), n))
            .min_by(|((a, x), _), ((b, y), _)| a.cmp(b).then(x.total_cmp(y)))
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
