//! Shroud's cooldown reset on a kill. The gem's text (1.0, read on
//! poe2db 2026-12-21): "Killing an enemy resets this Skill's Cooldown if
//! it has no uses available and you are not in Stealth". 1.0.0C also
//! "Fixed a bug where Shroud's damage was able to reset its own cooldown
//! if it killed an enemy".
//!
//! Ches asked (2026-12-21) whether the rotation counted it: in play he
//! kills with the ambush and Viper's Bite, and Shroud is back for the next
//! ambush almost at once. Until then the rotation waited out Shroud's
//! whole cooldown every cycle, so on packs that die it undercounted how
//! often he ambushes.
//!
//! Only on a rotation whose enemies die ([`Play::life`]): on a boss
//! nothing dies, and a note says how to count it.
//!
//! When a kill counts as "not in Stealth": the attack that Ambushes is
//! used from Stealth and ends it. Its kill is taken as made out of
//! Stealth (Stealth ends as the attack is used, its hit comes after),
//! which is what guides describe (Shroud, ambush the pack, Shroud again
//! at once). Not yet checked in the game: if only kills by a later
//! attack reset it, the ambush's own kill would have to be left out.
//! A kill by a use that keeps Stealth (a trap thrown, Ethereal Knives
//! from Stealth) or by poison ticking while still in Stealth doesn't
//! count. Shroud's own hit lands before its use is spent, so a use is
//! still "available" then and it can't reset itself, as 1.0.0C says.

use super::*;

/// The skill whose cooldown kills reset. Bloodstalker (First Blood) is
/// left out: nothing found says its cooldown resets.
const SHROUD: &str = "Shroud";

#[derive(Debug, Default)]
pub(super) struct ShroudReset {
    /// Kills that reset it, over the whole play-out (for the note).
    resets: u32,
}

impl ShroudReset {
    /// None unless a step uses Shroud.
    pub(super) fn new(steps: &[Step]) -> Option<ShroudReset> {
        steps
            .iter()
            .any(|s| s.skill == SHROUD)
            .then(ShroudReset::default)
    }
}

impl Mechanic for ShroudReset {
    fn died(&mut self, play: &mut Play<'_>, _dead: &Target, now: f64) {
        // In Stealth: Stealth is on and the use under way doesn't end it.
        let in_stealth = !play.ending_stealth && play.active().contains(&IN_STEALTH);
        if in_stealth {
            return;
        }
        // Not used yet (never spent), or a use still up: nothing to reset.
        let Some(uses) = play.ready.get_mut(SHROUD) else {
            return;
        };
        if uses.iter().any(|&t| t <= now + 1e-9) {
            return;
        }
        // The use coming back soonest is back now (with stored uses they
        // come back one at a time, so that is the one recharging).
        if let Some(t) = uses.iter_mut().min_by(|a, b| a.total_cmp(b)) {
            *t = now;
            self.resets += 1;
        }
    }

    fn notes(&self, play: &Play<'_>, cycles: usize, notes: &mut Vec<String>) {
        if play.life.is_none() {
            notes.push(
                "A kill out of Stealth resets Shroud's cooldown: tick \"Enemies die\" to count it."
                    .into(),
            );
        } else if self.resets > 0 && cycles > 0 {
            notes.push(format!(
                "Kills reset Shroud's cooldown {:.1} times a cycle.",
                self.resets as f64 / cycles as f64
            ));
        }
    }
}
