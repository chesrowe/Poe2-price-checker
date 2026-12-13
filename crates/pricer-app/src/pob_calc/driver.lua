-- poe2-pricer's driver for Path of Building's own calculations, run with
-- PoB's LuaJIT (lua51.dll) inside `poe2-pricer pob-calc`, in the installed
-- PoB's folder, with no window.
--
-- Adapted from Path of Building's HeadlessWrapper.lua and
-- _SimpleGraphic.def.lua (Path of Building Community, MIT licence).
--
-- It answers one JSON object a line on standard input, one JSON object a
-- line on standard output:
--   {"op":"load","path":"<build.xml>"}  -> {"ok":true,"skill":...,"main":{...}}
--   {"op":"compare","item":"<copy>"}    -> {"ok":true,"slots":[...]}
-- Anything PoB prints goes to standard error. Files may be written and
-- removed only under POE2_PRICER_CALC_DIR (PoB's settings live there, not
-- in the user's own PoB folder); nothing is spawned, and the network
-- library is never loaded.

local SANDBOX = os.getenv("POE2_PRICER_CALC_DIR")
if not SANDBOX or SANDBOX == "" then
	error("POE2_PRICER_CALC_DIR is not set")
end
SANDBOX = SANDBOX:gsub("\\", "/"):gsub("/$", "")

local stdout = io.stdout
local stderr = io.stderr

-- Everything PoB prints goes to standard error: standard output is ours.
function print(...)
	local parts = {}
	for i = 1, select("#", ...) do
		parts[#parts + 1] = tostring((select(i, ...)))
	end
	stderr:write(table.concat(parts, "\t"), "\n")
end

-- Writing, removing and spawning, kept to our own folder.
local function inside(path)
	local p = tostring(path):gsub("\\", "/")
	return p:sub(1, #SANDBOX + 1):lower() == (SANDBOX .. "/"):lower()
end
local raw_open = io.open
io.open = function(path, mode)
	mode = mode or "r"
	if mode:find("[wa+]") and not inside(path) then
		return nil, "poe2-pricer: writing outside its folder is refused: " .. tostring(path)
	end
	return raw_open(path, mode)
end
local raw_remove, raw_rename = os.remove, os.rename
os.remove = function(path)
	if not inside(path) then
		return nil, "poe2-pricer: removing outside its folder is refused"
	end
	return raw_remove(path)
end
os.rename = function(from, to)
	if not (inside(from) and inside(to)) then
		return nil, "poe2-pricer: renaming outside its folder is refused"
	end
	return raw_rename(from, to)
end
os.execute = nil
io.popen = nil
os.exit = function()
	error("poe2-pricer: os.exit refused")
end

package.path = "lua/?.lua;lua/?/init.lua;" .. package.path

-- No command line: PoB would open a build link given as its first argument.
arg = {}

-- SimpleGraphic's API, as PoB's headless mode defines it.
__callbackTable__ = {}
function SetCallback(name, func) __callbackTable__[name] = func end
function GetCallback(name) return __callbackTable__[name] end
function SetMainObject(object) __mainObject__ = object end
function runCallback(name, ...)
	if __callbackTable__[name] then
		return __callbackTable__[name](...)
	elseif __mainObject__ and __mainObject__[name] then
		return __mainObject__[name](__mainObject__, ...)
	end
end

local imageHandleClass = {}
imageHandleClass.__index = imageHandleClass
function NewImageHandle() return setmetatable({}, imageHandleClass) end
function imageHandleClass:Load() self.valid = true end
function imageHandleClass:LoadArtRectangle() end
function imageHandleClass:LoadArtArcBand() end
function imageHandleClass:Unload() self.valid = false end
function imageHandleClass:IsValid() return self.valid end
function imageHandleClass:IsLoading() return false end
function imageHandleClass:SetLoadingPriority() end
function imageHandleClass:ImageSize() return 1, 1 end
function NewArtHandle() end
Texture = {}
function Texture.new() end

function GetScreenSize() return 1920, 1080 end
function GetVirtualScreenSize() return 1920, 1080 end
function GetScreenScale() return 1 end
function SetClearColor() end
function SetDrawLayer() end
function GetDrawLayer() return 0, 0 end
function SetViewport() end
function SetBlendMode() end
function SetDrawColor() end
function GetDrawColor() return 1, 1, 1, 1 end
function SetDPIScaleOverridePercent() end
function GetDPIScaleOverridePercent() return 0 end
function DrawImage() end
function DrawImageQuad() end
function DrawString() end
function DrawStringWidth() return 1 end
function DrawStringCursorIndex() return 0 end
function StripEscapes(text)
	local s = text:gsub("%^%d", ""):gsub("%^x%x%x%x%x%x%x", "")
	return s
end
function GetAsyncCount() return 0 end
function RenderInit() end
function NewFileSearch() end
function GetCloudProvider() return nil, nil, nil end
function SetWindowTitle() end
function GetCursorPos() return 0, 0 end
function SetCursorPos() end
function ShowCursor() end
function IsKeyDown() return false end
function Copy() end
function Paste() end
function Deflate() return "" end
function Inflate() return "" end
function GetTime() return math.floor(os.clock() * 1000) end
function GetScriptPath() return "" end
function GetRuntimePath() return "" end
-- PoB keeps its settings (Settings.xml) under the user path: ours, so the
-- user's own PoB settings, which hold its sign-in, are never read.
function GetUserPath() return SANDBOX end
function MakeDir() end
function RemoveDir() end
function SetWorkDir() end
function GetWorkDir() return "" end
function LaunchSubScript() end
function AbortSubScript() end
function IsSubScriptRunning() return false end
function LoadModule(name, ...)
	if not name:match("%.lua") then name = name .. ".lua" end
	local func, err = loadfile(name)
	if func then return func(...) end
	error("LoadModule() error loading '" .. name .. "': " .. err)
end
function PCall(func, ...)
	local ret = { pcall(func, ...) }
	if ret[1] then
		table.remove(ret, 1)
		return nil, unpack(ret)
	end
	return ret[2]
end
function PLoadModule(name, ...)
	if not name:match("%.lua") then name = name .. ".lua" end
	local func, err = loadfile(name)
	if func then return PCall(func, ...) end
	error("PLoadModule() error loading '" .. name .. "': " .. err)
end
function ConPrintf(fmt, ...) stderr:write(string.format(fmt, ...), "\n") end
function ConPrintTable() end
function ConExecute() end
function ConClear() end
function SpawnProcess() end
function OpenURL() end
function SetProfiling() end
function TakeScreenshot() end
function Restart() end
function Exit() end
function SetForeground() end

local l_require = require
function require(name)
	-- The network library is never loaded: nothing here goes online.
	if name == "lcurl.safe" or name == "lcurl" then return nil end
	return l_require(name)
end

local json = require("dkjson")

local function reply(t)
	stdout:write(json.encode(t), "\n")
	stdout:flush()
end

-- Start PoB as its headless mode does.
dofile("Launch.lua")
__mainObject__.continuousIntegrationMode = nil
runCallback("OnInit")
runCallback("OnFrame")
if __mainObject__.promptMsg then
	reply({ ok = false, error = "Path of Building didn't start: " .. StripEscapes(__mainObject__.promptMsg) })
	return
end

local function build()
	return __mainObject__.main.modes["BUILD"]
end

-- The stat a build's damage is told by, and its value, from an output.
local DPS_STATS = { "FullDPS", "CombinedDPS", "TotalDPS", "TotalDotDPS", "TotalDot", "AverageDamage" }
local function headline(output, minion)
	local out = minion and output.Minion or output
	if not out then return nil end
	for _, stat in ipairs(DPS_STATS) do
		local v = out[stat]
		if type(v) == "number" and v > 0 then
			return stat, v
		end
	end
	return nil
end

local function main_skill_name(b)
	local ok, name = pcall(function()
		return b.calcsTab.mainEnv.player.mainSkill.activeEffect.grantedEffect.name
	end)
	return ok and name or nil
end

local function is_minion(b)
	local ok, m = pcall(function() return b.calcsTab.mainEnv.player.mainSkill.minion ~= nil end)
	return ok and m
end

local ops = {}

function ops.load(req)
	local f, err = raw_open(req.path, "r")
	if not f then error("can't read " .. tostring(req.path) .. ": " .. tostring(err)) end
	local xml = f:read("*a")
	f:close()
	__mainObject__.main:SetMode("BUILD", false, req.name or "", xml)
	runCallback("OnFrame")
	if __mainObject__.promptMsg then
		error(StripEscapes(__mainObject__.promptMsg))
	end
	local b = build()
	local base = b.calcsTab.mainOutput
	local minion = is_minion(b)
	local stat, value = headline(base, minion)
	return {
		ok = true,
		skill = main_skill_name(b),
		minion = minion,
		dps_stat = stat,
		dps = value,
		life = base.Life,
		energy_shield = base.EnergyShield,
		ehp = base.TotalEHP,
	}
end

-- A tooltip that keeps PoB's comparison lines.
local function recorder()
	local t = { lines = {} }
	function t:AddLine(_, text)
		self.lines[#self.lines + 1] = text
	end
	function t:AddSeparator() end
	return t
end

function ops.compare(req)
	local b = build()
	local itemsTab = b.itemsTab
	local item = new("Item", req.item)
	if not item.base then
		error("Path of Building couldn't read the item")
	end
	item:NormaliseQuality()
	item:BuildModList()
	itemsTab:UpdateSockets()
	local calcFunc, calcBase = b.calcsTab:GetMiscCalculator()
	local minion = is_minion(b)
	local base_stat, base_dps = headline(calcBase, minion)
	local slots = setmetatable({}, { __jsontype = "array" })
	for slotName, slot in pairs(itemsTab.slots) do
		local active = not slot.weaponSet
			or slot.weaponSet == (itemsTab.activeItemSet.useSecondWeaponSet and 2 or 1)
		if itemsTab:IsItemValidForSlot(item, slotName) and not slot.inactive and active and slot.shown() then
			local worn = itemsTab.items[slot.selItemId]
			local output = calcFunc({ repSlotName = slot.slotName, repItem = item })
			local tip = recorder()
			b:AddStatComparesToTooltip(tip, calcBase, output, "")
			-- dkjson writes an empty table as {}: these are lists.
			local lines = setmetatable({}, { __jsontype = "array" })
			for _, line in ipairs(tip.lines) do
				local good = line:sub(1, #colorCodes.POSITIVE) == colorCodes.POSITIVE
				local text = StripEscapes(line):gsub("^%s+", "")
				if text ~= "" and text ~= "Player:" and text ~= "Minion:" then
					lines[#lines + 1] = { text = text, good = good }
				end
			end
			local _, new_dps = headline(output, minion)
			slots[#slots + 1] = {
				slot = slot.slotName,
				replacing = worn and worn.name or nil,
				dps_stat = base_stat,
				dps_before = base_dps,
				dps_after = new_dps,
				lines = lines,
			}
		end
	end
	table.sort(slots, function(a, c) return a.slot < c.slot end)
	return { ok = true, slots = slots }
end

reply({ ok = true, ready = true })
for line in io.lines() do
	local req = json.decode(line)
	local handler = type(req) == "table" and ops[req.op]
	if not handler then
		reply({ ok = false, error = "unknown request" })
	else
		local ok, res = pcall(handler, req)
		if ok then
			reply(res)
		else
			reply({ ok = false, error = tostring(res) })
		end
	end
end
