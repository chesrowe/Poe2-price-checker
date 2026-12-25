-- The app's patch to Path of Building: the attributes needed by support
-- gems it doesn't know.
--
-- The game: every support gem socketed adds to the attribute its colour
-- needs ("Support Requirements: +5 Dex"), and with the total over yours
-- some supports stop working. PoB adds this up from the build's gems. A
-- gem newer than PoB's data never gets into the build (the character
-- import leaves it out), so what it needs was missing from the total and
-- PoB said every requirement was met: Ches was 3 Dexterity short for
-- Toxic Residue (PoB 0.28.1), and one of his supports was off in the game
-- with nothing in the app saying so (2026-12-25).
--
-- GGG's answer for the character says what each gem needs. The import
-- keeps the sum for the gems it left out (gem_sockets.rs), and the build's
-- load gives it to POE2_PRICER_UNKNOWN_NEEDS (driver.lua). Added in PoB's
-- own row for the supports, so its warning, its breakdown and the
-- optimizer's requirements all have it. Only what the gem needs is
-- counted: what it does isn't known.
--
-- Nothing to stand aside for: once PoB knows a gem, the import no longer
-- leaves it out, and the next import keeps a smaller sum.
local function with_unknown(attr, colour)
	return {
		find = ("%s = tonumber(slotSupportGemSocketsCount.%s * 5),"):format(attr, colour),
		replace = ("%s = tonumber(slotSupportGemSocketsCount.%s * 5) + POE2_PRICER_HOOK(\"unknown_gem_needs\", \"%s\"),"):format(attr, colour, attr),
	}
end
return {
	name = "unknown_gems",
	label = "What supports PoB doesn't know yet need",
	about = "Counts the Strength, Dexterity or Intelligence needed by support gems your character has but Path of Building doesn't know yet, so you're warned when you're short. What such a gem does isn't counted.",
	source = {
		["Modules/CalcSetup.lua"] = {
			with_unknown("Str", "R"),
			with_unknown("Dex", "G"),
			with_unknown("Int", "B"),
		},
	},
	hooks = {
		unknown_gem_needs = function(attr)
			local needs = POE2_PRICER_UNKNOWN_NEEDS
			return needs and tonumber(needs[attr:lower()]) or 0
		end,
	},
}
