-- The app's patch to Path of Building: Ambushing.
--
-- The game (keyword popup "Ambushing"): an Attack is Ambushing if it is
-- used while you are in Stealth and causes you to break Stealth; any Hit
-- from it is an Ambushing Hit. PoB (PoE2) reads "increased Damage" but not
-- "with Ambushing Skills", so such lines do nothing there. Here they count
-- while the Configuration's "Is the hit Ambushing?" is ticked.
--
-- Each rule is used only for a line PoB itself can't read: once PoB reads
-- one, PoB's own reading is used and this rule steps aside.
local P = ...
local ambushing = { type = "Condition", var = "Ambushing" }
return {
	name = "ambush",
	label = "Ambushing",
	about = "Damage, critical hit and other lines \"with Ambushing Skills\", Ambushing Hits that are Lucky or inflict Bleeding or Poison, count while the hit is Ambushing.",
	-- PoB reading this line itself means it handles this: the patch stands aside.
	pob_reads = "13% increased Damage with Ambushing Skills",
	lines = {
		P.suffix(" with ambushing skills", ambushing),
		P.suffix(" with ambushing attacks", ambushing),
		P.suffix(" with ambushing hits", ambushing),
		P.exact("damage of ambushing hits with this weapon is lucky", function()
			return { P.mod("LuckyHitsChance", "BASE", 100, ambushing) }
		end),
		P.exact("damage of ambushing hits is lucky", function()
			return { P.mod("LuckyHitsChance", "BASE", 100, ambushing) }
		end),
		-- The Obsidian Dagger's and Midnight Dirk's implicit (added
		-- 2026-12-19, Ches comparing dagger bases): every Ambushing Hit
		-- inflicts Bleeding. PoB has Bleeding (chance, magnitude, the
		-- rotation counts it) but reads no line for it with Ambushing.
		-- "With this weapon" is taken as every hit, as the Lucky line is:
		-- right for one dagger (and a shield or nothing) in the off hand.
		P.exact("ambushing hits with this weapon inflict bleeding", function()
			return { P.mod("BleedChance", "BASE", 100, ambushing) }
		end),
		-- Atsak's Sight (helmet; found by the unique review, 2026-12-20):
		-- every Ambushing Hit Poisons. Viper Strike already poisons on
		-- every hit, so it adds nothing there (Ches pointed this out); it
		-- matters for an opener that doesn't poison by itself, which is
		-- what lets the rotation try other skills as the opener.
		P.exact("ambushing hits inflict poison", function()
			return { P.mod("PoisonChance", "BASE", 100, ambushing) }
		end),
	},
	config = {
		{ after = "conditionOpeningBlow", var = "conditionAmbushing", type = "check",
			label = "Is the hit Ambushing?", ifCond = "Ambushing",
			tooltip = "An Attack is Ambushing if it is used while you are in Stealth and causes you to break Stealth.\nAny Hit from an Ambushing Attack is an Ambushing Hit.\n(Added by poe2-pricer: Path of Building doesn't read Ambushing yet.)",
			apply = function(val, modList, enemyModList)
				modList:NewMod("Condition:Ambushing", "FLAG", true, "Config", { type = "Condition", var = "Combat" })
			end },
	},
}
