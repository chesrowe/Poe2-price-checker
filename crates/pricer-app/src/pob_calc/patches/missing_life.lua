-- The app's patch to Path of Building: Defiance of Destiny's "Recover
-- (20-30)% of Missing Life before being Hit by an Enemy".
--
-- The game: each time an enemy's Hit lands, that share of the Life you
-- are missing at that moment comes back first, then the Hit is taken. At
-- full Life nothing is missing, so the first Hit is no smaller, and the
-- "maximum hit you can take" numbers (one Hit from full) don't change. It
-- is Life only: Energy Shield stays where it is, and while the shield
-- takes the Hits there is no Life missing to recover. An evaded Hit isn't
-- a Hit; a blocked or deflected one is.
--
-- PoB (PoE2, still so in 0.28.1) can't read the line, so the amulet's
-- best mod counted nothing (Ches asked for it, 2026-12-24). PoB for
-- PoE1 reads the same line and adds the recovery in its count of the Hits
-- you survive (CalcDefence's numberOfHitsToDie), which is what Effective
-- Hit Pool is made from. This does the same: the mod has PoE1's name, and
-- the Hits it adds go on that count.
--
-- Where it differs from PoE1's PoB, and why:
--   * Hit by hit. PoB's count takes Hits in batches of up to thousands to
--     be quick. This recovery depends on the Life left at each Hit, and a
--     batch gives back too much. So the Hits are played one at a time,
--     once with the recovery and once without, and the difference is
--     added to PoB's own number (which keeps whatever else PoB does).
--   * Only the first RECOVERIES of them count. PoB takes every Hit as the
--     same average size. When that size is under X% of your Life, each
--     Hit gives back what the last one took and you would never die: the
--     sum is endless. In the game Hits come in all sizes and a big one
--     ends it. An endless number is also no use to the windows: every
--     build with the amulet would be "best" or have no number at all. Ten
--     Hits in a row on your Life, with no other recovery, is about seven
--     seconds at PoB's enemy speed; past that it's no longer one fight's
--     burst. A choice, not a rule of the game.
local P = ...
local RECOVERIES = 10
-- More Hits than this and they are tiny: the sum below stands in for
-- playing each one (it is what playing them comes to).
local PLAYED = 100
local TYPES = { "Physical", "Lightning", "Cold", "Fire", "Chaos" }

-- The Hits survived from full, one at a time, `share` of the missing Life
-- back before each; `limit` ends a run nothing can end. The pools and what
-- each Hit takes from them are PoB's own (reducePoolsByDamage), so Mana,
-- Guard, Ward, allies and Life loss prevention all count as PoB has them.
local function hits_survived(calcs, output, actor, hit, total, share, limit)
	-- Missing from the unreserved Life (reserved Life isn't lost, and
	-- can't come back), never past what PoB says can be recovered.
	local full = output.LifeUnreserved or 0
	local cap = output.LifeRecoverable or 0
	local pools, hits, recovered = nil, 0, 0
	while hits < limit do
		if pools then
			-- What a block and the like give back, after each Hit, as
			-- PoB adds it (GainWhenHit).
			if hit.GainWhenHit then
				pools.Life = math.min(pools.Life + (hit.LifeWhenHit or 0), cap)
				pools.Mana = math.min(pools.Mana + (hit.ManaWhenHit or 0), output.ManaUnreserved or 0)
				pools.EnergyShield = math.min(pools.EnergyShield + (hit.EnergyShieldWhenHit or 0), output.EnergyShieldRecoveryCap or 0)
				pools.Ward = math.min(pools.Ward + (hit.WardWhenHit or 0), output.Ward or 0)
			end
			local missing = full - pools.Life
			if share > 0 and missing > 0 and recovered < RECOVERIES then
				recovered = recovered + 1
				pools.Life = math.min(pools.Life + missing * share, math.max(cap, pools.Life))
			end
		end
		local damage = {}
		for _, t in ipairs(TYPES) do
			if (hit[t] or 0) > 0 then damage[t] = hit[t] end
		end
		pools = calcs.reducePoolsByDamage(pools, damage, actor)
		hits = hits + 1
		if pools.Life <= 0 then
			-- The part of the last Hit that was more than needed isn't
			-- counted, as in PoB.
			return hits - pools.OverkillDamage / total
		end
	end
	return hits
end

return {
	name = "missing_life",
	label = "Missing Life recovered before each Hit (Defiance of Destiny)",
	about = "\"Recover X% of Missing Life before being Hit by an Enemy\": the Life it gives back between Hits counts in your Effective Hit Pool, for the first 10 Hits that find you hurt. The biggest single hit you can take from full is the same.",
	-- The day PoB reads the line itself, its own count is used.
	pob_reads = "Recover 25% of Missing Life before being Hit by an Enemy",
	lines = {
		P.exact("recover ([%d%.]+)%% of missing life before being hit by an enemy", function(share)
			return { P.mod("MissingLifeBeforeEnemyHit", "BASE", tonumber(share)) }
		end),
	},
	source = {
		["Modules/CalcDefence.lua"] = {
			-- PoB's count of Hits, wrapped just before the one function
			-- that asks for it. The count calls itself for its batches:
			-- those calls keep PoB's own, so the Hits are added once.
			{ find = "function calcs.buildDefenceEstimations(env, actor)",
				replace = [[local pobNumberOfHitsToDie = numberOfHitsToDie
local function numberOfHitsToDie(output, actor, DamageIn)
	local hits = pobNumberOfHitsToDie(output, actor, DamageIn)
	return hits + POE2_PRICER_HOOK("missing_life_hits", calcs, output, actor, DamageIn, hits)
end
function calcs.buildDefenceEstimations(env, actor)]] },
		},
	},
	hooks = {
		-- The Hits the recovery adds to PoB's count.
		missing_life_hits = function(calcs, output, actor, hit, hits)
			local modDB = actor.modDB
			local share = modDB:Sum("BASE", nil, "MissingLifeBeforeEnemyHit") / 100
			-- Nothing to add to a count that is endless already, or for a
			-- build whose Life comes back by Leech alone.
			if share <= 0 or hits == math.huge or modDB:Flag(nil, "CannotRecoverLifeOutsideLeech") then return 0 end
			share = math.min(share, 1)
			local total = 0
			for _, t in ipairs(TYPES) do total = total + (hit[t] or 0) end
			if total <= 0 then return 0 end
			if hits > PLAYED then
				-- Tiny Hits, each taking the same: the n-th recovery gives
				-- back (1 - left^n) of a Hit, `left` being what a recovery
				-- leaves missing. Their sum, in Hits.
				local left = 1 - share
				return RECOVERIES - left * (1 - left ^ RECOVERIES) / share
			end
			-- Each recovery gives back at most the last Hits' damage, so
			-- the count can't grow by more than one Hit a recovery.
			local limit = PLAYED + RECOVERIES + 2
			local with = hits_survived(calcs, output, actor, hit, total, share, limit)
			local without = hits_survived(calcs, output, actor, hit, total, 0, limit)
			return math.max(with - without, 0)
		end,
	},
}
