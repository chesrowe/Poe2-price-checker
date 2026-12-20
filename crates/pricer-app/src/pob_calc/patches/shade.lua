-- The app's patch to Path of Building: Shades.
--
-- The game (keyword popup "Shade"): spectral clones, 3 at most by default.
-- PoB (PoE2) doesn't read lines that count your Shades. Here a line "per
-- Shade you have" counts the Shades set in the Configuration.
--
-- Sorrowshroud (body armour; the unique review, 2026-12-20): "Shade
-- duration is infinite". Shades come back each time you're hit (Into the
-- Shadows) and now never run out, so in a fight you sit at your Shade
-- Limit: with the option left empty, such a build counts its limit (3, plus
-- "+N to Shade Limit" lines, which PoB doesn't read either). Without that
-- line the option left empty still counts 0, as before: how many Shades a
-- build keeps up with a timer depends on how often it's hit, which isn't
-- guessed. Its other line, "Shades cannot be damaged by enemies while you
-- have no Equipped Helmet", isn't counted: PoB doesn't model Shades being
-- killed at all, so the limit is already assumed to hold.
local P = ...
return {
	name = "shade",
	label = "Shades",
	about = "Lines \"per Shade you have\" (such as more Poison magnitude per Shade) count the Shades you set; with Sorrowshroud's infinite Shades and the option empty, your Shade Limit.",
	-- PoB reading this line itself means it handles this: the patch stands aside.
	pob_reads = "10% increased Magnitude of Poison you inflict per Shade you have",
	lines = {
		P.suffix(" per shade you have", { type = "Multiplier", var = "Shade" }),
		P.exact("shade duration is infinite", function()
			return { P.mod("Condition:ShadeDurationInfinite", "FLAG", true) }
		end),
		P.exact("%+(%d+) to shade limit", function(n)
			return { P.mod("Multiplier:ShadeLimit", "BASE", tonumber(n)) }
		end),
	},
	config = {
		{ after = "darknessExpended", var = "multiplierShade", type = "count",
			label = "Shades you have:", ifMult = "Shade",
			tooltip = "Your Shades (3 at most, unless something raises the Shade Limit).\nEmpty: none, or your Shade Limit if your Shades last forever (Sorrowshroud).\n(Added by poe2-pricer: Path of Building doesn't count Shades yet.)",
			apply = function(val, modList, enemyModList)
				modList:NewMod("Multiplier:Shade", "BASE", val, "Config")
				modList:NewMod("Condition:ShadeCountSet", "FLAG", true, "Config")
			end },
	},
	-- The default Shade Limit, and the option left empty with infinite
	-- Shades: one Shade per point of the limit (a Multiplier tag reads the
	-- limit's sum, so "+1 to Shade Limit" lines raise it too).
	base = function()
		return {
			P.mod("Multiplier:ShadeLimit", "BASE", 3),
			P.mod("Multiplier:Shade", "BASE", 1,
				{ type = "Multiplier", var = "ShadeLimit" },
				{ type = "Condition", var = "ShadeDurationInfinite" },
				{ type = "Condition", var = "ShadeCountSet", neg = true }),
		}
	end,
}
