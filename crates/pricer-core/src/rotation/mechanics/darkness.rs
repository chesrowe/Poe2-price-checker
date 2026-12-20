//! Darkness: a pool the build gains (Conceal on entering Stealth, Dark
//! Fortune's regeneration, Grim Bargain's while you've crit recently)
//! and an Ambushing use expends whole, 2% more damage each; Dark Torture
//! spends 30 of it to make an attack count as Ambushing. PoB is told how
//! much each ambush expends ([`DARKNESS_EXPENDED`], the app's `darkness`
//! patch). See [`DarknessFacts`].

use super::*;

/// The build's Darkness, and the pool as it stands.
#[derive(Debug)]
pub(super) struct Darkness {
    /// The build's Darkness (any step's facts: the pool and its
    /// regeneration are the build's, the same on every step).
    build: DarknessFacts,
    /// The Darkness you have now. You start with none: Darkness is only
    /// ever gained. (It decays after 30 seconds without a gain; a
    /// rotation that gains any gains it more often than that, and one
    /// that gains none has none to lose, so the decay isn't played out.)
    darkness: f64,
    /// When the pool was last brought up to date by its regeneration.
    at: f64,
}

impl Darkness {
    /// None with the darkness patch off (no step has Darkness facts).
    pub(super) fn new(numbers: &[StepAnswer]) -> Option<Darkness> {
        let build = numbers
            .iter()
            .find_map(|a| a.variants.iter().find_map(|v| v.darkness.clone()))?;
        Some(Darkness {
            build,
            darkness: 0.0,
            at: 0.0,
        })
    }

    fn max(&self) -> f64 {
        self.build.max.max(0.0)
    }

    /// Darkness regenerates up to `now` (Dark Fortune's always; Grim
    /// Bargain's while you've crit recently, taken as it is at `now` for
    /// the whole time since the last use: uses are a second or less apart).
    fn regen(&mut self, now: f64, crit_lately: bool) {
        let dt = (now - self.at).max(0.0);
        self.at = now;
        let mut rate = self.build.regen.max(0.0);
        if self.build.regen_crit > 0.0 && crit_lately {
            rate += self.build.regen_crit;
        }
        self.darkness = (self.darkness + rate * dt).min(self.max());
    }
}

impl Mechanic for Darkness {
    /// A use of `step` under `settings`: the pool regenerates up to now,
    /// then a Dark Torture attack not already Ambushing spends its cost,
    /// when you have it, to count as Attacking from Stealth (Ambushing);
    /// an Ambushing use expends all the Darkness you have, which PoB is
    /// told ([`DARKNESS_EXPENDED`]).
    ///
    /// Taken as the game's text reads, not yet checked in the game
    /// (2026-12-20): Dark Torture's 30 are part of the Darkness the ambush
    /// expends (its "30% less effect of Darkness" would mean nothing at the
    /// default 30 maximum otherwise), and its Ambush counts as any other
    /// (Viper Strike's Empowered attacks too). A triggered use (Virulent
    /// Burst) spends nothing: it is told what is there.
    ///
    /// The regeneration was brought up to date at the start of each use
    /// until the mechanics were split out (2026-12-20); here, as the use's
    /// settings are made, at the same moment and with the same "crit
    /// recently" (`lately`), except for a trap going off when Stealth ends,
    /// which now regenerates up to then too, as it should.
    fn settings(
        &mut self,
        play: &Play<'_>,
        step: usize,
        now: f64,
        on: &[&str],
        settings: &mut Settings,
    ) {
        self.regen(now, on.contains(&CRIT_RECENTLY));
        let max = self.max();
        let s = &play.steps[step];
        let ambushing = |s: &Settings| s.get(AMBUSHING) == Some(&serde_json::Value::Bool(true));
        // The step's own facts: Dark Torture is a support on its skill, the
        // same whatever the settings, so the first variant says.
        let cost = play.numbers[step]
            .variants
            .first()
            .and_then(|v| v.darkness.as_ref())
            .and_then(|d| d.cost)
            .filter(|c| *c > 0.0);
        if !ambushing(settings)
            && !s.free
            && let Some(c) = cost
            && self.darkness + 1e-9 >= c
        {
            settings.insert(AMBUSHING.into(), true.into());
        }
        if !ambushing(settings) {
            return;
        }
        let expended = self.darkness.clamp(0.0, max);
        if !s.free {
            self.darkness = 0.0;
        }
        settings.insert(
            DARKNESS_EXPENDED.into(),
            darkness_setting(expended, max).into(),
        );
    }

    /// A skill that puts you in Stealth (it leaves "in Stealth" for the
    /// next attack: Shroud, Bloodstalker) gains its Darkness as it does
    /// (Conceal), for the ambush after it to expend.
    fn used(&mut self, play: &mut Play<'_>, u: &Use<'_>) {
        if play.steps[u.step]
            .effects
            .iter()
            .any(|e| e.setting == IN_STEALTH)
            && let Some(d) = &u.numbers.darkness
        {
            self.darkness = (self.darkness + d.on_stealth.max(0.0)).min(self.max());
        }
    }

    /// What a step's uses did with Darkness, for its conditions: how often
    /// it Ambushed when that wasn't most of the time (a Dark Torture
    /// strike Ambushing once in a while doesn't show among the conditions
    /// it was used under most), and the Darkness its ambushes expended on
    /// average. Over the whole play-out, the first cycles too. Nothing
    /// when no use was told the Darkness.
    fn step_notes(&self, used: &BTreeMap<String, (u32, Settings)>) -> Vec<String> {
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
