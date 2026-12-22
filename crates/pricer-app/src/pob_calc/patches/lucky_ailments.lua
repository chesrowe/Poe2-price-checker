-- The app's patch to Path of Building: Lucky damage feeds ailments.
--
-- The game: Lucky damage is rolled twice and the higher roll is used.
-- A damaging ailment's magnitude (Poison, Bleeding, Ignite) comes from
-- the hit's damage, so a Lucky hit's poison is stronger too.
--
-- PoB (PoE2 0.26): CalcOffence makes the hit's average Lucky (min/3 +
-- 2max/3 in place of (min+max)/2, by the Lucky chance: LuckyHitsChance,
-- LuckyHits, CritLucky...), but keeps the damage's plain min and max for
-- the ailments (StoredHitMin/Max, StoredCritMin/Max), and works each
-- ailment's damage out from those alone: a single application at
-- (min+max)/2, the overlap rule along min..max. So Lucky hits did nothing
-- for poison. Found 2026-12-19 when Ches compared dagger bases: the
-- Engraved Knife's "Damage of Ambushing Hits with this weapon is Lucky"
-- (read by the ambush patch) raised Viper Strike's hit but not its
-- poison, which is nearly all of his damage.
--
-- Here the min kept for ailments is raised so that (min+max)/2 is the
-- Lucky average: min + (max-min) x chance/3 (for chance 1, min/3 + 2max/3,
-- PoB's own Lucky average). Why the min and not a new average: every
-- ailment sum PoB has (one application, the overlap rule's roll, the
-- crit share, "more" buildup, overrides) reads min and max, so moving the
-- min carries Lucky through all of them without touching each. The max is
-- left: a Lucky roll can't go past it. Under the overlap rule (many
-- poisons, the strongest counting) the spread is a little narrower than
-- a real Lucky roll's; for one poison (the Assassin's one-regular-poison
-- rule, the rotation's single application) it is exact.
local P = ...
return {
	name = "lucky_ailments",
	label = "Lucky damage feeds ailments",
	about = "Lucky hits (\"Damage ... is Lucky\") make their Poison, Bleeding and Ignite stronger too, as the hit's Lucky damage does in the game; PoB counted Lucky for the hit only.",
	source = {
		["Modules/CalcOffence.lua"] = {
			-- The crit pass's damage kept for ailments.
			{ find = [[output[damageType.."StoredCritMin"] = damageTypeHitMin]],
				replace = [[output[damageType.."StoredCritMin"] = damageTypeHitMin + POE2_PRICER_HOOK("lucky_ailment_min", damageTypeHitMin, damageTypeHitMax, damageTypeLuckyChance)]] },
			-- The non-crit pass's.
			{ find = [[output[damageType.."StoredHitMin"] = damageTypeHitMin]],
				replace = [[output[damageType.."StoredHitMin"] = damageTypeHitMin + POE2_PRICER_HOOK("lucky_ailment_min", damageTypeHitMin, damageTypeHitMax, damageTypeLuckyChance)]] },
		},
	},
	hooks = {
		-- How far the min moves up (hooks add numbers up; 0 when not Lucky).
		lucky_ailment_min = function(min, max, chance)
			min, max, chance = tonumber(min) or 0, tonumber(max) or 0, tonumber(chance) or 0
			if chance <= 0 or max <= min then return 0 end
			return (max - min) * math.min(chance, 1) / 3
		end,
	},
}
