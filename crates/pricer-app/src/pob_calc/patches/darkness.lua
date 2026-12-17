-- The app's patch to Path of Building: Darkness.
--
-- The game (keyword popup "Darkness"): Ambushing Attacks expend all of
-- your Darkness to deal 2% more damage per Darkness expended; by default
-- you have 30 maximum Darkness. PoB (PoE2) has none of it. Here, while
-- the hit is Ambushing (the ambush patch's "Is the hit Ambushing?"), the
-- Darkness expended (30 unless set) gives 2% more damage each; "+N to
-- Maximum Darkness" lines raise that maximum; "per Darkness spent in the
-- last 8 seconds" lines count the Darkness set as spent.
local P = ...
local ambushing = { type = "Condition", var = "Ambushing" }
return {
	name = "darkness",
	label = "Darkness",
	about = "An Ambushing Attack's 2% more damage per Darkness expended, Maximum Darkness, and lines per Darkness spent recently.",
	-- PoB reading this line itself means it handles this: the patch stands aside.
	pob_reads = "+5 to Maximum Darkness",
	lines = {
		P.exact("%+?(%d+) to maximum darkness", function(n)
			return { P.mod("Multiplier:MaximumDarkness", "BASE", tonumber(n)) }
		end),
		P.exact("(%d+)%% increased (%a+) damage per darkness spent in the last (%d+) seconds,? up to (%d+)%%", function(n, kind, _, cap)
			return { P.mod(P.title(kind) .. "Damage", "INC", tonumber(n),
				{ type = "Multiplier", var = "DarknessSpentRecently", limit = tonumber(cap), limitTotal = true }) }
		end),
	},
	config = {
		{ after = "conditionAmbushing", var = "darknessExpended", type = "countAllowZero",
			label = "Darkness expended by the hit:", ifCond = "Ambushing",
			tooltip = "Ambushing Attacks expend all of your Darkness to deal 2% more damage per Darkness expended.\nEmpty: all of it (30, plus any Maximum Darkness you have); 0: none.\n(Added by poe2-pricer: Path of Building doesn't model Darkness yet.)",
			apply = function(val, modList, enemyModList)
				modList:NewMod("Multiplier:DarknessExpended", "BASE", val, "Config")
				modList:NewMod("Condition:DarknessExpendedSet", "FLAG", true, "Config")
			end },
		{ after = "darknessExpended", var = "multiplierDarknessSpentRecently", type = "count",
			label = "Darkness spent in the last 8 seconds:", ifMult = "DarknessSpentRecently",
			apply = function(val, modList, enemyModList)
				modList:NewMod("Multiplier:DarknessSpentRecently", "BASE", val, "Config")
			end },
	},
	-- Mods every build gets while the patch is on: the expended Darkness's
	-- more damage, all of it (30 + Maximum Darkness: 2% each, so 60% and
	-- 2% per Maximum Darkness) unless a number is set.
	base = function()
		return {
			P.mod("Damage", "MORE", 2, ambushing,
				{ type = "Condition", var = "DarknessExpendedSet" },
				{ type = "Multiplier", var = "DarknessExpended" }),
			P.mod("Damage", "MORE", 2, ambushing,
				{ type = "Condition", var = "DarknessExpendedSet", neg = true },
				{ type = "Multiplier", var = "MaximumDarkness", base = 60 }),
		}
	end,
}
