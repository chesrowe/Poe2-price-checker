-- The long search's combinations of uniques: which ones there are, in what
-- order, and which are left out. No PoB in here, so it runs, and is
-- tested, on made-up lists (the tests in mod.rs), as tree_search.lua is.
-- driver.lua (`enumerate` in the long search) works each one out with PoB.
--
-- A pool is a list of options, each a slot and one of its uniques:
-- { slot = { name =, jewelry = }, u = { name = } }. A combination of k is
-- k places in that list, i1 < i2 < ... < ik.

local M = {}

-- The next combination after `idx`, in place; false after the last.
function M.next_index(idx, n)
	local k = #idx
	for i = k, 1, -1 do
		if idx[i] < n - (k - i) then
			idx[i] = idx[i] + 1
			for j = i + 1, k do idx[j] = idx[j - 1] + 1 end
			return true
		end
	end
	return false
end

-- Which options a pool has ("Ring 1=Andvarius" -> true), worked out once a
-- pool: `valid` is asked of every combination, tens of thousands of them.
local options = setmetatable({}, { __mode = "k" })
local function options_of(pool)
	local has = options[pool]
	if not has then
		has = {}
		for _, o in ipairs(pool) do has[o.slot.name .. "=" .. o.u.name] = true end
		options[pool] = has
	end
	return has
end

-- Whether a combination's rings are the ones to try. Rings are alike, so A
-- in Ring 1 with B in Ring 2 is B with A, and only one of the two is tried:
-- the one with the names in the slots' order. Told by the slots, not by
-- which option comes first in the pool: the pool is sorted best first, and
-- asking for name order there refused a pair both ways round (or took it
-- both ways) until 2026-12-24. The other way round is tried only where it's
-- the only one there is: each ring slot has its own budget, and the unique
-- a slot wears already isn't one of its options.
local function rings_ok(pool, rings)
	for i = 1, #rings do
		for j = i + 1, #rings do
			local a, b = rings[i], rings[j]
			if a.slot.name > b.slot.name then a, b = b, a end
			if a.u.name == b.u.name then return false end
			if a.u.name > b.u.name then
				local has = options_of(pool)
				if has[a.slot.name .. "=" .. b.u.name] and has[b.slot.name .. "=" .. a.u.name] then return false end
			end
		end
	end
	return true
end

-- Whether a combination is worth trying: each slot at most once, its rings
-- one way round (rings_ok), and no unique worn already (`worn`: slot name ->
-- unique) in a slot outside the combination.
function M.valid(pool, idx, worn, only_mixed)
	local seen_slot, rings = {}, {}
	local all_jewelry = true
	for _, i in ipairs(idx) do
		local o = pool[i]
		if seen_slot[o.slot.name] then return false end
		seen_slot[o.slot.name] = true
		if not o.slot.jewelry then all_jewelry = false end
		if o.slot.name:match("^Ring") then rings[#rings + 1] = o end
	end
	if only_mixed and all_jewelry then return false end
	if #rings > 1 and not rings_ok(pool, rings) then return false end
	for _, i in ipairs(idx) do
		local o = pool[i]
		for slot_name, name in pairs(worn) do
			if name == o.u.name and not seen_slot[slot_name] then return false end
		end
	end
	return true
end

-- How many combinations of k are worth trying.
function M.count(pool, k, worn, only_mixed)
	local n, idx, total = #pool, {}, 0
	if k > n then return 0 end
	for i = 1, k do idx[i] = i end
	repeat
		if M.valid(pool, idx, worn, only_mixed) then total = total + 1 end
	until not M.next_index(idx, n)
	return total
end

return M
