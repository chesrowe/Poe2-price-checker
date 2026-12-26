-- The long search's deeper passive search: the part that only looks at
-- the tree's shape and at numbers already worked out (no PoB in here, so
-- it runs, and is tested, on any small made-up tree: see the tests in
-- mod.rs). driver.lua (long_fns.deep_trees) works the numbers out with PoB
-- and uses this to decide which trees are worth working out in full.
--
-- Why (Ches, 2026-12-23: "does the optimizer try a bunch of different
-- paths with the passives to find more damage", and yes to a deeper
-- search): the optimizer's own passive search (driver.lua's `spend`) adds
-- one passive and the way to it at a time, the best per point, within
-- about 6 points, and refunds only passives at the end of a path. It can't
-- give up a whole branch for one further off, nor walk through poor
-- passives to a rich cluster past its reach.
--
-- How: PoB takes 20 ms or more to work out one tree (a skill rotation
-- many times that), and there are far too many trees for that. So PoB
-- first tells what each passive is worth on its own around one tree
-- (`worth` below); adding those up *guesses* any other tree's value in
-- microseconds. Tens of thousands of trees are guessed by simulated
-- annealing (a random branch torn out, the points spent again elsewhere),
-- and only the best few dozen guesses are worked out by PoB. Sums miss how
-- passives play together, which is why nothing is kept on a guess alone,
-- and why the driver measures again around each better tree it finds.
--
-- A tree is a table: passive id -> weapon set (0: shared by both). The
-- rules are the game's: a shared passive joins shared ones only, a weapon
-- set's passive joins shared ones or its own set's; both sets' passives
-- share points (the tree costs the shared ones plus the bigger set).

local M = {}
local S = {}
S.__index = S
-- The longest way walked at once, and how far out passives are measured
-- (in_reach): longer never paid for itself on the builds tried, and the
-- driver measures again around each better tree, so the reach grows with
-- it. (All 20 points of a swap at once was 3,000 passives to measure, and
-- a tree with 100 points to spend took 30 ms to guess.)
local FAR = 14

