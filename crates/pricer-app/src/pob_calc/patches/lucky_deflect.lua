-- The app's patch to Path of Building: Fidelio's "Chance to Deflect Hits is
-- Lucky if Stealth has broken Recently".
--
-- Found by the review of every unique's lines (2026-12-20, Ches's "Poison
-- Shadow" uniques). PoB-PoE2 reads "chance to deflect is lucky" (its
-- DeflectIsLucky flag, rolled twice in CalcDefence) and "if stealth has
-- broken recently" (its own StealthBrokenRecently condition and option), but
-- not this wording with "Hits" in it, so the whole line is dropped and the
-- helmet's defence counts nothing.
--
-- Here the line is PoB's own flag under either condition:
--   * StealthBrokenRecently: PoB's "Has Stealth broken Recently?" option;
--   * Ambushing: the ambush patch's "Is the hit Ambushing?". An Ambushing
--     hit is the one that breaks Stealth, so a build set up as ambushing
--     has broken Stealth recently by definition. Without this, a build
--     that ticked only the ambush option (Ches's) would score the helmet
--     at nothing and the optimizer would never pick it.
-- Left out: the helmet's "Surprise enemies in your Presence when you break
-- Stealth" (what Surprise does isn't documented anywhere we found) and
-- "Trigger Curtain Call when your Marks Activate" (a granted skill's
-- trigger, not a stat).
local P = ...
local broke_stealth = { type = "Condition", varList = { "StealthBrokenRecently", "Ambushing" } }
return {
	name = "lucky_deflect",
	label = "Lucky Deflect after Stealth (Fidelio)",
	about = "Fidelio's \"Chance to Deflect Hits is Lucky if Stealth has broken Recently\": Lucky while \"Has Stealth broken Recently?\" or \"Is the hit Ambushing?\" is ticked.",
	-- PoB reading this line itself means it handles it: the patch stands aside.
	pob_reads = "Chance to Deflect Hits is Lucky if Stealth has broken Recently",
	lines = {
		P.exact("chance to deflect hits is lucky if stealth has broken recently", function()
			return { P.mod("DeflectIsLucky", "FLAG", true, broke_stealth) }
		end),
	},
}
