-- The app's patch to Path of Building: Pure Brutality's more Physical
-- Damage.
--
-- The game (the gem's stats in PoB's Data/Skills/sup_str.lua): Pure
-- Brutality gives the supported skill 30% more Physical Damage, and it
-- deals no Elemental or Chaos Damage. PoB-PoE2 0.26 read the "30% more"
-- with a map kept on the gem itself; 0.27.0's data export lost that map,
-- so only the two drawbacks were left. On an all-physical build the gem
-- then added +0.0%, and the support list and the optimizer told a friend
-- of Ches's to swap it for the weaker Brutality II (2026-12-24). PoB put
-- the map back on 2026-12-22 (its pull request 3040), after 0.27.0.
--
-- Mapped here exactly as PoB does. No `pob_reads` line is needed to stand
-- aside: PoB looks at a gem's own map before the shared one this goes in,
-- so a PoB release with the fix uses its own and it's never counted twice
-- (tested on both). No other gem in 0.27.0 has this stat, and comparing
-- every gem of 0.26.0 with 0.27.0 found no other stat that lost its map.
return {
	name = "pure_brutality",
	label = "Pure Brutality's more Physical Damage",
	about = "Pure Brutality's \"30% more Physical Damage\", which Path of Building 0.27.0 leaves out (it counted only \"Deal no Elemental or Chaos Damage\").",
	skill_stats = function(mod)
		return {
			["support_brutality_physical_damage_+%_final"] = {
				mod("PhysicalDamage", "MORE", nil),
			},
		}
	end,
}
