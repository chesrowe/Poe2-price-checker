-- The app's patch to Path of Building: how many enemies Herald of Plague
-- spreads each poison to, for the skill rotation.
--
-- The game, since patch 1.0.1 (2026-12-23): "Each Poison affecting
-- enemies you kill is Spread to 5 enemies within 1.8 metres" (3 at gem
-- level 1, 5 from 17, 7 from 33). PoB 0.28 has the number in its data
-- but maps it to nothing, as PoB doesn't play deaths out. Mapped here
-- beside the Herald's reach, which PoB maps itself (PoisonProlifRange):
-- a buff on you while the Herald is up, which the driver reads into the
-- rotation's facts (`poison_spread_targets`; mechanics/herald.rs plays it).
--
-- Contagion has the same stat since 1.0.1 for its own spreading, which
-- isn't the Herald's: the driver takes the Herald's by the mod's source. PoB before 0.28
-- has no such stat, and the patch then does nothing.
local P = ...
return {
	name = "herald_of_plague",
	label = "Herald of Plague's spread",
	about = "For the skill rotation: how many enemies Herald of Plague spreads each Poison to when a Poisoned enemy dies (3 to 7, by the gem's level).",
	skill_stats = function(mod, flag, skill)
		return {
			["skill_spreads_each_poison_X_times_across_available_targets_when_spreading_poisons"] = {
				mod("PoisonProlifTargets", "BASE", nil, 0, 0,
					{ type = "GlobalEffect", effectType = "Buff", effectName = "Herald of Plague" }),
			},
		}
	end,
}
