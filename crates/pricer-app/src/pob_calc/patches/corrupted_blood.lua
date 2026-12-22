-- The app's patch to Path of Building: Viper's Pledge's "Ambushing Hits with
-- this Weapon inflict Corrupted Blood on Hit equal to (21-37)% of Damage
-- dealt".
--
-- Found by the review of every unique's lines (2026-12-20, Ches's "Poison
-- Shadow" uniques). The game (keyword "Corrupted Blood", poe2db, read
-- 2026-12-20): a debuff that makes the target lose extra Life when it takes
-- damage; losing Life to damage removes an equal amount of Corrupted Blood,
-- so later hits deal up to double until it's used up; at most half the
-- target's maximum Life; a hit that inflicts it can't remove it.
--
-- So an Ambushing hit stores X% of its own damage on the target, and the
-- hits that follow pay it out. Here that is counted as X% more of the
-- skill's hit damage while the hit is Ambushing (the ambush patch's "Is the
-- hit Ambushing?"), added after PoB has worked out the skill's ailments:
-- Corrupted Blood is Life loss, not a hit, so it doesn't feed Poison,
-- Bleeding or Impale. It is put on the hit's own numbers (TotalDPS and
-- AverageDamage) because every reader of a skill's damage (the sidebar's
-- Combined DPS, the rotation's steps, the optimizer) starts from those.
--
-- Simplifications, stated so they can be checked in game:
--   * it's paid out at once, as if follow-up hits always come (Ches's
--     rotation keeps hitting the same target after the opener);
--   * the half-of-Life cap isn't counted (a boss's Life is far bigger);
--   * "with this Weapon" is taken as every hit, as the ambush patch's
--     Lucky and Bleeding lines are: right for one dagger in the main hand.
--
-- PoB's data splits this implicit over two lines (Viper's Pledge's
-- "Implicits: 3": "...inflict Corrupted Blood on" / "Hit equal to (21-37)%
-- of Damage dealt"), so a unique taken from PoB's list has the halves, an
-- item copied from the game the whole line: both are read. The first half
-- alone says nothing countable; it's marked read (an empty flag) so it
-- doesn't show as unread.
-- Left out: "Regenerate 0.33 Life per second per 10 Corrupted Blood removed
-- by your Hits Recently" (needs the removal rate, not a stat PoB has), and
-- "Projectiles from Dagger Skills can Chain from any number of Bleeding
-- targets" (PoB doesn't count chains as damage on one target).
local P = ...
local ambushing = { type = "Condition", var = "Ambushing" }
local function stored(n)
	return { P.mod("CorruptedBloodOfHitDamage", "BASE", tonumber(n), ambushing) }
end
return {
	name = "corrupted_blood",
	label = "Corrupted Blood from Ambushing Hits (Viper's Pledge)",
	about = "Viper's Pledge: an Ambushing hit stores X% of its damage as Corrupted Blood, paid out by the hits after it; counted as X% more hit damage (not feeding ailments) while \"Is the hit Ambushing?\" is ticked.",
	-- PoB reading this line itself means it handles it: the patch stands aside.
	pob_reads = "Ambushing Hits with this Weapon inflict Corrupted Blood on Hit equal to 25% of Damage dealt",
	lines = {
		P.exact("ambushing hits with this weapon inflict corrupted blood on hit equal to (%d+)%% of damage dealt", stored),
		P.exact("hit equal to (%d+)%% of damage dealt", stored),
		P.exact("ambushing hits with this weapon inflict corrupted blood on", function()
			return { P.mod("ViperPledgeFirstHalf", "FLAG", true) }
		end),
	},
	source = {
		["Modules/CalcOffence.lua"] = {
			{ find = [[
	-- Calculate combined DPS estimate, including DoTs
	local baseDPS = output[(skillData.showAverage and "AverageDamage") or "TotalDPS"]
]],
				replace = [[
	-- poe2-pricer: Corrupted Blood stored by an Ambushing hit (Viper's Pledge).
	POE2_PRICER_HOOK("corrupted_blood", output, skillModList, skillCfg)
	-- Calculate combined DPS estimate, including DoTs
	local baseDPS = output[(skillData.showAverage and "AverageDamage") or "TotalDPS"]
]] },
		},
	},
	hooks = {
		-- X% more of the hit's damage, after the ailments are worked out.
		-- CorruptedBloodFromHits is shown in the output for the breakdown.
		corrupted_blood = function(output, skillModList, skillCfg)
			local pct = skillModList:Sum("BASE", skillCfg, "CorruptedBloodOfHitDamage")
			if pct <= 0 then return 0 end
			local more = pct / 100
			output.CorruptedBloodFromHits = (output.TotalDPS or 0) * more
			if output.TotalDPS then output.TotalDPS = output.TotalDPS * (1 + more) end
			if output.AverageDamage then output.AverageDamage = output.AverageDamage * (1 + more) end
			return 0
		end,
	},
}
