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
//! it.
//!
//! Where the enemies stand ([`Rotation::layout`], [`crate::pack_layout`]):
//! dots on a grid in metres. On a real layout (a clump, a loose pack, a
//! line, a boss with adds) a step reaches the enemies within its area,
//! PoB's own radius around its centre (the main target for a strike's
//! burst, a trap or the gas cloud; the enemy that died for Plague Burst
//! and Herald of Plague's spread); the main target is the enemy nearest
//! the player. A rotation kept before the grid stands its pack on one
//! spot ([`Preset::Stacked`]) and reaches enemies by count as it always
//! did ([`Step::targets`]), so its numbers don't change until a layout is
//! picked.
//!
//! How each game mechanic is played out is in its own module under
//! `mechanics`, joined to the play-out by one interface. A rotation as
//! text to send to someone else is in `share`. Pure: no I/O.

mod kept;
mod lives;
mod mechanics;
mod numbers;
mod opener;
mod opening;
mod play;
mod result;
mod share;
mod step;
mod target;
#[cfg(test)]
mod tests;

pub use kept::*;
use lives::over_lives;
use mechanics::{Fire, Landing, Mechanic, Use};
pub use numbers::*;
pub use opener::{OPENER_MAX, Opener, OpenerTrap, THROWN_TRAPS};
use opener::{OPENER_SKILLS_MAX, in_turn};
pub use opening::OPENING_BLOW;
use opening::Thresholds;
pub use play::*;
pub use result::*;
pub use share::CodeError;
pub use step::*;
use target::*;

#[allow(unused_imports)]
use crate::pack_layout::{self, Layout, Point, Preset};
