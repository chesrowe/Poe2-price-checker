-- The app's patch to Path of Building: skills and lines that inflict
-- Critical Weakness.
--
-- The game: Critical Weakness gives hits against the enemy +1% to Total
-- Critical Hit Chance per stack, up to 10, for 8 seconds. PoB-PoE2 0.26
-- has it (its Configuration's "Is the enemy Critically Weak" and
-- "Critical Weakness stacks", shown once something you have can inflict
-- it: the ApplyCriticalWeakness flag), but sets that flag only for a few
-- lines. Find Weakness (the support Ches runs on Viper Strike: "Hits
-- against enemies on Full Life inflict 5 Critical Weakness") maps none of
-- its stats, so it scored +0 and its option never showed; nor do
-- Silverthorne's and Effigy of Cruelty's lines. Found by the PoB gap scan
-- (2026-12-19), in Ches's "Poison Shadow batch".
--
-- Here they raise the flag, which is all PoB needs: the option shows, and
-- once ticked the enemy is Critically Weak with the stacks set there.
-- Left as PoB has it: the stacks default to 10 (PoB's placeholder), and
-- whether the enemy is Weak is the option's (or a rotation step's, which
-- can leave "enemy Critically Weak" for the steps after it): the first
-- hit on a full-life enemy is the one that inflicts it, so the gem can't
-- simply make every hit count it.
local P = ...
local flag = function() return { P.mod("ApplyCriticalWeakness", "FLAG", true) } end
return {
	name = "critical_weakness",
	label = "Critical Weakness (Find Weakness...)",
	about = "Find Weakness, and lines that inflict Critical Weakness (Silverthorne, Effigy of Cruelty), let \"Is the enemy Critically Weak\" count.",
	-- PoB reading this line itself means it handles these: the patch stands aside.
	pob_reads = "Parrying applies 10 Stacks of Critical Weakness",
	lines = {
		P.exact("parrying applies (%d+) stacks? of critical weakness", flag),
		P.exact("critical hits with spells apply (%d+) stacks? of critical weakness", flag),
	},
	-- Skill stats PoB maps to nothing.
	skill_stats = function(mod, flag_of, skill)
		return {
			["apply_X_stacks_of_critical_weakness_on_hit_vs_enemies_on_full_life"] = {
				flag_of("ApplyCriticalWeakness"),
			},
		}
	end,
}
