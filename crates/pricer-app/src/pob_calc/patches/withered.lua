-- The app's patch to Path of Building: Withering Presence's Withered stacks.
--
-- The game: Withering Presence is an Aura that Withers enemies in your
-- Presence every so often (1.62 s at gem level 10, from its stat
-- skill_withering_presence_frequency_ms); each Withered lasts the skill's
-- duration (6 s base). Withered: 5% increased Damage over Time taken per
-- stack, up to 10 stacks (poe2db, read 2026-12-18). Poison is Damage over
-- Time, so it's a poison build's Spirit gem.
--
-- PoB (PoE2 0.26) knows Withered: the gem lets you Wither (CalcPerform
-- adds WitherEffectStack, 5% a stack) but how many stacks the enemy has
-- comes only from the Configuration's "# of Withered Stacks", empty by
-- default: 0 stacks, so the gem added nothing. Ches (2026-12-18): every
-- Spirit gem tried on his poison Shadow's rotation came out +0%, this one
-- included. Here, while that option is empty, the stacks are the ones
-- Withering Presence keeps up: its duration over its frequency (each
-- application lasts that long; on average that many are up), at most 10.
-- An enemy out of your Presence isn't Withered in the game; PoB has no
-- distance, so the main target is taken as in it (melee, or close).
-- A number typed in the option wins: it's the player's own count.
--
-- Cospri's Will (added 2026-12-19, PoB gap scan, Ches's "Poison Shadow
-- batch"): "Withered you inflict has infinite Duration". PoB doesn't read
-- it. With it, Withered never runs out, so the aura's stacks build to the
-- cap of 10 however slowly it Withers: the hook takes 10.
--
-- The rotation builds Withered up (added 2026-12-26, Ches: "it sounds
-- good" to counting the Shadow's Withered passives). The steady number
-- above is right for a long fight only: with Cospri's Will it takes the
-- aura about 15 s to reach 10, and a boss of Ches's lives 10. It also
-- left nothing for Withered from hits to add. So `rotation_facts` tells
-- the rotation what puts Withered on, and how many PoB counted, and it
-- plays them out on each enemy (rotation/mechanics/withered.rs). PoB's
-- own numbers, outside a rotation, keep the steady number.
--
-- Withered from hits, read for the rotation alone (how many stacks they
-- hold up depends on how often you hit, which only it knows):
--  * "50% chance to Wither on Hit for 4 seconds with Ambushing Dagger
--    Skills" (Blighted Blade): WitherOnHitChance, while the hit is
--    Ambushing (the ambush patch's condition) and a dagger is wielded;
--  * "10% chance to Wither on Hit for 4 seconds per Necrotic Poison on
--    targets" (Instilled Venom): WitherOnHitPerNecrotic, times the
--    Necrotic Poisons the rotation has on each enemy.
-- Both give Condition:CanWither, PoB's own word for a build that Withers,
-- which brings the effect of a stack and the Configuration's count.
-- Not read: the few uniques' "chance to inflict Withered on Hit" lines,
-- which PoB reads itself as CanWither and no more.
--
-- "Withered also causes enemies to deal 1% reduced Damage" (Dark
-- Entropy, the same day): the enemy's Damage, for each Withered on it (10
-- at most), so it shows in the maximum hits you can take and in your
-- Effective Hit Pool. By the steady number: those are for any moment of a
-- fight, not for a rotation's.
local P = ...

-- How long the two passives' Withered lasts: both lines say 4 seconds.
local HIT_SECONDS = 4

-- The stat whose value is how often the aura Withers, in ms.
local FREQUENCY_STAT = "skill_withering_presence_frequency_ms"

-- How often (seconds) an active skill Withers, if it's such an aura.
local function frequency_of(activeSkill)
	local effect = activeSkill.activeEffect
	local ge = effect and effect.grantedEffect
	local set = ge and ge.statSets and ge.statSets[1]
	if not set or not set.stats then return nil end
	local at
	for i, stat in ipairs(set.stats) do
		if stat == FREQUENCY_STAT then at = i break end
	end
	if not at then return nil end
	local level = set.levels and (set.levels[effect.level or 1] or set.levels[1])
	local ms = level and tonumber(level[at])
	-- Quality's alternative stat ("-25 ms per quality") isn't read: PoE2's
	-- gems have no quality.
	if not ms or ms <= 0 then return nil end
	return ms / 1000
end

-- The aura that Withers the enemy the most, or nil: seconds between two,
-- and seconds each lasts (math.huge: never runs out).
local function aura_of(env, modDB, enemyDB)
	local best_every, best_duration
	for _, activeSkill in ipairs(env.player.activeSkillList or {}) do
		local every = frequency_of(activeSkill)
		if every and activeSkill.skillModList:Flag(nil, "Condition:CanWither") then
			local duration = activeSkill.skillData and tonumber(activeSkill.skillData.duration) or 6
			-- The skill's own duration, with its increases (PoB's
			-- calcSkillDuration, when loaded).
			if calcSkillDuration then
				local ok, d = pcall(calcSkillDuration, activeSkill.skillModList, activeSkill.skillCfg,
					activeSkill.skillData, env, enemyDB)
				if ok and tonumber(d) and d > 0 then duration = d end
			end
			-- Infinite Withered (Cospri's Will): every application
			-- stays, so the cap is reached.
			if modDB:Flag(nil, "WitheredInfiniteDuration") then duration = math.huge end
			if not best_every or duration / every > best_duration / best_every then
				best_every, best_duration = every, duration
			end
		end
	end
	return best_every, best_duration
end

-- What one more Withered adds to an ailment's damage, as a share of it: a
-- stack's 5% (PoB's WitherEffectStack, its Magnitude counted) over the sum
-- of "increased Damage taken" it goes into, the same sum CalcOffence makes
-- for the ailment's EffMult.
local TYPE_OF = { Poison = "Chaos", Bleed = "Physical", Ignite = "Fire" }
local function each_of(env, skill, kind)
	local effect = env.player.modDB:Max(nil, "WitherEffectStack")
	local dealt = TYPE_OF[kind]
	if not effect or not dealt then return nil end
	local mods, cfg = skill.skillModList, skill.skillCfg
	if mods:Flag(cfg, kind .. "ToChaos") then dealt = "Chaos" elseif mods:Flag(cfg, kind .. "ToFire") then dealt = "Fire" end
	local taken = env.enemyDB:Sum("INC", skill[kind:lower() .. "Cfg"] or { flags = ModFlag.Dot, keywordFlags = 0 },
		"DamageTaken", "DamageTakenOverTime", dealt .. "DamageTaken", dealt .. "DamageTakenOverTime",
		dealt == "Fire" and "ElementalDamageTaken" or nil)
	if 100 + taken <= 0 then return nil end
	return effect / (100 + taken)
