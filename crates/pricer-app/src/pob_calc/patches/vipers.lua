-- The app's patch to Path of Building: Viper Strike's Empowered attacks
-- and Viper's Bite's serpent, for the skill rotation.
--
-- The game (the gems' text): "Ambushing a target Empowers your next few
-- Melee Attacks to also Trigger Virulent Burst the first time they Hit a
-- target" (Viper Strike: 3 attacks at gem levels 1 to 9, 4 from 10, 5
-- from 20, and more with its alternative quality); "Inflicting Necrotic
-- Poison with total predicted damage of at least 10% of target's Ailment
-- Threshold lures a serpent" (Viper's Bite). PoB (PoE2) maps neither
-- stat: it can't play a skill out over time, so it has nothing to do
-- with them. The skill rotation does (rotation.rs: TriggerKind's
-- AfterAmbush and Serpent), so they are mapped here to mods the driver
-- reads into each step's numbers (`empowers`, `serpent_threshold`).
-- Mapping them through PoB's stat map, rather than reading the gem's
-- tables in the driver, gets the value at the gem's level and quality
-- exactly as PoB works out every other stat.
--
-- The mods change no number PoB shows, so the patch has no lines of its
-- own and nothing to stand aside for: with it off, the rotation counts 3
-- Empowered attacks and any poison a Bite turns lures the serpent.
local P = ...
return {
	name = "vipers",
	label = "Viper Strike's Empowered attacks, Viper's Bite's serpent",
	about = "For the skill rotation: how many attacks an Ambushing Viper Strike Empowers (by the gem's level), and how much poison a Viper's Bite must turn Necrotic to lure its serpent.",
	-- Skill stats PoB maps to nothing.
	skill_stats = function(mod, flag, skill)
		return {
			["viper_strike_on_first_hit_from_stealth_empower_the_next_X_melee_attacks_to_trigger_poison_nova"] = {
				mod("VirulentBurstEmpoweredAttacks", "BASE", nil),
			},
			["viper_bite_expected_ailment_threshold_%_poison_damage_to_create_serpent"] = {
				mod("SerpentAilmentThresholdPercent", "BASE", nil),
			},
		}
	end,
}
