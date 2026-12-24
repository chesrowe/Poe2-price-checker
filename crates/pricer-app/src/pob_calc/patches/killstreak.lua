-- The app's patch to Path of Building: Killstreak (the Assassin's Soul
-- Collector: "Gain 1 Killstreak per Power of slain enemies").
--
-- The game (Assassin ascendancy, 0.4/1.0; read from gamerfuzion's and
-- metabot's Assassin pages, 2026-12-19, GGG publishes no list): each
-- milestone reached gives its reward for the rest of the area, so a map's
-- streak keeps what it reached until you leave:
--     25   15% more Evasion Rating and Energy Shield
--     60   20 Reaper's Touch
--     100  5 Life on your Opening Blow
--     150  30% increased Damage (new in 1.0.1)
--     200  enemies in your Presence are Haunted for 4 s (150 before 1.0.1)
--     250  8% increased Skill Speed
--     350  Intimidate on kill (400 before 1.0.1)
--     450  10% increased Movement Speed (new in 1.0.1)
--     600  +5% crit chance a second, up to 40%, lost on a crit
--     800  a lower Opening Blow threshold
--     1000 Culling Strike against Unique enemies
-- Patch 1.0.1 (2026-12-23) took away hidden bonuses to Damage and
-- Movement Speed (never counted here) and added the 150 and 450 ones "to
-- partially compensate"; the streak is now kept with the instance.
-- PoB-PoE2 0.26 reads the node's line only in part and drops it, so the
-- node counts nothing (found by the PoB gap scan, in Ches's "Poison Shadow
-- batch").
--
-- Here: a "Killstreak" option (the streak reached in this area), and the
-- milestones a calculation can follow: 25 (more Evasion and ES), 150
-- (Damage), 250 (Skill Speed), 450 (Movement Speed) and 1000 (Culling
-- Strike against a Unique enemy: a boss).
-- Left empty it counts 250: a map cleared at a normal pace passes it well
-- before the map's boss (Power: normal 1, magic 2, rare 5), and an empty
-- option scoring 0 would make the optimizer throw the node away. 1000 is
-- left to be set by hand: whether it's reached before a boss depends on
-- the map.
-- Not counted: Reaper's Touch (it culls Normal and Magic enemies only, no
-- DPS on what PoB works out), Opening Blow's Life, Haunted and Intimidate
-- (PoE2 0.26 has neither as a damage modifier for the player), and the 600
-- crit ramp (it resets on every crit: its average depends on the crit
-- chance; left out rather than guessed).
--
-- Doubled gains (the unique review, 2026-12-20): Killjoy's "On-Kill Effects
-- happen twice" and Grip of Kulemak's "Targets affected by Abyssal Wasting
-- in your Presence have double Power" (the ring's own implicit inflicts
-- Abyssal Wasting on Hit, so that's everything it hits). Either doubles the
-- streak gained per kill, so with the option empty a map's pace reaches
-- twice the default (500), both together four times (1000: the Culling
-- Strike milestone). Each line counts one doubling
-- (Multiplier:KillstreakDoubled); a streak set by hand is taken as it is.
-- Not checked in game: that gaining Killstreak is an "On-Kill Effect" for
-- Killjoy. Its other effects aren't counted: Life gained on kill twice
-- (PoB sums Life on Kill as a flat number that no mod can double, and it
-- counts for neither DPS nor EHP) and "Flasks do not recover Life" (PoB's
-- EHP doesn't count flasks either).
local P = ...
local function at(n) return { type = "MultiplierThreshold", var = "Killstreak", threshold = n } end
return {
	name = "killstreak",
	label = "Killstreak (Soul Collector)",
	about = "Soul Collector's Killstreak milestones: 25 (15% more Evasion and ES), 150 (30% increased Damage), 250 (8% Skill Speed), 450 (10% Movement Speed), 1000 (Culling Strike on Unique enemies). Option \"Killstreak\"; empty counts 250, doubled by Killjoy and by Grip of Kulemak.",
	-- PoB reading this line itself means it handles it: the patch stands aside.
	pob_reads = "Gain 1 Killstreak per Power of slain enemies",
	lines = {
		P.exact("gain (%d+) killstreak per power of slain enemies", function()
			return {
				-- Two mods: PoB's "EvasionAndEnergyShield" is read only on an
				-- item's own (local) lines, not as a global stat.
				P.mod("Evasion", "MORE", 15, at(25)),
				P.mod("EnergyShield", "MORE", 15, at(25)),
				P.mod("Damage", "INC", 30, at(150)),
				P.mod("Speed", "INC", 8, at(250)),
				P.mod("WarcrySpeed", "INC", 8, at(250)),
				P.mod("TotemPlacementSpeed", "INC", 8, at(250)),
				P.mod("MovementSpeed", "INC", 10, at(450)),
				P.mod("CanCull", "FLAG", true, at(1000),
					{ type = "ActorCondition", actor = "enemy", var = "Unique" }),
			}
		end),
		P.exact("on%-kill effects happen twice", function()
			return { P.mod("Multiplier:KillstreakDoubled", "BASE", 1) }
		end),
		P.exact("targets affected by abyssal wasting in your presence have double power", function()
			return { P.mod("Multiplier:KillstreakDoubled", "BASE", 1) }
		end),
	},
	config = {
		{ after = "conditionInStealth", var = "multiplierKillstreak", type = "countAllowZero",
			label = "Killstreak:", ifMult = "Killstreak",
			tooltip = "Your Killstreak in this area (Soul Collector).\nMilestones counted: 25 (15% more Evasion and Energy Shield), 150 (30% increased Damage), 250 (8% increased Skill Speed), 450 (10% increased Movement Speed), 1000 (Culling Strike against Unique enemies).\nEmpty: 250, a map cleared at a normal pace (500 with Killjoy or Grip of Kulemak, 1000 with both).\n(Added by poe2-pricer: Path of Building doesn't model Killstreak yet.)",
			apply = function(val, modList, enemyModList)
				modList:NewMod("Multiplier:Killstreak", "BASE", val, "Config")
				modList:NewMod("Condition:KillstreakSet", "FLAG", true, "Config")
			end },
	},
	-- The default streak while the option is empty (see the top).
	base = function()
		return {
			P.mod("Multiplier:Killstreak", "BASE", 250, { type = "Condition", var = "KillstreakSet", neg = true }),
			-- One doubling: 500 in all; two: 1000 (250 + 250 + 500).
			P.mod("Multiplier:Killstreak", "BASE", 250, { type = "Condition", var = "KillstreakSet", neg = true },
				{ type = "MultiplierThreshold", var = "KillstreakDoubled", threshold = 1 }),
			P.mod("Multiplier:Killstreak", "BASE", 500, { type = "Condition", var = "KillstreakSet", neg = true },
				{ type = "MultiplierThreshold", var = "KillstreakDoubled", threshold = 2 }),
		}
	end,
}
