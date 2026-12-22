-- The app's patch to Path of Building: Jagged Edge (a Spirit gem).
--
-- The game (gem text, PoB-PoE2 0.26's skill data): while active,
-- extracting an Impale gives you a shard (8 s); each shard grants N to M
-- added Physical damage to Melee Hits (1-2 at level 1, 3-4 at 20), up to
-- a maximum (2 at level 1, 21 at 20). PoB maps none of its stats (found
-- by the PoB gap scan, 2026-12-19), so it scored 0; 56% of the poe.ninja
-- Viper Strike Assassins run it.
--
-- Here: the shards' added damage as the gem's buff, per shard, capped at
-- the gem's maximum. How many shards you hold is an option; left empty it
-- is the maximum, but only for a build that can Impale (a skill that
-- Impales, or any chance to Impale), else 0. A build that Impales keeps
-- extracting (every attack hit that can't Impale extracts one, see the
-- impale patch), so the shards stay topped up in a fight; a build that
-- can't would never get one, and counting the maximum there would let the
-- optimizer pick the gem for nothing. Worked out by a hook once the
-- skills are known (doActorMisc), because "this build can Impale" is
-- about every skill, which no mod tag can ask.
--
-- PoB 0.27 maps the gem itself ("Add support for Jagged Edge Shards"):
-- its stats (per shard, Multiplier:JaggedEdgeShards up to
-- JaggedEdgeShardsLimit) and an option of the same name as ours, "# of
-- Jagged Edge Shards:", which left empty means none. So on 0.27 this
-- patch's stats stand aside (the driver adds a skill stat only where PoB
-- maps none), its option too (PoB has one of that name: the driver shows
-- PoB's), and only the hook is left: the option empty, it fills PoB's
-- multiplier with the maximum for a build that can Impale, as before.
-- Left to PoB alone, Jagged Edge added nothing to a build that hadn't
-- typed a number in (16.73 -> 16.73 on the test build), and the
-- optimizer scored it 0. The hook reads the build's option itself
-- (`env.configInput`), the same var on 0.26 (ours) and 0.27 (PoB's).
local P = ...
local per_shard = { type = "Multiplier", var = "JaggedEdgeShard", limitVar = "JaggedEdgeShardMax" }
local buff = { type = "GlobalEffect", effectType = "Buff" }
-- "Melee Hits": attacks (a keyword flag, as PoB's own "Adds N to M Physical
-- Damage to Attacks" is) of a Melee skill. Not ModFlag.Melee: PoB sums a
-- hit's added damage with a config that doesn't carry it, so a mod with
-- that flag never counted (found by this patch's test).
local melee = { type = "SkillType", skillType = SkillType.Melee }
return {
	name = "jagged_edge",
	label = "Jagged Edge",
	about = "Jagged Edge's shards: added Physical damage to Melee Hits per shard. Option \"# of Jagged Edge shards\"; empty = the maximum if the build can Impale.",
	skill_stats = function(mod, flag, skill)
		return {
			["skill_buff_grants_jagged_edge_melee_attack_minimum_added_physical_damage"] = {
				mod("PhysicalMin", "BASE", nil, 0, KeywordFlag.Attack, melee, per_shard, buff),
			},
			["skill_buff_grants_jagged_edge_melee_attack_maximum_added_physical_damage"] = {
				mod("PhysicalMax", "BASE", nil, 0, KeywordFlag.Attack, melee, per_shard, buff),
			},
			["skill_buff_grants_maximum_jagged_edges_+"] = {
				mod("Multiplier:JaggedEdgeShardMax", "BASE", nil, 0, 0, buff),
			},
		}
	end,
	config = {
		{ after = "conditionInStealth", var = "jaggedEdgeShards", type = "countAllowZero",
			label = "# of Jagged Edge shards:", ifMult = "JaggedEdgeShard",
			tooltip = "Jagged Edge's shards held (one per Impale extracted, 8 s each).\nEmpty: the maximum, if your build can Impale; else none.\n(Added by poe2-pricer: Path of Building doesn't model Jagged Edge yet.)",
			apply = function(val, modList, enemyModList)
				modList:NewMod("Multiplier:JaggedEdgeShard", "BASE", val, "Config")
				modList:NewMod("Condition:JaggedEdgeShardsSet", "FLAG", true, "Config")
			end },
	},
	source = {
		["Modules/CalcPerform.lua"] = {
			{ find = [[
	local output = actor.output
	local condList = modDB.conditions

	-- Add misc buffs/debuffs
]],
				replace = [[
	local output = actor.output
	local condList = modDB.conditions
	POE2_PRICER_HOOK("jagged_edge_shards", env, actor, modDB)

	-- Add misc buffs/debuffs
]] },
		},
	},
	hooks = {
		-- The option empty: the maximum (well over any gem's: the tag's
		-- limit cuts it to the gem's), if some skill can Impale.
		jagged_edge_shards = function(env, actor, modDB)
			if actor ~= env.player or modDB:Flag(nil, "Condition:JaggedEdgeShardsSet") then return 0 end
			-- Set in PoB's own option (0.27): PoB's number stands.
			if env.configInput and env.configInput.jaggedEdgeShards ~= nil then return 0 end
			for _, skill in ipairs(actor.activeSkillList or {}) do
				local mods = skill.skillModList
				if mods and (mods:Sum("BASE", skill.skillCfg, "ImpaleTimesOnHit") > 0
					or mods:Sum("BASE", skill.skillCfg, "ImpaleChance") > 0) then
					-- Ours (0.26) and PoB's (0.27): each gem's limit cuts
					-- it to its own maximum, and the one not read is inert.
					modDB:NewMod("Multiplier:JaggedEdgeShard", "BASE", 1000, "Jagged Edge")
					modDB:NewMod("Multiplier:JaggedEdgeShards", "BASE", 1000, "Jagged Edge")
					return 0
				end
			end
			return 0
		end,
	},
}
