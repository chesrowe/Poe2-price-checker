-- The app's patch to Path of Building: Rage.
--
-- Two things, both found on Ches's build (2026-12-25), which has Raging
-- Cry on Whispers of the Damned:
--
-- 1. How fast Rage is lost. The game: 5 a second, once 4 seconds have
--    passed without gaining any or being hit (its character sheet, and
--    PoB's own tooltip on its Rage option). PoB 0.28 works out 10 a second
--    after 2 seconds, its numbers from before the game changed. Only
--    those two numbers are edited: what makes the loss slower, later or
--    stops it is still PoB's. Once PoB has the game's numbers the texts
--    below are gone from its code, and the edits do nothing.
--
-- 2. What a warcry's Rage goes by, for the skill rotation. "Grants 4 Rage
--    per 5 Power" (Raging Cry) is only a switch in PoB ("this build can
--    have Rage"), and Echoing Cry's halved Power is nothing at all: PoB
--    can't play a skill out over time. The rotation does
--    (rotation/mechanics/rage.rs), so both are mapped here to mods that
--    the driver reads into each step's numbers. They change no number PoB
--    shows by itself.
return {
	name = "rage",
	label = "Rage from warcries, and how fast it's lost",
	about = "Rage is lost at 5 a second after 4 seconds, as in the game (Path of Building has 10 after 2). The skill rotation counts the Rage your warcries grant (Raging Cry).",
	source = {
		["Modules/CalcPerform.lua"] = {
			{
				find = "output.InherentRageLossDelay = 2 + modDB",
				replace = "output.InherentRageLossDelay = 4 + modDB",
			},
			{
				find = [[not modDB:Flag(nil, "InherentRageLossIsPrevented")) and 10 * (1 +]],
				replace = [[not modDB:Flag(nil, "InherentRageLossIsPrevented")) and 5 * (1 +]],
			},
		},
	},
	skill_stats = function(mod, flag, skill)
		return {
			["support_echoing_cry_warcry_monster_power_+%_final"] = {
				mod("SupportedWarcryPower", "MORE", nil),
			},
		}
	end,
	-- PoB maps this one already, to its switch: that stays, and this is
	-- added beside it.
	skill_stats_beside = function(mod, flag, skill)
		return {
			["warcry_grant_X_rage_per_5_power"] = mod("WarcryRagePer5Power", "BASE", nil),
		}
	end,
}
