-- The app's patch to Path of Building: Bursting Plague and its Plague
-- Burst, for the skill rotation.
--
-- The game (the gem's text, PoB's Data/Skills/sup_dex.lua and poe2db,
-- read 2026-12-20): Bursting Plague supports any skill that hits:
-- "Poison from Supported Skills also adds 100% of Damage per Second to
-- Enemy as Plague, up to a maximum of 20% of Enemy's maximum Life"
-- (0.2.0g: from 200% and 10%). It grants Plague Burst: "Triggered when an
-- enemy Poisoned by a supported skill dies, dealing Physical damage
-- around them based on the built-up Plague": "Deals Physical Damage equal
-- to 100% of Plague on Triggering Enemy", 1.8 m, "Has up to 100% more
-- Area of Effect at maximum Plague", +5% critical hit chance, a 0.1 s
-- cooldown with one stored use, and it can't poison.
--
-- PoB-PoE2 maps none of these stats: it has no Plague (nothing builds up
-- over time in PoB) and no deaths, so Plague Burst comes out with no
-- damage at all. The skill rotation plays both out (rotation.rs:
-- Rotation::kills, TriggerKind::OnDeath): each enemy gains Plague from
-- the supported skills' poisons and bursts when it dies. What it needs
-- from PoB is mapped here:
--   * the support's two stats, as mods the driver reads into the
--     supported skill's numbers (`plague`: the share and the cap);
--   * Plague Burst's damage: its base physical damage is the Plague on
--     the enemy, PoB's Multiplier:PlagueStored, set by a Configuration
--     option ("Plague on the enemy"). The rotation sets it (20% of the
--     enemy's life) and divides PoB's average hit, every modifier of the
--     build counted (physical, area, crits, the enemy's armour), down to
--     one Plague. Mapping it through PoB's stat map, rather than working
--     the hit out in the driver, keeps it PoB's own calculation.
-- With the option empty the burst deals nothing in PoB's sidebar, as
-- before; set it to see a burst's hit there.
local P = ...
return {
	name = "plague",
	label = "Bursting Plague (Plague, Plague Burst)",
	about = "For the skill rotation: the Plague a Bursting Plague skill's poisons build, and Plague Burst's damage for the Plague on the enemy (\"Plague on the enemy\" in the Configuration).",
	-- Skill stats PoB maps to nothing.
	skill_stats = function(mod, flag, skill)
		return {
			["support_bursting_plague_store_%_poison_applied_magnitude_towards_burst"] = {
				mod("BurstingPlagueStore", "BASE", nil),
			},
			["support_bursting_plague_max_value_%_of_max_life"] = {
				mod("BurstingPlagueCap", "BASE", nil),
			},
			-- "Deals Physical Damage equal to 100% of Plague": base
			-- physical damage of (value / 100) for each point of Plague.
			["plague_burst_%_stored_value_to_deal_as_physical_damage"] = {
				skill("PhysicalMin", nil, { type = "Multiplier", var = "PlagueStored" }),
				skill("PhysicalMax", nil, { type = "Multiplier", var = "PlagueStored" }),
				div = 100,
			},
		}
	end,
	config = {
		{ after = "enemyIsBoss", var = "plagueStored", type = "count",
			label = "Plague on the enemy (Plague Burst):", ifSkill = "Plague Burst",
			tooltip = "Bursting Plague's Plague Burst deals Physical Damage equal to the Plague on the enemy that died (Poison from the supported skill adds its Damage per Second as Plague, up to 20% of the enemy's maximum Life).\nLeft empty: no burst damage here. The skill rotation works the Plague out itself.\n(Added by poe2-pricer: Path of Building doesn't model Plague yet.)",
			apply = function(val, modList, enemyModList)
				modList:NewMod("Multiplier:PlagueStored", "BASE", val, "Config")
			end },
	},
}
