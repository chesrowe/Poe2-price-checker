-- The app's patch to Path of Building: Multitrap's lower damage, as patch
-- 1.0.1 made it.
--
-- The game, since 1.0.1 (2026-12-23): Multitrap throws 2 additional
-- traps, which deal 20% less damage, and the skill has one less Cooldown
-- use (before: 1 more trap, 30% less damage, and each trap spent a use).
-- PoB 0.28 has all three in its data and counts only the lost use, so
-- the support looked free of its damage penalty. Mapped here as PoB maps
-- every support's "less".
--
-- The additional traps are NOT counted, on purpose. The patch notes:
-- "The traps are now thrown in an arc similar to multiple projectiles
-- rather than grouped together, with a large minimum distance between
-- where they land." So one enemy, a boss above all, is taken to stand on
-- one of them. Three times the damage on one target would be a guess in
-- the gem's favour; if it turns out in the game that a big enemy sets off
-- several, this is the place.
--
-- Up to PoB 0.27 the gem has another stat (30% less), and it reaches only
-- the throw, not what the trap sets off: nothing changes there.
local P = ...
return {
	name = "multitrap",
	label = "Multitrap's less damage",
	about = "Multitrap's \"20% less Damage\", which Path of Building 0.28 leaves out. Its additional traps land apart since patch 1.0.1, so each enemy is counted as hit by one.",
	skill_stats = function(mod, flag, skill)
		return {
			["support_multithrow_damage_+%_final"] = {
				mod("Damage", "MORE", nil),
			},
		}
	end,
}
