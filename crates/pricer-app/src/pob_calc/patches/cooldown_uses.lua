-- The app's patch to Path of Building: extra cooldown uses for kinds of
-- skills.
--
-- The game: the Infiltrator's Expert Planning ("Non-Instant Skills with
-- Cooldowns have +1 Cooldown Use") and the tree's Engineering Enigma
-- ("Skills which Throw Traps have +1 Cooldown Use"). PoB-PoE2 0.26 reads
-- only the plain "Skills have +1 Cooldown Use" (AdditionalCooldownUses),
-- so these did nothing there: found by the PoB gap scan (2026-12-19), in
-- Ches's "Poison Shadow batch". Here each is PoB's own AdditionalCooldownUses,
-- kept to the skills the line names by PoB's skill types: a skill with a
-- Cooldown that isn't Instant; a skill that Throws Traps. PoB then counts
-- the extra stored use itself (a burst before the cooldown), and the
-- skill rotation reads it as the step's stored uses.
local P = ...
local function uses(n, ...)
	return { P.mod("AdditionalCooldownUses", "BASE", tonumber(n), ...) }
end
return {
	name = "cooldown_uses",
	label = "Cooldown uses for kinds of skills",
	about = "\"Non-Instant Skills with Cooldowns have +1 Cooldown Use\" (Expert Planning) and \"Skills which Throw Traps have +1 Cooldown Use\" (Engineering Enigma).",
	-- PoB reading this line itself means it handles these: the patch stands aside.
	pob_reads = "Skills which Throw Traps have +1 Cooldown Use",
	lines = {
		P.exact("non%-instant skills with cooldowns have %+(%d+) cooldown uses?", function(n)
			return uses(n, { type = "SkillType", skillType = SkillType.Cooldown },
				{ type = "SkillType", skillType = SkillType.Instant, neg = true })
		end),
		P.exact("skills which throw traps have %+(%d+) cooldown uses?", function(n)
			return uses(n, { type = "SkillType", skillType = SkillType.ThrowsTrap })
		end),
	},
}
