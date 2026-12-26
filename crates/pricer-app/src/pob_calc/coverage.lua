-- What the app counts of the game's own words: every passive that does
-- something special (notables, keystones, ascendancies) and every line a
-- unique can have, each line with how it was read. For the running list in
-- docs/coverage (scripts/coverage.py), which Ches asked for on 2026-12-26
-- to work down over time: "a running list of passives that we model versus
-- that we don't model", and the same for unique items.
--
-- A module of its own (the driver's global POE2_PRICER_COVERAGE), as
-- driver.lua is near Lua's limit of 200 locals. It only reads what PoB and
-- the patches have already parsed, so the list can't disagree with what a
-- build is really worked out from: that is why the list is made here and
-- not by a script with a parser of its own.
--
-- Reading a line isn't counting it: PoB's parser knows many mods that none
-- of its calculations ever ask for. So each line's mod names and the
-- conditions they hang on go out too, and the script compares those with
-- the names PoB's calculations use.
local M = {}

local function array() return setmetatable({}, { __jsontype = "array" }) end

local function sorted_keys(set)
	local out = array()
	for k in pairs(set) do out[#out + 1] = k end
	table.sort(out)
	return out
end

-- The names of `list`'s mods, the conditions, multipliers and stats their
-- tags hang on ("Condition:LowLife"), and which patches made them. A LIST mod can
-- wrap another one (EnemyModifier, ExtraAura, MinionModifier): PoB's
-- calculations ask for the inner name later, so it is what decides whether
-- the line counts, and goes out beside the wrapper's.
local function walk(list, names, needs, by)
	for _, m in ipairs(list or {}) do
		if type(m) == "table" and m.name then
			names[m.name] = true
			if m.poe2Patch then by[m.poe2Patch] = true end
			for _, tag in ipairs(m) do
				if type(tag) == "table" and tag.type then
					local vars = tag.varList or tag.statList or { tag.var or tag.stat }
					for _, v in ipairs(vars) do
						needs[(tag.actor and tag.actor .. "/" or "") .. tag.type .. ":" .. tostring(v)] = true
					end
				end
			end
			if type(m.value) == "table" and type(m.value.mod) == "table" then
				walk({ m.value.mod }, names, needs, by)
			end
		end
	end
end

-- One line as the list keeps it. `read` is "no" (nothing understood),
-- "part" (words left over: PoB then drops the whole line, on a passive and
-- on an item alike, so it counts for as little as "no"), "empty" (read as
-- having no mods: usually handled elsewhere) or "yes".
local function line_facts(text, list, extra)
	local names, needs, by = {}, {}, {}
	if not extra then walk(list, names, needs, by) end
	local read = "yes"
	if not list or (extra and #list == 0) then
		read = "no"
	elseif extra then
		read = "part"
	elseif #list == 0 then
		read = "empty"
	end
	return {
		text = StripEscapes(tostring(text)),
		read = read,
		left = extra and tostring(extra) or nil,
		mods = sorted_keys(names),
		needs = sorted_keys(needs),
		by = sorted_keys(by),
	}
end

-- `node`'s lines, but those in `skip` (a set of texts).
local function node_lines(node, skip)
	local lines = array()
	for i, text in ipairs(node.sd or {}) do
		local mod = node.mods and node.mods[i]
		-- A line PoB joined to the one before it (`combined`) has its mods
		-- there: said, so the script gives both lines the same verdict.
		if not (skip and skip[text]) then
			local facts = line_facts(text, mod and mod.list, mod and mod.extra)
			if mod and mod.combined then facts.read = "joined" end
			lines[#lines + 1] = facts
		end
	end
	return lines
end

-- Sorts what is listed by name, then by everything else that tells two of a
-- name apart, down to their words: `pairs` hands them over in another order
-- each run, and the list in docs/ must come out the same for the same PoB.
local function in_order(out)
	local keys = {}
	for _, t in ipairs(out) do
		local key = { t.name, tostring(t.id), tostring(t.class), tostring(t.base) }
		for _, line in ipairs(t.lines) do key[#key + 1] = line.text end
		keys[t] = table.concat(key, "\0")
	end
	table.sort(out, function(x, y) return keys[x] < keys[y] end)
end

-- Notables, keystones and every ascendancy passive with a name of its own.
-- Plain small passives are left out: Ches asked for the ones with special
-- effects, and the small ones' lines are the same plain stats over again.
-- An ascendancy's small passives are plain too, so only its notables come.
function M.passives(tree)
	local out = array()
	for id, node in pairs(tree.nodes) do
		local kind = node.type == "Keystone" and "keystone" or node.type == "Notable" and "notable" or nil
		if kind and node.sd and #node.sd > 0 then
			-- PoB lists every choice's lines on the passive that offers them,
			-- to be searched (PassiveTree.lua): only its own (`stats`) are
			-- its effects here, the choices following as passives.
			local shared, of_choices = {}, nil
			if node.isMultipleChoiceVariant then
				of_choices = {}
				for _, text in ipairs(node.stats or {}) do shared[text] = true end
				for _, text in ipairs(node.sd) do of_choices[text] = not shared[text] or nil end
			end
			local own = node_lines(node, of_choices)
			-- One with nothing but its choices is only its choices.
			if #own > 0 then
				out[#out + 1] = {
					id = tonumber(id) or id, name = node.dn or "?", kind = kind,
					ascendancy = node.ascendancyName, lines = own,
				}
			end
			-- A passive that is another one for some classes (isSwitchable:
			-- the options are keyed by class), or that lets the player choose
			-- (isMultipleChoiceVariant): each is a passive of its own to the
			-- player. A choice repeats the lines every choice has; those are
			-- listed once, with the passive itself.
			local choice = node.isMultipleChoiceVariant
			if choice or node.isSwitchable then
				for key, o in pairs(node.options or {}) do
					local lines = o.sd and node_lines(o, choice and shared) or {}
					if #lines > 0 then
						out[#out + 1] = {
							id = tonumber(o.id) or id, name = o.dn or node.dn or "?", kind = kind,
							ascendancy = node.ascendancyName, class = not choice and tostring(key) or nil,
							of = node.dn, lines = lines,
						}
					end
				end
			end
		end
	end
	in_order(out)
	return out
end

-- Whether a unique's line is only on versions of it that no longer drop:
-- PoB keeps those as variants named "Pre 0.2.0". An owner of an old copy
-- still has it, but it isn't worth work, so the list leaves it out.
local function legacy(item, line)
	if not line.variantList then return false end
	for v in pairs(line.variantList) do
		local name = item.variantList and item.variantList[v]
		if not name or not name:match("^Pre ") then return false end
	end
	return true
end

-- Every unique in PoB's database with each of its lines. `db` is PoB's own
-- parsed items (the driver's unique_db).
function M.uniques(db)
	local out = array()
	for name, item in pairs(db) do
		if item.base then
			local lines, seen = array(), {}
			for _, part in ipairs({ "enchantModLines", "implicitModLines", "explicitModLines" }) do
				for _, line in ipairs(item[part] or {}) do
					-- The same words twice (a variant each, with other
					-- numbers) are one effect.
					local key = tostring(line.line):gsub("[%d%.]+", "#")
					if not seen[key] and not legacy(item, line) then
						seen[key] = true
						local facts = line_facts(line.line, line.modList, line.extra)
						facts.part = part:gsub("ModLines", "")
						lines[#lines + 1] = facts
					end
				end
			end
			out[#out + 1] = { name = item.title or name, base = item.baseName, type = item.base.type, lines = lines }
		end
	end
	in_order(out)
	return out
end

return M
