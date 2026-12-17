-- The app's patch to Path of Building: a Damaging Ailment inflicted lately.
--
-- The game (the Shadow's Weak Points): "16% increased Damage if you've
-- inflicted a Damaging Ailment in the past 8 seconds". PoB (PoE2) doesn't
-- read the condition, so the line does nothing there. Here it counts while
-- the Configuration's "Inflicted a Damaging Ailment in the past 8
-- seconds?" is ticked; the Skill rotation ticks it for each use that comes
-- within 8 seconds of an ailment landing.
--
-- Each rule is used only for a line PoB itself can't read: once PoB reads
-- one, PoB's own reading is used and this rule steps aside.
local P = ...
local recently = { type = "Condition", var = "InflictedDamagingAilmentPast8Sec" }
return {
	name = "ailment_recently",
	label = "Ailments inflicted lately",
	about = "Lines \"if you've inflicted a Damaging Ailment in the past 8 seconds\" count while you have.",
	-- PoB reading this line itself means it handles this: the patch stands aside.
	pob_reads = "16% increased Damage if you've inflicted a Damaging Ailment in the past 8 seconds",
	lines = {
		P.suffix(" if you've inflicted a damaging ailment in the past 8 seconds", recently),
	},
	config = {
		{ after = "conditionEnemyPoisoned", var = "conditionInflictedDamagingAilmentPast8Sec", type = "check",
			label = "Inflicted a Damaging Ailment in the past 8 seconds?", ifCond = "InflictedDamagingAilmentPast8Sec",
			tooltip = "Poison, Bleeding or Ignite landed on an enemy in the last 8 seconds.\n(Added by poe2-pricer: Path of Building doesn't read this condition yet.)",
			apply = function(val, modList, enemyModList)
				modList:NewMod("Condition:InflictedDamagingAilmentPast8Sec", "FLAG", true, "Config")
			end },
	},
}
