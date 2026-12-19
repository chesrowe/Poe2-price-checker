-- The app's patch to Path of Building: a trap's gas cloud that inflicts
-- Necrotic Poison as though Hitting (Poison Trap), for the skill
-- rotation's trap swap.
--
-- The game (Poison Trap's gas cloud, `display_fake_attack_hit_gas_poison`):
-- "Inflicts Necrotic Poison on targets within the cloud as though Hitting
-- them". PoB-PoE2 0.26 maps the stat to nothing: the cloud is a "fake
-- hit" (its hit deals nothing), which PoB works ailments out from, but
-- with no chance to Poison it gives no poison at all, so Poison Trap
-- showed none. Mapped here:
--  * PoisonChance 100 (it always inflicts it);
--  * Condition:NecroticPoison, as the necrotic patch reads a Necrotic
--    Poison (no poison limit; the rotation takes it as Necrotic);
--  * GasCloudPoison, a flag the driver reads into the ailment's numbers
--    (`gas`): "a target has one Necrotic Poison from gas clouds at a
--    time" (the game's Necrotic Poison text), so the rotation keeps one
--    per enemy, a new one taking the old one's place, held up for the
--    cloud's duration.
-- Only for skills a trap sets off (SkillType TriggeredByTrap): the same
-- stat is on Pestilent Volley's, Gas Arrow's, Toxic Grenade's clouds and
-- others, which the rotation counts its own way (Pestilent Volley's
-- spread) or which nobody here has checked; mapping it for them too
-- would change their numbers unasked. With the patch off, Poison Trap
-- deals nothing in the rotation (as before).
local P = ...
local trapped = { type = "SkillType", skillType = SkillType.TriggeredByTrap }
return {
	name = "gas_traps",
	label = "Poison Trap's gas cloud",
	about = "For the skill rotation: Poison Trap's gas cloud inflicts Necrotic Poison as though Hitting (one gas poison on an enemy at a time).",
	skill_stats = function(mod, flag, skill)
		return {
			["display_fake_attack_hit_gas_poison"] = {
				mod("PoisonChance", "BASE", nil, 0, 0, trapped),
				flag("Condition:NecroticPoison", trapped),
				flag("GasCloudPoison", trapped),
				value = 100,
			},
		}
	end,
}
