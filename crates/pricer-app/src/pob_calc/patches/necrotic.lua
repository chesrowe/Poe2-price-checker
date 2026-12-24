-- The app's patch to Path of Building: Necrotic Poison.
--
-- The game (keyword popup "Necrotic Poison"): Necrotic Poison behaves
-- identically to regular Poison, except that it does not count towards
-- the maximum number of Poisons that can affect a target: any number of
-- Necrotic Poisons can affect a target at the same time. PoB (PoE2) reads
-- none of its lines and its skills' stat (poisons_you_inflict_can_stack_
-- infintely: Viper's Bite's serpent, and Cobra Lash until patch 1.0.1 took
-- it off that gem) does nothing there.
-- Here, Poison that is Necrotic has no stack limit (each poison counts,
-- at its average roll); Viper's Bite, which turns the target's poisons
-- Necrotic, has an option for it; and Poison re-inflicted as Necrotic on
-- expiry (the Assassin's) adds the poisons that expire each second times
-- the chance times the re-inflicted duration (16 s, unscalable).
--
-- PoB 0.27 (2026-12-20) maps one of these itself: the skill stat
-- poisons_you_inflict_can_stack_infintely (Viper's Bite's serpent, Cobra
-- Lash) as skillFlags.necroticPoison, unlimited stacks. `skill_stats` only
-- fills stats PoB maps to nothing, so ours steps aside for that one there
-- by itself. Everything else here PoB 0.27 still doesn't read (checked:
-- ModParser, SkillStatMap, ConfigOptions): the "Poison ... is Necrotic"
-- item and passive lines, the melee-hits and weapon stats, the Assassin's
-- one-regular-poison and re-inflict lines, and Viper's Bite turning every
-- skill's poisons Necrotic (the option). So the patch stays (Ches asked,
-- 2026-12-20, whether it could be retired).
local P = ...
local necrotic = { type = "Condition", var = "NecroticPoison" }
local melee = { type = "SkillType", skillType = SkillType.Melee }
local function is_necrotic(...)
	return P.mod("Condition:NecroticPoison", "FLAG", true, ...)
