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
-- cap of 10 however slowly it Withers: the hook takes 10. (Withered on
-- hit, such as Blighted Blade's "chance to Wither on Hit ... with
-- Ambushing Dagger Skills" or Instilled Venom's, is still not read: its
-- stacks depend on how often you hit, which PoB doesn't know yet where
-- the stacks are set. Blighted Blade's on Ches's ambush, ~one hit in 7 s
-- at 50% for 4 s, would average under half a stack anyway.)
local P = ...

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

return {
	name = "withered",
	label = "Withered (Withering Presence)",
	about = "Withering Presence keeps Withered stacks on the enemy (its duration over how often it Withers, at most 10; all 10 with \"Withered you inflict has infinite Duration\") while \"# of Withered Stacks\" is empty.",
	lines = {
		P.exact("withered you inflict has infinite duration", function()
			return { P.mod("WitheredInfiniteDuration", "FLAG", true) }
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
			local stacks = 0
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
					stacks = math.max(stacks, math.min(10, duration / every))
				end
			end
			if stacks > 0 then
				enemyDB:NewMod("Multiplier:WitheredStack", "BASE", stacks, "Withering Presence",
					{ type = "Condition", var = "Effective" })
			end
			return 0
		end,
	},
}
