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

mod kept;
mod mechanics;
mod numbers;
mod play;
mod result;
mod step;
mod target;
#[cfg(test)]
mod tests;

pub use kept::*;
use mechanics::{Fire, Landing, Mechanic, Use};
pub use numbers::*;
pub use play::*;
pub use result::*;
pub use step::*;
use target::*;
