-- The app's patch to Path of Building: Batwing Brume's storm of bats, for
-- the skill rotation (Ches, 2026-12-26, on Belmund's Bane, the dagger that
-- grants it: "I'd probably just buy the cheapest one I could find just to
-- try out the bat thing").
--
-- The game: "Dissolve into a swarm of bats, reappearing at target location
-- and setting loose a Storm of bats. The Storm rapidly deals Attack damage
-- to Enemies in it". By its stats a hit every 0.33 s for 12 s, 2 storms at
-- most, 50% longer used from Stealth, and it "cannot Impale".
--
-- PoB works out one hit of it and, as the skill's DPS, one storm standing.
-- A rotation needs the two apart: the use is one attack, and the storm it
-- leaves hits on its own while other skills are used
-- (rotation/mechanics/storm.rs). It matters most for Belmund's Bane:
-- hits that can Impale can't Extract, so every strike with that dagger
-- only puts Impales on, and the storm, which can't Impale, is what takes
-- them off.
local P = ...
return {
	name = "bat_storm",
	label = "Batwing Brume's storm",
	about = "For the skill rotation: Batwing Brume leaves a storm that hits by itself every 0.33 s for its duration (longer from Stealth), Extracting Impales, 2 storms at most.",
	skill_stats = function(mod, flag, skill)
		return {
			["batstorm_maximum_number_of_storms_allowed"] = { mod("BatStormLimit", "BASE", nil) },
			["from_stealth_batswarm_duration_+%_final"] = { mod("BatStormFromStealth", "BASE", nil) },
		}
	end,
	-- For the driver, on each step of a rotation: nothing for any other
	-- skill.
	rotation_facts = function(env, skill, out)
		local mods, cfg = skill.skillModList, skill.skillCfg
		local limit = mods:Sum("BASE", cfg, "BatStormLimit")
		local every, seconds = tonumber(out.HitTime), tonumber(out.Duration)
		if limit <= 0 or not every or every <= 0 or not seconds or seconds <= 0 then return nil end
		-- PoB's speed for it is the storm's hits; the use itself is an
		-- attack at the weapon's own speed, with the gem's 35% less.
		local rate = env.player.weaponData1 and tonumber(env.player.weaponData1.AttackRate)
		local use_time
		if rate and rate > 0 then
			local level = skill.activeEffect.grantedEffectLevel or {}
			use_time = 1 / (rate * (1 + (tonumber(level.attackSpeedMultiplier) or 0) / 100)
				* calcLib.mod(mods, skill.weapon1Cfg or cfg, "Speed"))
		end
		return {
			use_time = use_time,
			storm = {
				every = every,
				seconds = seconds,
				limit = limit,
				from_stealth = mods:Sum("BASE", cfg, "BatStormFromStealth") / 100,
			},
		}
	end,
}
