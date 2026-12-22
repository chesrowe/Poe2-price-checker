-- The app's patch to Path of Building: Ghost Dance (a Spirit gem).
--
-- The game (PoE2 1.0's gem text, PoB-PoE2 0.26's skill data): you gain a
-- Ghost Shroud every few seconds (up to 3); when Hit you lose one, and
-- while you've lost one Recently you Regenerate Energy Shield equal to 2%
-- of your Evasion Rating per second (the stat is 120 "per minute"). PoB
-- shows the shrouds but maps no stat to the regeneration (found by the
-- PoB gap scan, 2026-12-19), so the gem counted nothing; 70% of the
-- poe.ninja Viper Strike Assassins run it.
--
-- Here: the regeneration as the gem's buff while "Have you been Hit
-- Recently?" is ticked (PoB's own option; being Hit is what loses a
-- shroud, and with a shroud gained every few seconds one is nearly always
-- there to lose). It's recovery, so it shows in Energy Shield regeneration
-- and recovery, not in the EHP number, which counts no regeneration.
local P = ...
return {
	name = "ghost_dance",
	label = "Ghost Dance",
	about = "Ghost Dance's Energy Shield regeneration (2% of Evasion a second) while \"Have you been Hit Recently?\" is ticked.",
	skill_stats = function(mod, flag, skill)
		return {
			-- Per minute, % of Evasion: per second per 100 Evasion is the
			-- stat / 60.
			["skill_base_ghost_dance_grants_%_evasion_as_es_regeneration_per_minute_if_have_lost_ghost_dance_shroud_recently"] = {
				mod("EnergyShieldRegen", "BASE", nil, 0, 0,
					{ type = "PerStat", stat = "Evasion", div = 100 },
					{ type = "Condition", var = "BeenHitRecently" },
					{ type = "GlobalEffect", effectType = "Buff" }),
				div = 60,
			},
		}
	end,
}
