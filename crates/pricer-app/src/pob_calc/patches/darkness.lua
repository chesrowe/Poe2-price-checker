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
-- the rotation plays it out (below).
--
-- Gaining Darkness (Ches asked 2026-12-20, for Dark Torture and Conceal).
-- The game has no Darkness regeneration of its own: you only have what
-- something gives you, and "Darkness only decays if you gain none for 30
-- seconds" (poe2db's Darkness page; MetaBot's glossary). Left alone, PoB
-- (with this patch) has every ambush expend a full pool: 60% more damage a
-- build with no Darkness source never gets in the game. So the skill
-- rotation keeps the pool itself (pricer-core rotation.rs, DarknessFacts)
-- and sets "Darkness expended by the hit" on each Ambushing use; this
-- patch tells it the pool and how it fills (rotation_facts):
--   - Maximum Darkness: 30 + "+N to Maximum Darkness".
--   - Dark Fortune (Assassin): "Regenerate 3 Darkness per second".
--   - Grim Bargain: 180 Darkness a minute while you've crit recently
--     (its stat skill_buff_grants_base_darkness_regeneration_per_minute_
--     if_have_crit_recently; the rotation plays "crit recently" out).
--   - Conceal (support on a Stealth skill): "Gain 10 Darkness when you
--     enter Stealth" (support_enter_shadow_gain_darkness_on_entering_
--     stealth); Domhan Bodach's "Gain (10-15) Darkness when you enter
--     Stealth" the same.
--   - Dark Torture (support on a melee attack): "spend 30 Darkness to
--     count as Attacking from Stealth", and "30% less effect of Darkness"
--     on the skill (support_dark_torture_darkness_cost 30,
--     skill_count_as_consuming_darkness_amount_+%_final -30, PoB-PoE2's
--     gem data). The rotation spends the 30 and has the use Ambush; the
--     less effect is the skill's own: its Darkness gives 1.4% more each
--     instead of 2% (below, base()).
local P = ...
-- Dark Torture's "Supported Skills have 30% less effect of Darkness".
local DARK_TORTURE_LESS = 0.30
local ambushing = { type = "Condition", var = "Ambushing" }
return {
	name = "darkness",
	label = "Darkness",
	about = "An Ambushing Attack's 2% more damage per Darkness expended, Maximum Darkness, lines per Darkness spent recently, and the Darkness you gain (Conceal, Dark Fortune, Grim Bargain) and spend (Dark Torture), for the skill rotation.",
	-- PoB reading this line itself means it handles this: the patch stands aside.
	pob_reads = "+5 to Maximum Darkness",
	lines = {
		P.exact("%+?(%d+) to maximum darkness", function(n)
			return { P.mod("Multiplier:MaximumDarkness", "BASE", tonumber(n)) }
		end),
		P.exact("regenerate (%d+) darkness per second", function(n)
			return { P.mod("DarknessRegen", "BASE", tonumber(n)) }
		end),
		P.exact("gain (%d+) darkness when you enter stealth", function(n)
			return { P.mod("DarknessOnEnteringStealth", "BASE", tonumber(n)) }
		end),
		-- The Assassin's "Darkness Effect" small: as Grim Bargain's buff.
		P.exact("skills that consume darkness count as consuming (%d+)%% increased amount of darkness", function(n)
			return { P.mod("DarknessCountedAsMore", "INC", tonumber(n)) }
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
	--
	-- Dark Torture's "30% less effect of Darkness" is the skill's own (a
	-- skill mod, Condition:DarknessLessEffect, from its gem stat): each of
	-- these comes twice, 2% a Darkness without it and 1.4% with. A second
	-- MORE mod can't do it (PoB multiplies MORE mods: 1.6 x 0.82 is not
	-- 1.42), nor the hook (it works the player's number out once, for
	-- every skill), so the 30% is written here: the gem's stat is a
	-- constant -30 at every level.
	base = function()
		local counted = { type = "Condition", var = "DarknessCountedSet" }
		local not_counted = { type = "Condition", var = "DarknessCountedSet", neg = true }
		local list = {}
		for _, each in ipairs({
			{ 2, { type = "Condition", var = "DarknessLessEffect", neg = true } },
			{ 2 * (1 - DARK_TORTURE_LESS), { type = "Condition", var = "DarknessLessEffect" } },
		}) do
			local per, torture = each[1], each[2]
			list[#list + 1] = P.mod("Damage", "MORE", per, ambushing, torture, counted,
				{ type = "Multiplier", var = "DarknessCounted" })
			list[#list + 1] = P.mod("Damage", "MORE", per, ambushing, torture, not_counted,
				{ type = "Condition", var = "DarknessExpendedSet" },
				{ type = "Multiplier", var = "DarknessExpended" })
			list[#list + 1] = P.mod("Damage", "MORE", per, ambushing, torture, not_counted,
				{ type = "Condition", var = "DarknessExpendedSet", neg = true },
				{ type = "Multiplier", var = "MaximumDarkness", base = 30 * per })
		end
		return list
	end,
	-- Grim Bargain's stat, as a buff the gem gives while it's on.
	skill_stats = function(mod, flag, skill)
		return {
			["skill_buff_grants_skills_count_as_consuming_darkness_amount_+%"] = {
				mod("DarknessCountedAsMore", "INC", nil, 0, 0, { type = "GlobalEffect", effectType = "Buff" }),
			},
			-- Grim Bargain's other half: Darkness regenerated while you've
			-- crit recently (180 a minute); the rotation plays it out.
			["skill_buff_grants_base_darkness_regeneration_per_minute_if_have_crit_recently"] = {
				mod("DarknessRegenPerMinuteIfCrit", "BASE", nil, 0, 0, { type = "GlobalEffect", effectType = "Buff" }),
			},
			-- Conceal, on the skill that puts you in Stealth.
			["support_enter_shadow_gain_darkness_on_entering_stealth"] = {
				mod("DarknessOnEnteringStealth", "BASE", nil),
			},
			-- Dark Torture: the Darkness a use spends to count as
			-- Attacking from Stealth, and its less effect of Darkness.
			["support_dark_torture_darkness_cost"] = {
				mod("DarkTortureDarknessCost", "BASE", nil),
			},
			["skill_count_as_consuming_darkness_amount_+%_final"] = {
				flag("Condition:DarknessLessEffect"),
			},
		}
	end,
	-- What the skill rotation needs to keep the pool (rotation.rs
	-- DarknessFacts), for the skill `skill` (its own mods and the
	-- player's: Conceal and Dark Torture are supports on it).
	rotation_facts = function(env, skill, output)
		local mods, cfg = skill.skillModList, skill.skillCfg
		local cost = mods:Sum("BASE", cfg, "DarkTortureDarknessCost")
		return {
			max = 30 + mods:Sum("BASE", cfg, "Multiplier:MaximumDarkness"),
			regen = mods:Sum("BASE", cfg, "DarknessRegen"),
			regen_crit = mods:Sum("BASE", cfg, "DarknessRegenPerMinuteIfCrit") / 60,
			on_stealth = mods:Sum("BASE", cfg, "DarknessOnEnteringStealth"),
			cost = cost > 0 and cost or nil,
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