-- `g`, the tree searched:
--   links   id -> array of ids: every passive that may be in a tree.
--   global  id -> true: never one weapon set's (keystones, sockets).
--   named   id -> true: a passive worth naming a row by (notables...).
--   flex    id -> true: an attribute passive (its attribute is picked).
--   roots   array of ids: where the class starts (always had, free).
--   start   the build's own tree: what refunds are counted against.
--   now     the tree the search starts from (the greedy's answer).
--   fixed   id -> true: never refunded.
--   free    id -> true: costs no point.
--   points, respec: what may be spent and refunded beyond `start`.
--   modes   the weapon sets to allocate as ({0}, or {0, 1, 2}).
--   back    set -> true: of that set, only the build's own passives (a
--           search for one weapon set takes no new ones for the other,
--           but one of the build's torn out may still come back).
--   cap     the most passives one weapon set may have.
--   rand    a random number in [0, 1).
function M.new(g)
	local self = setmetatable({}, S)
	self.g = g
	self.fixed = {}
	for id in pairs(g.fixed or {}) do self.fixed[id] = true end
	-- Allocated without being joined on (a jewel that allows it): PoB and
	-- the game keep those by another rule than paths, so they stay as
	-- they are, and nothing grows from them.
	self.loose = {}
	for _, tree in ipairs({ g.start, g.now or g.start }) do
		local got = self:reached(tree)
		for id in pairs(tree) do
			if not got[id] then self.loose[id], self.fixed[id] = true, true end
		end
	end
	self.start_used = self:used(g.start)
	-- A number of its own for each passive in each set: a tree's are
	-- added into its key (order doesn't matter, and adding or taking out
	-- a passive changes the key by just that), exact in doubles.
	self.stamp = {}
	return self
end

-- The points a tree costs, and each set's passives.
function S:used(tree)
	local free = self.g.free or {}
	local shared, n1, n2, n3 = 0, 0, 0, 0
	for id, m in pairs(tree) do
		if not free[id] then
			if m == 0 then shared = shared + 1 elseif m == 1 then n1 = n1 + 1
			elseif m == 2 then n2 = n2 + 1 else n3 = n3 + 1 end
		end
	end
	-- (Three for a Master at Arms, whose sets share the points alike.)
	return shared + math.max(n1, n2, n3), n1, n2, n3
end

-- The build's own passives a tree doesn't have (or has as another
-- weapon set's: that takes a refund too).
function S:refunds(tree)
	local free, n = self.g.free or {}, 0
	for id, m in pairs(self.g.start) do
		if tree[id] ~= m and not free[id] then n = n + 1 end
	end
	return n
end

-- The passives of `tree` joined to the class's start.
function S:reached(tree)
	local links = self.g.links
	local got, queue, at = {}, {}, 1
	for _, id in ipairs(self.g.roots) do
		got[id] = true
		queue[#queue + 1] = id
	end
	while queue[at] do
		local id = queue[at]
		at = at + 1
		local m = tree[id] or 0
		for _, o in ipairs(links[id] or {}) do
			local om = tree[o]
			if om and not got[o] and (m == 0 or m == om) then
				got[o] = true
				queue[#queue + 1] = o
			end
		end
	end
	return got
end

-- Whether a tree keeps every rule: joined up, the fixed passives had, no
-- more spent or refunded than allowed.
function S:valid(tree)
	for id in pairs(self.fixed) do
		if tree[id] == nil then return false, "a passive that must stay is missing" end
	end
	local got = self:reached(tree)
	for id, m in pairs(tree) do
		if not self.g.links[id] then return false, "a passive this tree hasn't got" end
		if not got[id] and not self.loose[id] then return false, "not joined up" end
		if m ~= 0 and self.g.global[id] then return false, "a shared passive in one set" end
	end
	local used, n1, n2, n3 = self:used(tree)
	if used > self.start_used + self.g.points then return false, "too many points" end
	if math.max(n1, n2, n3) > self.g.cap then return false, "too many of one weapon set" end
	if self:refunds(tree) > self.g.respec then return false, "too many refunds" end
	return true
end

function S:key(tree)
	local k = 0
	for id, m in pairs(tree) do k = k + self:stamp_of(id, m) end
	return k
end
function S:stamp_of(id, m)
	local at = id * 4 + m
	local v = self.stamp[at]
	if not v then
		-- Any well-spread fixed function of (id, set): the same tree has
		-- the same key in every process (Park and Miller's step, thrice).
		v = at % 2147483646 + 1
		for _ = 1, 3 do v = (v * 48271) % 2147483647 end
		self.stamp[at] = v
	end
	return v
end

-- A tree's key counting only the changes that do something around
-- `m.base` (a worth, a guard moved, half of a pair).
function S:meaning(m, tree)
	local worth = m.first or m.worth
	local function does(id, set)
		return math.abs((worth[set] or {})[id] or 0) > 1e-7 or (m.moves and m.moves[id] ~= nil)
			or (m.pair_of and m.pair_of[id] ~= nil)
	end
	local k = 0
	for id, set in pairs(tree) do
		if m.base[id] ~= set and does(id, set) then k = k + self:stamp_of(id, set) end
	end
	for id, set in pairs(m.base) do
		if tree[id] ~= set and does(id, set) then k = k - self:stamp_of(id, set) end
	end
	return k
end

-- How many passives two trees differ by.
function M.differ(a, b)
	local n = 0
	for id, m in pairs(a) do if b[id] ~= m then n = n + 1 end end
	for id in pairs(b) do if a[id] == nil then n = n + 1 end end
	return n
end

function M.copy(t)
	local c = {}
	for k, v in pairs(t) do c[k] = v end
	return c
end

-- Every passive any allowed tree could have, given the points: within
-- that many steps of a passive of the build's own tree or `tree`. (What
-- a refund frees counts as a point too.) The rest needn't be measured.
function S:in_reach(tree)
	local far = math.min(self.g.points + self.g.respec, FAR)
	local dist, queue, at = {}, {}, 1
	for _, t in ipairs({ self.g.start, tree }) do
		for id in pairs(t) do
			if not dist[id] and not self.loose[id] then dist[id] = 0 queue[#queue + 1] = id end
		end
	end
	for _, id in ipairs(self.g.roots) do
		if not dist[id] then dist[id] = 0 queue[#queue + 1] = id end
	end
	while queue[at] do
		local id = queue[at]
		at = at + 1
		if dist[id] < far then
			for _, o in ipairs(self.g.links[id] or {}) do
				if not dist[o] then
					dist[o] = dist[id] + 1
					queue[#queue + 1] = o
				end
			end
		end
	end
	local out = {}
	for id, d in pairs(dist) do if d > 0 then out[id] = d end end
	return out
end

-- `tree` without passive `id` and all that hung from it: the new tree and
-- what went; nil if a passive that must stay would go.
function S:without(tree, id)
	local t = M.copy(tree)
	t[id] = nil
	local got = self:reached(t)
	local gone = { id }
	for o in pairs(t) do
		if not got[o] and not self.loose[o] then
			if self.fixed[o] then return nil end
			gone[#gone + 1] = o
		end
	end
	for _, o in ipairs(gone) do t[o] = nil end
	return t, gone
end

-- What was measured around a tree (`m`):
--   base     that tree.
--   worth    [set] -> id -> what the passive adds (in `base`: what is
--            lost without it), as a share of the base's score.
--   pairs    { a, b, extra }: two worth more together than apart.
--   once     id -> name: a jewel socket's worth is a jewel's, and each
--            jewel can be in one socket only.
--   slack    how far `base` is from each limit (a guard: attributes,
--            resistances...), in units of its own scale.
--   moves    id -> array: how much of each slack the passive adds.
--   flex_by  what one attribute passive adds to an attribute's slack;
--   flex_n   how many of the first slacks are attributes.
-- The guess for a tree: its worth against the base's, less a penalty for
-- each limit it seems to break. A penalty, not a refusal: sums of slacks
-- are guesses too (resistances are capped, requirements move), and the
-- search may pass through a tree that breaks one on the way to one that
-- doesn't. PoB's own numbers decide in the end (the driver's guards).
-- (At 0.15 for 2% of EHP, trees worth twice the damage and breaking the EHP
-- guard were most of what PoB was asked, and it refused them all.)
local BREAK, BROKEN = 0.5, 0.05
function S:guess(m, tree)
	local v, slack = 0, nil
	local worth, base = m.worth, m.base
	local flex = 0
	for id, set in pairs(tree) do
		if base[id] ~= set then
			local w = worth[set]
			v = v + (w and w[id] or 0)
			slack = self:shift(m, slack, id, 1)
			if self.g.flex[id] then flex = flex + 1 end
		end
	end
	for id, set in pairs(base) do
		if tree[id] ~= set then
			local w = worth[set]
			v = v - (w and w[id] or 0)
			slack = self:shift(m, slack, id, -1)
		end
	end
	for _, p in ipairs(m.pairs or {}) do
		if tree[p.a] and tree[p.b] then v = v + p.extra end
	end
	if m.once then
		local seen
		for id, name in pairs(m.once) do
			if tree[id] and not base[id] then
				seen = seen or {}
				-- The jewel's already in another socket: this one's empty.
				if seen[name] then v = v - math.min(worth[0][id] or 0, seen[name]) end
				seen[name] = math.max(seen[name] or 0, worth[0][id] or 0)
			end
		end
	end
	local short = 0
	if slack then
		local attrs = 0
		for i, s in ipairs(slack) do
			local before = math.min(0, m.slack[i])
			local miss = before - s
			if miss > 1e-9 then
				if i <= (m.flex_n or 0) then attrs = attrs + miss else short = short + miss end
			end
		end
		-- New attribute passives go to whichever attribute is short (the
		-- driver picks them so).
		short = short + math.max(0, attrs - flex * (m.flex_by or 0))
	end
	return v - BREAK * short - (short > 0.01 and BROKEN or 0), v, slack, short
end
-- What PoB said of trees worked out around `m.base`, taught to the sums:
-- `samples` are { tree, gain (nil: a guard refused it, its score isn't
-- known), slack, given (guard -> how much of its slack comes from the
-- attribute passives it takes) }. Sums overshoot where passives share a benefit (on
-- Spud's build with 20 refunds a guess of +91% was +71%), and then every
-- next guess is made of the same passives. Each miss is spread over the
-- passives that made the tree, in the measure of what each was thought
-- worth, a part at a time over a few passes, so passives that keep
-- turning up in misses come down and those that don't stay.
--
-- A miss the thought worths can't account for (two passives of which
-- either would do: each is free to refund, both together cost 11%) goes
-- to all of them alike, and no passive is ever thought worth much more
-- than PoB measured: a miss may lower a hope, not raise one from nothing.
function S:learn(m, samples)
	if not m.first then
		m.first = {}
		for set, worth in pairs(m.worth) do m.first[set] = M.copy(worth) end
	end
	for _ = 1, 4 do
		for _, e in ipairs(samples) do
			local _, v, slack = self:guess(m, e.tree)
			local changed, total = {}, 0
			for id, set in pairs(e.tree) do
				if m.base[id] ~= set then changed[#changed + 1] = { id, set, 1 } end
			end
			for id, set in pairs(m.base) do
				if e.tree[id] ~= set then changed[#changed + 1] = { id, set, -1 } end
			end
			local miss = e.gain and e.gain - v or 0
			-- The same share for each on top of its own worth's.
			local even = #changed > 0 and 0.25 * math.abs(miss) / #changed or 0
			for _, c in ipairs(changed) do total = total + math.abs(m.worth[c[2]][c[1]] or 0) + even end
			if math.abs(miss) > 1e-7 and total > 0 then
				for _, c in ipairs(changed) do
					local id, set = c[1], c[2]
					local w = m.worth[set][id] or 0
					local first = m.first[set][id] or 0
					w = w + 0.5 * miss * c[3] * (math.abs(w) + even) / total
					if c[3] == 1 then w = math.min(w, first + 0.5 * math.abs(first)) end
					m.worth[set][id] = w
				end
			end
			-- The guards' slacks the same way.
			for i, s in ipairs(e.slack or {}) do
				-- What new attribute passives gave (`given`) isn't in the
				-- guess (they go wherever it's short: see guess), so it's
				-- no miss of the others'. Counted as one, the dexterity
				-- they brought was put down to the passives around them,
				-- and the next lot dropped attribute passives it needed:
				-- all ten trees 23 dexterity short (Ches's build,
				-- 2026-12-24).
				local off = s - (e.given and e.given[i] or 0) - (slack or m.slack)[i]
				if math.abs(off) > 1e-6 then
					local all = 0
					for _, c in ipairs(changed) do
						local mv = m.moves[c[1]]
						if mv and mv[i] then all = all + math.abs(mv[i]) end
					end
					if all > 1e-9 then
						for _, c in ipairs(changed) do
							local mv = m.moves[c[1]]
							if mv and mv[i] then mv[i] = mv[i] + 0.5 * off * c[3] * math.abs(mv[i]) / all end
						end
					end
				end
			end
		end
	end
end
function S:shift(m, slack, id, by)
	local mv = m.moves and m.moves[id]
	if not mv then return slack end
	if not slack then
		slack = {}
		for i, s in ipairs(m.slack) do slack[i] = s end
	end
	for i, d in pairs(mv) do slack[i] = slack[i] + by * d end
	return slack
end

-- The points left in `tree`, spent: again and again the passive (and the
-- way to it) with the most worth per point, `noise` making a different
-- choice now and then. Unlike the greedy's, the way there counts what it
-- picks up, any length is tried, and it costs no PoB calculation.
function S:fill(m, tree, noise)
	local g = self.g
	local rand = g.rand
	local links, global, free_of = g.links, g.global, g.free or {}
	local pair_of = m.pair_of
	-- Pairs worth more together: half the time each half is credited its
	-- share before the other is had, or neither would ever be walked to
	-- first (each may be worth nothing alone).
	local lean = rand() < 0.5
	for _ = 1, 60 do
		local used, n1, n2, n3 = self:used(tree)
		local n_of = { n1, n2, n3 }
		local most = math.max(n1, n2, n3)
		local left = self.start_used + g.points - used
		local best, best_per, best_set, best_from
		local _, _, slack = self:guess(m, tree)
		for _, set in ipairs(g.modes) do
			local worth = m.worth[set] or {}
			-- The longest way affordable in this set: one set's passives
			-- cost nothing while the other set has more.
			local reach = left
			if set ~= 0 then reach = math.min(g.cap - n_of[set], left + most - n_of[set]) end
			reach = math.min(reach, FAR)
			if reach > 0 then
				-- Layer by layer from the tree; each passive keeps the
				-- richest of its shortest ways.
				local dist, val, from, layer = {}, {}, {}, {}
				for id, tm in pairs(tree) do
					if (tm == 0 or tm == set) and not self.loose[id] then
						dist[id], val[id] = 0, 0
						layer[#layer + 1] = id
					end
				end
				for _, id in ipairs(g.roots) do
					if not dist[id] then dist[id], val[id] = 0, 0 layer[#layer + 1] = id end
				end
				local d = 0
				while #layer > 0 and d < reach do
					d = d + 1
					local next_layer = {}
					for _, id in ipairs(layer) do
						for _, o in ipairs(links[id] or {}) do
							local start_set = g.start[o]
							if tree[o] == nil and (set == 0 or not global[o])
								-- The build's own passive comes back only as
								-- it was: as another set's it's a refund and
								-- a point, for a worth nobody measured.
								and (start_set == set or (start_set == nil and not (g.back and g.back[set])))
								and (dist[o] == nil or dist[o] == d) then
								local w = worth[o] or 0
								local p = pair_of and pair_of[o]
								if p then
									for _, e in ipairs(p) do
										if tree[e.other] then w = w + e.extra
										elseif lean then w = w + e.extra / 2 end
									end
								end
								-- What it does for a limit now broken.
								local mv = slack and m.moves[o]
								if mv then
									for i, by in pairs(mv) do
										local miss = math.min(0, m.slack[i]) - slack[i]
										if miss > 0 and by > 0 then w = w + BREAK * math.min(miss, by) end
									end
								end
								local v = val[id] + w
								if dist[o] == nil then
									dist[o], val[o], from[o] = d, v, id
									next_layer[#next_layer + 1] = o
								elseif v > val[o] then
									val[o], from[o] = v, id
								end
							end
						end
					end
					local cost = d
					if set ~= 0 then cost = math.max(n_of[set] + d, most) - most end
					for _, o in ipairs(next_layer) do
						if val[o] > 1e-9 then
							local per = val[o] / math.max(cost, 0.5) * (1 + noise * (rand() - 0.5))
							if not best_per or per > best_per then
								best, best_per, best_set, best_from = o, per, set, from
							end
						end
					end
					layer = next_layer
				end
			end
		end
		if not best then break end
		-- Back along the way there.
		local at = best
		while at and tree[at] == nil and not free_of[at] do
			tree[at] = best_set
			at = best_from[at]
		end
	end
	return tree
end

-- `tree` with up to `n` of the build's refunded passives had again (those
-- that join on), and as many passives it took torn out as that takes to
-- pay for. Nil if there's nothing to give back.
function S:give_back(tree, n)
	local rand = self.g.rand
	local t = M.copy(tree)
	local given = 0
	for _ = 1, n do
		local got = self:reached(t)
		local can = {}
		for id, m in pairs(self.g.start) do
			if t[id] == nil then
				for _, o in ipairs(self.g.links[id] or {}) do
					local om = t[o] or (got[o] and 0)
					if got[o] and (om == 0 or om == m) then can[#can + 1] = id break end
				end
			end
		end
		if #can == 0 then break end
		table.sort(can)
		local id = can[1 + math.floor(rand() * #can)]
		t[id] = self.g.start[id]
		given = given + 1
	end
	if given == 0 then return nil end
	local most = self.start_used + self.g.points
	while self:used(t) > most do
		local took = {}
		for id in pairs(t) do
			if self.g.start[id] == nil and not self.fixed[id] then took[#took + 1] = id end
		end
		if #took == 0 then return nil end
		table.sort(took)
		local less
		for _ = 1, 4 do
			less = self:without(t, took[1 + math.floor(rand() * #took)])
			if less and self:refunds(less) <= self.g.respec then break end
			less = nil
		end
		if not less then return nil end
		t = less
	end
	return t
end

-- Trees worth working out in full, best guess first, at most `keep`:
-- simulated annealing from `from` over `steps` trees, by the guesses of
-- `m`. `seen` (key -> true): trees worked out already. `tick` is asked now
-- and then how much of the time allowed is gone (1: stop).
-- A step tears out a branch (or a few), a poor one more often than a rich
-- one, and spends the points again. Whole branches come out in one step,
-- however long, as long as the refunds allowed cover them: that's what the
-- greedy can't do.
function S:propose(m, from, steps, keep, seen, tick)
	local rand = self.g.rand
	m.pair_of = {}
	for _, p in ipairs(m.pairs or {}) do
		m.pair_of[p.a] = m.pair_of[p.a] or {}
		m.pair_of[p.b] = m.pair_of[p.b] or {}
		table.insert(m.pair_of[p.a], { other = p.b, extra = p.extra })
		table.insert(m.pair_of[p.b], { other = p.a, extra = p.extra })
	end
	local archive, count, weighed = {}, 0, 0
	local function keep_tree(tree, v)
		local k = self:key(tree)
		if archive[k] or (seen and seen[k]) then return end
		archive[k] = { tree = tree, guess = v, key = k }
		count = count + 1
		-- Thinned now and then, so a long run stays small.
		if count > keep * 40 then
			local list = {}
			for _, e in pairs(archive) do list[#list + 1] = e end
			table.sort(list, M.before)
			archive, count = {}, 0
			for i = 1, keep * 10 do
				archive[list[i].key] = list[i]
				count = count + 1
			end
		end
	end
	local cur = self:fill(m, M.copy(from), 0)
	if not self:valid(cur) then cur = M.copy(from) end
	local cur_v = self:guess(m, cur)
	keep_tree(cur, cur_v)
	local best, best_v = cur, cur_v
	-- Warm at first (a tree a few percent worse is often taken), cold at
	-- the end: shares of the base's score, as the guesses are.
	local hot, cold, gone_by = 0.03, 0.0005, 0
	for step = 1, steps do
		if step % 25 == 0 and tick then gone_by = tick() end
		if gone_by >= 1 then break end
		local temp = hot * (cold / hot) ^ math.max(step / steps, gone_by)
		-- Back to the best a few times on the way.
		if step % math.max(1, math.floor(steps / 6)) == 0 then cur, cur_v = best, best_v end
		local ids = {}
		for id in pairs(cur) do
			if not self.fixed[id] then ids[#ids + 1] = id end
		end
		if #ids == 0 then break end
		-- pairs()' order isn't the same from run to run: sorted, so the
		-- same random numbers make the same search.
		table.sort(ids)
		-- Some refunds given back first, half the time: once all of them
		-- are used (a few points to swap: 6 is what the window offers),
		-- nothing of the build's own could be torn out any more, and the
		-- first six refunds picked would be the last looked at.
		local t = cur
		if rand() < 0.5 then t = self:give_back(cur, 1 + math.floor(rand() ^ 2 * 6)) or cur end
		for _ = 1, 1 + math.floor(rand() ^ 2 * 4) do
			local pick, pick_per
			for _ = 1, 3 do
				local id = ids[1 + math.floor(rand() * #ids)]
				if t[id] ~= nil then
					local less, gone = self:without(t, id)
					if less then
						local lost = 0
						for _, o in ipairs(gone) do
							local w = m.worth[t[o]]
							lost = lost + (w and w[o] or 0)
						end
						local per = lost / #gone
						if not pick or per < pick_per then pick, pick_per = less, per end
					end
				end
			end
			if pick and self:refunds(pick) <= self.g.respec then t = pick end
		end
		if t ~= cur then
			t = self:fill(m, t, 0.2 + rand())
			weighed = weighed + 1
			if self:valid(t) then
				local v = self:guess(m, t)
				keep_tree(t, v)
				if v >= cur_v or rand() < math.exp((v - cur_v) / temp) then cur, cur_v = t, v end
				if v > best_v then best, best_v = t, v end
			end
		end
	end
	local list = {}
	for _, e in pairs(archive) do list[#list + 1] = e end
	table.sort(list, M.before)
	-- Not a dozen trees that differ by one small passive: at least two
	-- apart (a swap) from every one picked before it.
	-- and at most two, over every lot around this tree, that differ from
	-- each other only by passives that do nothing here: without that, most
	-- of a lot was the best tree again with another idle passive dropped.
	-- (Two, not one: of two passives either of which would do, each looks
	-- idle, and dropping both isn't.) Nor more than two guessed the same.
	-- None hopeless beside the best.
	local out, same = {}, {}
	m.told = m.told or {}
	for _, e in ipairs(list) do
		if #out >= keep or (#out >= 5 and e.guess < list[1].guess - 0.15) then break end
		local g = self:meaning(m, e.tree)
		local v = math.floor(e.guess * 1e5 + 0.5)
		local near = (m.told[g] or 0) >= 2 or (same[v] or 0) >= 2
		for _, o in ipairs(out) do
			if M.differ(e.tree, o.tree) < 2 then near = true break end
		end
		if not near then
			out[#out + 1] = e
			m.told[g] = (m.told[g] or 0) + 1
			same[v] = (same[v] or 0) + 1
		end
	end
	return out, weighed
end
function M.before(x, y)
	if x.guess ~= y.guess then return x.guess > y.guess end
	return x.key < y.key
end

-- How `tree` is made from the build's own, for the rows shown: the
-- passives refunded, and those taken in steps, each a passive to name it
-- by and what was picked up on the way ({ id, set, ids }).
function S:rows(tree)
	local g = self.g
	local refunds, add = {}, {}
	local have, left = {}, 0
	for id, m in pairs(g.start) do
		if tree[id] == m then have[id] = m else refunds[#refunds + 1] = id end
	end
	for id, m in pairs(tree) do
		if g.start[id] ~= m then add[id] = m left = left + 1 end
	end
	table.sort(refunds)
	local rows = {}
	while left > 0 do
		-- Out from what's had, through what's to be taken only.
		local dist, from, queue, at = {}, {}, {}, 1
		for id in pairs(self:reached(have)) do dist[id] = 0 queue[#queue + 1] = id end
		table.sort(queue)
		while queue[at] do
			local id = queue[at]
			at = at + 1
			local m = have[id] or add[id] or 0
			for _, o in ipairs(g.links[id] or {}) do
				if add[o] and not dist[o] and (m == 0 or m == add[o]) then
					dist[o], from[o] = dist[id] + 1, id
					queue[#queue + 1] = o
				end
			end
		end
		-- The nearest named passive; none left: the end of the longest way.
		local best
		for id in pairs(add) do
			local d = dist[id]
			if d and d > 0 then
				local b = best and dist[best]
				local n, bn = g.named[id], best and g.named[best]
				if not best or (n and not bn) or (n == bn and ((n and d < b) or (not n and d > b)
					or (d == b and id < best))) then
					best = id
				end
			end
		end
		-- (Can't be reached: a loose one. A row of its own.)
		if not best then
			for id in pairs(add) do if not best or id < best then best = id end end
		end
		local row = { id = best, set = add[best], ids = {} }
		local id = best
		while id and add[id] do
			row.ids[#row.ids + 1] = id
			have[id], add[id] = add[id], nil
			left = left - 1
			id = from[id]
		end
		rows[#rows + 1] = row
	end
	return refunds, rows
end

return M
