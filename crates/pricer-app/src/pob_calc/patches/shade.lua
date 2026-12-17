-- The app's patch to Path of Building: Shades.
--
-- The game (keyword popup "Shade"): spectral clones, 3 at most by default.
-- PoB (PoE2) doesn't read lines that count your Shades. Here a line "per
-- Shade you have" counts the Shades set in the Configuration.
local P = ...
return {
	name = "shade",
	label = "Shades",
	about = "Lines \"per Shade you have\" (such as more Poison magnitude per Shade) count the Shades you set.",
	-- PoB reading this line itself means it handles this: the patch stands aside.
	pob_reads = "10% increased Magnitude of Poison you inflict per Shade you have",
	lines = {
		P.suffix(" per shade you have", { type = "Multiplier", var = "Shade" }),
	},
	config = {
		{ after = "darknessExpended", var = "multiplierShade", type = "count",
			label = "Shades you have:", ifMult = "Shade",
			tooltip = "Your Shades (3 at most, unless something raises the Shade Limit).\n(Added by poe2-pricer: Path of Building doesn't count Shades yet.)",
			apply = function(val, modList, enemyModList)
				modList:NewMod("Multiplier:Shade", "BASE", val, "Config")
			end },
	},
}
