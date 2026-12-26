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
--  * extract_up_to_X_additional_impale_stacks_on_hit (the Excision
--    support, "remove an additional Impale on Hit"), as
--    ImpaleExtraExtractChance, 100 for each (added 2026-12-24);
--  * display_statset_no_hit_damage (the same: "Does not Hit, but Impales
--    targets as though Hitting"): its hit deals nothing;
--  * cannot_extract_impale (Blade Vortex's blades, the Impale support):
--    an attack hit that leaves the Impales on the enemy;
--  * cannot_impale (Batwing Brume's storm, Blade Vortex): never Impales,
--    whatever the weapon says ("Hits with this Weapon Impale 5 times",
--    Belmund's Bane, which grants Batwing Brume), so its attack hits can
--    still Extract;
--  * projectiles_can_shotgun: several of the skill's projectiles can hit
--    one enemy, as many as the option below says (all of them unless
--    set: at point blank, which is how a Stealth throw goes).
-- With the patch off, no skill Impales and nothing is Extracted.
--
-- Lines (added 2026-12-19, after the PoB gap scan found every Impale line
-- on the tree, Prospero's Coins and jewels unread, Festering Wounds on
-- Ches's path among them; Ches picked the "Poison Shadow batch"):
--  * "N% increased Impale Magnitude": PoB's ImpaleEffect INC, which the
--    driver already multiplies each Impale's stored damage by (PoB reads
--    "increased Magnitude of Impales inflicted" but not this wording);
--  * "You can apply +N Maximum Impales on targets": ImpaleMaxStacks, the
--    driver's limit on top of the game's 20;
--  * "N% Surpassing chance to extract an additional Impale" and "Extracts
--    an additional Impale on Hit": ImpaleExtraExtractChance, so an attack
--    hit Extracts 1 + N/100 on average. Surpassing chance: past 100% the
--    hundreds are certain and the rest a chance, which on average is the
--    same N/100, so the average is all the rotation needs;
--  * "Impales inflicted are Spectral" (the Infiltrator's Maligaro's
--    Workshop): every Impale explodes when Extracted, as Ethereal Knives'
--    from Stealth do;
--  * "Critical Hits Impale" (Dreadfist): a hit Impales at least as often
--    as it crits;
--  * "... per Impale on target" (Festering Wounds' 1% increased poison
--    magnitude): counted from the option below, 0 unless set. Not PoB's
--    own "per Impale on enemy" count (enemy ImpaleStacks): PoB fills that
--    with PoE1's maximum (5) whenever it isn't set, so every build would
--    have been given 5 Impales it may never inflict (a poison build with
--    no Impaling skill got +5% from Festering Wounds for nothing, found
--    by this patch's test). In a rotation with a skill that Impales, the
--    rotation sets it step by step (since 2026-12-26; to the nearest 10,
--    rotation/step.rs `impales_told`), and only a build with such a line
--    pays for the extra calculations (driver.lua `heard`);
--  * "2% increased Magnitude of Curses you inflict on targets per Impale
--    on them up to 20%" (Blighted Barbs, 2026-12-26): PoB's CurseEffect,
--    counted the same way;
--  * "4% increased Impale Magnitude per Impale you have extracted in the
--    past 8 seconds, up to 40%" (Torturer's Thrill, the same day): as
--    Necrosectomy's below, but by the Impales the rotation has Extracted;
--  * "Impales inflicted on targets Pinned by you have 50% increased
--    Magnitude" (Excruciation, the same day): ImpaleEffect while the
--    Configuration's "Is the enemy Pinned?" is ticked. Who Pinned it isn't
--    asked: the option is about you;
--  * "N% increased Impale Magnitude per Necrotic Poison on target, up to a
--    maximum of M%" (Necrosectomy; Ches, 2026-12-26): mods of their own,
--    ImpaleEffectPerNecrotic and ImpaleEffectNecroticMost, not a counted
--    ImpaleEffect: the rotation knows each enemy's Necrotic Poisons and
--    adds what they give itself (rotation/target.rs `impale`), so PoB
--    needn't be asked again for every count;
--  * "Hits with this Weapon Impale 5 times" (Belmund's Bane; Ches,
--    2026-12-26: "worth modeling to see"): ImpaleTimesOnHit, for the hand
--    that holds it. Mind the rule at the top: a hit that can Impale can't
--    Extract, so with it as the only weapon every strike puts Impales on
--    and none takes one off. With another dagger in the other hand, that
--    one's hits Extract (the driver goes by hand);
--  * "... if your Hits have Extracted Impale in the past 8 seconds" (Weak
--    Points, the same day; its line on ailments is the ailment_recently
--    patch's): counts while the option below is ticked, which the
--    rotation does use by use.
-- Lines not read: "Hits with Empowered Attacks Impale" (an Empowered
-- attack is the rotation's, not a PoB condition), Impales on Frozen
-- enemies, cold counted as physical for Impale, Neurotoxin.
local P = ...
local function n_of(s) return tonumber(s) end
return {
	name = "impale",
	label = "Impale",
	about = "For the skill rotation: Impales your skills inflict (Ethereal Knives' and Spectral Impales, Impaling Blade's...), Extracted by later attack hits for their stored damage; Impale magnitude, maximum Impales, extra Extractions and lines per Impale on the target.",
	-- No `pob_reads`: PoB reading one Impale line some day wouldn't mean
	-- it plays Impales out, and standing aside would drop the gems' stats
	-- the rotation needs. Each line rule is only tried on a line PoB can't
	-- read, and each stat only mapped while PoB maps nothing to it, so a
	-- reading of PoB's own wins piece by piece.
	lines = {
		P.exact("(%d+)%% increased impale magnitude", function(n)
			return { P.mod("ImpaleEffect", "INC", n_of(n)) }
		end),
		P.exact("(%d+)%% reduced impale magnitude", function(n)
			return { P.mod("ImpaleEffect", "INC", -n_of(n)) }
		end),
		P.exact("you can apply %+?(%d+) maximum impales? on targets", function(n)
			return { P.mod("ImpaleMaxStacks", "BASE", n_of(n)) }
		end),
		P.exact("%+?(%d+)%% surpassing chance to extract an additional impale", function(n)
			return { P.mod("ImpaleExtraExtractChance", "BASE", n_of(n)) }
		end),
		P.exact("extracts an additional impale on hit", function()
			return { P.mod("ImpaleExtraExtractChance", "BASE", 100) }
		end),
		P.exact("impales inflicted are spectral", function()
			return { P.mod("SpectralImpale", "FLAG", true) }
		end),
		P.exact("hits with this weapon impale (%d+) times", function(n)
			return { P.mod("ImpaleTimesOnHit", "BASE", n_of(n), { type = "Condition", var = "{Hand}Attack" }) }
		end),
		P.exact("critical hits impale", function()
			return { P.mod("ImpaleOnCrit", "FLAG", true) }
		end),
		P.exact("(%d+)%% increased impale magnitude per necrotic poison on target, up to a maximum of (%d+)%%", function(n, most)
			return {
				P.mod("ImpaleEffectPerNecrotic", "BASE", n_of(n)),
				P.mod("ImpaleEffectNecroticMost", "BASE", n_of(most)),
			}
		end),
		P.exact("(%d+)%% increased impale magnitude per impale you have extracted in the past 8 seconds, up to (%d+)%%", function(n, most)
			return {
				P.mod("ImpaleEffectPerExtracted", "BASE", n_of(n)),
				P.mod("ImpaleEffectExtractedMost", "BASE", n_of(most)),
			}
		end),
		P.exact("impales inflicted on targets pinned by you have (%d+)%% increased magnitude", function(n)
			return { P.mod("ImpaleEffect", "INC", n_of(n), { type = "ActorCondition", actor = "enemy", var = "Pinned" }) }
		end),
		P.exact("(%d+)%% increased magnitude of curses you inflict on targets per impale on them up to (%d+)%%", function(n, most)
			return { P.mod("CurseEffect", "INC", n_of(n),
				{ type = "Multiplier", var = "ImpalesOnTarget", actor = "enemy", limit = n_of(most), limitTotal = true }) }
		end),
		P.suffix(" if your hits have extracted impale in the past 8 seconds",
			{ type = "Condition", var = "ImpaleExtractedPast8Sec" }),
		P.suffix(" per impale on target", { type = "Multiplier", var = "ImpalesOnTarget", actor = "enemy" }),
	},
	skill_stats = function(mod, flag, skill)
		return {
			["inflict_impale_X_times_on_hit"] = { mod("ImpaleTimesOnHit", "BASE", nil) },
			["active_skill_impale_magnitude_+%_final"] = { mod("ImpaleEffect", "MORE", nil) },
			["impales_are_spectral"] = { flag("SpectralImpale") },
			["extract_up_to_X_additional_impale_stacks_on_hit"] = {
				mod("ImpaleExtraExtractChance", "BASE", nil),
				mult = 100,
			},
			["cannot_extract_impale"] = { flag("CannotExtractImpale") },
			["cannot_impale"] = { flag("CannotImpale") },
			["display_statset_no_hit_damage"] = { flag("NoHitDamage") },
			["projectiles_can_shotgun"] = { flag("ProjectilesCanShotgun") },
		}
	end,
	config = {
		{ after = "conditionEnemyPoisoned", var = "conditionImpaleExtractedPast8Sec", type = "check",
			label = "Extracted an Impale in the past 8 seconds?", ifCond = "ImpaleExtractedPast8Sec",
			tooltip = "An attack hit of yours took an Impale off an enemy in the last 8 seconds (Weak Points).\nThe skill rotation works this out for you.\n(Added by poe2-pricer: Path of Building (PoE2) has no Impale yet.)",
			apply = function(val, modList, enemyModList)
				modList:NewMod("Condition:ImpaleExtractedPast8Sec", "FLAG", true, "Config")
			end },
		{ after = "multiplierImpalesOnEnemy", var = "impalesOnEnemyPatched", type = "count",
			label = "# of Impales on the enemy:", ifEnemyMult = "ImpalesOnTarget",
			tooltip = "For lines \"per Impale on target\" (Festering Wounds' poison magnitude, Blighted Barbs' Curses).\nEmpty: none. The skill rotation counts them for you when one of its skills Impales.\n(Added by poe2-pricer: Path of Building (PoE2) has no Impale yet.)",
			apply = function(val, modList, enemyModList)
				enemyModList:NewMod("Multiplier:ImpalesOnTarget", "BASE", val, "Config", { type = "Condition", var = "Combat" })
			end },
		{ after = "conditionAmbushing", var = "impaleProjectilesOnTarget", type = "count",
			label = "Projectiles hitting one enemy:", ifFlag = "ProjectilesCanShotgun",
			tooltip = "How many of the skill's projectiles hit the same enemy (Ethereal Knives' fan, thrown at point blank: most of them).\nLeft empty: all of them for a skill that Impales; one (Path of Building's own) for any other.\nEach knife that hits Impales.\n(Added by poe2-pricer for the skill rotation's Impales.)",
			apply = function(val, modList, enemyModList)
				modList:NewMod("ImpaleProjectilesOnTarget", "OVERRIDE", val, "Config")
			end },
	},
}
