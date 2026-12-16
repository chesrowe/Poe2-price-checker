-- PoB's lua-utf8 (a native module), stood in for by poe2-pricer. PoB's
-- calculations use it only to group a number's digits (Common.lua's
-- formatNumSep), with patterns of ASCII alone, where string's own
-- functions answer the same. Positions count characters, as lua-utf8's
-- do. A pattern with other characters is refused, not answered wrongly.

local CHAR = "[%z\1-\127\194-\244][\128-\191]*"
local u = {}
u.charpattern = CHAR
local function chars(s)
	local t = {}
	for c in s:gmatch(CHAR) do t[#t + 1] = c end
	return t
end
function u.len(s) return #chars(s) end
function u.reverse(s)
	local t = chars(s)
	local r = {}
	for i = #t, 1, -1 do r[#r + 1] = t[i] end
	return table.concat(r)
end
-- Character index i (negative from the end) as a byte index.
local function byte_at(t, i, edge)
	local n = #t
	if i < 0 then i = n + i + 1 end
	if i < 1 then i = 1 end
	if i > n + 1 then i = n + 1 end
	local b = 1
	for k = 1, i - 1 do b = b + #t[k] end
	if edge and i <= n then b = b + #t[i] - 1 end
	return b, i
end
function u.sub(s, i, j)
	local t = chars(s)
	j = j or -1
	local n = #t
	if i < 0 then i = math.max(n + i + 1, 1) elseif i == 0 then i = 1 end
	if j < 0 then j = n + j + 1 elseif j > n then j = n end
	if i > j then return "" end
	local from = byte_at(t, i)
	local to = byte_at(t, j, true)
	return s:sub(from, to)
end
local function ascii(p) return not p:find("[\128-\255]") end
-- Byte positions back to character positions.
local function char_index(s, b)
	if not b then return nil end
	local _, n = s:sub(1, b - 1):gsub(CHAR, "")
	return n + 1
end
function u.find(s, pattern, init, plain)
	local t = chars(s)
	local b = init and byte_at(t, init) or 1
	if not plain and not ascii(pattern) then
		error("poe2-pricer: lua-utf8 stand-in: find with a non-ASCII pattern")
	end
	local first, last = s:find(pattern, b, plain)
	if not first then return nil end
	return char_index(s, first), char_index(s, last + 1) - 1
end
function u.gsub(s, pattern, repl, n)
	if not ascii(pattern) then
		error("poe2-pricer: lua-utf8 stand-in: gsub with a non-ASCII pattern")
	end
	return s:gsub(pattern, repl, n)
end
function u.match(s, pattern, init)
	if not ascii(pattern) then
		error("poe2-pricer: lua-utf8 stand-in: match with a non-ASCII pattern")
	end
	return s:match(pattern, init and byte_at(chars(s), init) or nil)
end
return u
