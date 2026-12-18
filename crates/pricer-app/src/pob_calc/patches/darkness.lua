-- The app's patch to Path of Building: Darkness.
--
-- The game (keyword popup "Darkness"): Ambushing Attacks expend all of
-- your Darkness to deal 2% more damage per Darkness expended; by default
-- you have 30 maximum Darkness. PoB (PoE2) has none of it. Here, while
-- the hit is Ambushing (the ambush patch's "Is the hit Ambushing?"), the
-- Darkness expended (30 unless set) gives 2% more damage each; "+N to
-- Maximum Darkness" lines raise that maximum; "per Darkness spent in the
-- last 8 seconds" lines count the Darkness set as spent.
--
-- Grim Bargain (a Spirit gem, Ches asked 2026-12-18): "Skills count as
-- consuming X% more Darkness" (3% at gem level 1, 12% at 10, 22% at 20;
-- its stat skill_buff_grants_skills_count_as_consuming_darkness_amount_+%,
-- which PoB maps to nothing). Here it's a buff while the gem is on, and
-- the Darkness an Ambushing Attack counts is the expended Darkness times
-- (1 + X/100): one number (Multiplier:DarknessCounted) worked out by a
-- hook, because PoB's mods can't multiply two multipliers and add a base
-- in one (two MORE mods would compound and overcount). Its other half,
-- Darkness regeneration after a crit, decides how fast Darkness refills;
-- the rotation already takes every ambush as expending all of it, so it
-- isn't counted.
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
	-- With the hook in (DarknessCounted set), that number counts; without
	-- (PoB's code changed under the edit), the plain expended Darkness.
	base = function()
		local counted = { type = "Condition", var = "DarknessCountedSet" }
		local not_counted = { type = "Condition", var = "DarknessCountedSet", neg = true }
		return {
			P.mod("Damage", "MORE", 2, ambushing, counted,
				{ type = "Multiplier", var = "DarknessCounted" }),
			P.mod("Damage", "MORE", 2, ambushing, not_counted,
				{ type = "Condition", var = "DarknessExpendedSet" },
				{ type = "Multiplier", var = "DarknessExpended" }),
			P.mod("Damage", "MORE", 2, ambushing, not_counted,
				{ type = "Condition", var = "DarknessExpendedSet", neg = true },
				{ type = "Multiplier", var = "MaximumDarkness", base = 60 }),
		}
	end,
	-- Grim Bargain's stat, as a buff the gem gives while it's on.
	skill_stats = function(mod, flag, skill)
		return {
			["skill_buff_grants_skills_count_as_consuming_darkness_amount_+%"] = {
				mod("DarknessCountedAsMore", "INC", nil, 0, 0, { type = "GlobalEffect", effectType = "Buff" }),
			},
		}
	end,
	-- The Darkness counted, worked out once the buffs are in (doActorMisc
	-- runs after them), for the player only.
	source = {
		["Modules/CalcPerform.lua"] = {
			{ find = [[
local function doActorMisc(env, actor)
	local modDB = actor.modDB
	local enemyDB = actor.enemy.modDB
]],
				replace = [[
local function doActorMisc(env, actor)
	local modDB = actor.modDB
	local enemyDB = actor.enemy.modDB
	POE2_PRICER_HOOK("darkness_counted", env, actor, modDB)
]] },
		},
	},
	hooks = {
		darkness_counted = function(env, actor, modDB)
			if actor ~= env.player then return 0 end
			local expended
			if modDB:Flag(nil, "Condition:DarknessExpendedSet") then
				expended = modDB:Sum("BASE", nil, "Multiplier:DarknessExpended")
			else
				expended = 30 + modDB:Sum("BASE", nil, "Multiplier:MaximumDarkness")
			end
			local more = modDB:Sum("INC", nil, "DarknessCountedAsMore")
			modDB:NewMod("Multiplier:DarknessCounted", "BASE", expended * (1 + more / 100), "Darkness")
			modDB:NewMod("Condition:DarknessCountedSet", "FLAG", true, "Darkness")
			return 0
		end,
	},
}
