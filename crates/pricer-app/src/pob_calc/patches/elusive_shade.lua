-- The app's patch to Path of Building: "Deflect all Hits while in Stealth"
-- (the Assassin's Into the Shadows, its Elusive Shade choice).
--
-- The game: Deflecting a hit makes it deal less damage (PoB's DeflectEffect,
-- 40% less by default) instead of avoiding it. Elusive Shade turns the
-- deflect chance into 100% while you're in Stealth. PoB-PoE2 0.26 lets you
-- pick the choice (its stats apply), but reads none of this line (found by
-- the PoB gap scan, 2026-12-19, in Ches's "Poison Shadow batch"), so the
-- node did nothing for EHP.
--
-- Here the line is a flag held while "Are you in Stealth?" is ticked (PoB's
-- own option, shown once anything you have counts Stealth), and PoB's deflect
-- chance becomes 100 while the flag holds. It's a source edit, not a mod,
-- because PoB works the chance out from Deflection Rating against the
-- enemy's accuracy: no mod can set the result. 100% is a case PoB's
-- defence code already knows (every hit takes the deflected damage), so
-- nothing past the chance needs changing.
--
-- Left as it is: Veil of Night ("Deflected Hits do not break Stealth"), the
-- other choice, changes how long Stealth lasts, which no calculation here
-- follows; and the granted Into the Shadows skill itself (Stealth and a
-- Shade when hit) is the shade patch's business.
local P = ...
local in_stealth = { type = "Condition", var = "InStealth" }
return {
	name = "elusive_shade",
	label = "Deflect all Hits while in Stealth",
	about = "Into the Shadows' Elusive Shade: while \"Are you in Stealth?\" is ticked, every hit is Deflected (deflect chance 100%).",
	-- PoB reading this line itself means it handles it: the patch stands aside.
	pob_reads = "Deflect all Hits while in Stealth",
	lines = {
		P.exact("deflect all hits while in stealth", function()
			return { P.mod("DeflectAllHits", "FLAG", true, in_stealth) }
		end),
	},
	source = {
		["Modules/CalcDefence.lua"] = {
			{ find = [[
		output.DeflectEffect = m_min(m_max(data.misc.DeflectEffect + modDB:Sum("BASE", nil, "DeflectEffect"), 0), 100)
]],
				replace = [[
		-- poe2-pricer: Elusive Shade's "Deflect all Hits while in Stealth".
		if modDB:Flag(nil, "DeflectAllHits") then
			output.DeflectChance = 100
		end
		output.DeflectEffect = m_min(m_max(data.misc.DeflectEffect + modDB:Sum("BASE", nil, "DeflectEffect"), 0), 100)
]] },
		},
	},
}
