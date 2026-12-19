-- The app's patch to Path of Building: Impale, as PoE2 has it, for the
-- skill rotation.
--
-- The game (keyword popup "Impale"): a debuff inflicted by Hits that
-- stores 30% of the Impaling hit's physical damage before mitigation;
-- Attack Hits against an Impaled enemy Extract one Impale each (the
-- strongest), adding its damage; Hits that can inflict Impale cannot
-- Extract it; at most 20 on an enemy. PoB-PoE2 0.26 keeps PoE1's Impale
-- code, turned off ("Legacy PoE1 ailments (to be removed later)": its
-- ImpaleChance is set to 0), and maps none of the skills' Impale stats.
-- The rotation plays Impales out itself (rotation.rs: Target::impale,
-- extract); this patch maps the skills' stats to mods the driver reads
-- into each step's numbers (`impales`):
--  * inflict_impale_X_times_on_hit (Ethereal Knives: each knife's hit
--    Impales once), as ImpaleTimesOnHit;
--  * active_skill_impale_magnitude_+%_final (Ethereal Knives: 100% more
--    Impale), as PoB's own ImpaleEffect MORE, which PoB's Impale lines'
--    increases (ImpaleEffect INC) sit beside;
--  * impales_are_spectral (Ethereal Knives from Stealth) as a flag;
--  * display_statset_no_hit_damage (the same: "Does not Hit, but Impales
--    targets as though Hitting"): its hit deals nothing;
--  * projectiles_can_shotgun: several of the skill's projectiles can hit
--    one enemy, as many as the option below says (all of them unless
--    set: at point blank, which is how a Stealth throw goes).
-- With the patch off, no skill Impales and nothing is Extracted.
local P = ...
return {
	name = "impale",
	label = "Impale",
	about = "For the skill rotation: Impales your skills inflict (Ethereal Knives' and Spectral Impales, Impaling Blade's...), Extracted by later attack hits for their stored damage.",
	skill_stats = function(mod, flag, skill)
		return {
			["inflict_impale_X_times_on_hit"] = { mod("ImpaleTimesOnHit", "BASE", nil) },
			["active_skill_impale_magnitude_+%_final"] = { mod("ImpaleEffect", "MORE", nil) },
			["impales_are_spectral"] = { flag("SpectralImpale") },
			["display_statset_no_hit_damage"] = { flag("NoHitDamage") },
			["projectiles_can_shotgun"] = { flag("ProjectilesCanShotgun") },
		}
	end,
	config = {
		{ after = "conditionAmbushing", var = "impaleProjectilesOnTarget", type = "count",
			label = "Projectiles hitting one enemy:", ifFlag = "ProjectilesCanShotgun",
			tooltip = "How many of the skill's projectiles hit the same enemy (Ethereal Knives' fan, thrown at point blank: most of them).\nLeft empty: all of them.\nEach knife that hits Impales.\n(Added by poe2-pricer for the skill rotation's Impales.)",
			apply = function(val, modList, enemyModList)
				modList:NewMod("ImpaleProjectilesOnTarget", "OVERRIDE", val, "Config")
			end },
	},
}