end
return {
	name = "necrotic",
	label = "Necrotic Poison",
	about = "Poison that is Necrotic has no stack limit (lines and skills that make it Necrotic, Viper's Bite turning poisons), and Poison re-inflicted as Necrotic on expiry.",
	-- PoB reading this line itself means it handles this: the patch stands aside.
	pob_reads = "Poison you inflict is Necrotic",
	lines = {
		P.exact("poison you inflict is necrotic", function()
			return { is_necrotic() }
		end),
		-- A weapon's line: counted for the whole character (the app
		-- doesn't tell one hand's poisons from the other's).
		P.exact("poison inflicted with this weapon is necrotic", function()
			return { is_necrotic() }
		end),
		P.exact("poison you inflict with melee hits is necrotic", function()
			return { is_necrotic(melee) }
		end),
		P.exact("cannot inflict non%-necrotic poison on targets already inflicted with non%-necrotic poison", function()
			return { P.mod("Condition:OneNonNecroticPoison", "FLAG", true) }
		end),
		P.exact("non%-necrotic poison you inflict has (%d+)%% chance to be re%-inflicted as necrotic poison after expiring,? with an unscalable duration of (%d+) seconds", function(n, secs)
			return {
				P.mod("NecroticReinflictChance", "BASE", tonumber(n)),
				P.mod("NecroticReinflictSeconds", "OVERRIDE", tonumber(secs)),
			}
		end),
	},
	-- Skill stats PoB maps to nothing.
	skill_stats = function(mod, flag, skill)
		return {
			["poisons_you_inflict_can_stack_infintely"] = { flag("Condition:NecroticPoison") },
			["poisons_inflicted_with_melee_hits_can_stack_infinitely"] = { flag("Condition:NecroticPoison", melee) },
			["local_hits_with_this_weapon_ignore_poison_limit"] = { flag("Condition:NecroticPoison") },
		}
	end,
	config = {
		{ after = "multiplierPoisonOnEnemy", var = "necroticFromVipersBite", type = "check",
			label = "Are your Poisons Necrotic (Viper's Bite)?", ifSkill = "Viper's Bite",
			tooltip = "Viper's Bite transforms all regular Poison on a Poisoned target into Necrotic Poison and refreshes its duration.\nNecrotic Poison doesn't count towards the maximum number of Poisons: tick this when you keep turning your poisons Necrotic, and every skill's poisons count without a stack limit.\n(Added by poe2-pricer: Path of Building doesn't model Necrotic Poison yet.)",
			apply = function(val, modList, enemyModList)
				modList:NewMod("Condition:NecroticPoison", "FLAG", true, "Config")
			end },
	},
	-- Necrotic: poisons stack without a limit. One non-Necrotic Poison at
	-- a time: the limit is 1.
	base = function()
		return {
			P.mod("PoisonCanStack", "FLAG", true, necrotic),
			P.mod("PoisonStacks", "OVERRIDE", 9999, necrotic),
			P.mod("PoisonStacks", "OVERRIDE", 1,
				{ type = "Condition", var = "OneNonNecroticPoison" },
				{ type = "Condition", var = "NecroticPoison", neg = true }),
		}
	end,
	-- The re-inflicted Necrotic Poisons, as more poisons on the target:
	-- the poisons expiring each second (those PoB counts, over their
	-- duration) times the chance, each lasting the re-inflicted duration.
	-- Each is one application at the average roll (PoB's applicationVal),
	-- not the regular poison's per-stack value (baseVal), which PoB shifts
	-- towards the top past the limit as only the strongest of the overlap
	-- counts: a Necrotic one always counts. So the count is scaled by
	-- applicationVal / baseVal, both in scope at the line edited (until
	-- the skill rotation audit, 2026-12-18, each counted at baseVal: about
	-- 1.5x on Ches's Viper Strike).
	source = {
		["Modules/CalcOffence.lua"] = {
			{ find = "local activeAilments = m_min(ailmentStacks, maxStacks)",
				replace = "local activeAilments = m_min(ailmentStacks, maxStacks) + POE2_PRICER_HOOK(\"extra_ailments\", ailment, skillModList, cfg, ailmentStacks, maxStacks, globalOutput, (baseVal > 0 and applicationVal) and applicationVal / baseVal or 1)" },
			-- One regular poison at a time (the Assassin's "Cannot inflict
			-- non-Necrotic Poison on targets already inflicted with
			-- non-Necrotic Poison"): a second never lands while one is on,
			-- so the one on is never the strongest of an overlap. PoB
			-- shifts the roll and the crit chance towards the top by how
			-- many it would overlap; not for these (until the skill
			-- rotation audit, 2026-12-18, Ches's Viper Strike's one poison
			-- counted as the strongest of ten: 2.2x).
			{ find = "if globalOutput[ailment .. \"StackPotential\"] > 1 then",
				replace = "if globalOutput[ailment .. \"StackPotential\"] > 1 and POE2_PRICER_HOOK(\"one_at_a_time\", ailment, skillModList, cfg) == 0 then" },
			{ find = "m_max(globalOutput[ailment .. \"StackPotential\"], 1)",
				replace = "(POE2_PRICER_HOOK(\"one_at_a_time\", ailment, skillModList, cfg) > 0 and 1 or m_max(globalOutput[ailment .. \"StackPotential\"], 1))" },
		},
	},
	hooks = {
		-- 1 for a regular poison that can't be inflicted while another is on.
		one_at_a_time = function(ailment, skillModList, cfg)
			if ailment ~= "Poison" then return 0 end
			if skillModList:GetCondition("NecroticPoison", cfg) then return 0 end
			return skillModList:Flag(cfg, "Condition:OneNonNecroticPoison") and 1 or 0
		end,
		extra_ailments = function(ailment, skillModList, cfg, stacks, maxStacks, globalOutput, single_share)
			if ailment ~= "Poison" or skillModList:GetCondition("NecroticPoison", cfg) then return 0 end
			local chance = math.min(skillModList:Sum("BASE", cfg, "NecroticReinflictChance"), 100)
			local duration = globalOutput.PoisonDuration or 0
			if chance <= 0 or duration <= 0 then return 0 end
			local seconds = skillModList:Override(cfg, "NecroticReinflictSeconds") or 16
			return math.min(stacks, maxStacks) / duration * chance / 100 * seconds * (tonumber(single_share) or 1)
		end,
	},
}