end

return {
	name = "withered",
	label = "Withered (Withering Presence)",
	about = "Withering Presence keeps Withered stacks on the enemy (its duration over how often it Withers, at most 10; all 10 with \"Withered you inflict has infinite Duration\") while \"# of Withered Stacks\" is empty. The skill rotation builds them up on each enemy instead, with those your hits inflict (Blighted Blade, Instilled Venom).",
	-- For the driver, on each step of a rotation: what this skill and the
	-- build's aura Wither with, and each ailment's share a stack. Nothing
	-- for a build that doesn't Wither, or while the player's own count
	-- stands.
	rotation_facts = function(env, skill, out, facts)
		local modDB, enemyDB = env.player.modDB, env.enemyDB
		if not modDB:Max(nil, "WitherEffectStack") then return nil end
		if (tonumber(env.configInput.multiplierWitheredStackCount) or 0) > 0 then return nil end
		-- PoB counts whole stacks (its Multiplier tag rounds 4.2 down to 4).
		local told = math.floor(math.min(enemyDB:Sum("BASE", nil, "Multiplier:WitheredStack"), 10))
		local every, seconds = aura_of(env, modDB, enemyDB)
		-- Counted by something this patch doesn't know: leave its number be.
		if told > 0 and not every then return nil end
		local mods, cfg = skill.skillModList, skill.skillCfg
		local endless = modDB:Flag(nil, "WitheredInfiniteDuration") or false
		local hits = 0
		if skill.skillTypes and skill.skillTypes[SkillType.Hit] or (facts.hit or 0) > 0 then
			-- As the ailments' own count per use has it.
			hits = (tonumber(out.HitChance) or 100) / 100 * (tonumber(out.DpsMultiplier) or 1)
		end
		local answer = {
			told = told,
			aura = every and { every = every, seconds = endless and 0 or seconds, endless = endless } or nil,
			hits = hits,
			chance = mods:Sum("BASE", cfg, "WitherOnHitChance") / 100,
			chance_per_necrotic = mods:Sum("BASE", cfg, "WitherOnHitPerNecrotic") / 100,
			seconds = HIT_SECONDS,
			endless = endless,
		}
		for _, a in ipairs(facts.ailments) do a.withered = each_of(env, skill, a.kind) end
		return answer
	end,
	lines = {
		P.exact("withered you inflict has infinite duration", function()
			return { P.mod("WitheredInfiniteDuration", "FLAG", true) }
		end),
		P.exact("(%d+)%% chance to wither on hit for 4 seconds with ambushing dagger skills", function(n)
			return {
				P.mod("WitherOnHitChance", "BASE", tonumber(n),
					{ type = "Condition", var = "Ambushing" }, { type = "Condition", var = "UsingDagger" }),
				P.mod("Condition:CanWither", "FLAG", true),
			}
		end),
		P.exact("(%d+)%% chance to wither on hit for 4 seconds per necrotic poison on targets", function(n)
			return {
				P.mod("WitherOnHitPerNecrotic", "BASE", tonumber(n)),
				P.mod("Condition:CanWither", "FLAG", true),
			}
		end),
		P.exact("withered also causes enemies to deal (%d+)%% reduced damage", function(n)
			return { P.mod("EnemyModifier", "LIST", {
				mod = P.mod("Damage", "INC", -tonumber(n), { type = "Multiplier", var = "WitheredStack", limit = 10 }),
			}) }
		end),
	},
	source = {
		["Modules/CalcPerform.lua"] = {
			{ find = [[
		if modDB:Max(nil, "WitherEffectStack") then
			modDB:NewMod("Condition:CanWither", "FLAG", true, "Config")]],
				replace = [[
		POE2_PRICER_HOOK("withered_stacks", env, actor, modDB, enemyDB)
		if modDB:Max(nil, "WitherEffectStack") then
			modDB:NewMod("Condition:CanWither", "FLAG", true, "Config")]] },
		},
	},
	hooks = {
		-- Adds the enemy's Withered stacks; answers 0 (hooks add numbers up).
		withered_stacks = function(env, actor, modDB, enemyDB)
			if actor ~= env.player or not modDB:Max(nil, "WitherEffectStack") then return 0 end
			-- The player's own count, from the Configuration, wins.
			if enemyDB:Sum("BASE", nil, "Multiplier:WitheredStack") > 0 then return 0 end
			local every, duration = aura_of(env, modDB, enemyDB)
			local stacks = every and math.min(10, duration / every) or 0
			if stacks > 0 then
				enemyDB:NewMod("Multiplier:WitheredStack", "BASE", stacks, "Withering Presence",
					{ type = "Condition", var = "Effective" })
			end
			return 0
		end,
	},
}
