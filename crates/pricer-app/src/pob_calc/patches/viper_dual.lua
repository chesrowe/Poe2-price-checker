-- The app's patch to Path of Building: Viper Strike's extra poison while
-- dual wielding.
--
-- The game (the gem's text, every level): "Targets can be affected by +1
-- Poisons from this Skill at the same time while you are Dual Wielding",
-- beside "30% less Damage while Dual Wielding". PoB-PoE2 0.26 maps the
-- penalty (active_skill_damage_+%_final_while_dual_wielding) but not the
-- extra poison (number_of_additional_poison_stacks_while_dual_wielding):
-- found by the PoB gap scan (2026-12-19, report "What Path of Building
-- can't model"). So two daggers only ever looked worse in PoB, and the
-- optimizer could never rate the top players' set-up (dual daggers, no
-- Lethal Venom) fairly; Ches asked for this one first, to compare it with
-- his one dagger + Lethal Venom.
--
-- Mapped as PoB maps the same line on gear (Snakebite's "Targets can be
-- affected by +1 of your Poisons at the same time": PoisonCanStack and
-- PoisonStacks BASE), only while dual wielding. Lethal Venom's "one
-- regular poison" (the necrotic patch) is an OVERRIDE of 1, so under it
-- this adds nothing, as in the game; Necrotic Poison has no limit anyway.
local P = ...
local dual = { type = "Condition", var = "DualWielding" }
return {
	name = "viper_dual",
	label = "Viper Strike's extra poison while dual wielding",
	about = "Viper Strike's \"+1 Poisons from this Skill at the same time while you are Dual Wielding\": one more of its poisons on a target with two weapons.",
	-- Skill stats PoB maps to nothing (added only while PoB doesn't map
	-- them: the day it does, its own reading is used).
	skill_stats = function(mod, flag, skill)
		return {
			["number_of_additional_poison_stacks_while_dual_wielding"] = {
				flag("PoisonCanStack", dual),
				mod("PoisonStacks", "BASE", nil, 0, 0, dual),
			},
		}
	end,
}
