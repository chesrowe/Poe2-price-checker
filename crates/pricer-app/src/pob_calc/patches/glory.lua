-- The app's patch to Path of Building: Glory.
--
-- The game: some skills (Banners, Hammer of the Gods, Rain of Steel...)
-- and some supports (Zerphi's Infamy, Meginord's Pride) give a skill a
-- Glory requirement. The skill can be used only once it has that much
-- Glory, and using it spends it. Glory is built by what the skill's own
-- stats name: a share of a hit enemy's Power per hit (Power: normal 1,
-- magic 2, rare 5, unique 20), a share of the Life you spend on skills,
-- so much per ignite or shock... A skill gains Glory from the same
-- monster at most once every 0.5 s. (Values from poe2db's Monster Power
-- page, read 2026-12-18; GGG doesn't publish them.)
--
-- PoB (PoE2 0.26) reads none of it: the Glory stats map to nothing, so a
-- Glory skill is worked out as if it could be used over and over, and a
-- Glory support only adds its damage. Ches's case (2026-12-18): Zerphi's
-- Infamy (50 Glory, built only from Life spent) on Viper Strike, which
-- costs Mana, came first in the gem list and the optimizer, for a skill
-- that could then never be used.
--
-- Here, PoB's own view (one skill, used again and again):
--   uses per second r is at most what the Glory allows:
--     r * required <= r * (Glory one use of it builds itself)
--                     + "Glory per second from your other skills" (option)
--   with the hit part capped by the 0.5 s rule (2 a second per enemy).
--   The skill's Speed is lowered to that r, as PoB lowers it to a
--   cooldown, so every per-second number follows.
-- Only Glory a skill builds from its own Life spent and its own hits is
-- worked out here (ailments are counted after Speed in PoB's code). A
-- skill with any other source (heavy stuns, armour breaks, kills, Ward,
-- Darkness, Rage, ignites, shocks, freezes...) is left as PoB has it,
-- unless the option says what the other skills give: guessing would turn
-- a real skill's damage to 0. The skill rotation counts more (ignites and
-- shocks, every step's hits and Life feeding every Glory skill) in its
-- own play-out; while it asks PoB for a step, this patch stays quiet.
local P = ...

-- Every Glory stat the game's skill data has (PoB 0.26, Data/Skills/*),
-- to the mod name it becomes here. "mp_%" stats are a percent of the hit
-- enemy's Power; "hundred_times" ones are Glory x100 per event. The
-- "virtual_" copies of these are left alone: they repeat the base stat.
local POWER_PER = {
	attack_hit = "active_skill_generates_mp_%_glory_per_attack_hit",
	hit = "active_skill_generates_mp_%_glory_per_hit",
	chaos_hit = "active_skill_generates_mp_%_glory_per_chaos_hit",
	elemental_hit = "active_skill_generates_mp_%_glory_per_elemental_hit",
	ignite = "active_skill_generates_mp_%_glory_per_ignite",
	freeze = "active_skill_generates_mp_%_glory_per_freeze",
	heavy_stun = "active_skill_generates_mp_%_glory_per_heavy_stun",
	armour_break = "active_skill_generates_mp_%_glory_per_armour_break",
	bleed = "active_skill_generates_mp_%_glory_on_inflicting_bleed_on_a_non_bleeding_enemy",
}
local FLAT_PER = {
	ignite = "active_skill_hundred_times_generates_glory_per_ignite",
	shock = "active_skill_hundred_times_generates_glory_per_shock",
	kill = "virtual_hundred_times_active_skill_generates_glory_per_kill",
	sand_disk = "active_skill_generates_hundred_times_glory_per_sand_disk_radius",
}
local SHARE_OF = {
	life = "active_skill_generates_%_of_life_spent_as_glory",
	ward = "active_skill_generates_%_of_ward_spent_as_glory",
	darkness = "active_skill_generates_%_of_darkness_gained_as_glory",
	rage = "active_skill_generates_%_of_excess_rage_gained_as_glory",
}
-- The sources PoB's own view works out (see the top).
local SELF_COUNTED = { attack_hit = true, hit = true, chaos_hit = true, elemental_hit = true, life = true }

local function mod_name(kind, source)
	return "Glory" .. kind .. ":" .. source
end

-- A skill's Glory: what it needs and every source, from its mods.
-- `nil` if it needs none.
local function glory_of(mods, cfg)
	local required = mods:Sum("BASE", cfg, "GloryRequired")
	if required <= 0 then return nil end
	local g = { required = required, power = {}, flat = {}, share = {} }
	for source in pairs(POWER_PER) do
		local v = mods:Sum("BASE", cfg, mod_name("Power", source))
		if v > 0 then g.power[source] = v / 100 end
	end
	for source in pairs(FLAT_PER) do
		local v = mods:Sum("BASE", cfg, mod_name("Flat", source))
		if v > 0 then g.flat[source] = v end
	end
	for source in pairs(SHARE_OF) do
		local v = mods:Sum("BASE", cfg, mod_name("Share", source))
		if v > 0 then g.share[source] = v / 100 end
	end
	-- Hammer of the Gods, Walking Calamity: a chance not to spend it. On
	-- average a use spends that much less.
	local keep = math.min(mods:Sum("BASE", cfg, "GloryNotConsumedChance"), 100)
	g.spent = required * (1 - keep / 100)
	g.other = 0
	for source in pairs(g.power) do
		if not SELF_COUNTED[source] then g.other = g.other + 1 end
	end
	for source in pairs(g.share) do
		if not SELF_COUNTED[source] then g.other = g.other + 1 end
	end
	for _ in pairs(g.flat) do g.other = g.other + 1 end
	return g
end

-- The Power of the enemy hit: the option if set, else by PoB's enemy
-- (a boss is Unique: 20; "Is the enemy Rare?": 5; else a normal one, 1).
local function enemy_power(env, mods)
	local set = mods:Override(nil, "GloryEnemyPower")
	if set then return set end
	local enemy = env.enemyDB
	if enemy and enemy:Flag(nil, "Condition:Unique") then return 20 end
	if enemy and enemy:Flag(nil, "Condition:RareOrUnique") then return 5 end
	return 1
end

-- Life one use spends: its flat Life cost and its % of maximum Life cost.
local function life_per_use(output, actor)
	local life = 0
	if output.LifeHasCost then life = life + (tonumber(output.LifeCost) or 0) end
	if output.LifePercentHasCost then
		local max = actor and actor.output and tonumber(actor.output.Life) or 0
		life = life + (tonumber(output.LifePercentCost) or 0) / 100 * max
	end
	return life
end

-- Which hit sources one use of the skill sets off: an attack's hits are
-- attack hits; a hit dealing chaos (or elemental) damage is a chaos (or
-- elemental) hit.
local function hit_kinds(skillFlags, output)
	local kinds = {}
	if not skillFlags or not skillFlags.hit then return kinds end
	kinds.hit = true
	if skillFlags.attack then kinds.attack_hit = true end
	local function deals(t)
		return (tonumber(output[t .. "HitAverage"]) or tonumber(output[t .. "MaxHit"]) or 0) > 0
	end
	if deals("Chaos") then kinds.chaos_hit = true end
	if deals("Fire") or deals("Cold") or deals("Lightning") then kinds.elemental_hit = true end
	return kinds
end

return {
	name = "glory",
	label = "Glory",
	about = "A skill with a Glory requirement (Banners, Hammer of the Gods, Zerphi's Infamy, Meginord's Pride...) is used only as fast as it builds Glory: from its own hits (by the enemy's Power) and Life spent, plus the Glory your other skills give it.",
	-- PoB mapping the requirement itself would mean it models Glory: this
	-- patch's mods would then be PoB's, and the patch stands aside (see
	-- skill_stats: a stat PoB maps is PoB's).
	skill_stats = function(mod, flag, skill)
		local map = {
			["active_skill_requires_X_glory"] = { mod("GloryRequired", "BASE", nil) },
			["chance_to_not_consume_glory_%"] = { mod("GloryNotConsumedChance", "BASE", nil) },
		}
		for source, stat in pairs(POWER_PER) do map[stat] = { mod(mod_name("Power", source), "BASE", nil) } end
		for source, stat in pairs(FLAT_PER) do map[stat] = { mod(mod_name("Flat", source), "BASE", nil), div = 100 } end
		for source, stat in pairs(SHARE_OF) do map[stat] = { mod(mod_name("Share", source), "BASE", nil) } end
		return map
	end,
	config = {
		{ after = "enemyIsBoss", var = "gloryEnemyPower", type = "count",
			label = "Enemy's Power (for Glory):", ifMod = "GloryRequired",
			tooltip = "Glory from hits is a share of the hit enemy's Power: normal 1, magic 2, rare 5, unique (bosses) 20.\nLeft empty: 20 against a boss, 5 if the enemy is Rare, else 1.\n(Added by poe2-pricer: Path of Building doesn't model Glory yet.)",
			apply = function(val, modList, enemyModList)
				modList:NewMod("GloryEnemyPower", "OVERRIDE", val, "Config")
			end },
		{ after = "gloryEnemyPower", var = "gloryFromOtherSkills", type = "float",
			label = "Glory per second from your other skills:", ifMod = "GloryRequired",
			tooltip = "Glory your Glory skills gain from what your other skills do (their hits, Life they spend...).\nA Glory skill is used only as fast as it gains its Glory requirement: from its own hits and Life spent, plus this.\nThe skill rotation works this out itself from its steps.\n(Added by poe2-pricer: Path of Building doesn't model Glory yet.)",
			apply = function(val, modList, enemyModList)
				modList:NewMod("GloryFromOtherSkills", "BASE", val, "Config")
			end },
	},
	-- Speed: lowered to what the Glory allows, at the place PoB lowers it
	-- to a cooldown (before every per-second number is worked out). The
	-- hook answers how much less: PoB's hooks add their answers up, and 0
	-- (no patch, or a quiet one) must leave the Speed as it is.
	source = {
		["Modules/CalcOffence.lua"] = {
			{ find = [[
			if globalOutput.Cooldown then
				output.Cooldown = globalOutput.Cooldown
				if not skillModList:Flag(skillCfg, "CooldownDoesNotLimitSkillSpeed") then
					output.Speed = m_min(output.Speed, 1 / output.Cooldown * output.Repeats)
				end
			end
]],
				replace = [[
			if globalOutput.Cooldown then
				output.Cooldown = globalOutput.Cooldown
				if not skillModList:Flag(skillCfg, "CooldownDoesNotLimitSkillSpeed") then
					output.Speed = m_min(output.Speed, 1 / output.Cooldown * output.Repeats)
				end
			end
			output.Speed = output.Speed - POE2_PRICER_HOOK("glory_speed", env, actor, output, globalOutput, skillModList, skillCfg, skillFlags, skillData)
]] },
		},
	},
	hooks = {
		glory_speed = function(env, actor, output, globalOutput, mods, cfg, skillFlags, skillData)
			local speed = tonumber(output.Speed) or 0
			if speed <= 0 or (skillData and skillData.triggered) then return 0 end
			local g = glory_of(mods, cfg)
			if not g then return 0 end
			local other = mods:Sum("BASE", nil, "GloryFromOtherSkills")
			-- A source this view can't count, and the option left at 0:
			-- PoB's number stands (see the top).
			if g.other > 0 and other <= 0 then
				globalOutput.GloryRequired = g.required
				globalOutput.GloryNotModelled = true
				return 0
			end
			local power = enemy_power(env, mods)
			-- One use's own Glory: from Life (no cap) and from hits (one
			-- gain per enemy per 0.5 s: at most 2 a second).
			local from_life = (g.share.life or 0) * life_per_use(globalOutput, actor)
			local from_hit = 0
			for kind in pairs(hit_kinds(skillFlags, globalOutput)) do
				from_hit = from_hit + (g.power[kind] or 0) * power
			end
			-- Glory a second at r uses a second, less what r uses spend.
			local function left(r)
				return r * from_life + math.min(r, 2) * from_hit + other - r * g.spent
			end
			local r = speed
			if left(speed) < 0 then
				-- left() is concave and left(0) = other >= 0: the uses a
				-- second it allows are [0, r*]; r* by halving.
				local lo, hi = 0, speed
				for _ = 1, 50 do
					local mid = (lo + hi) / 2
					if left(mid) >= 0 then lo = mid else hi = mid end
				end
				r = lo
			end
			globalOutput.GloryRequired = g.required
			globalOutput.GloryPerUse = from_life + from_hit
			globalOutput.GloryUsesPerSecond = r
			-- Never quite 0: PoB divides by Speed (a use's time is
			-- 1 / Speed), and 0 would make infinities and NaNs downstream.
			-- A use every 11 days deals no damage worth showing.
			r = math.max(r, 1e-6)
			return speed - r
		end,
	},
	-- For the skill rotation (driver.lua's rotation_numbers_of): a skill's
	-- Glory and what one use of it does that builds Glory, so the
	-- rotation can feed every Glory skill from every step.
	rotation_facts = function(env, skill, output)
		local mods, cfg = skill.skillModList, skill.skillCfg
		local facts = {}
		local g = glory_of(mods, cfg)
		if g then
			facts.required = g.required
			facts.spent = g.spent
			-- Maps as JSON objects even when empty (dkjson writes an
			-- empty table as an array).
			local object = { __jsontype = "object" }
			facts.power_share = setmetatable(g.power, object)
			facts.flat = setmetatable(g.flat, object)
			facts.share = setmetatable(g.share, object)
			-- Sources the rotation can't count either (heavy stuns, armour
			-- breaks, kills, Ward, Darkness, Rage, freezes, bleeds, sand
			-- disks): the skill is then counted as always having its Glory.
			local unknown = {}
			for source in pairs(g.power) do
				if not (SELF_COUNTED[source] or source == "ignite") then unknown[#unknown + 1] = source end
			end
			for source in pairs(g.share) do
				if source ~= "life" then unknown[#unknown + 1] = source end
			end
			for source in pairs(g.flat) do
				if source ~= "ignite" and source ~= "shock" then unknown[#unknown + 1] = source end
			end
			if #unknown > 0 then
				table.sort(unknown)
				facts.not_modelled = unknown
			end
		end
		-- What one use does: its hits (by kind), Life spent, and ignites and
		-- shocks inflicted (chance per hit, as PoB has it).
		local kinds = hit_kinds(skill.skillFlags, output)
		local hits = setmetatable({}, { __jsontype = "array" })
		for kind in pairs(kinds) do hits[#hits + 1] = kind end
		table.sort(hits)
		facts.hits = hits
		facts.life_spent = life_per_use(output, env.player)
		facts.ignites = (tonumber(output.IgniteChancePerHit) or 0) / 100
		facts.shocks = (tonumber(output.ShockChancePerHit) or 0) / 100
		facts.enemy_power = enemy_power(env, mods)
		return facts
	end,
}
