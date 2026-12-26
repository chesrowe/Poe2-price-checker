-- The app's patch to Path of Building: what a trap gets by its place among
-- those breaking Stealth sets off, and traps that Rearm.
--
-- The game (three notables of the Shadow's trap passives, read from PoB's
-- tree 2026-12-26): "Traps Triggered by breaking Stealth grant bonuses to the
-- skills they Trigger based on order Triggered:", then a line each for
-- "First Trap:", "Second Trap:" and "Third Trap:" (Careful Planning,
-- Prospero's Pact, Devastating Devices). PoB-PoE2 0.28 reads none of them, so
-- which trap to throw first made no difference (Ches asked, 2026-12-26: "to
-- see if it'd be better to have a poison trap or a shrapnel trap first").
--
--  * Each line is PoB's own reading of what follows the colon, counted only
--    while the Configuration's "Which trap ..." is that place. The skill
--    rotation sets it on each trap as it goes off; left empty, none count.
--  * "Lucky" and "Rearm" lines are mapped here, as PoB reads neither in
--    these words. Lucky reaches the trap's ailments too (lucky_ailments).
--  * Lines for things nobody counts (Immobilisation Buildup) are left as
--    PoB has them: unread, so they show as doing nothing.
--
-- Rearm: "Hazards can be made to Rearm after enemies set them off, allowing
-- them to be set off again before they are destroyed"; Surpassing: every
-- full 100% is a sure one more. The driver reads TrapRearmChance (and PoB's
-- own HazardRearmChance: a thrown trap is a Hazard) into the trap's hit,
-- counting each expected extra time it goes off as at once. That is a
-- little early: some seconds pass before it is armed again.
local P = ...
local ORDER = { first = "FirstTrap", second = "SecondTrap", third = "ThirdTrap" }

-- "<Nth> trap: <a line PoB or this patch reads>".
local function by_place(line, parse)
	local place, rest = line:lower():match("^%s*(%a+) trap: (.-)%s*$")
	local var = place and ORDER[place]
	if not var then return nil end
	local tag = { type = "Condition", var = var }
	local lucky = rest:match("^(%d+)%% chance for damage with hits to be lucky$")
	if lucky then return { P.mod("LuckyHitsChance", "BASE", tonumber(lucky), tag) } end
	local rearm = rest:match("^%+?(%d+)%% surpassing chance to rearm$")
	if rearm then return { P.mod("TrapRearmChance", "BASE", tonumber(rearm), tag) } end
	-- PoB reads a line by its own capitals or none: the line as written.
	local list, extra = parse((line:gsub("^%s*%a+ [Tt]rap: ", "")))
	if not list or extra or not list[1] then return nil end
	for _, m in ipairs(list) do m[#m + 1] = copyTable(tag) end
	return list
end

return {
	name = "trap_order",
	label = "Traps by their order, and Rearming traps",
	about = "\"First Trap: 50% increased Damage\" and the like (Careful Planning, Prospero's Pact, Devastating Devices) count for the trap in that place when breaking Stealth sets them off, and a trap's chance to Rearm counts as going off again. For the skill rotation.",
	lines = {
		by_place,
		P.exact("traps have (%d+)%% surpassing chance to rearm", function(n)
			return { P.mod("TrapRearmChance", "BASE", tonumber(n)) }
		end),
		-- As PoB maps its own wording of it.
		P.exact("hazards have (%d+)%% surpassing chance to rearm", function(n)
			return { P.mod("HazardRearmChance", "BASE", tonumber(n), { type = "SkillType", skillType = SkillType.Hazard }) }
		end),
	},
	config = {
		{ after = "conditionAmbushing", var = "stealthTrapOrder", type = "count",
			label = "Which trap set off by breaking Stealth:", ifCond = { "FirstTrap", "SecondTrap", "ThirdTrap" },
			tooltip = "1, 2 or 3: the trap's place among those that go off as you break Stealth, for \"First Trap: ...\" lines.\nLeft empty: none of them count. The skill rotation sets it itself.\n(Added by poe2-pricer: Path of Building doesn't read these lines yet.)",
			apply = function(val, modList, enemyModList)
				local var = ({ "FirstTrap", "SecondTrap", "ThirdTrap" })[tonumber(val) or 0]
				if var then modList:NewMod("Condition:" .. var, "FLAG", true, "Config") end
			end },
	},
}
