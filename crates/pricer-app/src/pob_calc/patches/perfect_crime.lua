-- The app's patch to Path of Building: Perfect Crime (the Infiltrator's),
-- "20% of Damage from Hits is taken from your nearest Shade's Life before
-- you" (Ches, 2026-12-26: yes to counting it, off the list of what the app
-- misses).
--
-- PoB has this kind of line for Totems, Companions, Spectres and, from
-- PoE1, the Sentinel of Radiance: a share of each Hit goes to the ally's
-- Life until it runs out, in the maximum hits you can take and in the
-- Effective Hit Pool. PoE2 has no Sentinel of Radiance, so nothing uses
-- that one: the Shade takes its place, rather than a new kind of ally
-- being written into the five places of CalcDefence that go through them.
-- The labels PoB shows for it are changed to the Shade's.
--
-- Whose Life: a Shade's own, from the skill that makes it (the game's stat
-- skill_shade_base_maximum_life, by level). PoB knows no Shades' Life, so
-- it is read from the skill's data here. Decisions, none checked in the
-- game (docs/manual-checks.md):
--  * ONE Shade's Life counts, whatever number you have: PoB adds a pool
--    once, and which Shade is nearest when the first is gone, or whether
--    another has come (Scapegoat makes one every 3 s, when you're hit),
--    is the fight's to say. So a long fight is better than shown.
--  * with several skills that make Shades, the weakest's: never more than
--    the truth.
--  * a Shade is there when the Hit comes.
--  * a Shade's own defences and "Minion Life" lines aren't counted.
-- "Your Shade's Life" in the Configuration replaces all that.
local P = ...

local LIFE_STAT = "skill_shade_base_maximum_life"

-- The Life of the Shades an active skill makes, or nil if it makes none.
local function life_of(activeSkill, character_level)
	local effect = activeSkill.activeEffect
	local ge = effect and effect.grantedEffect
	local set = ge and ge.statSets and ge.statSets[1]
	local at
	for i, stat in ipairs(set and set.stats or {}) do
		if stat == LIFE_STAT then at = i break end
	end
	if not at or not set.levels then return nil end
	if not ge.fromTree then
		local level = set.levels[effect.level or 1] or set.levels[1]
		return level and tonumber(level[at])
	end
	-- A skill the tree grants (Perfect Crime's own Scapegoat) grows with
	-- the character, while PoB has such skills at level 1: 25 Life at any
	-- level. Each of its levels says the character level it is for
	-- (actorLevel), so the Life is taken between the two around yours.
	local below
	for _, level in ipairs(set.levels) do
		local life, needs = tonumber(level[at]), tonumber(level.actorLevel)
		if not life or not needs then return below and below.life end
		if needs > character_level then
			if not below then return life end
			return below.life + (life - below.life) * (character_level - below.needs) / (needs - below.needs)
		end
		below = { life = life, needs = needs }
	end
	return below and below.life
end

return {
	name = "perfect_crime",
	label = "Damage taken by your Shade (Perfect Crime)",
	about = "\"20% of Damage from Hits is taken from your nearest Shade's Life before you\": one Shade's Life, by the skill that makes it, takes its share in your maximum hits and Effective Hit Pool, until it runs out.",
	pob_reads = "20% of Damage from Hits is taken from your nearest Shade's Life before you",
	lines = {
		P.exact("(%d+)%% of damage from hits is taken from your nearest shade's life before you", function(n)
			return { P.mod("takenFromRadianceSentinelBeforeYou", "BASE", tonumber(n)) }
		end),
	},
	source = {
		["Modules/CalcDefence.lua"] = {
			{ find = [[output["TotalRadianceSentinelLife"] = modDB:Sum("BASE", nil, "TotalRadianceSentinelLife")]],
				replace = [[output["TotalRadianceSentinelLife"] = modDB:Sum("BASE", nil, "TotalRadianceSentinelLife") + POE2_PRICER_HOOK("shade_life", env)]] },
			{ find = [["Total Sentinel of Radiance Life ^7]], replace = [["Your Shade's Life ^7]] },
			{ find = [["Total Sentinel of Radiance Life"]], replace = [["Your Shade's Life"]] },
		},
		["Modules/ConfigOptions.lua"] = {
			{ find = [[label = "Total life pool of Sentinel of Radiance",]],
				replace = [[label = "Your Shade's Life:", tooltip = "Perfect Crime: the Life of the Shade that takes part of each Hit for you.\nEmpty: worked out from the skill that makes your Shades (the weakest one's, if several do).\n(Added by poe2-pricer.)",]] },
		},
	},
	hooks = {
		shade_life = function(env)
			-- The player's own number stands, 0 (no Shade up) too.
			if env.configInput.TotalRadianceSentinelLife ~= nil then return 0 end
			local least
			for _, activeSkill in ipairs(env.player.activeSkillList or {}) do
				local life = life_of(activeSkill, env.build.characterLevel or 1)
				if life then least = math.min(least or life, life) end
			end
			return least or 0
		end,
	},
}
