-- poe2-pricer's driver for Path of Building's own calculations, run with
-- the LuaJIT built into `poe2-pricer pob-calc`, in PoB's
-- folder (or a copy of PoB's source: its src folder), with no window.
--
-- Adapted from Path of Building's HeadlessWrapper.lua and
-- _SimpleGraphic.def.lua (Path of Building Community, MIT licence).
--
-- It answers one JSON object a line on standard input, one JSON object a
-- line on standard output:
--   {"op":"load","path":"<build.xml>","xml":"<its text>"} -> {"ok":true,"skill":...,"main":{...}}
--   {"op":"compare","item":"<copy>","main":{"group":2,"active":1}}
--                                       -> {"ok":true,"slots":[...],"skill":...,"main":{...}}
--     (for the skill named by "main", one of the load's "skills": PoB's
--     main skill picked in the build in memory, never saved; without it,
--     the build's own main skill)
--   {"op":"import","character":{...},"tree":true} -> {"ok":true,"xml":"<the build>",...}
--     (the build loaded, with the character GGG's API gave imported by
--     PoB's own import code, as its Import tab's buttons do; the build's
--     new text is answered, for the app to save)
--   {"op":"trader"} -> {"ok":true,"slots":[{slot,item,...}],"stats":[{stat,label}],...}
--   {"op":"trade_query","slot":"Helmet","weights":[{stat,weight}],...} -> {"ok":true,"query":{...}}
--     (PoB's Trader's "Find best": its weighted search for the slot)
--   {"op":"trade_score","slot":"Helmet","items":["<PoB item text>",...],"weights":[...]}
--                                       -> {"ok":true,"scores":[{weight,score,details,lines}|{error}]}
--     (both Trader ops take "rotation_steps" too, for the weight
--     "RotationDPS": each calculation then asks the app for the skill
--     rotation's DPS, {"rotation_numbers":true,...}, as the optimizer does)
--   {"op":"trade_equip","slot":"Helmet","item":"<PoB item text>"} -> {"ok":true,"xml":"<the build>"}
--   {"op":"passives","depth":5} -> {"ok":true,"nodes":[{id,name,kind,stats,points,via,dps_after,...}],...}
--     (each passive within `depth` points, and what it and the passives on
--     the way give; nothing is allocated)
--   {"op":"gems"} -> {"ok":true,"supports":[{index,name,without}],"candidates":[{name,tries:[{target,...}]}],...}
--     (the main skill's supports, what each adds now, and each support
--     gem that can support it, tried in each support's place and in a
--     new socket; the build stays as it was)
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

-- Writing, removing and spawning, kept to our own folder: a path is
-- inside when it starts with the folder and climbs nowhere (no `..`).
local function inside(path)
	local p = tostring(path):gsub("\\", "/")
	for part in p:gmatch("[^/]+") do
		if part == ".." then return false end
	end
	return p:sub(1, #SANDBOX + 1):lower() == (SANDBOX .. "/"):lower()
end
local raw_open = io.open
io.open = function(path, mode)
	mode = mode or "r"
	-- PoB's settings (its sign-in) outside our folder: never opened, even
	-- to read (a portable or dev PoB looks for them beside itself).
	local name = tostring(path):gsub("\\", "/"):match("([^/]*)$") or ""
	if name:lower():match("^settings%.xml") and not inside(path) then
		return nil, "poe2-pricer: PoB's own settings are never read"
	end
	-- Outside the folder only plain reading: no writing, and none of the C
	-- runtime's other flags (`D` deletes the file when it is closed).
	if not mode:match("^r[bt]?$") and not inside(path) then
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
local raw_output = io.output
io.output = function(file)
	if type(file) == "string" and not inside(file) then
		error("poe2-pricer: writing outside its folder is refused: " .. file)
	end
	return raw_output(file)
end
os.execute = nil
io.popen = nil
-- Native code: none is loaded. The app's stand-ins (zlib's Deflate and
-- Inflate) come in a global it set, taken here; PoB's lua-utf8 is the
-- app's stand-in too, put in package.preload. LuaJIT's FFI stays out, and
-- so do sockets.
local NATIVE = __poe2_pricer_native or {}
__poe2_pricer_native = nil
-- PoB's own launch files start with a "#@ SimpleGraphic" line, which
-- SimpleGraphic's LuaJIT skips as a header; this LuaJIT reads a first
-- "#" line as a line-number directive and refuses it. Files are loaded
-- with that line blanked, so line numbers stay as PoB's.
local raw_open = io.open
function loadfile(name)
	local f, err = raw_open(name, "rb")
	if not f then return nil, err end
	local text = f:read("*a")
	f:close()
	if text:sub(1, 1) == "#" then
		text = text:gsub("^[^\n]*", "", 1)
	end
	return loadstring(text, "@" .. name)
end
function dofile(name)
	local func, err = loadfile(name)
	if not func then error(err, 2) end
	return func()
end
package.loadlib = nil
package.cpath = ""
-- The searchers for native modules go too (a cpath set again finds none).
package.loaders[4] = nil
package.loaders[3] = nil
package.loaded.ffi = nil
package.preload.ffi = nil
-- What could reach the guarded functions' originals (upvalues, the
-- registry) goes; PoB uses none of the debug library.
debug = { traceback = debug.traceback, getinfo = debug.getinfo }
package.loaded.debug = debug
os.exit = function()
	error("poe2-pricer: os.exit refused")
end

-- An install keeps its Lua libraries in lua/; PoB's source, in
-- ../runtime/lua/.
package.path = "lua/?.lua;lua/?/init.lua;../runtime/lua/?.lua;../runtime/lua/?/init.lua;" .. package.path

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
Deflate = NATIVE.deflate or function() return nil, "no zlib" end
Inflate = NATIVE.inflate or function() return nil, "no zlib" end
function GetTime() return math.floor(os.clock() * 1000) end
-- PoB's folder is the working folder. Its runtime path differs from the
-- script path, so PoB keeps its settings under the user path (ours), as an
-- installed PoB does, even run from a copy of its source.
function GetScriptPath() return "." end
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

-- The app's patches to PoB: mod lines and Configuration options PoB
-- doesn't have yet (patches/*.lua, given by the program as
-- POE2_PRICER_PATCHES, those turned off named in POE2_PRICER_PATCHES_OFF).
-- A patch's line rule is tried only on a line PoB's own parser can't read
-- whole, so the day PoB reads a line, its reading wins. Mods a patch made
-- carry `poe2Patch` (its name) and `poe2Line`, for the patches op.
local patches = {}
local patch_off = {}
for name in tostring(POE2_PRICER_PATCHES_OFF or ""):gmatch("[^,%s]+") do patch_off[name] = true end
-- What a patch file is given (its `...`): ways to write a rule.
local P = {}
function P.mod(name, kind, value, ...)
	return modLib.createMod(name, kind, value, ...)
end
function P.title(word)
	return (word:gsub("^%l", string.upper))
end
local function lower_trim(line)
	return line:lower():gsub("^%s+", ""):gsub("%s+$", "")
end
-- A rule for "<a line PoB reads><suffix>": PoB's reading of the part
-- before the suffix, each mod given `tags` too.
function P.suffix(suffix, ...)
	local tags = { ... }
	return function(line, parse)
		local low = lower_trim(line)
		if #low <= #suffix or low:sub(-#suffix) ~= suffix then return nil end
		local head = line:gsub("^%s+", ""):sub(1, #low - #suffix)
		local list, extra = parse(head)
		if not list or extra or not list[1] then return nil end
		for _, m in ipairs(list) do
			for _, t in ipairs(tags) do m[#m + 1] = copyTable(t) end
		end
		return list
	end
end
-- A rule for a whole line matching `pattern` (Lua, on the line in lower
-- case, anchored at both ends): `make(captures...)` gives its mods.
function P.exact(pattern, make)
	return function(line)
		local caps = { lower_trim(line):match("^" .. pattern .. "$") }
		if caps[1] == nil then return nil end
		return make(unpack(caps))
	end
end
local patches_loaded = false
local function load_patches()
	if patches_loaded then return end
	patches_loaded = true
	for _, p in ipairs(POE2_PRICER_PATCHES or {}) do
		local chunk, err = loadstring(p.source, "=patch " .. p.name)
		local ok, patch = false, err
		if chunk then ok, patch = pcall(chunk, P) end
		if ok and type(patch) == "table" then
			patch.on = not patch_off[patch.name]
			patches[#patches + 1] = patch
		else
			stderr:write("patch ", tostring(p.name), " not loaded: ", tostring(patch), "\n")
		end
	end
end
-- PoB's own parser, before the patches.
local pob_parse
-- Whether a patch is in use: on, and not standing aside. A patch names a
-- line of its own (`pob_reads`); the day PoB reads that line itself, PoB
-- has its own handling, and the whole patch (its options and every-build
-- mods too, not only its lines) stands aside.
local function active(patch)
	if not patch.on then return false end
	-- Known once PoB's parser is there (the skill data loads before it).
	if patch.aside == nil and pob_parse then
		patch.aside = false
		if type(patch.pob_reads) == "string" then
			local ok, list, extra = pcall(pob_parse, patch.pob_reads)
			patch.aside = ok and list ~= nil and list[1] ~= nil and not extra
		end
	end
	return not patch.aside
end
-- A patch's own function `fn` (glory's rotation_facts), if that patch is
-- in use: how the driver asks a patch for what only it knows, without
-- copying the patch's rules into the driver.
local function patch_fn(name, fn)
	for _, patch in ipairs(patches) do
		if patch.name == name and active(patch) and type(patch[fn]) == "function" then
			return patch[fn]
		end
	end
	return nil
end
-- modLib.parseMod with the patches' rules after PoB's own.
local function patched_parser(parse)
	pob_parse = parse
	return function(line, isComb)
		local list, extra = parse(line, isComb)
		if (list and not extra) or isComb or type(line) ~= "string" then return list, extra end
		for _, patch in ipairs(patches) do
			if active(patch) then
				for _, rule in ipairs(patch.lines or {}) do
					local ok, out = pcall(rule, line, parse)
					if ok and out and out[1] then
						for _, m in ipairs(out) do
							m.poe2Patch = patch.name
							m.poe2Line = line
						end
						return out, nil
					end
				end
			end
		end
		return list, extra
	end
end
-- The patches' Configuration options, each after the option it names.
local function add_config_options(varList)
	for _, patch in ipairs(patches) do
		if active(patch) then
			for _, opt in ipairs(patch.config or {}) do
				-- PoB has an option of that name itself now (PoB 0.27's
				-- "# of Jagged Edge Shards:" took the jagged_edge patch's
				-- `jaggedEdgeShards`): PoB's is the one shown and applied.
				-- Two controls on one var would both apply it, each with
				-- its own rules, and the window would show it twice. A
				-- patch keeping the same var name for the same question
				-- means a build's saved answer carries over to PoB's.
				local pobs_own = false
				for _, v in ipairs(varList) do
					if opt.var and v.var == opt.var then pobs_own = true break end
				end
				if not pobs_own then
					local at = #varList + 1
					for i, v in ipairs(varList) do
						if v.var == opt.after then at = i + 1 break end
					end
					local copy = copyTable(opt, true)
					copy.after = nil
					copy.poe2Patch = patch.name
					table.insert(varList, at, copy)
				end
			end
		end
	end
end
-- Skill stats PoB has no mapping for (in the game's skill data), mapped
-- by the patches; a stat PoB maps is PoB's.
local function patch_stat_map(make)
	return function(mod, flag, skill)
		local map = make(mod, flag, skill)
		for _, patch in ipairs(patches) do
			if active(patch) and patch.skill_stats then
				for stat, entry in pairs(patch.skill_stats(mod, flag, skill)) do
					if map[stat] == nil then map[stat] = entry end
				end
			end
			-- One mod more on a stat PoB maps already, its own kept.
			if active(patch) and patch.skill_stats_beside then
				for stat, more in pairs(patch.skill_stats_beside(mod, flag, skill)) do
					local entry = map[stat]
					if entry == nil then
						map[stat] = { more }
					else
						entry[#entry + 1] = more
					end
				end
			end
		end
		return map
	end
end
-- A patch's hooks, called from places its `source` edits put them in
-- PoB's code (in memory; PoB's files are never changed): the sum of
-- every active patch's answer, 0 if none.
-- Hooks a caller has quieted for a while (the rotation counts what they
-- add itself): their answers are 0.
local quiet_hooks = {}
function POE2_PRICER_HOOK(name, ...)
	local sum = 0
	if quiet_hooks[name] then return sum end
	for _, patch in ipairs(patches) do
		local hook = patch.hooks and patch.hooks[name]
		if hook and active(patch) and patch.edited then
			local ok, out = pcall(hook, ...)
			if ok and type(out) == "number" then sum = sum + out end
		end
	end
	return sum
end
-- A module PoB requires, with the patches' edits to its code: each edit
-- a plain text found once and replaced. An edit whose text PoB's code no
-- longer has leaves that patch's hooks out (`broken` says which).
local function patched_module(module)
	local path = module:gsub("%.", "/") .. ".lua"
	return function()
		local f = assert(io.open(path, "rb"))
		local text = f:read("*a")
		f:close()
		for _, patch in ipairs(patches) do
			local edits = patch.source and patch.source[path]
			if edits and active(patch) then
				local new, ok = text, true
				for _, e in ipairs(edits) do
					local at = new:find(e.find, 1, true)
					if not at or new:find(e.find, at + 1, true) then
						ok = false
						patch.broken = "Path of Building's code changed (" .. path .. ")"
						break
					end
					new = new:sub(1, at - 1) .. e.replace .. new:sub(at + #e.find)
				end
				if ok then
					text = new
					patch.edited = true
				end
			end
		end
		local chunk = assert(loadstring(text, "@" .. path))
		return chunk(module)
	end
end
local function preload_patched_modules()
	local modules = {}
	for _, patch in ipairs(patches) do
		for path in pairs(patch.source or {}) do
			modules[(path:gsub("%.lua$", ""):gsub("/", "."))] = true
		end
	end
	for module in pairs(modules) do
		package.preload[module] = patched_module(module)
	end
end
-- Mods every build gets from the patches (with the Configuration's).
local function patch_ConfigTab(class)
	local build_mod_list = class.BuildModList
	class.BuildModList = function(self, ...)
		local r = { build_mod_list(self, ...) }
		for _, patch in ipairs(patches) do
			if patch.base and active(patch) then
				for _, m in ipairs(patch.base()) do
					m.source = "Config"
					m.poe2Patch = patch.name
					self.modList:AddMod(m)
				end
			end
		end
		return unpack(r)
	end
end

-- Uniques whose granted skill reserves no Spirit, though the gem's own
-- would: PoB 0.28 knows it only of sceptres and amulets, and took 30 more
-- Spirit for Cospri's Will than the game does. Read from GGG's own answers
-- for characters wearing them (poe.ninja's character pages, 2026-12-25): a
-- gem's skill lists "Reservation", these uniques' never do. A list, not a
-- rule, because it isn't so for all: The Thaumic Draw's Archmage lists 100.
-- Supports socketed in the skill still reserve theirs, as PoB counts them.
local RESERVE_NOTHING = {
	["Cospri's Will"] = true,
	["The Coming Calamity"] = true,
	["Sands of Silk"] = true,
	["Powertread"] = true,
}
local function patch_Item(class)
	local raw = class.BuildModList
	function class:BuildModList(...)
		local r = raw(self, ...)
		if RESERVE_NOTHING[self.title or ""] then
			for _, skill in ipairs(self.grantedSkills or {}) do skill.noReservation = true end
		end
		return r
	end
end

-- A saved tree put back leaves the saved copy as it was. PoB hands the
-- copy's own table of picks (attributes, and the "one of two" passives: a
-- quest's reward, an ascendancy's) to the tree it restores, and its next
-- restore empties the table it finds there (ResetNodes). PoB itself puts
-- each copy back once; the optimizer puts one back again and again, and
-- from the second time on the build had lost those picks: resistances,
-- energy shield, a charm slot. On Ches's build (2026-12-24) that read as
-- mana running out sooner, so the long search refused the build's own
-- tree and never searched whole trees at all. Only the table is the
-- copy's own: the picks in it are never changed, just swapped for others.
local function patch_PassiveSpec(class)
	local restore = class.RestoreUndoState
	class.RestoreUndoState = function(self, state, ...)
		local own = setmetatable({ hashOverrides = {} }, { __index = state })
		for id, pick in pairs(state.hashOverrides or {}) do own.hashOverrides[id] = pick end
		return restore(self, own, ...)
	end
end

function LoadModule(name, ...)
	if not name:match("%.lua") then name = name .. ".lua" end
	local func, err = loadfile(name)
	if not func then error("LoadModule() error loading '" .. name .. "': " .. err) end
	local r = { func(...) }
	-- The patches go on as PoB's parser and Configuration tab load.
	if name == "Modules/ModTools.lua" and modLib and modLib.parseMod then
		load_patches()
		modLib.parseMod = patched_parser(modLib.parseMod)
		preload_patched_modules()
	elseif name == "Classes/ConfigTab.lua" and common.classes.ConfigTab then
		patch_ConfigTab(common.classes.ConfigTab)
	elseif name == "Classes/Item.lua" and common.classes.Item then
		patch_Item(common.classes.Item)
	elseif name == "Classes/PassiveSpec.lua" and common.classes.PassiveSpec then
		patch_PassiveSpec(common.classes.PassiveSpec)
	elseif name == "Data/SkillStatMap.lua" and type(r[1]) == "function" then
		load_patches()
		r[1] = patch_stat_map(r[1])
	end
	return unpack(r)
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
	-- PoB run from a copy of its source sees a repository's manifest and
	-- turns on its developer mode, which keeps its settings beside itself
	-- and saves builds by itself. Never here: off before its main module.
	if name == "Modules/Main" and launch then
		launch.devMode = false
	end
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
	if name == "ffi" or name == "socket" or name:match("^socket%.") then
		error("poe2-pricer: module " .. name .. " is refused")
	end
	local loaded = package.loaded[name]
	local r = l_require(name)
	-- PoB's Configuration options, once: the patches' among them.
	if name == "Modules.ConfigOptions" and not loaded and type(r) == "table" then
		add_config_options(r)
	end
	return r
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
-- PoB's error prompt as one line: "Error:" and the key help dropped.
local function prompt_text(msg)
	local text = StripEscapes(msg)
	text = text:gsub("^%s*Error:%s*", "")
	text = text:gsub("%s*Press Enter.*$", "")
	text = text:gsub("%s*\n%s*", " ")
	return text
end

-- PoB's own error first: it says why better than anything after it.
-- (These start-up replies are prefixed "Path of Building didn't start" by
-- the program.)
if __mainObject__.promptMsg then
	reply({ ok = false, error = prompt_text(__mainObject__.promptMsg) })
	return
end
local userPath = __mainObject__.main and __mainObject__.main.userPath
if not userPath then
	reply({ ok = false, error = "no main module" })
	return
end
-- PoB keeps its settings and builds in our folder, or it doesn't run (a
-- portable or dev install would use its own folder, or a drive's root).
if not inside(userPath .. "x") then
	reply({ ok = false, error = "this PoB (portable or dev) can't be used: it keeps its settings beside itself" })
	return
end

local function build()
	return __mainObject__.main.modes["BUILD"]
end

-- The stat a build's damage is told by, and its value, from an output.
-- A skill with no DPS (Viper Strike) is told by its Combined Total Damage,
-- which counts the poison and bleeding its hits leave, before the hit alone.
local DPS_STATS = { "FullDPS", "CombinedDPS", "TotalDPS", "TotalDotDPS", "TotalDot", "CombinedAvg", "AverageDamage" }
-- An attack PoB shows by its average hit (Viper Strike: "showAverage"),
-- told per second instead: its hit DPS (TotalDPS, which counts attack speed)
-- plus its damage over time (TotalDotDPS: poison, bleeding, ignite, as PoB
-- sums them for a skill shown as DPS), with an impale's per-hit damage at
-- its hit rate, under the same culling and reservation multipliers PoB puts
-- on CombinedDPS. Ches chose this (2026-12-18): told per hit (CombinedAvg),
-- attack speed counted for nothing, so Rapid Attacks II read +3.9% on
-- Viper Strike though its hit DPS rose 18.5%, and the optimizer swapped it
-- out. Not a stat PoB writes: read through stat_value.
local ATTACK_DPS = "AttackDPS"

local function attack_dps(out)
	local total = tonumber(out.TotalDPS)
	if not total or total <= 0 then return nil end
	-- A change can make PoB show the skill by DPS after all (a support that
	-- puts it on a cooldown: Expanse). PoB's CombinedAvg is then its
	-- TotalDPS (CalcOffence: "CombinedAvg = baseDPS", added to only for a
	-- skill shown by its average), and CombinedDPS is already per second,
	-- with its DoTs: take it as it is. (Scaled as below, it read 4,049
	-- for Expanse's 8-second cooldown.)
	local combined_avg = tonumber(out.CombinedAvg)
	if combined_avg and math.abs(combined_avg - total) <= 1e-9 * math.max(1, total) then
		return tonumber(out.CombinedDPS)
	end
	local dps = total + (tonumber(out.TotalDotDPS) or 0)
	local impale = tonumber(out.ImpaleDPS)
	local speed = tonumber(out.HitSpeed) or tonumber(out.Speed)
	if impale and impale > 0 and speed then dps = dps + impale * speed end
	-- PoB's CombinedDPS for such a skill is AverageDamage times the culling
	-- and reservation multipliers: the same multiplier, kept.
	local avg, combined = tonumber(out.AverageDamage), tonumber(out.CombinedDPS)
	if avg and avg > 0 and combined and combined > 0 then dps = dps * combined / avg end
	return dps
end

-- A headline stat's value in an output: PoB's own, or ATTACK_DPS worked
-- out. Every reader of a `base_stat` goes through it.
local function stat_value(out, stat)
	if not out or not stat then return nil end
	if stat == ATTACK_DPS then return attack_dps(out) end
	return out[stat]
end

-- Whether PoB's main skill is an attack: by its skill types (an active
-- skill's own flags live on its stat set in PoB 0.26, not on the skill).
local function main_is_attack(b)
	local ok, attack = pcall(function()
		return b.calcsTab.mainEnv.player.mainSkill.skillTypes[SkillType.Attack]
	end)
	return ok and attack and true or false
end

-- Whether the main skill's group is one PoB adds up in Full DPS (the
-- Skills tab's "Include in Full DPS").
local function main_in_full_dps(b)
	local ok, inc = pcall(function()
		return b.skillsTab.socketGroupList[b.mainSocketGroup].includeInFullDPS
	end)
	return ok and inc and true or false
end

-- The damage number a window tells changes by, and PoB's name for it.
-- With `b`, Full DPS counts only while the main skill (the one the window
-- is about) is part of it: Full DPS adds up the groups ticked "Include in
-- Full DPS", and once another skill is ticked but this one isn't, Full DPS
-- is that other skill's damage. The build-math audit found the Support gems
-- window then showing +0% for every one of Viper Strike's 288 gems, told
-- by Viper's Bite's Full DPS. Every caller has the window's skill picked
-- as PoB's main skill before asking.
local function headline(output, minion, b)
	local out = output
	if minion then out = output.Minion end
	if not out then return nil end
	local skip_full = b ~= nil and not main_in_full_dps(b)
	for _, stat in ipairs(DPS_STATS) do
		local v = out[stat]
		if skip_full and stat == "FullDPS" then
			v = nil
		end
		if type(v) == "number" and v > 0 then
			-- A skill PoB shows average damage for (Viper Strike) has its
			-- hit's average as CombinedDPS; CombinedAvg adds the poison and
			-- bleeding to it.
			local avg, combined = out.AverageDamage, out.CombinedAvg
			if stat == "CombinedDPS" and type(avg) == "number" and type(combined) == "number"
				and math.abs(v - avg) <= 1e-9 * math.max(1, avg) and combined > v then
				-- An attack: per second (see ATTACK_DPS), when PoB has a
				-- hit DPS for it. Anything else (a triggered spell...)
				-- keeps its average, as PoB shows it.
				local per_second = b and main_is_attack(b) and attack_dps(out)
				if per_second and per_second > 0 then
					return ATTACK_DPS, per_second
				end
				return "CombinedAvg", combined
			end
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

-- The skills the build can be told by, as PoB's sidebar lists them: each
-- enabled socket group's active skills, by group and place in it.
-- The skills of the groups in another weapon set than the one PoB last
-- worked the build out in (a trap in weapon set 2, its Shrapnel Trap and a Poison Trap
-- socketed for it), each found once per group as it stands: PoB fills a
-- group's displaySkillList only for the weapon set it works out (CalcSetup
-- builds the list for groups with usingSkillSet == env.weaponSet), and it
-- works out the set of the main skill's group. So such a group's skills
-- are seen by making it the main group for a moment. Kept by group (its
-- gems and the item in its slot), as every answer lists the skills and a
-- rebuild for each would slow every request down.
local other_set_names = setmetatable({}, { __mode = "k" })

local function group_key(b, group)
	local parts = { tostring(group.slot or ""), tostring(group.source or "") }
	for _, gem in ipairs(group.gemList or {}) do
		parts[#parts + 1] = tostring(gem.skillId or gem.nameSpec) .. ":" .. tostring(gem.enabled)
	end
	local slot = group.slot and b.itemsTab.slots[group.slot]
	parts[#parts + 1] = tostring(slot and slot.selItemId or "")
	return table.concat(parts, "|")
end

local function display_name(calcs, active)
	local ok, name = pcall(calcs.getActiveSkillDisplayName, active)
	if not ok or type(name) ~= "string" then
		ok, name = pcall(function() return active.activeEffect.grantedEffect.name end)
	end
	if ok and type(name) == "string" and name ~= "" then return StripEscapes(name) end
end

local function skill_list(b)
	local list = setmetatable({}, { __jsontype = "array" })
	local calcs = b.calcsTab.calcs
	local in_use = tonumber(b.itemsTab.activeItemSet and b.itemsTab.activeItemSet.weaponSet) or 1
	-- The set the lists were filled for: the main skill's, which isn't
	-- always the one in use. With a main skill on set 2 only and set 1 in
	-- use, it is set 1's groups that are left without a list. Those were
	-- taken to have no skills until 2026-12-23 (only groups outside the
	-- set in use were looked up), so once a friend of Ches ticked Set 1 on
	-- their Cyclone, with Engage on set 2 as the build's main skill, it
	-- was gone from every list of skills. The helper's first load hid it
	-- (every list came filled); each load after, as every import makes
	-- one, showed it.
	local env = b.calcsTab.mainEnv
	local worked_out = tonumber(env and env.weaponSet) or in_use
	local main_was, looked = b.mainSocketGroup, false
	for g, group in ipairs(b.skillsTab.socketGroupList or {}) do
		-- A group turned off in PoB isn't one the character uses.
		if group.enabled ~= false then
			local set = b.skillsTab:GetSocketGroupWeaponSet(group)
			local skills = group.displaySkillList or {}
			if set ~= worked_out and #skills == 0 then
				local key = group_key(b, group)
				local kept = other_set_names[group]
				if not kept or kept.key ~= key then
					b.mainSocketGroup = g
					b.buildFlag = true
					runCallback("OnFrame")
					looked = true
					local names = {}
					for a, active in ipairs(group.displaySkillList or {}) do
						names[a] = display_name(calcs, active) or false
					end
					kept = { key = key, names = names }
					other_set_names[group] = kept
				end
				for a, name in ipairs(kept.names) do
					if name then
						list[#list + 1] = { name = name, group = g, active = a,
							weapon_set = set ~= in_use and set or nil }
					end
				end
			else
				for a, active in ipairs(skills) do
					local name = display_name(calcs, active)
					if name then
						list[#list + 1] = { name = name, group = g, active = a,
							weapon_set = set ~= in_use and set or nil }
					end
				end
			end
		end
	end
	if looked then
		b.mainSocketGroup = main_was
		b.buildFlag = true
		runCallback("OnFrame")
	end
	return list
end

-- The main skill PoB has picked: its group and place in the group.
local function main_of(b)
	local g = tonumber(b.mainSocketGroup) or 1
	local group = (b.skillsTab.socketGroupList or {})[g]
	return { group = g, active = group and tonumber(group.mainActiveSkill) or 1 }
end

-- The build's own main skill, as it was loaded (or imported): what a
-- comparison with no skill named goes back to.
local own_main = nil

-- The edits made since the build was loaded (see ops.edit): one undo list
-- across PoB's tabs, and whether the build has edits not yet saved.
local history = { undo = {}, redo = {}, unsaved = false }

local function reset_history()
	history.undo, history.redo, history.unsaved = {}, {}, false
end

local function edit_state()
	return { undo = #history.undo, redo = #history.redo, unsaved = history.unsaved }
end

-- Makes `want` ({group, active}) the main skill and works the build out
-- again, if it isn't already.
local function pick_main(b, want)
	local groups = b.skillsTab.socketGroupList or {}
	local group = want and groups[tonumber(want.group) or 0]
	if not group then return end
	local now = main_of(b)
	local active = tonumber(want.active) or 1
	if now.group == want.group and now.active == active then return end
	b.mainSocketGroup = want.group
	group.mainActiveSkill = active
	b.buildFlag = true
	runCallback("OnFrame")
end

-- The build's facts beside a comparison or a load: its main skill and the
-- numbers PoB has for it.
-- The main skill's minion choices, as PoB's sidebar offers them under the
-- skill: which minion (a list for skills that have one) and which of its
-- skills; nil for a skill without minions (or one that takes item sets).
local function main_active(b)
	local group = (b.skillsTab.socketGroupList or {})[b.mainSocketGroup or 0]
	local skill = group and group.displaySkillList and group.displaySkillList[group.mainActiveSkill or 1]
	return skill, skill and skill.activeEffect and skill.activeEffect.srcInstance
end
local function minion_choices(b)
	local ok, choices = pcall(function()
		local skill, src = main_active(b)
		if not skill or not src then return nil end
		local effect = skill.activeEffect
		local list = skill.minionList or effect.grantedEffect.minionList
		if not list or not list[1] or effect.grantedEffect.minionHasItemSet then return nil end
		local minions = setmetatable({}, { __jsontype = "array" })
		for _, id in ipairs(list) do
			local m = (b.data or data).minions[id]
			if m then minions[#minions + 1] = { id = id, label = m.name } end
		end
		local skills = setmetatable({}, { __jsontype = "array" })
		for _, ms in ipairs(skill.minion and skill.minion.activeSkillList or {}) do
			skills[#skills + 1] = ms.activeEffect.grantedEffect.name
		end
		return {
			minions = minions,
			minion = src.skillMinion or (minions[1] and minions[1].id),
			skills = skills,
			skill = src.skillMinionSkill or 1,
		}
	end)
	return ok and choices or nil
end

local function build_facts(b, into)
	local base = b.calcsTab.mainOutput
	local minion = is_minion(b)
	local stat, value = headline(base, minion, b)
	into.skill = main_skill_name(b)
	into.minion = minion
	into.dps_stat = stat
	into.dps = value
	into.life = base.Life
	into.energy_shield = base.EnergyShield
	into.ehp = base.TotalEHP
	into.skills = skill_list(b)
	into.main = main_of(b)
	into.minions = minion_choices(b)
	return into
end

local ops = {}

function ops.load(req)
	-- The build's text comes in the request (read by the app: LuaJIT opens
	-- paths in the ANSI code page, which can't name every folder); a path
	-- alone is read here.
	local xml = req.xml
	-- A new, empty build (a character's first, for an import to fill).
	if req.new then
		xml = nil
	elseif not xml then
		local f, err = raw_open(req.path, "r")
		if not f then error("can't read " .. tostring(req.path) .. ": " .. tostring(err), 0) end
		xml = f:read("*a")
		f:close()
	end
	-- An earlier error's prompt stays until a key dismisses it, and none
	-- ever will here: clear it, or every load after would fail with it.
	__mainObject__.promptMsg = nil
	__mainObject__.promptFunc = nil
	-- This build's (patches/unknown_gems.lua), before its first
	-- calculation; a new build has none, and never the last one's.
	POE2_PRICER_UNKNOWN_NEEDS = req.unknown_needs
	__mainObject__.main:SetMode("BUILD", false, req.name or (req.new and "Unnamed build") or "", xml)
	runCallback("OnFrame")
	if __mainObject__.promptMsg then
		error(prompt_text(__mainObject__.promptMsg), 0)
	end
	local b = build()
	own_main = main_of(b)
	reset_history()
	-- A plan kept from before: not saved, though nothing is to undo.
	if req.planned then history.unsaved = true end
	return build_facts(b, { ok = true, edits = edit_state() })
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

-- PoB's comparison lines between two outputs, as its tooltips show them.
local function compare_lines(b, base, output)
	local tip = recorder()
	b:AddStatComparesToTooltip(tip, base, output, "")
	local lines = setmetatable({}, { __jsontype = "array" })
	for _, line in ipairs(tip.lines) do
		local good = line:sub(1, #colorCodes.POSITIVE) == colorCodes.POSITIVE
		local text = StripEscapes(line):gsub("^%s+", "")
		if text ~= "" and text ~= "Player:" and text ~= "Minion:" then
			lines[#lines + 1] = { text = text, good = good }
		end
	end
	return lines
end

-- PoB's own tooltip for a gem (Classes/GemTooltip, as its Skills tab
-- and gem lists show it): its lines with PoB's colour codes, "" for a
-- separator, one gap between parts. The optimizer's change list shows it
-- when a gem's row is hovered (Ches, 2026-12-19: "hovering over a support
-- gem in the change list should show its item text"). PoB's key hints
-- (build planner notes) aren't the app's, so they're left out. Nil when
-- PoB can't draw it (a gem without its data): the row keeps its name.
local function gem_tip_lines(b, gem)
	if not (gem and gem.gemData and gem.gemData.grantedEffect) then return nil end
	local tip = setmetatable({ lines = {} }, {
		-- Any other tooltip method PoB calls (its icon, a note): nothing.
		__index = function(_, k)
			if type(k) == "string" and k:match("^%u") then return function() end end
		end,
	})
	function tip:AddLine(_, text) self.lines[#self.lines + 1] = tostring(text) end
	function tip:AddSeparator() self.lines[#self.lines + 1] = "" end
	local ok = pcall(function()
		LoadModule("Classes/GemTooltip").AddGemTooltip(tip, b, gem, {})
	end)
	if not ok then return nil end
	local lines = setmetatable({}, { __jsontype = "array" })
	for _, line in ipairs(tip.lines) do
		-- PoB indents the name and type past its gem icon: not here.
		local plain = StripEscapes(line):match("^%s*(.-)%s*$")
		if plain:match("Right%-Click") or plain:match("^Tip: ") then
		elseif plain == "" then
			if #lines > 0 and lines[#lines] ~= "" then lines[#lines + 1] = "" end
		else
			lines[#lines + 1] = (line:gsub("^(%^x%x%x%x%x%x%x)%s+", "%1"):gsub("^(%^%d)%s+", "%1"):gsub("^%s+", ""))
		end
	end
	while lines[#lines] == "" do lines[#lines] = nil end
	return #lines > 0 and lines or nil
end

-- An item from its text. PoB 0.25 builds objects as new("Item"):Item(raw)
-- and refuses the older new("Item", raw), which earlier versions need.
local function new_item(raw)
	local ok, item = pcall(new, "Item", raw)
	if ok then
		return item
	end
	if tostring(item):find("Extra argument passed to new", 1, true) then
		return new("Item"):Item(raw)
	end
	error(item, 0)
end

-- The weapon set in use: a number in PoB 0.25 (1.0 added a third), a flag
-- for the second before.
local function weapon_set(itemSet)
	return tonumber(itemSet.weaponSet) or (itemSet.useSecondWeaponSet and 2 or 1)
end

function ops.compare(req)
	local b = build()
	pick_main(b, type(req.main) == "table" and req.main or own_main)
	local itemsTab = b.itemsTab
	local item = new_item(req.item)
	if not item.base then
		error("Path of Building couldn't read the item", 0)
	end
	-- At its own quality: PoB's NormaliseQuality (what its paste does)
	-- raises an item without a Unique ID, which copied text never has, to
	-- the default quality, so a worn 0% weapon read as an upgrade over
	-- itself. Only a missing quality is made 0, as that function does.
	if item.base and item.base.quality and not item.quality then
		item.quality = 0
	end
	item:BuildModList()
	itemsTab:UpdateSockets()
	local calcFunc, calcBase = b.calcsTab:GetMiscCalculator()
	local minion = is_minion(b)
	local base_stat, base_dps = headline(calcBase, minion, b)
	local slots = setmetatable({}, { __jsontype = "array" })
	for slotName, slot in pairs(itemsTab.slots) do
		local active = not slot.weaponSet
			or slot.weaponSet == weapon_set(itemsTab.activeItemSet)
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
			-- The same stat as before, even if it fell to nothing.
			local after = output
			if minion then after = output.Minion end
			local new_dps = base_stat and after and stat_value(after, base_stat) or nil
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
	return build_facts(b, { ok = true, slots = slots })
end

-- How many weapon sets the build has (PoB 0.27's third comes with a
-- passive), for the import below and the Trader's picker.
local function weapon_set_count(b)
	local itemsTab = b.itemsTab
	if itemsTab.GetWeaponSetCount then
		local ok, n = pcall(itemsTab.GetWeaponSetCount, itemsTab, b.calcsTab.mainEnv and b.calcsTab.mainEnv.modDB)
		if ok and tonumber(n) then return tonumber(n) end
	end
	return 2
end

-- The weapon sets PoB itself took from skills because the set's weapon
-- can't use them, and giving them back.
--
-- GGG's character data doesn't say which weapon set a skill is used in, so
-- PoB starts each one ticked for every set and unticks those whose weapon
-- doesn't fit (SkillsTab:ApplySocketGroupWeaponSetValidity). It never
-- ticks one again: "valid sets keep their state", and its import puts the
-- old ticks back on the new groups. So one import while a set held the
-- wrong weapon, or none, left the skill off that set for good, and
-- everything here worked the skill out with the other set's weapon (Ches,
-- 2026-12-23: a Duelist's Cyclone, used on set 1, on set 2 only).
--
-- PoB doesn't keep why a set is unticked. It is taken as PoB's doing when
-- the set's weapon, before the import, can't use the skill; unticked with
-- a weapon that fits is the user's choice, and is left alone. (A set the
-- user unticked that later held a wrong weapon is given back too: the two
-- can't be told apart, and a skill on both sets is PoB's own default.)
--
-- Groups are told by their skill's name, in order: the import makes new
-- ones, and their support gems may have changed.
local function skill_key(b, group)
	-- A weapon's own skill is on that weapon's set, always.
	if b.skillsTab:IsSocketGroupWeaponSetLocked(group) then return nil end
	for _, gem in ipairs(group.gemList or {}) do
		local effect = gem.gemData and gem.gemData.grantedEffect or gem.grantedEffect
		if not (effect and effect.support) and gem.nameSpec and gem.nameSpec ~= "" then
			return gem.nameSpec
		end
	end
end

-- Why a group's weapon sets can't be chosen, as PoB's Skills tab greys its
-- boxes out: "weapon" (the skill comes with a weapon, so it's on that
-- weapon's set), "spirit" (it reserves Spirit in every set, so it's on in
-- all), or nil when they can. PoB notes the second (`forcedBoth`) while it
-- works the build out. An older PoB without these rules greys out none.
local function sets_fixed(b, group)
	local tab = b.skillsTab
	if tab.IsSocketGroupWeaponSetLocked and tab:IsSocketGroupWeaponSetLocked(group) then return "weapon" end
	if group.forcedBoth then return "spirit" end
end

-- By skill name, one table per group of it: the sets PoB unticked, and in
-- `chosen` the ones the user did (their weapon fits).
local function sets_pob_unticked(b)
	local taken = {}
	local tab = b.skillsTab
	-- PoB before weapon sets were checked against the skill: it unticks
	-- nothing.
	if not tab.IsSocketGroupWeaponSetValid or not tab.IsSocketGroupWeaponSetLocked then return taken end
	for _, group in ipairs(tab.socketGroupList or {}) do
		local key = skill_key(b, group)
		if key then
			local sets = { chosen = {} }
			for set = 1, weapon_set_count(b) do
				if group["set" .. set] == false then
					local list = tab:IsSocketGroupWeaponSetValid(group, set) and sets.chosen or sets
					list[#list + 1] = set
				end
			end
			taken[key] = taken[key] or {}
			table.insert(taken[key], sets)
		end
	end
	return taken
end

-- After the import: each of those sets ticked again where its weapon now
-- fits; and the sets the user unticked taken off again where PoB forgot
-- them. PoB knows a group by all its gems, so one support changed in the
-- game makes it a new group to PoB, on every set, and the choice made in
-- the Skills window would be gone at the next import. Only a group on
-- every set is touched (PoB carried the ticks of any other over), and one
-- set the skill can be used in is always left.
local function give_sets_back(b, taken)
	if not next(taken) then return end
	local tab = b.skillsTab
	for _, group in ipairs(tab.socketGroupList or {}) do
		local key = skill_key(b, group)
		local sets = key and taken[key] and table.remove(taken[key], 1)
		for _, set in ipairs(sets or {}) do
			if group["set" .. set] == false and tab:IsSocketGroupWeaponSetValid(group, set) then
				group["set" .. set] = true
				b.buildFlag = true
			end
		end
		local chosen = sets and sets.chosen or {}
		if #chosen > 0 and tab:IsSocketGroupInAllWeaponSets(group) and not group.forcedBoth then
			local off = {}
			for _, set in ipairs(chosen) do off[set] = true end
			local left = false
			for set = 1, weapon_set_count(b) do
				left = left or not off[set] and tab:IsSocketGroupWeaponSetValid(group, set)
			end
			if left then
				for set in pairs(off) do group["set" .. set] = false end
				b.buildFlag = true
			end
		end
	end
end

-- An item GGG sends, put on by PoB's import. A Prospero's Coin (the
-- Assassin's Prospero's Blade lets two be worn) comes as inventory
-- "AssassinCoins", slot 1 or 2 by its `x` (0, or left out, and 1). PoB
-- (0.28.1) looks for "AssassinCoin1" and "AssassinCoin2", which GGG never
-- sends, and an item it finds no slot for is dropped without a word: both
-- slots stayed empty after every import (Ches, 2026-12-24). The slot is
-- named to PoB here, rather than the item's inventory renamed, so this
-- goes on working when PoB learns GGG's name, whatever it does then with
-- its own two.
local function import_coins(tab)
	-- The class's own method, called through the instance for this import.
	local raw = tab.ImportItem
	tab.ImportItem = function(self, item, slot)
		if not slot and item.inventoryId == "AssassinCoins" then
			slot = "Prospero's Coin " .. (tonumber(item.x) or 0) + 1
		end
		return raw(self, item, slot)
	end
	-- Taken off again after the import: a second one would wrap the first.
	return function() tab.ImportItem = nil end
end

-- A skill an item grants, joined with the same skill as GGG lists it.
--
-- GGG's answer has an item's granted skill twice: on the item ("Grants
-- Skill: Level 16 Withering Presence", Cospri's Will) and among the
-- character's skills, with the supports socketed in it. PoB makes a group
-- of each and joins them only for skills no gem gives (its `fromItem`),
-- so one a gem gives too stayed in the build twice: the aura counted
-- twice and reserved Spirit twice (Ches, 2026-12-25: -57 of 100 Spirit
-- left, which the game never allows).
--
-- The list's group is the one kept (it has the supports): given the item
-- as its source, PoB takes it for the item's from then on, also when the
-- saved build is loaded. The character may have the gem as well, so the
-- level must be the item's (`sourceLevel`: PoB lowers the group's own for
-- attributes the character lacks), and of two that fit, the one GGG lists
-- with no Reservation is the item's: a gem's own line has it.
local function join_granted_skills(b, char)
	local list = b.skillsTab.socketGroupList or {}
	-- The skills GGG lists with a Reservation (a gem's), by name, level and
	-- supports: the gem and the item's skill can be of one level.
	local reserving = {}
	for _, skill in pairs(char.skills or {}) do
		local level, reserves
		for _, p in pairs(skill.properties or {}) do
			local value = type(p.values) == "table" and p.values[1] and tostring(p.values[1][1]) or ""
			if p.name == "Level" then level = value:match("%d+") end
			-- With "+1 to Level of..." the gem's own level is a line after.
			level = value:match("^(%d+) Levels? from Gem") or level
			if p.name == "Reservation" then reserves = true end
		end
		if reserves then
			local key = { tostring(skill.typeLine), tostring(level) }
			for _, support in ipairs(skill.socketedItems or {}) do key[#key + 1] = tostring(support.typeLine) end
			reserving[table.concat(key, "|"):lower()] = true
		end
	end
	local function lead(group) return group.gemList and group.gemList[1] end
	local function is_reserving(group)
		local key = {}
		for i, gem in ipairs(group.gemList) do
			key[#key + 1] = tostring(gem.nameSpec)
			if i == 1 then key[#key + 1] = tostring(gem.level) end
		end
		return reserving[table.concat(key, "|"):lower()]
	end
	for i = #list, 1, -1 do
		local granted = list[i]
		local gem = lead(granted)
		-- An item's own group, still with nothing in it but the skill.
		if gem and #granted.gemList == 1 and tostring(granted.source or ""):match("^Item:") then
			local found, found_reserves
			for _, group in ipairs(list) do
				local other = lead(group)
				if group ~= granted and not group.source and other
					and other.skillId == gem.skillId and other.level == (gem.sourceLevel or gem.level) then
					local reserves = is_reserving(group)
					if not found or found_reserves and not reserves then
						found, found_reserves = group, reserves
					end
				end
			end
			if found then
				found.source, found.slot = granted.source, granted.slot
				-- The main skill is kept by its place in the list.
				local main = list[tonumber(b.mainSocketGroup) or 0]
				if main == granted then main = found end
				table.remove(list, i)
				for at, group in ipairs(list) do
					if group == main then b.mainSocketGroup = at end
				end
				if b.skillsTab.displayGroup == granted then b.skillsTab.displayGroup = nil end
				b.buildFlag = true
			end
		end
	end
end

-- PoB's Import tab, as its two buttons do it with their default ticks:
-- items and skills (the old ones cleared, the weapon swap kept), then the
-- passive tree and jewels when asked.
function ops.import(req)
	local b = build()
	-- The build's own main skill back (a comparison may have picked
	-- another): the build saved keeps the user's choice.
	pick_main(b, own_main)
	local char = req.character
	if type(char) ~= "table" or type(char.equipment) ~= "table" then
		error("no character to import", 0)
	end
	local tab = b.importTab
	local controls = tab.controls
	local function tick(name, state)
		if controls[name] then controls[name].state = state end
	end
	tick("charImportItemsClearItems", true)
	tick("charImportItemsClearSkills", true)
	tick("charImportItemsIgnoreWeaponSwap", false)
	tick("charImportTreeClearJewels", true)
	__mainObject__.promptMsg = nil
	-- The import may open a message (unrecognised gems): kept to report.
	local messages = setmetatable({}, { __jsontype = "array" })
	-- The gems it names, a line each after the first. Kept apart from the
	-- message (one line there): the app needs to know whose sockets are
	-- full with a gem that isn't in the build. PoB tells it nowhere else.
	local skipped = setmetatable({}, { __jsontype = "array" })
	local main = __mainObject__.main
	local raw_popup = main.OpenMessagePopup
	main.OpenMessagePopup = function(_, title, text)
		for name in StripEscapes(tostring(text)):gmatch("\n([^\n]+)") do
			skipped[#skipped + 1] = name
		end
		messages[#messages + 1] = StripEscapes(tostring(title) .. ": " .. tostring(text)):gsub("\n", " ")
	end
	-- PoB's import of the passive tree sets "Elemental Resistance penalty"
	-- from its guess at the character's act (EstimatePlayerProgress, by the
	-- points spent), and the app imports the character again every few
	-- minutes (pob_import_minutes): each import put that guess over the
	-- penalty the user had picked in the Configuration window (Ches, 2026-12-20: Act 4 set "multiple times
	-- now and it says endgame again"; at level 48 PoB guessed Endgame). A
	-- build that has a penalty keeps it; a new build (none yet) takes
	-- PoB's guess, as PoB's own import would.
	local config = b.configTab
	local config_input = config.configSets[config.activeConfigSetId].input
	local penalty = config_input.resistancePenalty
	local coins_done = import_coins(tab)
	local ok, err = pcall(function()
		-- Read on the gear the ticks were made with, before it goes.
		local taken = sets_pob_unticked(b)
		if req.tree and type(char.passives) == "table" then
			char.jewels = char.jewels or {}
			tab:ImportPassiveTreeAndJewels(char)
		end
		char.skills = char.skills or {}
		tab:ImportItemsAndSkills(char)
		join_granted_skills(b, char)
		give_sets_back(b, taken)
	end)
	main.OpenMessagePopup = raw_popup
	coins_done()
	if not ok then error(err, 0) end
	if penalty ~= nil and config_input.resistancePenalty ~= penalty then
		config_input.resistancePenalty = penalty
		local control = config.varControls and config.varControls.resistancePenalty
		if control and control.SelByValue then pcall(control.SelByValue, control, penalty, "val") end
		config:BuildModList()
		b.buildFlag = true
	end
	tab.lastCharacterHash = common.sha1(char.name)
	if char.league then tab.lastLeague = char.league end
	tab.lastRealm = "PoE2"
	runCallback("OnFrame")
	if __mainObject__.promptMsg then
		error(prompt_text(__mainObject__.promptMsg), 0)
	end
	local xml = b:SaveDB("import")
	if not xml then error("Path of Building couldn't write the build", 0) end
	own_main = main_of(b)
	-- The app writes this text: what's in memory is what's saved.
	reset_history()
	return build_facts(b, {
		ok = true,
		xml = xml,
		status = StripEscapes(type(tab.charImportStatus) == "string" and tab.charImportStatus or ""),
		messages = messages,
		skipped = skipped,
	})
end

-- The Trader: PoB's own "Trade for these items" screen, without its
-- window. PoB's TradeQueryGenerator makes each slot's weighted search (its
-- weights from PoB's calculations, one mod at a time); the app sends it to
-- the trade site and asks back how each listing would change the build.

-- The slots PoB's Trader lists, in its order.
local TRADER_SLOTS = { "Weapon 1", "Weapon 2", "Weapon 1 Swap", "Weapon 2 Swap", "Weapon 1 Set 3", "Weapon 2 Set 3",
	"Helmet", "Body Armour", "Gloves", "Boots", "Amulet", "Ring 1", "Ring 2", "Ring 3", "Belt",
	"Charm 1", "Charm 2", "Charm 3", "Flask 1", "Flask 2" }
-- The trade site's listing statuses, as the generator numbers them.
local TRADE_TYPES = { "securable", "available", "onlineleague", "online", "any" }
-- The same, as a set (the optimizer buys rares only for these).
local TRADER_SLOT_SET = {}
for _, name in ipairs(TRADER_SLOTS) do TRADER_SLOT_SET[name] = true end

-- The jewels a search can be for, as SearchOptions' JewelKind names them:
-- PoB's two "Jewel Type"s, and the uniques its Trader lists under "Other
-- trades" because what one adds differs from listing to listing.
local JEWEL_UNIQUES = { "Megalomaniac", "Heart of the Well", "Against the Darkness", "Pale Sovereign's Demand" }

-- An object of a PoB class, as new_item makes an item (0.25's
-- new("X"):X(...), or the older new("X", ...)).
local function new_object(class, ...)
	local ok, obj = pcall(new, class, ...)
	if ok then return obj end
	if tostring(obj):find("Extra argument passed to new", 1, true) then
		local made = new(class)
		return made[class](made, ...)
	end
	error(obj, 0)
end

-- The skill rotation's scorer for CALCULATOR tries (defined before
-- ops.optimize). Declared this early because the Trader's ops below use
-- it too ("Skill rotation DPS" as a search weight): a local declared
-- after them would be a global nil inside them.
local make_rotation_dps


-- The Trader's own stat beside PoB's power stats: the DPS of the build's
-- skill rotation (the Skill rotation window's), played out by the app for
-- each calculation (Ches, 2026-12-21: "give you the option to search by
-- skill rotation dps"). PoB knows nothing of it: the Trader's ops put it
-- in each output PoB's Trader reads (rotation_outputs below), so PoB's
-- own weighting and scoring take it like any of its stats.
local ROTATION_STAT = "RotationDPS"

-- The life a build gets back each second while it attacks nonstop: what
-- regenerates, leech and gains on hit, less what the main skill costs in
-- life and what the build itself burns (Berserk, for one: the rest of the
-- friend's losses, 87 a second at 30 Rage). Ches asked for it on 2026-12-25 ("the optimizer should be able to
-- look for HP regen") over a friend whose helmet has Blood Magic: his
-- Cyclone spent 76 life a second, his leech gave back 73, and EHP, which
-- is only how much a build can take from full, saw nothing wrong.
-- The cost counts because it is life gone all the same: without it a
-- search would call that build's leech a gain.
-- Energy Shield is added in the same way: hits take from both. Its
-- recharge isn't, as any hit stops it. Nor is life recouped: PoB's figure
-- grows with the damage taken, so worse armour would read as better
-- recovery.
local function life_back(output)
	local function of(key) return tonumber(output[key]) or 0 end
	local back = { regen = 0, leech = 0, cost = 0, drain = 0, pool = 0 }
	local function add(pool, regen, net, degen, leech, cost)
		-- No pool to fill: Chaos Inoculation's 1 Life, or no Energy Shield
		-- (PoB still counts leech into it).
		if of(pool) <= 1 then return end
		back.pool = back.pool + of(pool)
		-- PoB's regeneration has one kind of drain taken off already
		-- (Berserk's), and its net another (damage the build does to
		-- itself; only there when it does any). Kept apart here, so the
		-- window can say how much is regenerated and how much is lost.
		back.regen = back.regen + of(regen) + of(degen)
		back.drain = back.drain + of(degen) + of(regen) - (tonumber(output[net]) or of(regen))
		back.leech = back.leech + of(leech)
		back.cost = back.cost + of(cost)
	end
	add("Life", "LifeRegenRecovery", "NetLifeRegen", "LifeDegen", "LifeLeechGainRate", "LifePerSecondCost")
	-- A few skills cost a share of the pool, which PoB keeps apart.
	if of("Life") > 1 then back.cost = back.cost + of("Life") * of("LifePercentPerSecondCost") / 100 end
	back.life_only = back.pool
	add("EnergyShield", "EnergyShieldRegenRecovery", "NetEnergyShieldRegen", "EnergyShieldDegen", "EnergyShieldLeechGainRate", "ESPerSecondCost")
	back.with_es = back.pool > back.life_only
	back.life_only = nil
	back.net = back.regen + back.leech - back.cost - back.drain
	return back
end

-- EHP with the life a build gets back over `seconds` of a fight in it: EHP
-- is what the pool can take before it's empty, so life back is so much
-- more pool. This puts recovery in EHP's own units instead of giving it a
-- weight of its own, and it can start from nothing (a build with no
-- regeneration), where a ratio couldn't.
local function ehp_with_recovery(output, seconds)
	local ehp = tonumber(output.TotalEHP) or ((tonumber(output.Life) or 0) + (tonumber(output.EnergyShield) or 0))
	local back = life_back(output)
	if back.pool <= 0 then return ehp end
	local more = back.net * seconds / back.pool
	-- Losing life: 1 / (1 + the loss), which runs on from the line above
	-- with the same slope but never reaches nothing. A skill can cost
	-- more than the whole pool in that time, and a score of 0 there would
	-- tell none of its fixes apart.
	return ehp * (more >= 0 and 1 + more or 1 / (1 - more))
end

-- The stat PoB's Trader is given for it (as ROTATION_STAT above: no stat of
-- PoB's), with its `seconds` on the weight itself. PoB reads every weight's
-- stat through this one function of its own.
local RECOVERY_STAT = "EHPWithRecovery"
local function teach_recovery_stat()
	local list = data.powerStatList
	if list.poe2_recovery then return end
	list.poe2_recovery = true
	local get = list.GetFromOutput
	function list.GetFromOutput(output, entry, ...)
		if entry.stat == RECOVERY_STAT then return ehp_with_recovery(output, entry.seconds or 0) end
		return get(output, entry, ...)
	end
end

-- The stats a search is told by: PoB's power stats, each with the weight
-- asked ({stat, weight}); PoB's default (Full DPS 1, EHP 0.5) without.
-- The rotation's stat counts only when `rotating` (a rotation was sent):
-- without one the app refuses the search before asking (pob_calc's
-- rotation_for), so it is never quietly dropped for PoB's default here.
local function stat_weights(asked, rotating)
	local list = {}
	for _, want in ipairs(type(asked) == "table" and asked or {}) do
		local weight = tonumber(want.weight) or 0
		if want.stat == ROTATION_STAT and rotating and weight > 0 then
			list[#list + 1] = { label = "Skill rotation DPS", stat = ROTATION_STAT, weightMult = weight }
		end
		if want.stat == RECOVERY_STAT and weight > 0 then
			teach_recovery_stat()
			list[#list + 1] = {
				label = "Effective Hit Pool with recovery", stat = RECOVERY_STAT,
				seconds = tonumber(want.seconds) or 0, weightMult = weight,
			}
		end
		for _, entry in ipairs(data.powerStatList) do
			if entry.stat and entry.stat == want.stat and not entry.ignoreForItems then
				if weight > 0 then
					local s = copyTable(entry, true)
					s.weightMult = weight
					list[#list + 1] = s
				end
				break
			end
		end
	end
	if #list == 0 then
		list = { { label = "Full DPS", stat = "FullDPS", weightMult = 1.0 }, { label = "Effective Hit Pool", stat = "TotalEHP", weightMult = 0.5 } }
	end
	return list
end

local function main_asked(req)
	return type(req.main) == "table" and req.main or own_main
end

local function slot_named(b, name)
	local slot = b.itemsTab.slots[tostring(name)]
	if not slot then error("the build has no slot " .. tostring(name), 0) end
	return slot
end

-- The kinds of jewel a jewel slot takes (nil: not a slot for jewels), as
-- PoB's IsItemValidForSlot and CalcSetup have it. Offered per socket so
-- the app never sends a search whose every listing would be refused.
local function jewel_kinds(b, slot)
	local kinds = setmetatable({ "Base" }, { __jsontype = "array" })
	-- A socket in an item (Tabula Rasa, a "Bejewelled" one): no uniques,
	-- and no passives around it for a Time-Lost jewel to change.
	if slot.parentSlot and slot.slotName:find(" Jewel Socket ", 1, true) then return kinds end
	if not slot.nodeId then return nil end
	local node = b.spec.nodes[slot.nodeId]
	-- A charm socket on the tree takes charms only.
	if not node or node.charmSocket then return nil end
	-- An ascendancy's socket takes basic jewels only; a sinister one no
	-- uniques, and PoB gives a radius jewel in it no radius.
	if node.containJewelSocket or node.sinister then return kinds end
	kinds[2] = "Radius"
	for _, name in ipairs(JEWEL_UNIQUES) do kinds[#kinds + 1] = name end
	return kinds
end

-- The kinds of item a hand can hold, by the trade site's categories: one
-- search looks in one category, so each kind is a search of its own.
-- PoB's base types as they were up to 0.27, except where the site splits
-- one in two: a buckler was a Shield to PoB, a quarterstaff a Staff. PoB
-- 0.28 (2026-12-24) gave each a type of its own ("Buckler",
-- "Quarterstaff") and split the other shields into "Targe", "Tower
-- Shield" and "Crest Shield", which are still one category on the site.
-- The app updates its PoB by itself, and people get there at different
-- times, so the kinds here are the app's own, the same on both: nothing
-- outside this table may compare a base's type with one of these names.
-- PoB's Trader searches only the
-- kind worn, and by its type, so a worn buckler was looked for among the
-- shields, and nobody with a shield was ever shown a focus (Ches,
-- 2026-12-24: "I wonder if I should expand to focus' and other
-- offhands?"). `held` ones are held, not attacked with. In the order the
-- window lists them.
-- (One table rather than locals: this file is near LuaJIT's limit of 200.)
local hands = {
	order = { "Shield", "Buckler", "Focus", "Sceptre", "Quiver", "Dagger", "Claw", "One Hand Sword", "One Hand Axe",
		"One Hand Mace", "Spear", "Flail", "Wand", "Bow", "Crossbow", "Staff", "Quarterstaff", "Two Hand Sword",
		"Two Hand Axe", "Two Hand Mace", "Talisman", "Trap" },
	held = { Shield = true, Buckler = true, Focus = true, Sceptre = true, Quiver = true },
	-- PoB 0.28's shields that are the site's "Shield".
	shields = { ["Targe"] = true, ["Tower Shield"] = true, ["Crest Shield"] = true },
}
-- What lets an off-hand be held that otherwise can't be: the flag a passive
-- gives, and what PoB's IsItemValidForSlot calls it.
hands.RULES = {
	GiantsBlood = "giantsBlood", InstrumentsOfPower = "instrumentsOfPower",
	LordOfTheWilds = "lordOfTheWilds", ArcaneArchery = "arcaneArchery",
}
-- Whether a worn off-hand can only be held thanks to `node` (Giant's Blood:
-- a two-hander beside a shield, a focus or another weapon; and the like).
-- PoB's calculator leaves the off-hand where it is when the passive is
-- tried away, so the refund looked free, and only the plan itself (PoB's
-- ValidateWeaponSlots, or the game) took the weapon out: a friend's
-- two-sword build was promised 20.8 million damage by a plan that makes 6.2
-- (audit, 2026-12-26). Both weapon sets are looked at, though PoB checks
-- only the one in use: the game empties either.
function hands.holds(b, node)
	local mods = node.modList
	if not mods then return false end
	local with, without, gives = {}, {}, false
	local now = b.calcsTab.mainEnv.modDB
	for flag, field in pairs(hands.RULES) do
		local mine = mods:Flag(nil, flag) and true or false
		with[field] = mine or now:Flag(nil, flag) or false
		without[field] = with[field] and not mine
		gives = gives or mine
	end
	if not gives then return false end
	for _, slot in pairs(b.itemsTab.orderedSlots) do
		local item = slot.slotName:match("^Weapon 2") and b.itemsTab.items[slot.selItemId or 0]
		if item and b.itemsTab:IsItemValidForSlot(item, slot.slotName, nil, with)
			and not b.itemsTab:IsItemValidForSlot(item, slot.slotName, nil, without) then
			return true
		end
	end
	return false
end
function hands.kind(base)
	if not base then return nil end
	if base.type == "Shield" and base.tags and base.tags.buckler then return "Buckler" end
	if base.type == "Staff" and base.subType == "Warstaff" then return "Quarterstaff" end
	if hands.shields[base.type] then return "Shield" end
	return base.type
end
-- The wider kind the optimizer's picker offers it under (WEAPON_KINDS in
-- pricer-core's optimize.rs: PoB's types before 0.28, kept because saved
-- requests and long searches name them).
function hands.type(kind)
	return kind == "Buckler" and "Shield" or kind == "Quarterstaff" and "Staff" or kind
end
-- Blank items of `kind`: of each sort of it (armour, evasion...), the best
-- base wearable at `level` (none wearable: the least demanding).
function hands.blanks(kind, level)
	local best = {}
	for _, list in pairs(data.itemBaseLists) do
		for _, entry in ipairs(list) do
			local base = entry.base
			local tags = base.tags or {}
			if hands.kind(base) == kind and not tags.not_for_sale and not tags.demigods then
				local sort = base.subType or ""
				local req = base.req and tonumber(base.req.level) or 0
				local had = best[sort]
				local better = not had
				if had then
					local fits, had_fits = req <= level, had.req <= level
					if fits ~= had_fits then
						better = fits
					elseif req ~= had.req then
						better = fits == (req > had.req)
					else
						-- The same pick every time, whatever order `pairs` has.
						better = entry.name < had.name
					end
				end
				if better then best[sort] = { name = entry.name, req = req } end
			end
		end
	end
	local out = {}
	for _, sort in pairs(best) do
		local item = new_item("Rarity: RARE\nStat Tester\n" .. sort.name)
		if item and item.base then out[#out + 1] = item end
	end
	table.sort(out, function(x, y) return x.baseName < y.baseName end)
	return out
end
-- The kinds a hand's slot can hold beside what's in the other hand, as
-- PoB has it (nothing beside a crossbow, a quiver beside a bow).
function hands.kinds(b, slot)
	local out = setmetatable({}, { __jsontype = "array" })
	if not slot.slotName:match("^Weapon %d") or slot.parentSlot then return out end
	for _, kind in ipairs(hands.order) do
		local blank = hands.blanks(kind, 100)[1]
		if blank and b.itemsTab:IsItemValidForSlot(blank, slot.slotName) then out[#out + 1] = kind end
	end
	return out
end
-- What the Trader offers for an off-hand: the kinds it can hold, the one
-- it does (empty: the first), and those "every kind" looks through. Only
-- the held kinds are in that: a second weapon is another way to play, and
-- all ten or so would spend the trade site's searches in one press. Not
-- for the main hand: its kind is what the build's skills are used with.
function hands.info(b, slot)
	if not slot.slotName:match("^Weapon 2") then return nil end
	local kinds = hands.kinds(b, slot)
	if #kinds == 0 then return nil end
	local worn = b.itemsTab.items[slot.selItemId]
	local own = worn and hands.kind(worn.base)
	local every, known = setmetatable({}, { __jsontype = "array" }), false
	for _, kind in ipairs(kinds) do
		if hands.held[kind] then every[#every + 1] = kind end
		known = known or kind == own
	end
	return { kinds = kinds, worn = known and own or kinds[1], every = every }
end

-- PoB 0.28.0's Trader knows next to nothing of what shields and
-- quarterstaves can roll. Its table of mods by kind (Data/QueryMods.lua)
-- is made from the names of PoB's base lists, and when 0.28 renamed the
-- shields' lists to "Targe: Armour/Evasion" and the like, and the
-- quarterstaves' to "Quarterstaff", the maker kept looking for "Targe"
-- and "Staff: Warstaff". It found no bases, so every ordinary mod of a
-- shield (54 in 0.27) and most of a quarterstaff's went missing, leaving
-- the runes': a search for a shield with life weighed no life.
--
-- Put back here from the same data PoB's maker reads (the mods and the
-- bases' tags), through PoB's own ProcessMod, which turns a mod into its
-- trade stat and range. It widens a range it already has, so doing this
-- on a PoB that has fixed its table changes nothing. PoB up to 0.27 has
-- its table right, and is left alone.
function hands.restore_trade_mods(gen)
	-- PoB's names for the kinds, and the bases whose mods each gets. The
	-- three shields share theirs: one search looks for all of them.
	local shields = { "Targe", "TowerShield", "CrestShield", "Shield" }
	local lost = { Shield = shields, Buckler = { "Buckler" }, Quarterstaff = { "Quarterstaff" } }
	local split = false
	local tags, implicits = {}, {}
	for _, base in pairs(data.itemBases) do
		split = split or hands.shields[base.type] or false
		local kind = hands.kind(base)
		if lost[kind] and not base.hidden then
			tags[kind], implicits[kind] = tags[kind] or {}, implicits[kind] or {}
			-- Bases with the same tags roll the same mods: each set once.
			local names = {}
			for tag in pairs(base.tags or {}) do names[#names + 1] = tag end
			table.sort(names)
			tags[kind][table.concat(names, ",")] = base.tags
			for line in (base.implicit or ""):gmatch("[^\n]+") do
				if not line:find("Grants Skill:", 1, true) then implicits[kind][line] = true end
			end
		end
	end
	if not split then return end
	-- The first of a mod's keys the base has decides, as in the game.
	local function rolls(mod, sets)
		for _, set in pairs(sets) do
			for i, key in ipairs(mod.weightKey or {}) do
				if set[key] then
					if (mod.weightVal[i] or 0) > 0 then return true end
					break
				end
			end
		end
		return false
	end
	for kind, categories in pairs(lost) do
		local into = {}
		for _, category in ipairs(categories) do into[category] = true end
		for _, group in ipairs({ "Item", "Desecrated", "Bloodmarked", "Corruption" }) do
			for _, mod in pairs(data.itemMods[group] or {}) do
				if mod.tradeHashes and rolls(mod, tags[kind] or {}) then gen:ProcessMod(mod, nil, into) end
			end
		end
		for _, mod in pairs(data.itemMods.Exclusive or {}) do
			if mod.tradeHashes and mod[1] and (implicits[kind] or {})[mod[1]] then
				-- A copy: PoB's mod keeps its own type.
				local implicit = {}
				for k, v in pairs(mod) do implicit[k] = v end
				implicit.type = "Implicit"
				gen:ProcessMod(implicit, nil, into)
			end
		end
	end
	-- Runes for any armour are listed under "Shield" alone.
	for _, entry in pairs(gen.modData.Rune or {}) do
		if entry.Shield then
			for _, category in ipairs({ "Targe", "TowerShield", "CrestShield", "Buckler" }) do
				entry[category] = entry[category] or entry.Shield
			end
		end
	end
end

-- PoB's TradeQueryGenerator, made once (it reads its table of mods).
local generator = nil
local function trade_generator(b)
	if not generator then
		generator = new_object("TradeQueryGenerator", { itemsTab = b.itemsTab })
		hands.restore_trade_mods(generator)
	end
	-- A build loaded since has its own items tab.
	generator.queryTab = { itemsTab = b.itemsTab }
	generator.itemsTab = b.itemsTab
	return generator
end

-- The name of the notable nearest a socket: every socket on the tree is
-- just "Jewel Socket" to PoB, and a number alone doesn't say which one it
-- is to someone looking at the tree in game.
local function notable_near(b, node)
	local best, best_d
	for _, other in pairs(b.spec.nodes) do
		if other.type == "Notable" and not other.ascendancyName and other.x and other.y and node.x and node.y then
			local d = (other.x - node.x) ^ 2 + (other.y - node.y) ^ 2
			if not best_d or d < best_d then best, best_d = other, d end
		end
	end
	return best and StripEscapes(tostring(best.dn or "")) or nil
end

-- ops.trader's answer on the build as it stands.
local function trader_info(b)
	local itemsTab = b.itemsTab
	local slots = setmetatable({}, { __jsontype = "array" })
	local function add(slot, label, jewel)
		local worn = itemsTab.items[slot.selItemId]
		if jewel and worn and worn.base and worn.base.subType == "Radius" and worn.rarity ~= "UNIQUE" then
			jewel.worn = "Radius"
		end
		slots[#slots + 1] = {
			slot = slot.slotName,
			label = label,
			jewel = jewel,
			item = worn and worn.name or nil,
			rarity = worn and worn.rarity or nil,
			corrupted = worn and worn.corrupted and true or false,
			text = worn and worn.raw or nil,
			hand = hands.info(b, slot),
		}
	end
	for _, name in ipairs(TRADER_SLOTS) do
		local slot = itemsTab.slots[name]
		if slot and (not slot.shown or slot.shown()) then
			add(slot)
			-- The jewel sockets in the item worn there, under it, as PoB's
			-- Trader lists them.
			for i = 1, 6 do
				local socket = itemsTab.slots[name .. " Jewel Socket " .. i]
				if socket and socket.shown and socket.shown() then
					add(socket, name .. " jewel " .. i, { kinds = jewel_kinds(b, socket) })
				end
			end
		end
	end
	-- The tree's allocated jewel sockets (Ches, 2026-12-23: "search for
	-- your best jewel socket items"). Numbered as the passive tree window
	-- numbers them (every allocated socket, by node id), so "Jewel 2" here
	-- is its "Socket 2".
	local nodes = {}
	for nodeId in pairs(itemsTab.sockets or {}) do
		if b.spec.allocNodes[nodeId] then nodes[#nodes + 1] = nodeId end
	end
	table.sort(nodes)
	for number, nodeId in ipairs(nodes) do
		local socket = itemsTab.sockets[nodeId]
		local kinds = jewel_kinds(b, socket)
		if kinds then
			add(socket, "Jewel " .. number, { kinds = kinds, near = notable_near(b, b.spec.nodes[nodeId]) })
		end
	end
	local stats = setmetatable({}, { __jsontype = "array" })
	for _, entry in ipairs(data.powerStatList) do
		if entry.stat and not entry.ignoreForItems then
			stats[#stats + 1] = { stat = entry.stat, label = entry.label }
		end
	end
	return build_facts(b, { ok = true, slots = slots, stats = stats, level = b.characterLevel })
end

-- The weapon set a skill group is used in when weapon set `prefer` is the
-- one asked for: `prefer` itself if the group is in it, else the first
-- set the group is in (PoB's SkillsTab:GetSocketGroupWeaponSet, with
-- `prefer` in place of the item set's set in use). A group whose "I" box
-- is off in PoB's Skills tab (a Duelist's Cyclone kept for weapon set 2)
-- is never worked out in set 1: PoB leaves a group out of a set it isn't
-- in (CalcSetup: usingSkillSet ~= env.weaponSet), so set 1's calculation
-- of it is some other skill, or set 1's weapon under its name.
local function group_weapon_set(group, prefer)
	prefer = tonumber(prefer) or 1
	if not group or group["set" .. prefer] ~= false then return prefer end
	for set = 1, 3 do
		if group["set" .. set] ~= false then return set end
	end
	return prefer
end

-- The Trader on one weapon set (Ches, 2026-12-21: "If I have a build that
-- runs 2 different weapons on each weapon set, the Trade for these items
-- screen need to let you choose your weapon set"). PoB's own Trader works
-- on the set its Items tab has in use: the weapon slots it lists are that
-- set's (a slot's shown() follows the item set's weaponSet), and its
-- calculations are made in it, since PoB's initEnv takes the weapon set
-- from the item set's, unless the main skill's group can't be used in
-- that set. So `fn` runs with the item set switched to `set` and PoB's
-- outputs (and its misc calculator, which the Trader's ops take) worked
-- out again, then everything is put back and worked out again: the
-- helper keeps the build loaded between requests, and a save
-- (trade_equip, pob-edit) must write the set the build had.
--
-- A main skill that can't be used in the set (a group ticked for set I
-- only) would make PoB fall back to that skill's own set: every number
-- would be set I's while the slots were set II's. The first group that
-- can be used in the set and has a skill is made the main one instead
-- (one used only in that set first: on a build with a skill per set,
-- that set's own), and the answer names it (build_facts' main skill).
-- This goes for the set in use too: until 2026-12-23 that one ran `fn`
-- alone, so a build saved on set I whose main skill is ticked for set II
-- only (Ches's Duelist with Cyclone) listed set I's weapons beside set
-- II's numbers, and the window said no skill could be used in set I
-- though the build had others that could.
--
-- `set` none: the set the main skill is used in (the one in use, if the
-- skill is in it). The window opens on it, so the weapons listed are the
-- ones the skill named above them hits with, whichever set the build
-- happened to be saved on.
-- Returns what `fn` returns.
local function in_weapon_set(b, set, fn)
	local itemSet = b.itemsTab.activeItemSet
	if not itemSet then return fn() end
	local groups = b.skillsTab.socketGroupList or {}
	set = tonumber(set) or group_weapon_set(groups[b.mainSocketGroup or 0], weapon_set(itemSet))
	local function usable(g)
		return g and g.enabled ~= false and g["set" .. set] ~= false
			and g.displaySkillList and #g.displaySkillList > 0
	end
	-- Nothing to switch: PoB as it stands works in `set` already. Only the
	-- main group's tick is asked here, not whether it has a skill: a main
	-- group without one is the build's own choice, left as PoB has it.
	local main_group = groups[b.mainSocketGroup or 0]
	if set == weapon_set(itemSet) and not (main_group and main_group["set" .. set] == false) then return fn() end
	local was = { num = itemSet.weaponSet, flag = itemSet.useSecondWeaponSet, main = b.mainSocketGroup }
	local function refresh()
		b.buildFlag = true
		runCallback("OnFrame")
	end
	local ok, res = pcall(function()
		-- PoB 0.25 on numbers the sets (1.0 added a third); before, a
		-- flag for the second.
		if was.num ~= nil then itemSet.weaponSet = set else itemSet.useSecondWeaponSet = set == 2 end
		if not usable(groups[b.mainSocketGroup or 0]) then
			local pick
			for i, g in ipairs(groups) do
				if usable(g) then
					local only_here = true
					for other = 1, 3 do
						if other ~= set and g["set" .. other] ~= false then only_here = false end
					end
					if only_here then pick = i break end
					pick = pick or i
				end
			end
			if pick then b.mainSocketGroup = pick end
		end
		refresh()
		return fn()
	end)
	if was.num ~= nil then itemSet.weaponSet = was.num else itemSet.useSecondWeaponSet = was.flag end
	b.mainSocketGroup = was.main
	refresh()
	if not ok then error(res, 0) end
	return res
end

-- The slots and what is worn in each, and the stats a search can be told
-- by; for the weapon set `weapon_set` asks (none: the main skill's, see
-- in_weapon_set).
function ops.trader(req)
	local b = build()
	pick_main(b, main_asked(req))
	local in_use = weapon_set(b.itemsTab.activeItemSet)
	-- The main skill, when it isn't ticked for every set the picker
	-- offers: its name and the sets it is ticked for, read before
	-- in_weapon_set may put another skill in its place. The window says
	-- so, as the tick is the build's own (PoB keeps it through every
	-- import: the game's data doesn't say which set a gem is used in)
	-- and an old one is otherwise invisible. Only the sets the build has
	-- count (PoB leaves the third's tick on without a third set), and not
	-- a skill that comes with a weapon, whose set PoB doesn't let change.
	local skill_sets
	local tab = b.skillsTab
	local group = (tab.socketGroupList or {})[b.mainSocketGroup or 0]
	local locked = group and tab.IsSocketGroupWeaponSetLocked and tab:IsSocketGroupWeaponSetLocked(group)
	if group and not locked then
		local sets, count = {}, weapon_set_count(b)
		for set = 1, count do
			if group["set" .. set] ~= false then sets[#sets + 1] = set end
		end
		if #sets > 0 and #sets < count then
			local skills = group.displaySkillList or {}
			local active = skills[tonumber(group.mainActiveSkill) or 1]
			skill_sets = {
				skill = active and display_name(b.calcsTab.calcs, active) or main_skill_name(b),
				sets = sets,
			}
		end
	end
	return in_weapon_set(b, req.weapon_set, function()
		local info = trader_info(b)
		info.weapon_sets = weapon_set_count(b)
		-- The set PoB's numbers are worked out in (its env's), and the
		-- one the build has in use.
		info.weapon_set = tonumber(b.calcsTab.mainEnv and b.calcsTab.mainEnv.weaponSet) or weapon_set(b.itemsTab.activeItemSet)
		info.weapon_set_in_use = in_use
		info.skill_sets = skill_sets
		return info
	end)
end

-- PoB's weighted search for a slot of the build as it stands, as its
-- "Find best" makes it, with the Trader's options in `req` (status,
-- weights, corrupted, mirrored, augments, max_price..., and for a jewel
-- slot `jewel`, the kind to look for). Shared by the Trader's op below and
-- the optimizer's bought rares, so both send the search PoB's own Trader
-- would. This one is for the kind of item worn; weighted_query, below, for
-- a hand's other kinds too.
local function worn_kind_query(b, slot, req)
	local gen = trade_generator(b)
	-- A jewel slot's kind: PoB asks for it in its popup ("Jewel Type"),
	-- and errors without one.
	local kinds, jewel, special = jewel_kinds(b, slot), nil, nil
	if kinds then
		jewel = type(req.jewel) == "string" and req.jewel or "Base"
		local takes = false
		for _, k in ipairs(kinds) do takes = takes or k == jewel end
		if not takes then error("that jewel socket doesn't take a jewel of the kind asked (" .. jewel .. ")", 0) end
		if jewel ~= "Base" and jewel ~= "Radius" then
			-- One of the uniques: PoB's `special`, in place of a type.
			jewel, special = nil, { itemName = jewel }
		end
	end
	local worn = b.itemsTab.items[slot.selItemId]
	local made
	gen.requesterCallback = function(_, query, err) made = { query = query, err = err } end
	gen.requesterContext = {}
	gen.calcContext = {}
	gen.lastMaxPrice, gen.lastMaxPriceTypeIndex, gen.lastMaxLevel = nil, nil, nil
	gen.tradeTypeIndex = 1
	for i, t in ipairs(TRADE_TYPES) do
		if t == req.status then gen.tradeTypeIndex = i end
	end
	gen.lastAugmentBehaviour = req.augments
	local options = {
		includeCorrupted = req.corrupted ~= false and not (worn and worn.corrupted),
		includeMirrored = req.mirrored == true,
		includeRunes = req.augments == "Keep",
		maxPrice = tonumber(req.max_price),
		maxPriceType = req.max_price_type,
		maxLevel = tonumber(req.max_level),
		sockets = tonumber(req.sockets),
		statWeights = stat_weights(req.weights, req.rotating),
		jewelType = jewel,
		special = special,
	}
	if kinds and (slot.parentSlot or (special and special.itemName == "Megalomaniac")) then
		-- Two things PoB gets wrong for jewels, put right by handing it a
		-- calculator that corrects what it asks (taken when it starts):
		--
		-- A socket in a weapon is a slot named "Weapon 1 Jewel Socket 1",
		-- which PoB's Trader takes for the weapon itself (its category is
		-- told by the slot's name): it is given a stand-in slot named as a
		-- jewel's, and its calculations go to the real one.
		--
		-- Megalomaniac's notables are weighed by allocating each on the
		-- build as it is, against the build with a blank jewel in the
		-- socket: what the worn jewel gives was added to every notable, so
		-- two worthless ones could outweigh a good one. Each is worked out
		-- with the blank jewel in too.
		local tab = b.calcsTab
		local own = rawget(tab, "GetMiscCalculator")
		local calc, base = tab:GetMiscCalculator()
		local real = slot.slotName
		if slot.parentSlot then slot = { slotName = "Jewel in item", selItemId = slot.selItemId } end
		local named = slot.slotName
		local blank = special and new_item("Rarity: RARE\nStat Tester\nDiamond") or nil
		tab.GetMiscCalculator = function()
			return function(override, ...)
				local o = override
				if o and o.repSlotName == named then
					-- A copy: PoB may go over its fields, or keep it.
					o = {}
					for k, v in pairs(override) do o[k] = v end
					o.repSlotName = real
				elseif blank and o and o.addNodes and not o.repSlotName then
					o = { addNodes = o.addNodes, repSlotName = real, repItem = blank }
				end
				return calc(o, ...)
			end, base
		end
		local ok, err = pcall(gen.StartQuery, gen, slot, options)
		-- As it was: the rotation's calculator (trade_query_in), or the
		-- class's own.
		tab.GetMiscCalculator = own
		if not ok then error(err, 0) end
	else
		gen:StartQuery(slot, options)
	end
	if not gen.calcContext.co then
		error("Path of Building can't make a weighted search for " .. tostring(slot.slotName), 0)
	end
	while gen.calcContext.co do
		gen:OnFrame()
	end
	if __mainObject__.main.ClosePopup then pcall(__mainObject__.main.ClosePopup, __mainObject__.main) end
	if not made then error("Path of Building made no search", 0) end
	if made.err then
		-- PoB's words for this ("Could not generate search, found no mods
		-- to search for") read as a failure; for a jewel it's an answer: a
		-- unique whose every mod is for other builds, say.
		if kinds and tostring(made.err):find("found no mods", 1, true) then
			error("nothing this kind of jewel can have helps the build, by what the search weighs", 0)
		end
		error(made.err, 0)
	end
	return made.query
end

-- The same for any kind a hand can hold (`req.kind`, one of hands.order;
-- none: the kind worn, or for an empty off-hand the first it can hold,
-- where PoB would weigh a wand's mods on a jewel).
local function weighted_query(b, slot, req)
	if not slot.slotName:match("^Weapon %d") or slot.parentSlot then return worn_kind_query(b, slot, req) end
	local items = b.itemsTab.items
	local worn = items[slot.selItemId]
	local own = worn and hands.kind(worn.base)
	local kind = req.kind or own
	if not kind and slot.slotName:match("^Weapon 2") then
		kind = hands.kinds(b, slot)[1]
		if not kind then error("nothing can be held there beside the main hand's weapon", 0) end
	end
	local query
	if not kind or kind == own then
		query = worn_kind_query(b, slot, req)
	else
		-- PoB takes the category, the mods to weigh and the base to weigh
		-- them on from the item in the slot. So it is given a stand-in slot
		-- holding a blank item of the kind; its calculations go by the
		-- slot's name, so they are made in the real one. The base matters
		-- ("80% increased Energy Shield" is worth nothing on one without
		-- any): of the kind's sorts, the one that does most for the build.
		local calc, base = b.calcsTab:GetMiscCalculator()
		local weigh = trade_generator(b).WeightedRatioOutputs
		local weights = stat_weights(req.weights, req.rotating)
		local blank, most
		for _, item in ipairs(hands.blanks(kind, tonumber(req.max_level) or 100)) do
			if b.itemsTab:IsItemValidForSlot(item, slot.slotName) then
				local w = weigh(base, calc({ repSlotName = slot.slotName, repItem = item }), weights)
				if not most or w > most then blank, most = item, w end
			end
		end
		if not blank then error("a " .. tostring(kind) .. " can't be held there", 0) end
		local id = 2000000
		while items[id] do id = id + 1 end
		items[id] = blank
		local ok, made = pcall(worn_kind_query, b, { slotName = slot.slotName, selItemId = id }, req)
		items[id] = nil
		if not ok then error(made, 0) end
		query = made
		-- The least weight a listing must have: half of what the worn item
		-- is worth over a blank of this kind, PoB's rule (its "small
		-- upgrades" start) with the worn item in place of the blank the
		-- slot stood in with, which is worth nothing and would let every
		-- listing through.
		local group = query.stats and query.stats[1]
		if group and group.value then
			group.value.min = math.max(0, (weigh(base, base, weights) - most) * 1000 * 0.5)
		end
	end
	-- The site has two categories for shields. PoB up to 0.27 looks for a
	-- buckler among the others; 0.28 looks for a targe among the focuses
	-- ("armour.focus", its slip) and for tower and crest shields in
	-- categories of their own, which nobody here has seen the site answer.
	local filters = query.filters and query.filters.type_filters and query.filters.type_filters.filters
	local category = kind == "Buckler" and "armour.buckler" or kind == "Shield" and "armour.shield"
	if category and filters and filters.category then filters.category.option = category end
	return query
end

-- The rotation's DPS put in an output PoB's Trader reads: a table of its
-- own that falls back to `out` for everything else. Not written into
-- `out` itself: the misc calculator's base output is PoB's own, shared
-- with every other calculation of the build, and must stay as PoB made it.
local function with_rotation_dps(out, dps)
	return setmetatable({ [ROTATION_STAT] = dps }, { __index = out })
end

-- The Trader's calculations with the skill rotation's DPS in each output,
-- when the request has a rotation (`rotation_steps`: the steps the app
-- settled, as for the optimizer's rotation goal). Returns a calculator
-- that stands in for PoB's misc calculator, the base output with the
-- build's own rotation DPS, and a function that raises the first error
-- the rotation met (none: nil). Without a rotation, PoB's own.
--
-- An error inside PoB's Trader (its weights are worked out in a
-- coroutine) would end that coroutine quietly, and the search would go
-- out weighted by whatever was done; so a try whose rotation fails counts
-- 0 there and the error is kept, to be raised once PoB is done.
--
-- Raised once: the Trader's scores ask after each listing, and an error
-- kept past that put every listing after a bad one down as bad too. The
-- build's own rotation failing stays, as nothing can be measured by it.
local function rotation_calculator(b, req)
	local calcFunc, baseOutput = b.calcsTab:GetMiscCalculator()
	if type(req.rotation_steps) ~= "table" or #req.rotation_steps == 0 then
		return calcFunc, baseOutput, function() end
	end
	-- Settled once (errors here, e.g. a step's skill gone, end the op).
	local rotation_dps = make_rotation_dps(b, req.rotation_steps)
	local first_err
	local function dps(override)
		local ok, v = pcall(rotation_dps, override)
		if ok then return v end
		first_err = first_err or tostring(v)
		return 0
	end
	local wrapped = function(override, ...)
		return with_rotation_dps(calcFunc(override, ...), dps(override))
	end
	local base = with_rotation_dps(baseOutput, dps(nil))
	local base_err = first_err
	return wrapped, base, function()
		local err = first_err
		first_err = base_err
		if err then error("the skill rotation: " .. err, 0) end
	end
end

-- PoB's weighted search for a slot, as its "Find best" makes it, in the
-- weapon set asked (in_weapon_set: the numbers are that set's).
local trade_query_in
function ops.trade_query(req)
	local b = build()
	pick_main(b, main_asked(req))
	return in_weapon_set(b, req.weapon_set, function() return trade_query_in(b, req) end)
end
trade_query_in = function(b, req)
	local slot = slot_named(b, req.slot)
	local rawCalc = b.calcsTab:GetMiscCalculator()
	local calcFunc, baseOutput, raise = rotation_calculator(b, req)
	-- PoB's Trader takes its calculator from the calcs tab when it
	-- starts (TradeQueryGenerator:StartQuery); for a rotation weight it
	-- is handed the one above for this search only, then PoB's own is
	-- back (the method is the class's: the build's own field is removed).
	local tab = b.calcsTab
	req.rotating = calcFunc ~= rawCalc
	if req.rotating then
		tab.GetMiscCalculator = function() return calcFunc, baseOutput end
	end
	local ok, query = pcall(weighted_query, b, slot, req)
	if req.rotating then tab.GetMiscCalculator = nil end
	if not ok then error(query, 0) end
	raise()
	local weights = query.stats and query.stats[1] and query.stats[1].filters or {}
	return { ok = true, query = query, mods = #weights }
end

-- How each stat the search is told by changes, as PoB's Trader's
-- tooltip says it.
local function trade_stat_value(output, statTable, fullDpsFallback)
	local get = data.powerStatList.GetFromOutput
	if fullDpsFallback then
		return get(output, { stat = "TotalDPS" }, true) + get(output, { stat = "TotalDotDPS" }, true)
			+ get(output, { stat = "CombinedDPS" }, true)
	end
	return get(output, statTable, true)
end
local function trade_stat_ratio(base, new, statTable)
	local fallback = statTable.stat == "FullDPS" and not (base.FullDPS and new.FullDPS)
	local before = trade_stat_value(base, statTable, fallback)
	local after = trade_stat_value(new, statTable, fallback)
	local most = data.misc.maxStatIncrease
	if before == math.huge then
		return after == math.huge and 1 or 0
	elseif after == math.huge then
		return most
	elseif before == 0 then
		if after == 0 then return 1 end
		return after > 0 and most or 0
	end
	return math.min(after / before, most)
end

-- How each listing (PoB's item text) would change the build in the slot:
-- PoB's weighted score, each weighted stat's change, and its tooltip lines.
-- In the weapon set asked, as trade_query.
local trade_score_in
function ops.trade_score(req)
	local b = build()
	pick_main(b, main_asked(req))
	return in_weapon_set(b, req.weapon_set, function() return trade_score_in(b, req) end)
end
trade_score_in = function(b, req)
	local itemsTab = b.itemsTab
	local slot = slot_named(b, req.slot)
	local gen = trade_generator(b)
	local rawCalc, rawBase = b.calcsTab:GetMiscCalculator()
	local calcFunc, baseOutput, raise = rotation_calculator(b, req)
	local rotating = calcFunc ~= rawCalc
	local weights = stat_weights(req.weights, rotating)
	local out = setmetatable({}, { __jsontype = "array" })
	for i, raw in ipairs(type(req.items) == "table" and req.items or {}) do
		local entry = {}
		local ok, err = pcall(function()
			local item = new_item(raw)
			if not item.base then
				entry.error = "Path of Building couldn't read it"
				return
			end
			if not itemsTab:IsItemValidForSlot(item, slot.slotName) then
				entry.error = "doesn't go in " .. slot.slotName
				return
			end
			-- "Copy Current": the worn item's anoint and augments, as the
			-- Trader puts them on each result.
			if req.augments == "Copy Current" and itemsTab.CopyAnointsAndAugments then
				itemsTab:CopyAnointsAndAugments(item, true, true, slot.slotName)
				item = new_item(item:BuildRaw())
			end
			entry.text = item.raw or item:BuildRaw()
			local output = calcFunc({ repSlotName = slot.slotName, repItem = item })
			-- A listing whose rotation can't be worked out isn't scored
			-- as if it took the rotation to nothing: it says why.
			raise()
			entry.weight = gen.WeightedRatioOutputs(baseOutput, output, weights)
			local details = setmetatable({}, { __jsontype = "array" })
			local total, score = 0, 0
			for _, statTable in ipairs(weights) do
				local ratio = trade_stat_ratio(baseOutput, output, statTable)
				local change = (ratio - 1) * 100
				if statTable.transform then
					change = (statTable.transform(ratio) - statTable.transform(1)) * 100
				end
				details[#details + 1] = { label = statTable.label, stat = statTable.stat, change = change, weight = statTable.weightMult }
				total = total + statTable.weightMult
				score = score + change * statTable.weightMult
			end
			entry.details = details
			entry.score = total > 0 and score / total or nil
			local tip = recorder()
			-- PoB's own lines, from its own outputs (the rotation's are
			-- tables of the app's: PoB's tooltip only needs to read them,
			-- but it is given exactly what it made).
			local rawOut = rotating and getmetatable(output).__index or output
			b:AddStatComparesToTooltip(tip, rawBase, rawOut, "")
			local lines = setmetatable({}, { __jsontype = "array" })
			if rotating then
				-- PoB has no line for the rotation: the app's, in PoB's
				-- manner ("+5.1% Skill rotation DPS"), first.
				local before, after = baseOutput[ROTATION_STAT] or 0, output[ROTATION_STAT] or 0
				if before > 0 and math.abs(after - before) > before * 1e-4 then
					lines[1] = {
						text = string.format("%+.1f%% Skill rotation DPS (%s)", (after / before - 1) * 100, formatNumSep(string.format("%.0f", after))),
						good = after > before,
					}
				end
			end
			for _, line in ipairs(tip.lines) do
				local good = line:sub(1, #colorCodes.POSITIVE) == colorCodes.POSITIVE
				local text = StripEscapes(line):gsub("^%s+", "")
				if text ~= "" and text ~= "Player:" and text ~= "Minion:" then
					lines[#lines + 1] = { text = text, good = good }
				end
			end
			entry.lines = lines
		end)
		if not ok then entry.error = tostring(err) end
		out[i] = entry
	end
	return { ok = true, scores = out }
end

-- The upgrade watch's last word on a listing (pricer_core::upgrade_watch):
-- the build before and after it is really worn, by the Trader's weights.
-- trade_score compares PoB's numbers with one item in another's place and
-- the rest of the build held still; here the item has been put in the
-- build (an edit), with everything that follows from that: the off-hand a
-- two-handed weapon takes off, the skill the old item gave gone, and the
-- rotation settled anew on what is left.
--
-- Asked with `mark` it only keeps the numbers as they are; without, it
-- answers what changed since. The numbers kept are PoB's own output
-- tables: a calculation makes new ones, so later edits don't touch them.
local worn_mark
function ops.trade_worn(req)
	local b = build()
	pick_main(b, main_asked(req))
	return in_weapon_set(b, req.weapon_set, function()
		local rawCalc, rawBase = b.calcsTab:GetMiscCalculator()
		local calcFunc, output, raise = rotation_calculator(b, req)
		-- A rotation that can't be played with the item (a step's skill
		-- gone with the old one) is an error, said as such by the app: its
		-- 0 would otherwise only read as a very bad item.
		if (output[ROTATION_STAT] or 0) == 0 then raise() end
		local rotating = calcFunc ~= rawCalc
		local speed = tonumber(rawBase.EffectiveMovementSpeedMod)
		if req.mark then
			worn_mark = { output = output, raw = rawBase, speed = speed }
			return { ok = true }
		end
		local was = worn_mark
		if not was then error("nothing to compare with", 0) end
		local details = setmetatable({}, { __jsontype = "array" })
		local total, score = 0, 0
		for _, statTable in ipairs(stat_weights(req.weights, rotating)) do
			local ratio = trade_stat_ratio(was.output, output, statTable)
			local change = (ratio - 1) * 100
			if statTable.transform then
				change = (statTable.transform(ratio) - statTable.transform(1)) * 100
			end
			details[#details + 1] = { label = statTable.label, stat = statTable.stat, change = change, weight = statTable.weightMult }
			total = total + statTable.weightMult
			score = score + change * statTable.weightMult
		end
		local tip = recorder()
		b:AddStatComparesToTooltip(tip, was.raw, rawBase, "")
		local lines = setmetatable({}, { __jsontype = "array" })
		for _, line in ipairs(tip.lines) do
			local good = line:sub(1, #colorCodes.POSITIVE) == colorCodes.POSITIVE
			local text = StripEscapes(line):gsub("^%s+", "")
			if text ~= "" and text ~= "Player:" and text ~= "Minion:" then
				lines[#lines + 1] = { text = text, good = good }
			end
		end
		return {
			ok = true, score = total > 0 and score / total or nil, details = details,
			lines = lines, speed_before = was.speed, speed = speed,
		}
	end)
end

-- PoB's Trader's "Import Item": the listing added to the build's items
-- and worn in the slot. The build's new text is answered, for the app to
-- save (as an import's is).
function ops.trade_equip(req)
	local b = build()
	pick_main(b, own_main)
	local itemsTab = b.itemsTab
	local slot = slot_named(b, req.slot)
	itemsTab:CreateDisplayItemFromRaw(tostring(req.item))
	local item = itemsTab.displayItem
	if not item or not item.base then error("Path of Building couldn't read the item", 0) end
	if not itemsTab:IsItemValidForSlot(item, slot.slotName) then
		error("it doesn't go in " .. slot.slotName, 0)
	end
	itemsTab:AddDisplayItem(true)
	slot:SetSelItemId(item.id)
	itemsTab:PopulateSlots()
	itemsTab:AddUndoState()
	b.buildFlag = true
	runCallback("OnFrame")
	local xml = b:SaveDB("trade")
	if not xml then error("Path of Building couldn't write the build", 0) end
	reset_history()
	return build_facts(b, { ok = true, xml = xml, item = item.name })
end

-- Editing the build in memory, as PoB's own tabs do, with one undo list
-- across them all (PoB keeps one per tab: each entry here names the tab
-- whose undo to call). Nothing is written: `save` gives the build's text
-- for the app to write.

-- The tab whose undo list holds an edit of `kind`.
local function undo_handler(b, tab)
	if tab == "tree" then return b.spec end
	if tab == "config" then return b.configTab end
	if tab == "skills" then return b.skillsTab end
	if tab == "items" then return b.itemsTab end
	return nil
end

local function recalc(b)
	b.buildFlag = true
	runCallback("OnFrame")
end

local function set_level(b, level)
	b.characterLevel = math.min(math.max(math.floor(level), 1), 100)
	b.characterLevelAutoMode = false
	b.configTab:BuildModList()
	b.modFlag = true
end

local function node_of(b, id)
	local node = b.spec.nodes[tonumber(id) or id]
	if not node then error("the tree has no passive " .. tostring(id), 0) end
	return node
end

local config_vars = nil
local function config_var(name)
	if not config_vars then
		config_vars = {}
		for _, v in ipairs(require("Modules.ConfigOptions")) do
			if v.var then config_vars[v.var] = v end
		end
	end
	local v = config_vars[tostring(name)]
	if not v then error("PoB has no setting " .. tostring(name), 0) end
	return v
end

local function gem_at(b, change)
	local group = (b.skillsTab.socketGroupList or {})[tonumber(change.group) or 0]
	if not group then error("the build has no skill group " .. tostring(change.group), 0) end
	local gem = (group.gemList or {})[tonumber(change.gem) or 0]
	if not gem then error("that skill group has no gem " .. tostring(change.gem), 0) end
	return group, gem
end

-- Each change: what it does to the build, and the tab it's undone by.
local changes = {}
-- Every change must be named here: ops.edit counts the PoB undo states a
-- change adds to its tab's list, and Undo steps back that many. A change
-- missing here was counted as 0 states, so Undo did nothing while saying
-- it had (set_tree, the optimizer's tree: audit 2026-12-18, finding 4), and
-- ops.edit now refuses a kind without a tab rather than allow that again.
-- "level" and "notes" have no PoB undo list: the driver keeps what they
-- were itself (the second value their change returns).
local CHANGE_TAB = {
	alloc = "tree", dealloc = "tree", set_tree = "tree", config = "config", custom_mods = "config",
	gem = "skills", group = "skills", add_gem = "skills", remove_gem = "skills", remove_group = "skills",
	wear = "items", equip = "items", unequip = "items", add_item = "items", level = "level",
	minion = "skills", edit_item = "items", remove_item = "items", notes = "notes",
}

-- PoB's index of attribute `name` among an attribute passive's options
-- (the same order on every one, as PoB's hotkeys take it).
local function attribute_index(spec, node, name)
	local index = 0
	if node.isAttribute then index = spec:GetAttributeIndexForNodeId(node.id, name) end
	if index == 0 then
		for _, other in pairs(spec.nodes) do
			if other.isAttribute then
				index = spec:GetAttributeIndexForNodeId(other.id, name)
				break
			end
		end
	end
	if index == 0 then error("no attribute " .. tostring(name), 0) end
	return index
end

function changes.alloc(b, c)
	local node = node_of(b, c.node)
	local spec = b.spec
	if c.attribute then spec.attributeIndex = attribute_index(spec, node, c.attribute) end
	if node.alloc and node.isAttribute and c.attribute then
		-- As PoB's right-click on an allocated attribute passive: switched.
		spec:SwitchAttributeNode(node.id, spec.attributeIndex)
		-- PoB only notes the pick there; the passive itself gives it from
		-- the next rebuild of the tree. Without one the tree said Dexterity
		-- and the numbers were still Strength's, until some later edit
		-- rebuilt it (found 2026-12-25).
		spec:BuildAllDependsAndPaths()
		spec:AddUndoState()
		return "tree"
	end
	if node.alloc then error((node.dn or "that passive") .. " is already allocated", 0) end
	-- Attribute passives on the way get spec.attributeIndex, as in PoB.
	-- `weapon_set` (1, 2): allocated to that weapon set, as PoB's tree
	-- does with its weapon set picked (spec.allocMode), and put back.
	local set = tonumber(c.weapon_set) or 0
	if set < 0 or set > 2 then error("no weapon set " .. tostring(c.weapon_set), 0) end
	local was_mode = spec.allocMode
	spec.allocMode = set
	local ok, err = pcall(spec.AllocNode, spec, node)
	spec.allocMode = was_mode
	if not ok then error(err, 0) end
	if not node.alloc then error((node.dn or "that passive") .. " can't be reached", 0) end
	b.spec:AddUndoState()
	return "tree"
end

function changes.dealloc(b, c)
	local node = node_of(b, c.node)
	if not node.alloc then error((node.dn or "that passive") .. " isn't allocated", 0) end
	b.spec:DeallocNode(node)
	b.spec:AddUndoState()
	return "tree"
end

-- The tree made to have exactly these passives (the class's starts kept),
-- attribute passives giving the attribute named for them in `chosen`
-- (else the one last picked): the optimizer's tree put in at once, so
-- refunds with passives hanging from them don't take those along.
function changes.set_tree(b, c)
	local spec = b.spec
	local want = {}
	for _, id in ipairs(c.nodes or {}) do
		local node = spec.nodes[tonumber(id)]
		if not node then error("the tree has no passive " .. tostring(id), 0) end
		want[node.id] = node
	end
	for id, node in pairs(spec.allocNodes) do
		if not want[id] and node.type ~= "ClassStart" and node.type ~= "AscendClassStart" then
			if node.isAttribute or node.isMultipleChoiceVariant then spec.hashOverrides[id] = nil end
			spec:DeallocSingleNode(node)
		end
	end
	local chosen = c.chosen or {}
	-- Each passive's weapon set (1, 2; shared if not named), when given:
	-- the optimizer's tree with both weapon sets searched names every
	-- passive's. Not given (an older plan, another window): new passives
	-- are shared, allocated ones keep theirs.
	local sets = type(c.weapon_sets) == "table" and c.weapon_sets or nil
	for id, node in pairs(want) do
		if not node.alloc then
			node.alloc = true
			node.allocMode = 0
			spec.allocNodes[id] = node
		end
		if sets then
			local m = tonumber(sets[tostring(id)]) or 0
			-- As PoB's AllocNode: these are never one set's.
			if node.ascendancyName or node.type == "Keystone" or node.type == "Socket" or node.containJewelSocket then
				m = 0
			end
			node.allocMode = m
		end
		if node.isAttribute then
			local name = chosen[tostring(id)]
			local ok, index = pcall(attribute_index, spec, node, name)
			local over = spec.hashOverrides[id]
			if name and ok and not (over and over.dn and StripEscapes(tostring(over.dn)) == name) then
				spec:SwitchAttributeNode(id, index)
			elseif not over then
				spec:SwitchAttributeNode(id, spec.attributeIndex or 1)
			end
		end
	end
	spec:BuildAllDependsAndPaths()
	spec:AddUndoState()
	return "tree"
end

function changes.config(b, c)
	local var = config_var(c.var)
	local value = c.value
	if value ~= nil then
		local t = var.type
		if t == "check" and type(value) ~= "boolean" then
			error(var.var .. " is on or off", 0)
		elseif (t == "count" or t == "integer" or t == "countAllowZero" or t == "float") and type(value) ~= "number" then
			error(var.var .. " is a number", 0)
		elseif t == "list" then
			local found = false
			for _, entry in ipairs(var.list or {}) do
				if entry.val == value then found = true end
			end
			if not found then error(tostring(value) .. " isn't one of " .. var.var .. "'s choices", 0) end
		elseif t == "text" and type(value) ~= "string" then
			error(var.var .. " is text", 0)
		end
	end
	local tab = b.configTab
	tab.configSets[tab.activeConfigSetId].input[var.var] = value
	tab:AddUndoState()
	tab:BuildModList()
	return "config"
end

-- The Configuration tab's Custom Modifiers: every group at once (title,
-- on or off, its lines), as PoB's boxes hold them.
function changes.custom_mods(b, c)
	if type(c.groups) ~= "table" then error("custom modifiers are a list of groups", 0) end
	local list = {}
	for i, g in ipairs(c.groups) do
		if type(g) ~= "table" then error("a group of custom modifiers is a table", 0) end
		list[#list + 1] = {
			title = (type(g.title) == "string" and g.title ~= "") and g.title or ("Group " .. i),
			enabled = g.enabled ~= false,
			text = type(g.text) == "string" and g.text:gsub("\r", "") or "",
		}
	end
	if #list == 0 then list[1] = { title = "Default", enabled = true, text = "" } end
	local tab = b.configTab
	tab.configSets[tab.activeConfigSetId].customModsList = list
	tab:AddUndoState()
	tab:BuildModList()
	return "config"
end

-- PoB's Notes tab: the build's notes (PoB's colour codes kept).
local function notes_edit(b)
	local edit = b.notesTab and b.notesTab.controls.edit
	if not edit then error("Path of Building's notes aren't loaded", 0) end
	return edit
end

function changes.notes(b, c)
	if type(c.text) ~= "string" then error("notes are text", 0) end
	local edit = notes_edit(b)
	local was = edit.buf
	local now = c.text:gsub("\r", "")
	edit:SetText(now)
	return "notes", { was = was, now = now }
end

function changes.gem(b, c)
	local group, gem = gem_at(b, c)
	if c.level ~= nil then gem.level = math.min(math.max(math.floor(tonumber(c.level) or 1), 1), 40) end
	if c.quality ~= nil then gem.quality = math.min(math.max(math.floor(tonumber(c.quality) or 0), 0), 23) end
	if c.enabled ~= nil then gem.enabled = c.enabled and true or false end
	b.skillsTab:ProcessSocketGroup(group)
	b.skillsTab:AddUndoState()
	return "skills"
end

-- The main skill's minion, or the minion's skill (from 1), as PoB's
-- sidebar lists pick them (kept in the skill's gem, as PoB keeps them).
function changes.minion(b, c)
	local skill, src = main_active(b)
	if not skill or not src then error("the main skill has no minions", 0) end
	local choices = minion_choices(b)
	if not choices then error("the main skill has no minions to pick", 0) end
	if c.minion ~= nil then
		local found = false
		for _, m in ipairs(choices.minions) do
			if m.id == c.minion or m.label == c.minion then
				src.skillMinion = m.id
				src.skillMinionCalcs = m.id
				found = true
			end
		end
		if not found then error("the main skill has no minion " .. tostring(c.minion), 0) end
	end
	if c.skill ~= nil then
		local n = tonumber(c.skill) or 0
		if n < 1 or n > #choices.skills then error("the minion has no skill " .. tostring(c.skill), 0) end
		src.skillMinionSkill = n
		src.skillMinionSkillCalcs = n
	end
	b.buildFlag = true
	b.skillsTab:AddUndoState()
	return "skills"
end

function changes.group(b, c)
	local group = (b.skillsTab.socketGroupList or {})[tonumber(c.group) or 0]
	if not group then error("the build has no skill group " .. tostring(c.group), 0) end
	if c.enabled ~= nil then group.enabled = c.enabled and true or false end
	if c.full_dps ~= nil then group.includeInFullDPS = c.full_dps and true or false end
	if type(c.label) == "string" then group.label = c.label end
	-- The weapon sets it is used in (PoB keeps set1..set3, false for a set
	-- left out); at least one, as PoB's own choice always has.
	if type(c.weapon_sets) == "table" and #c.weapon_sets > 0 then
		-- PoB would quietly put these two kinds back as they were (its own
		-- boxes are greyed out): say so instead, so a plan or an agent
		-- isn't told a change was made that wasn't.
		local fixed = sets_fixed(b, group)
		if fixed == "weapon" then
			error("this skill comes with a weapon: it's used in that weapon's set only", 0)
		elseif fixed == "spirit" then
			error("this skill reserves Spirit in every weapon set: it has to be on in all of them", 0)
		end
		local on = {}
		for _, set in ipairs(c.weapon_sets) do
			set = tonumber(set)
			if not set or set < 1 or set > 3 then error("weapon sets are 1 to 3", 0) end
			on[set] = true
		end
		-- A set the build doesn't have (the third, for most) keeps its
		-- tick unless asked for, as in PoB: turned off unseen, it would
		-- leave the skill off that set if the build ever gets it.
		local count = weapon_set_count(b)
		for set = 1, 3 do
			if set <= count or on[set] then group["set" .. set] = on[set] or false end
		end
	end
	b.skillsTab:ProcessSocketGroup(group)
	b.skillsTab:AddUndoState()
	return "skills"
end

-- A gem PoB knows by its name (any case), as its gem box finds one.
local function gem_named(b, name)
	local want = tostring(name or ""):lower():match("^%s*(.-)%s*$")
	for _, gemData in pairs((b.data or data).gems) do
		if gemData.name:lower() == want and not gemData.uniqueTriggered
			and not gemData.grantedEffect.fromItem and not gemData.grantedEffect.fromTree then
			return gemData
		end
	end
	error("Path of Building has no gem " .. tostring(name), 0)
end

-- A gem added to a group (group 0: a new group), at the level PoB gives
-- a new gem, as its gem box adds one.
function changes.add_gem(b, c)
	local tab = b.skillsTab
	local groups = tab.socketGroupList
	local g = tonumber(c.group) or 0
	local group
	if g == 0 then
		group = { label = "", enabled = true, gemList = { } }
		table.insert(groups, group)
	else
		group = groups[g]
		if not group then error("the build has no skill group " .. tostring(c.group), 0) end
		if group.source then error("that group comes from an item", 0) end
	end
	local gemData = gem_named(b, c.name)
	local gem = {
		nameSpec = gemData.name, gemId = gemData.id, skillId = gemData.grantedEffectId,
		-- PoE2's support gems have no quality (PoB's default is a PoE1 habit).
		level = tab:ProcessGemLevel(gemData),
		quality = (gemData.grantedEffect and gemData.grantedEffect.support) and 0 or (tab.defaultGemQuality or 0),
		enabled = true, enableGlobal1 = true, enableGlobal2 = true, count = 1,
		corrupted = false, corruptLevel = 0,
	}
	-- In place of a gem the group has (one change, one undo).
	local replace = tonumber(c.replace)
	if replace and g ~= 0 then
		if not group.gemList[replace] then
			error("the group has no gem " .. tostring(c.replace), 0)
		end
		group.gemList[replace] = gem
	else
		table.insert(group.gemList, gem)
	end
	tab:ProcessSocketGroup(group)
	tab:AddUndoState()
	return "skills"
end

function changes.remove_gem(b, c)
	local group, gem = gem_at(b, c)
	if group.source then error("that group comes from an item", 0) end
	table.remove(group.gemList, tonumber(c.gem))
	b.skillsTab:ProcessSocketGroup(group)
	b.skillsTab:AddUndoState()
	return "skills"
end

-- A group removed, as PoB's Delete does (the main skill's group number
-- follows).
function changes.remove_group(b, c)
	local g = tonumber(c.group) or 0
	local groups = b.skillsTab.socketGroupList
	local group = groups[g]
	if not group then error("the build has no skill group " .. tostring(c.group), 0) end
	if group.source then error("that group comes from an item", 0) end
	table.remove(groups, g)
	if b.skillsTab.displayGroup == group then b.skillsTab.displayGroup = nil end
	local main = tonumber(b.mainSocketGroup) or 1
	if main > g then b.mainSocketGroup = main - 1 end
	if main > #groups then b.mainSocketGroup = math.max(#groups, 1) end
	local calcs = b.calcsTab.input.skill_number
	if calcs and calcs > g then b.calcsTab.input.skill_number = calcs - 1 end
	-- The build's own main skill (`own_main`, what every edit and the save
	-- go back to) follows too, as PoB's own does above. Without this a
	-- group removed before it made the next edit, and the saved file, use
	-- the group after it (audit 2026-12-18, finding 5). PoB's undo puts
	-- its mainSocketGroup back from its state; `own_main` is put back from
	-- this entry's note by step().
	local own_was = own_main and { group = own_main.group, active = own_main.active }
	if own_main then
		local own = tonumber(own_main.group) or 1
		if own > g then own = own - 1 end
		if own > #groups then own = math.max(#groups, 1) end
		own_main = { group = own, active = own_main.active }
	end
	b.skillsTab:AddUndoState()
	return "skills", { own_was = own_was, own_now = own_main }
end

-- PoB's unique database (Main's uniqueDB), loaded as its frames would.
local function unique_db()
	local db = main.uniqueDB
	local frames = 0
	while db.loading and frames < 2000 do
		runCallback("OnFrame")
		frames = frames + 1
	end
	if db.loading then error("Path of Building's uniques didn't load", 0) end
	return db.list
end

-- A unique from that database, at the quality a new item gets.
-- NormaliseQuality only sets the number: the item's own figures (a
-- weapon's damage, an armour's defences, how much a flask recovers) are
-- worked out from it by BuildModList, which PoB runs when the item goes in
-- the build's list. Without it here, a unique was tried at 0% quality and
-- worn at 20%, if its text names no quality (35 of 0.28.1's: Lioneye's
-- Glare at 223 damage a second instead of 268, Olroth's Resolve at 920
-- life instead of 1,104). The optimizer and the Trader undersold those,
-- and what was said of one wasn't what the plan then made (audit,
-- 2026-12-26).
local function unique_item(db)
	local item = new("Item"):Item(db.raw)
	item:NormaliseQuality()
	if item.base then item:BuildModList() end
	return item
end

-- A base from PoB's base lists, by its label (its name, with PoB's
-- distinction where several share one).
local function base_named(name)
	for _, list in pairs(data.itemBaseLists) do
		for _, entry in ipairs(list) do
			if entry.label == name or entry.name == name then return entry end
		end
	end
end

-- A new item, as PoB's Items tab makes one: a unique from its database
-- (as a Ctrl+click adds it), a Normal item of a base (as its Craft item
-- does, adapted), or an item's text (as its paste does).
local function new_item(b, c)
	if c.source == "unique" then
		local db = unique_db()[tostring(c.name)]
		if not db then error("Path of Building has no unique " .. tostring(c.name), 0) end
		return unique_item(db)
	elseif c.source == "base" then
		local entry = base_named(tostring(c.name))
		if not entry then error("Path of Building has no base " .. tostring(c.name), 0) end
		local base = entry.base
		local item = new("Item"):Item()
		item.name = entry.name
		item.base = base
		item.baseName = entry.name
		item.charmLimit = base.charmLimit
		item.spiritValue = base.spiritValue
		item.buffModLines = {}
		item.enchantModLines = {}
		item.runeModLines = {}
		item.classRequirementModLines = {}
		item.implicitModLines = {}
		item.explicitModLines = {}
		item.sockets = {}
		item.runes = {}
		item.quality = base.quality and 0 or nil
		if base.socketLimit and (base.weapon or base.armour or base.tags.wand or base.tags.staff or base.tags.sceptre) then
			for _ = 1, base.socketLimit do item.sockets[#item.sockets + 1] = { group = 0 } end
			item.itemSocketCount = #item.sockets
		end
		item.rarity = "NORMAL"
		if base.implicit then
			local at = 1
			for line in base.implicit:gmatch("[^\n]+") do
				local modList, extra = modLib.parseMod(line)
				item.implicitModLines[#item.implicitModLines + 1] = {
					line = line, extra = extra, modList = modList or {},
					modTags = base.implicitModTypes and base.implicitModTypes[at] or {},
				}
				at = at + 1
			end
		end
		if base.variantList then
			item.variantList = copyTable(base.variantList, true)
			item.variant = 1
			item.baseLines = {}
		end
		if base.type == "Jewel" and base.subType == "Radius" then item.jewelRadiusLabel = "Small" end
		item:NormaliseQuality()
		item:BuildAndParseRaw()
		return item
	else
		local item = new("Item"):Item(tostring(c.item or ""))
		if not item.base then error("Path of Building couldn't read the item", 0) end
		return item
	end
end

-- Where PoB's Ctrl+click wears a new item: its primary slot (in the
-- weapon set in use), if it goes there.
local function wear_slot(b, item)
	local itemsTab = b.itemsTab
	local name = item:GetPrimarySlot()
	local slot = name and itemsTab.slots[name]
	if slot and slot.weaponSet then
		name = weaponSetSlotName(name, itemsTab.activeItemSet.weaponSet)
		slot = itemsTab.slots[name]
	end
	if slot and itemsTab:IsItemValidForSlot(item, name) then return slot end
end

-- A new item into the build (a unique, a base or a text), worn in its
-- slot when asked and it goes there.
function changes.add_item(b, c)
	local itemsTab = b.itemsTab
	local item = new_item(b, c)
	-- Where it's worn is checked before the item is added: an edit that's
	-- refused must change nothing. (Audit: it was added first, so a
	-- refused "wear it in the Helmet" still left the item in the build's
	-- list, with no undo step to take it out.)
	local slot
	if c.wear then
		slot = c.slot and slot_named(b, c.slot) or wear_slot(b, item)
		if not slot then error((item.name or "it") .. " has no slot to go in", 0) end
		if not itemsTab:IsItemValidForSlot(item, slot.slotName) then
			error((item.name or "it") .. " doesn't go in " .. slot.slotName, 0)
		end
	end
	itemsTab:AddItem(item, true)
	if slot then
		slot:SetSelItemId(item.id)
		-- A flask or charm counted as kept up, as ticking its slot does.
		if c.active then
			slot.active = true
			itemsTab.activeItemSet[slot.slotName].active = true
		end
	end
	itemsTab:PopulateSlots()
	itemsTab:AddUndoState()
	return "items"
end

function changes.equip(b, c)
	local itemsTab = b.itemsTab
	local slot = slot_named(b, c.slot)
	itemsTab:CreateDisplayItemFromRaw(tostring(c.item))
	local item = itemsTab.displayItem
	if not item or not item.base then error("Path of Building couldn't read the item", 0) end
	if not itemsTab:IsItemValidForSlot(item, slot.slotName) then
		error("it doesn't go in " .. slot.slotName, 0)
	end
	itemsTab:AddDisplayItem(true)
	slot:SetSelItemId(item.id)
	itemsTab:PopulateSlots()
	itemsTab:AddUndoState()
	return "items"
end

-- An item of the build's rewritten from its text, as PoB's "Edit..."
-- saves it: the same id, so it stays worn wherever it was.
function changes.edit_item(b, c)
	local itemsTab = b.itemsTab
	local id = tonumber(c.id) or 0
	if not itemsTab.items[id] then error("the build has no item " .. tostring(c.id), 0) end
	local item = new("Item"):Item(tostring(c.item or ""))
	if not item.base then
		error("Path of Building couldn't read the item: check its name and base lines", 0)
	end
	item.id = id
	itemsTab:AddItem(item, true)
	itemsTab:PopulateSlots()
	itemsTab:AddUndoState()
	return "items"
end

-- An item taken out of the build (and off wherever it was worn), as
-- PoB's Delete does.
function changes.remove_item(b, c)
	local itemsTab = b.itemsTab
	local item = itemsTab.items[tonumber(c.id) or 0]
	if not item then error("the build has no item " .. tostring(c.id), 0) end
	itemsTab:DeleteItem(item)
	return "items"
end

-- An item the build has (by PoB's id) worn in a slot.
function changes.wear(b, c)
	local itemsTab = b.itemsTab
	local slot = slot_named(b, c.slot)
	local item = itemsTab.items[tonumber(c.id) or 0]
	if not item then error("the build has no item " .. tostring(c.id), 0) end
	if not itemsTab:IsItemValidForSlot(item, slot.slotName) then
		error((item.name or "it") .. " doesn't go in " .. slot.slotName, 0)
	end
	if slot.selItemId == item.id then error((item.name or "it") .. " is already worn there", 0) end
	slot:SetSelItemId(item.id)
	itemsTab:PopulateSlots()
	itemsTab:AddUndoState()
	return "items"
end

function changes.unequip(b, c)
	local slot = slot_named(b, c.slot)
	-- Empty already is as asked, not an error: PoB itself takes an off-hand
	-- out when a plan's tree or weapon leaves no hand for it, before the
	-- plan's own edit saying so comes.
	if (slot.selItemId or 0) == 0 then return "items" end
	slot:SetSelItemId(0)
	b.itemsTab:PopulateSlots()
	b.itemsTab:AddUndoState()
	return "items"
end

function changes.level(b, c)
	local level = tonumber(c.level)
	if not level then error("a level is a number", 0) end
	local was = b.characterLevel
	set_level(b, level)
	return "level", { was = was, now = b.characterLevel }
end

-- The build's facts after an edit, undo or redo, and PoB's lines for what
-- changed against `before` (the output before it).
local function after_edit(b, before, into)
	into.ok = true
	into.edits = edit_state()
	into.lines = compare_lines(b, before, b.calcsTab.mainOutput)
	return build_facts(b, into)
end

-- One change to the build (`change`: {kind = alloc, dealloc, config, gem,
-- group, equip, unequip, level, ...}), kept until saved, undone by `undo`.
function ops.edit(req)
	local b = build()
	local c = type(req.change) == "table" and req.change or {}
	local apply = changes[c.kind]
	if not apply then error("no such change: " .. tostring(c.kind), 0) end
	if not CHANGE_TAB[c.kind] then error("the change " .. c.kind .. " can't be undone", 0) end
	pick_main(b, main_asked(req))
	local before = b.calcsTab.mainOutput
	-- How many undo states the change adds to its tab's list (adding an
	-- item adds two: the item, then wearing it). A tab whose list has no
	-- state from before (PoB starts some lists at their first edit) gets
	-- one first, or the change couldn't be undone.
	local handler = undo_handler(b, CHANGE_TAB[c.kind])
	if handler and not handler.undo[1] then handler:ResetUndo() end
	local had = handler and #handler.undo or 0
	local tab, level = apply(b, c)
	if tab ~= CHANGE_TAB[c.kind] then
		error("the change " .. c.kind .. " was undone by " .. tostring(tab) .. ", not " .. CHANGE_TAB[c.kind], 0)
	end
	local states = handler and math.max(#handler.undo - had, 1) or 0
	history.undo[#history.undo + 1] = { tab = tab, level = level, states = states }
	history.redo = {}
	history.unsaved = true
	recalc(b)
	return after_edit(b, before, {})
end

local function step(req, from, to, how)
	local b = build()
	local entry = table.remove(from)
	if not entry then error("nothing to " .. how, 0) end
	pick_main(b, main_asked(req))
	local before = b.calcsTab.mainOutput
	if entry.tab == "level" then
		set_level(b, how == "undo" and entry.level.was or entry.level.now)
	elseif entry.tab == "notes" then
		notes_edit(b):SetText(how == "undo" and entry.level.was or entry.level.now)
	else
		local handler = undo_handler(b, entry.tab)
		for _ = 1, entry.states or 1 do
			handler[how == "undo" and "Undo" or "Redo"](handler)
		end
		-- A change that moved the build's own main skill (remove_group)
		-- noted where it was and where it went.
		if entry.level and entry.level.own_was then
			own_main = how == "undo" and entry.level.own_was or entry.level.own_now
		end
		if entry.tab == "items" then
			local itemsTab = b.itemsTab
			-- PoB's items undo puts back the items and the item sets (each
			-- slot's tick, "active", kept in the set) but not the slots'
			-- own ticks, which its calculations read: a flask put in counted
			-- as kept up (add_item's `active`) left the slot ticked after
			-- the undo, so what was worn there before counted as kept up.
			-- The ticks are taken from the set again, as PoB does when it
			-- switches sets (SetActiveItemSet). Eighth audit, finding 4.
			local set = itemsTab.activeItemSet or {}
			for name, slot in pairs(itemsTab.slots or {}) do
				if not slot.nodeId and set[name] then
					slot.active = set[name].active
				end
			end
			itemsTab:PopulateSlots()
		end
	end
	to[#to + 1] = entry
	history.unsaved = true
	recalc(b)
	return after_edit(b, before, { tab = entry.tab })
end

function ops.undo(req)
	return step(req, history.undo, history.redo, "undo")
end

function ops.redo(req)
	return step(req, history.redo, history.undo, "redo")
end

-- The build's text with its edits, for the app to write. The build's own
-- main skill is put back first: a skill picked for a comparison is never
-- saved.
-- PoB's Notes tab's text.
function ops.notes(req)
	local b = build()
	return { ok = true, text = notes_edit(b).buf, edits = edit_state() }
end

-- PoB's build code (Import/Export's "Generate"), of the build as the app
-- has it (plan included), with its own main skill.
function ops.build_code(req)
	local b = build()
	pick_main(b, own_main)
	local xml = b:SaveDB("code")
	if not xml then error("Path of Building couldn't write the build", 0) end
	local packed, err = Deflate(xml)
	if not packed then error("couldn't pack the build: " .. tostring(err), 0) end
	local code = common.base64.encode(packed):gsub("+", "-"):gsub("/", "_")
	return { ok = true, code = code }
end

-- PoE2's in-game Build Planner (the passive tree's "Build Planner"
-- button) reads `*.build` files: JSON in GGG's documented format
-- (developer docs, "File Formats", Build Planner, version 1). It names
-- everything by the game's own ids, which PoB's data already carries:
-- a passive by its PassiveSkills id (the tree's `stringId`), a gem by
-- its BaseItemTypes id (the gem's `gameId`), the ascendancy by its
-- `internalId` ("Warrior1"), a gear slot by its Inventories id. So the
-- file is made from the build alone, with nothing read from the game.
--
-- The slots the planner can mark, PoB's name -> the game's inventory id.
-- GGG's example names Weapon1, BodyArmour1, Boots1, Helm1, Gloves1,
-- Belt1, Ring1, Ring2 and Amulet1; the off hand and the second weapon
-- set follow the game's inventory names (Offhand1, Weapon2, Offhand2).
-- Flasks and charms are left out: their slots are a row of one inventory
-- each (slot_x), which the docs don't spell out.
local PLANNER_SLOTS = {
	{ "Weapon 1", "Weapon1" },
	{ "Weapon 2", "Offhand1" },
	{ "Weapon 1 Swap", "Weapon2" },
	{ "Weapon 2 Swap", "Offhand2" },
	{ "Helmet", "Helm1" },
	{ "Body Armour", "BodyArmour1" },
	{ "Gloves", "Gloves1" },
	{ "Boots", "Boots1" },
	{ "Amulet", "Amulet1" },
	{ "Ring 1", "Ring1" },
	{ "Ring 2", "Ring2" },
	{ "Belt", "Belt1" },
}
-- How many of a rare's mods its slot's note lists: enough to say what to
-- look for, few enough for a tooltip.
local PLANNER_MODS = 8

-- Text for the planner's hover notes. They take the game's markup
-- (`<b>{...}`, `<silver>{...}`), so a line that held `<`, `>`, `{` or `}`
-- would be read as markup: those are dropped (PoB's mod lines have none
-- in practice; this only keeps a stray one from breaking the note).
local function planner_text(text)
	return (StripEscapes(tostring(text or "")):gsub("[<>{}]", ""))
end

function ops.planner(req)
	local b = build()
	local spec = b.spec
	local tree = spec.tree

	-- Passives: every allocated node but the class's and the ascendancy's
	-- starts (the game gives those). The id is the base tree's node's: an
	-- attribute passive PoB has switched to Strength (and the like) is an
	-- override node, which may not carry the id; the choice goes in the
	-- hover note instead, as GGG's example does for attribute picks. A
	-- weapon-set passive keeps its set (PoB's allocMode 1 or 2 is the
	-- game's weapon_set). Sorted by node number, so the same build always
	-- writes the same file.
	local ids = {}
	for id in pairs(spec.allocNodes) do ids[#ids + 1] = id end
	table.sort(ids)
	local passives = setmetatable({}, { __jsontype = "array" })
	local missing = 0
	for _, id in ipairs(ids) do
		local node = spec.allocNodes[id]
		local base = tree.nodes[id] or node
		if node.type ~= "ClassStart" and node.type ~= "AscendClassStart" then
			local string_id = base.stringId or node.stringId
			if not string_id or string_id == "" then
				-- A node PoB's tree data has no game id for: it can't be
				-- named to the game, so it's counted (the app says so).
				missing = missing + 1
			else
				local entry = { id = string_id }
				local mode = tonumber(node.allocMode) or 0
				if mode == 1 or mode == 2 then entry.weapon_set = mode end
				local override = spec.hashOverrides and spec.hashOverrides[id]
				if (base.isAttribute or node.isAttribute) and override and override.dn then
					entry.additional_text = "<b>{" .. planner_text(override.dn) .. "}"
				end
				-- A jewel socket says which jewel the build puts in it.
				local jewel_id = spec.jewels and spec.jewels[id]
				local jewel = jewel_id and b.itemsTab.items[jewel_id]
				if jewel then
					entry.additional_text = "<b>{" .. planner_text(jewel.name) .. "}"
				end
				-- A Master at Arms's third set: GGG's docs end the index at
				-- 2, and one past it made the app refuse the whole build.
				-- Said in the hover note instead, so it's still planned.
				if mode > 2 then
					local note = entry.additional_text
					entry.additional_text = (note and note .. "\n" or "") .. "<b>{Weapon set " .. mode .. "}"
				end
				passives[#passives + 1] = entry
			end
		end
	end

	-- Skills: each enabled gem the build socketed (not those an item or a
	-- passive grants: there is no gem to plan), with the supports of its
	-- group. Meta gems aren't taken by the planner (GGG's docs), so they
	-- are left out and the skills socketed in them stand on their own.
	-- A skill in two groups is listed once (its first group's supports).
	local skills = setmetatable({}, { __jsontype = "array" })
	local seen = {}
	for _, group in ipairs(b.skillsTab.socketGroupList or {}) do
		if group.enabled ~= false and not group.source then
			local actives, supports = {}, setmetatable({}, { __jsontype = "array" })
			for _, gem in ipairs(group.gemList or {}) do
				local gd = gem.gemData
				local ge = gd and gd.grantedEffect
				if gem.enabled ~= false and gd and gd.gameId and ge then
					if ge.support then
						supports[#supports + 1] = { id = gd.gameId }
					elseif not (gd.tags and gd.tags.meta) then
						actives[#actives + 1] = gd.gameId
					end
				end
			end
			for _, id in ipairs(actives) do
				if not seen[id] then
					seen[id] = true
					local skill = { id = id }
					if #supports > 0 then skill.support_skills = supports end
					skills[#skills + 1] = skill
				end
			end
		end
	end

	-- Gear: a unique by its name (the game shows it in the slot); a rare
	-- or magic item as a note of its base and its mods, to look for.
	local slots = setmetatable({}, { __jsontype = "array" })
	local itemsTab = b.itemsTab
	for _, pair in ipairs(PLANNER_SLOTS) do
		local slot = itemsTab.slots[pair[1]]
		local item = slot and (slot.selItemId or 0) ~= 0 and itemsTab.items[slot.selItemId]
		if item then
			local entry = { inventory_id = pair[2] }
			if item.rarity == "UNIQUE" or item.rarity == "RELIC" then
				entry.unique_name = item.title
			else
				local lines = { "<silver>{" .. planner_text(item.baseName or item.name) .. "}" }
				for _, l in ipairs(item.explicitModLines or {}) do
					if #lines > PLANNER_MODS then break end
					local text = planner_text(l.line)
					if text ~= "" then lines[#lines + 1] = text end
				end
				entry.additional_text = table.concat(lines, "\n")
			end
			slots[#slots + 1] = entry
		end
	end

	local class = tree.classes[spec.curClassId]
	local asc = class and class.classes and class.classes[spec.curAscendClassId]
	return {
		ok = true,
		missing = missing,
		build = {
			name = req.name or b.buildName or "Build",
			description = "Path of Building's build, as poe2-pricer had it.",
			ascendancy = asc and asc.internalId or nil,
			passives = passives,
			skills = skills,
			inventory_slots = slots,
		},
	}
end

function ops.save(req)
	local b = build()
	pick_main(b, own_main)
	local xml = b:SaveDB(req.name or "save")
	if not xml then error("Path of Building couldn't write the build", 0) end
	-- A plan kept aside isn't a save.
	if not req.plan then history.unsaved = false end
	return build_facts(b, { ok = true, xml = xml, edits = edit_state() })
end

-- Whether PoB has a breakdown to show for `key` in an actor's breakdowns
-- (as Build.lua's GetStatBreakdownKey decides: something to draw).
local function has_breakdown(breakdown, key)
	if not breakdown then return false end
	local ns, name = key:match("^(%a+)%.(%a+)$")
	local data = ns and breakdown[ns] and breakdown[ns][name] or breakdown[key]
	return type(data) == "table" and (#data > 0
		or data.radius
		or data.rowList and #data.rowList > 0
		or data.reservations and #data.reservations > 0
		or data.damageTypes and #data.damageTypes > 0
		or data.slots and #data.slots > 0
		or data.modList and #data.modList > 0) and true or false
end

-- The Character window's own stat, "Elemental DPS": the part of the
-- skill's damage per second that is Fire, Cold or Lightning. PoB's sidebar
-- has no such line (Ches asked for one, for a friend, 2026-12-24); the key
-- can't be one of PoB's, whose stats have no dot after "Pricer".
local ELEMENTAL_KEY = "Pricer.ElementalDPS"
local ELEMENTS = { "Fire", "Cold", "Lightning" }

-- An actor's elemental damage per second from PoB's output, by where it
-- comes from; nil when it deals none. `actor`: "player" or "minion". What it counts, and why:
--   * hits: PoB's "Hit DPS" split by damage type. PoB keeps each type's
--     average only for a non-critical and a critical hit apart, so both are
--     weighed by the crit chance, as its own AverageHit is. Enemy
--     resistances are in these averages already. The *share* of the hit is
--     taken and applied to TotalDPS, rather than multiplying up again, so
--     that hit chance, speed and quantity stay PoB's.
--   * ignite and burning ground: Fire damage over time, as PoB counts them
--     in its Total DoT DPS. An ailment turned to another type goes by
--     that type: "Ignite you inflict deals Chaos Damage" isn't counted.
--   * the skill's own damage over time, its elemental part.
-- Poison, bleeding, impale and culling aren't elemental, so aren't in it.
-- Always per second, also for a skill PoB shows by its average hit.
local function elemental_dps(b, actor)
	local env = b.calcsTab.mainEnv and b.calcsTab.mainEnv[actor]
	local out = env and env.output
	if type(out) ~= "table" then return nil end
	local skill = env.mainSkill
	local function has(flag)
		return skill and skill.skillModList and skill.skillModList:Flag(skill.skillCfg, flag)
	end
	local function num(v) return type(v) == "number" and v == v and v or 0 end
	-- Attacks are worked out per hand (dual wielding: both), each with its
	-- own damage and crit chance; anything else on the output itself.
	local hands = {}
	for _, hand in ipairs({ "MainHand", "OffHand" }) do
		local h = out[hand]
		if type(h) == "table" and num(h.TotalDPS) > 0 then hands[#hands + 1] = h end
	end
	if #hands == 0 then hands[1] = out end
	local dealt, by_type = 0, { Fire = 0, Cold = 0, Lightning = 0 }
	for _, h in ipairs(hands) do
		local crit = num(h.CritChance) / 100
		local dps, average = num(h.TotalDPS), num(h.AverageHit)
		if dps > 0 and average > 0 then
			dealt = dealt + dps
			for _, t in ipairs(ELEMENTS) do
				local hit = num(h[t .. "HitAverage"]) * (1 - crit) + num(h[t .. "CritAverage"]) * crit
				by_type[t] = by_type[t] + dps * hit / average
			end
		end
	end
	-- Both hands' numbers are added up or averaged by PoB, depending on the
	-- skill: scaled to its total, either comes out right. Corrupted Blood
	-- (the app's patch) is put on that total but has no element.
	local total = num(out.TotalDPS) - num(out.CorruptedBloodFromHits)
	local scale = dealt > 0 and total / dealt or 0
	local parts, hits = {}, 0
	for _, t in ipairs(ELEMENTS) do
		by_type[t] = by_type[t] * scale
		hits = hits + by_type[t]
	end
	if hits > 0 then parts[#parts + 1] = { name = "hits", value = hits } end
	local dots = 0
	local function dot(name, value)
		-- Less than the sidebar can show (a hit with next to no Fire
		-- ignites now and then): "+ ignite 0.0" would only be noise.
		if value >= 0.05 then
			parts[#parts + 1] = { name = name, value = value }
			dots = dots + value
		end
	end
	-- (The order PoB asks these flags in: to Chaos wins.)
	if not has("IgniteToChaos") then dot("ignite", num(out.TotalIgniteDPS or out.IgniteDPS)) end
	-- "Bleeding you inflict deals Fire Damage instead of Physical Damage".
	if has("BleedToFire") and not has("BleedToChaos") then
		dot("bleeding as fire", num(out.TotalBleedDPS or out.BleedDPS))
	end
	dot("burning ground", num(out.BurningGroundDPS))
	-- TotalDot is 0 for a skill whose own damage over time is burning
	-- ground, so that isn't counted twice.
	local elemental, every = 0, 0
	for _, t in ipairs({ "Physical", "Lightning", "Cold", "Fire", "Chaos" }) do
		local v = num(out[t .. "Dot"])
		every = every + v
		if by_type[t] then elemental = elemental + v end
	end
	if every > 0 then dot("damage over time", num(out.TotalDot) * elemental / every) end
	local sum = hits + dots
	if sum <= 0 then return nil end
	return { total = sum, all_hits = num(out.TotalDPS), by_type = by_type, parts = parts }
end

-- A damage number as the sidebar writes its own.
local function dps_text(v)
	-- In brackets: formatNumSep also returns gsub's count.
	return (formatNumSep(string.format("%.1f", v)))
end

-- The stats the elemental line goes under: the last of these PoB lists, so
-- that it follows the numbers it's made of (Hit DPS, Ignite DPS...), or for
-- a skill shown by its average hit, that hit's.
local ELEMENTAL_AFTER = {
	AverageHit = true, AverageDamage = true, CritMultiplier = true, HitChance = true,
	TotalDPS = true, TotalDot = true, IgniteDPS = true, IgniteDamage = true,
	BurningGroundDPS = true,
}

-- The sidebar's rows, each with the breakdown behind it: the sidebar's
-- own, or for a stat the sidebar names none for (the offence lines of
-- many skills), the Calcs tab's for it, by the stat's name or the main
-- hand's (PoB keeps attack numbers per hand).
local function sidebar_rows(b)
	b:RefreshStatList()
	local stats = {}
	for actor, list in pairs({ player = b.displayStats, minion = b.minionDisplayStats }) do
		for _, data in ipairs(list or {}) do
			if data.label and data.stat then
				stats[actor .. "|" .. data.label .. ":"] = data.stat
			end
		end
	end
	local rows = {}
	for _, row in ipairs(b.controls.statBox.list or {}) do
		local key = type(row.breakdown) == "string" and row.breakdown or nil
		local actor = row.actorName or "player"
		local stat = row[2] and row.actorName
			and stats[actor .. "|" .. StripEscapes(tostring(row[1]))] or nil
		if not key and stat then
			local env = b.calcsTab.calcsEnv and b.calcsTab.calcsEnv[actor]
			local breakdown = env and env.breakdown
			if stat and has_breakdown(breakdown, stat) then
				key = stat
			elseif stat and has_breakdown(breakdown, "MainHand." .. stat) then
				key = "MainHand." .. stat
			end
		end
		rows[#rows + 1] = { row = row, key = key, actor = actor, stat = stat }
	end
	return rows
end

-- What Energy Shield and Evasion are before a Killstreak (Soul Collector),
-- as the game shows them in town, for a line under each; nil when no
-- Killstreak counts in it. The app counts a map's streak by default
-- (patches/killstreak.lua), which is right for a fight, but beside the
-- game's own number it looked like a mistake (Ches, 2026-12-25: 3,511 here,
-- 3,053 in his hideout). Those lines are "more" multipliers, so dividing
-- by them gives the number without.
local BEFORE_KILLSTREAK = { EnergyShield = true, Evasion = true }
local function before_killstreak(b, actor, stat)
	local env = b.calcsTab.mainEnv and b.calcsTab.mainEnv[actor]
	local value = env and env.output and env.output[stat]
	if type(value) ~= "number" or value <= 0 or not env.modDB then return nil end
	local more = 1
	for _, entry in ipairs(env.modDB:Tabulate("MORE", nil, stat)) do
		for _, tag in ipairs(entry.mod) do
			if tag.var == "Killstreak" then
				more = more * (1 + entry.value / 100)
				break
			end
		end
	end
	if more == 1 then return nil end
	return (formatNumSep(string.format("%d", round(value / more))))
end

-- PoB's sidebar: the stats it lists under the build (BuildDisplayStats,
-- as Build.lua's RefreshStatList draws them), with its colour codes left
-- in for the app, and its warnings. Each line names the breakdown behind
-- it (the Calcs tab's), if any.
function ops.stats(req)
	local b = build()
	pick_main(b, main_asked(req))
	local lines = setmetatable({}, { __jsontype = "array" })
	local rows = sidebar_rows(b)
	-- Where each actor's elemental line goes: after which row.
	local elemental_at = {}
	for i, r in ipairs(rows) do
		if r.stat and ELEMENTAL_AFTER[r.stat] then elemental_at[r.actor] = i end
	end
	for i, r in ipairs(rows) do
		local row = r.row
		if row[1] then
			lines[#lines + 1] = {
				label = tostring(row[1]),
				value = row[2] and tostring(row[2]) or nil,
				centred = row.align == "CENTER_X" or nil,
				breakdown = r.key,
				actor = row.actorName,
			}
		elseif #lines > 0 and not lines[#lines].gap then
			lines[#lines + 1] = { gap = true }
		end
		local before = BEFORE_KILLSTREAK[r.stat] and before_killstreak(b, r.actor, r.stat)
		if before then
			lines[#lines + 1] = {
				label = before .. " in town, before a Killstreak",
				centred = true,
				actor = r.actor,
			}
		end
		if elemental_at[r.actor] == i then
			local e = elemental_dps(b, r.actor)
			if e then
				lines[#lines + 1] = {
					label = "^7Elemental DPS:",
					value = "^7" .. dps_text(e.total),
					breakdown = ELEMENTAL_KEY,
					actor = r.actor,
				}
				-- What the number counts, under it.
				local counted = {}
				for _, p in ipairs(e.parts) do
					counted[#counted + 1] = #e.parts > 1 and p.name .. " " .. dps_text(p.value) or p.name
				end
				lines[#lines + 1] = {
					label = #counted > 1 and table.concat(counted, " + ") or counted[1] .. " only",
					centred = true,
					actor = r.actor,
				}
			end
		end
	end
	local warnings = setmetatable({}, { __jsontype = "array" })
	for _, line in ipairs(b.controls.warnings.lines or {}) do
		warnings[#warnings + 1] = tostring(line)
	end
	local points = b.controls.pointDisplay or {}
	return build_facts(b, {
		ok = true,
		lines = lines,
		warnings = warnings,
		level = tonumber(b.characterLevel),
		class = b.spec and b.spec.curClassName,
		ascendancy = b.spec and b.spec.curAscendClassName,
		points = points.str and tostring(points.str) or nil,
		progress = points.req and tostring(points.req) or nil,
		edits = edit_state(),
	})
end

-- The sidebar's stats as numbers, for putting two builds side by side
-- (pricer_core::build_compare). `stats` above gives PoB's text, which has
-- the overcap and notes in it and can't be subtracted; PoB's comparison
-- lines give only the change. The list, what's shown and how it's written
-- are PoB's (its BuildDisplayStats), so a stat a new PoB adds is compared
-- with nothing done here. Stats not shown now are given too, marked: the
-- other build may show them.
function ops.stat_values(req)
	local b = build()
	pick_main(b, main_asked(req))
	local stats = setmetatable({}, { __jsontype = "array" })
	local seen = {}
	local function take(list, actor, name, group)
		local out = actor and actor.output
		local skill = actor and actor.mainSkill
		local flags = skill and skill.activeEffect.statSet.skillFlags or {}
		if not out then return end
		for _, d in ipairs(list or {}) do
			if not d.stat and not d.label then
				group = group + 1
			elseif d.stat and d.label and d.fmt and not d.hideStat and (not d.flag or flags[d.flag]) then
				local v = out[d.stat]
				if type(v) == "table" and d.childStat then v = v[d.childStat] end
				local key = table.concat({ name, d.stat, d.childStat or "", d.label }, "|")
				if type(v) == "number" and v == v and not seen[key] then
					local ok, shown = pcall(function()
						if d.condFunc then return d.condFunc(v, out) and true or false end
						return v ~= 0
					end)
					shown = ok and shown
					-- A second entry of the same stat is for another
					-- condition: the one that holds is taken.
					if shown then seen[key] = true end
					local endless = v == math.huge
					if d.pc or d.mod then v = v * 100 end
					if d.mod then v = v - 100 end
					local decimals, suffix = d.fmt:match("%.(%d+)f(.*)$")
					if not decimals then suffix = d.fmt:match("^[%+%d]*[dgfi](.*)$") end
					if v ~= -math.huge then
						stats[#stats + 1] = {
							key = key, label = StripEscapes(d.label), value = not endless and v or nil,
							decimals = tonumber(decimals) or 0, suffix = ((suffix or ""):gsub("%%%%", "%%")),
							lower = d.lowerIsBetter or nil, shown = shown, group = group,
						}
					end
				end
			end
		end
	end
	local env = b.calcsTab.mainEnv or {}
	if is_minion(b) then take(b.minionDisplayStats, env.minion, "minion", -100) end
	take(b.displayStats, env.player, "player", 0)
	-- Of two entries of one stat only a shown one counts, if there is one.
	local kept = setmetatable({}, { __jsontype = "array" })
	local had = {}
	for _, s in ipairs(stats) do
		if s.shown or not seen[s.key] and not had[s.key] then
			had[s.key] = true
			kept[#kept + 1] = s
		end
	end
	return { ok = true, stats = kept }
end

-- A number JSON can carry: PoB's output holds math.huge now and then (an
-- EHP nothing can get through) and NaN after a 0/0, and neither is JSON.
local function json_number(v)
	if type(v) ~= "number" or v ~= v or v == math.huge or v == -math.huge then return nil end
	return v
end

-- The build in maps with other mods on them (pricer_core::map_effect, which
-- knows what each waystone mod is): one answer per set of changes asked for,
-- the first being a map without any. Nothing of the build changes: the mods
-- are put at the end of the lists the Configuration tab hands to each
-- calculation, and its options for the enemy's hits set, only while one runs.
-- (Adding them to the build's "Custom Modifiers" instead would need them as
-- text, and PoB's parser has no words for most enemy mods.)
function ops.map_effect(req)
	local b = build()
	pick_main(b, main_asked(req))
	local tab = b.configTab
	local input, placeholder = tab.input, tab.placeholder or {}
	local types = { "Physical", "Lightning", "Cold", "Fire", "Chaos" }
	local minion = is_minion(b)
	local calc = b.calcsTab:GetMiscCalculator()
	-- The headline damage is told by the stat of the plain map throughout.
	local dps_stat = nil
	-- What one hit of each type deals in a plain map, all of them together:
	-- the scale every run's hit pool is told in.
	local plain_hit = nil

	local function run(knobs)
		local lists = { tab.modList, tab.enemyModList }
		local lengths = { #lists[1], #lists[2] }
		local was = {}
		local function set(var, value)
			if was[var] == nil then was[var] = { value = input[var] } end
			input[var] = value
		end
		local function option(var)
			return tonumber(input[var]) or tonumber(placeholder[var]) or 0
		end
		local ok, out = pcall(function()
			for _, m in ipairs(knobs.mods or {}) do
				lists[m.enemy and 2 or 1]:NewMod(m.name, m.kind, m.value, "Map mod")
			end
			for t, v in pairs(knobs.pen or {}) do
				set("enemy" .. t .. "Pen", option("enemy" .. t .. "Pen") + v)
			end
			-- Extra damage of all the monster deals, not of its physical
			-- part alone as PoB's "DamageGainAs" for enemies has it: put
			-- on that type's hit, for the hit pool.
			local all = 0
			for _, t in ipairs(types) do all = all + option("enemy" .. t .. "Damage") end
			local more = {}
			for t, v in pairs(knobs.extra or {}) do
				more["enemy" .. t .. "Damage"] = option("enemy" .. t .. "Damage") + all * v / 100
			end
			for var, v in pairs(more) do set(var, v) end
			return calc({})
		end)
		for i, list in ipairs(lists) do
			for at = #list, lengths[i] + 1, -1 do list[at] = nil end
		end
		for var, old in pairs(was) do input[var] = old.value end
		if not ok then error(out, 0) end

		if not dps_stat then dps_stat = headline(out, minion, b) end
		plain_hit = plain_hit or tonumber(out.totalEnemyDamageIn)
		local hits = setmetatable({}, { __jsontype = "object" })
		local over = setmetatable({}, { __jsontype = "object" })
		for _, t in ipairs(types) do
			hits[t] = json_number(out[t .. "MaximumHitTaken"])
			over[t] = json_number(out[t .. "ResistOverCap"])
		end
		local before_death = tonumber(out.TotalNumberOfHits)
		return {
			hits = hits,
			over_cap = over,
			-- PoB's hit pool is hits survived times what each deals before
			-- the enemy's modifiers. A map's extra damage was put into the
			-- latter above, so the plain map's is used for every run.
			ehp = before_death and plain_hit and json_number(before_death * plain_hit),
			life_regen = json_number(out.LifeRegenRecovery),
			life_leech = json_number(out.LifeLeechGainRate),
			es_recharge = json_number(out.EnergyShieldRecharge),
			dps = json_number(stat_value(minion and out.Minion or out, dps_stat)),
			crit = json_number(out.EnemyCritChance),
			armour = json_number(out.Armour),
			curse_avoid = json_number(out.CurseAvoidChance),
		}
	end

	local runs = setmetatable({}, { __jsontype = "array" })
	for i, knobs in ipairs(req.runs or {}) do runs[i] = run(knobs) end
	return build_facts(b, { ok = true, runs = runs })
end

-- PoB's raw numbers (calcsTab.mainOutput, what the sidebar is drawn from)
-- by their keys, for the skill `main`: for `compare`, which agents use to
-- weigh build variants against each other. Raw keys rather than the
-- sidebar's text so the caller can work out deltas without parsing PoB's
-- formatting. A dotted key walks into PoB's nested tables
-- (`Minion.TotalDPS`, `MainHand.Accuracy`). `all`: every top-level number
-- and flag (an agent's way to find the key it wants, or to see everything
-- an edit moved). A key PoB doesn't have is left out of the answer, not an
-- error: a variant may well lack a stat its base had (a minion's).
function ops.output(req)
	local b = build()
	pick_main(b, main_asked(req))
	local out = b.calcsTab.mainOutput or {}
	-- An object even when empty (dkjson would write an empty table as []).
	local values = setmetatable({}, { __jsontype = "object" })
	if req.all then
		for k, v in pairs(out) do
			if type(k) == "string" then
				if type(v) == "boolean" then values[k] = v else values[k] = json_number(v) end
			end
		end
	end
	for _, key in ipairs(type(req.keys) == "table" and req.keys or {}) do
		local v = out
		for part in tostring(key):gmatch("[^%.]+") do
			if type(v) ~= "table" then v = nil break end
			v = v[part]
		end
		if type(v) == "boolean" then values[key] = v else values[key] = json_number(v) end
	end
	return build_facts(b, { ok = true, values = values })
end

-- A breakdown control's sections, as PoB lays them out: text lines, and
-- tables with the columns some row has text in.
local function breakdown_sections(control)
	local sections = setmetatable({}, { __jsontype = "array" })
	for _, section in ipairs(control.shown and control.sectionList or {}) do
		if section.type == "TEXT" then
			local lines = setmetatable({}, { __jsontype = "array" })
			for _, l in ipairs(section.lines) do lines[#lines + 1] = tostring(l) end
			sections[#sections + 1] = { kind = "text", lines = lines }
		elseif section.type == "TABLE" then
			-- The columns some row has text in, as PoB draws them.
			local cols = {}
			for _, col in ipairs(section.colList) do
				for _, row in ipairs(section.rowList) do
					local v = row[col.key]
					if v ~= nil and tostring(v) ~= "" then
						cols[#cols + 1] = col
						break
					end
				end
			end
			local columns = setmetatable({}, { __jsontype = "array" })
			for _, col in ipairs(cols) do
				columns[#columns + 1] = { label = col.label, right = col.right or nil }
			end
			local rows = setmetatable({}, { __jsontype = "array" })
			for _, row in ipairs(section.rowList) do
				local cells = setmetatable({}, { __jsontype = "array" })
				for _, col in ipairs(cols) do
					local v = row[col.key]
					cells[#cells + 1] = v ~= nil and tostring(v) or ""
				end
				rows[#rows + 1] = cells
			end
			sections[#sections + 1] = {
				kind = "table", label = section.label, footer = section.footer,
				columns = columns, rows = rows,
			}
		end
	end
	return sections
end

-- The elemental line's breakdown, in the shape of PoB's: each element's
-- part of the hits, the damage over time, and what is and isn't counted.
local function elemental_breakdown(b, actor)
	local e = elemental_dps(b, actor)
	if not e then error("the skill deals no elemental damage", 0) end
	local lines = setmetatable({}, { __jsontype = "array" })
	for _, t in ipairs(ELEMENTS) do
		local v = e.by_type[t]
		if v > 0 then
			lines[#lines + 1] = string.format("%s%s ^8(%s hits, %.0f%% of Hit DPS)",
				colorCodes[t:upper()], dps_text(v), t, v / e.all_hits * 100)
		end
	end
	for _, p in ipairs(e.parts) do
		if p.name ~= "hits" then
			lines[#lines + 1] = string.format("%s ^8(%s)", dps_text(p.value), p.name)
		end
	end
	lines[#lines + 1] = "= " .. dps_text(e.total)
	local about = setmetatable({
		"^8Fire, Cold and Lightning damage per second, after the enemy's resistances.",
		"^8Counts hits, ignite, burning ground and the skill's own damage over time.",
		"^8Not poison, impale, culling or (unless made Fire) bleeding.",
	}, { __jsontype = "array" })
	return {
		ok = true,
		key = ELEMENTAL_KEY,
		actor = actor,
		label = "^7Elemental DPS:",
		value = "^7" .. dps_text(e.total),
		sections = setmetatable({
			{ kind = "text", lines = lines },
			{ kind = "text", lines = about },
		}, { __jsontype = "array" }),
	}
end

-- PoB's breakdown of one sidebar stat (what hovering it in PoB shows,
-- from its Calcs tab): text lines (formulas) and tables (the modifiers
-- and their sources, gear slots, damage types), as PoB's
-- CalcBreakdownControl lays them out. Colour codes are left in.
function ops.breakdown(req)
	local b = build()
	pick_main(b, main_asked(req))
	local actor = req.actor or "player"
	-- The app's own line: PoB has no breakdown of it.
	if req.key == ELEMENTAL_KEY then return elemental_breakdown(b, actor) end
	local line
	for _, r in ipairs(sidebar_rows(b)) do
		if r.key == req.key and r.actor == actor then
			line = r.row
			break
		end
	end
	if not line then error("PoB's sidebar has no " .. tostring(req.key), 0) end
	local data = b:GetSidebarBreakdown(req.key, line.modNames, line.ignoredSections, actor)
	local control = b.controls.breakdown
	control.sourceData = nil
	control:SetBreakdownData(data, true, actor)
	local sections = breakdown_sections(control)
	control:SetBreakdownData()
	return {
		ok = true,
		key = req.key,
		actor = actor,
		label = tostring(line[1] or ""),
		value = line[2] and tostring(line[2]) or nil,
		sections = sections,
	}
end

-- The Calcs tab works out the skill it shows (its own pick, apart from
-- the sidebar's): made the main skill's, as the app has one skill.
local function calcs_follow_main(b)
	local tab = b.calcsTab
	local group = (b.skillsTab.socketGroupList or {})[tonumber(b.mainSocketGroup) or 1]
	local changed = false
	if tab.input.skill_number ~= b.mainSocketGroup then
		tab.input.skill_number = b.mainSocketGroup
		changed = true
	end
	if group and group.mainActiveSkillCalcs ~= group.mainActiveSkill then
		group.mainActiveSkillCalcs = group.mainActiveSkill
		changed = true
	end
	if changed then
		b.buildFlag = true
		runCallback("OnFrame")
	end
end

-- PoB's Calcs tab: each section (Skill Hit Damage, Life, Resists...)
-- with its rows and cells as PoB formats them (formatCalcStr), the
-- sections and rows that don't apply to the skill left out as PoB does
-- (CheckFlag). A cell with a breakdown is named by where it sits, for
-- `calc_breakdown`. Colour codes are left in.
function ops.calcs(req)
	local b = build()
	pick_main(b, main_asked(req))
	calcs_follow_main(b)
	local tab = b.calcsTab
	local actor = tab.input.showMinion and tab.calcsEnv.minion or tab.calcsEnv.player
	local sections = setmetatable({}, { __jsontype = "array" })
	for si, section in ipairs(tab.sectionList) do
		if not section.hasControls and tab:CheckFlag(section) then
			local subs = setmetatable({}, { __jsontype = "array" })
			for ssi, sub in ipairs(section.subSection) do
				local rows = setmetatable({}, { __jsontype = "array" })
				for ri, row in ipairs(sub.data) do
					if tab:CheckFlag(row) then
						local cells = setmetatable({}, { __jsontype = "array" })
						for ci, col in ipairs(row) do
							if col.format and tab:CheckFlag(col) then
								local ok, text = pcall(formatCalcStr, col.format, actor, col)
								cells[#cells + 1] = {
									text = ok and tostring(text) or "?",
									at = { si, ssi, ri, ci },
									breakdown = (col[1] ~= nil) or nil,
								}
							else
								cells[#cells + 1] = { text = "" }
							end
						end
						rows[#rows + 1] = { label = row.label, colour = row.color, cells = cells }
					end
				end
				local extra
				if sub.data.extra then
					local ok, text = pcall(formatCalcStr, sub.data.extra, actor)
					extra = ok and tostring(text) or nil
				end
				if #rows > 0 then
					subs[#subs + 1] = {
						label = sub.label, extra = extra,
						collapsed = sub.defaultCollapsed or nil, rows = rows,
					}
				end
			end
			if #subs > 0 then
				sections[#sections + 1] = {
					id = section.id, group = section.group,
					colour = type(section.colour) == "string" and section.colour or nil,
					subsections = subs,
				}
			end
		end
	end
	return build_facts(b, { ok = true, sections = sections, edits = edit_state() })
end

-- PoB's breakdown of a Calcs tab cell (by where it sits: section,
-- subsection, row, cell, as `calcs` names it): what hovering it shows.
function ops.calc_breakdown(req)
	local b = build()
	pick_main(b, main_asked(req))
	calcs_follow_main(b)
	local at = req.at or {}
	local section = b.calcsTab.sectionList[tonumber(at[1]) or 0]
	local sub = section and section.subSection[tonumber(at[2]) or 0]
	local row = sub and sub.data[tonumber(at[3]) or 0]
	local col = row and row[tonumber(at[4]) or 0]
	if not col or not col.format then error("the Calcs tab has no such cell", 0) end
	local control = b.calcsTab.controls.breakdown
	control.sourceData = nil
	control:SetBreakdownData(col, true)
	local sections = breakdown_sections(control)
	control:SetBreakdownData()
	return { ok = true, label = row.label, sections = sections }
end

-- PoB's Configuration tab: each section (General, Skill Options, When In
-- Combat, For Effective DPS...) with the options PoB shows for this build
-- (its own `shown` rules: the skills, items and conditions the build has),
-- and any set away from its default even where PoB would hide it (PoB
-- shows those in red). Each option: its var, kind, label, value, default,
-- choices (a list's), and PoB's tooltip.
-- The app's patches: each one's name, what it does, whether it's on, and
-- the build's lines it reads now (from the build's gear, tree, skills and
-- Custom Modifiers, as the last calculation took them).
local function patch_report(b)
	local used = {}
	local function walk(db)
		while db do
			for _, list in pairs(db.mods or {}) do
				for _, m in ipairs(list) do
					if m.poe2Patch and m.poe2Line then
						local seen = used[m.poe2Patch] or {}
						used[m.poe2Patch] = seen
						seen[m.poe2Line] = true
					end
				end
			end
			db = db.parent
		end
	end
	local env = b.calcsTab.mainEnv
	if env then
		walk(env.player and env.player.modDB)
		walk(env.enemy and env.enemy.modDB)
		local skill = env.player and env.player.mainSkill
		walk(skill and skill.skillModList)
	end
	local out = setmetatable({}, { __jsontype = "array" })
	for _, patch in ipairs(patches) do
		local lines = setmetatable({}, { __jsontype = "array" })
		for line in pairs(used[patch.name] or {}) do lines[#lines + 1] = line end
		table.sort(lines)
		out[#out + 1] = { name = patch.name, label = patch.label or patch.name, about = patch.about, on = patch.on, aside = active(patch) == false and patch.on or nil, broken = patch.broken, lines = lines }
	end
	return out
end

-- PoB's options that only Path of Exile 1 can make true. PoB-PoE2 grew out
-- of PoB for PoE1 and still shows these to every build (they have no
-- ifSkill/ifCond rule to hide them), yet nothing in PoE2 gives them: no
-- line in PoB-PoE2's own data (uniques, mods, the 1.0 tree, skills) grants
-- Chaotic Might, Adrenaline, Unnerve or Covered in Ash/Frost (checked
-- against PoB 0.26.0; PoE2's "Adrenaline Vial" is a Sekhemas relic, not a
-- buff in maps). Ticking one would only make the numbers wrong, so the
-- window leaves them out, as Ches asked (2026-12-18). One already set is
-- still listed (as "set but unused", like PoB's red options) so it can be
-- cleared. Delirious stays: PoE2 has Delirium fog.
local POE1_ONLY = {
	buffChaoticMight = true,
	buffAdrenaline = true,
	conditionEnemyUnnerved = true,
	conditionEnemyCoveredInAsh = true,
	conditionEnemyCoveredInFrost = true,
}

function ops.config(req)
	local b = build()
	pick_main(b, main_asked(req))
	local tab = b.configTab
	local input = tab.configSets[tab.activeConfigSetId].input
	local sections = setmetatable({}, { __jsontype = "array" })
	local current
	local function text_of(v)
		if type(v) == "function" then
			local ok, out = pcall(v, tab.modList, b)
			v = ok and out or nil
		end
		return type(v) == "string" and v ~= "" and v or nil
	end
	for _, data in ipairs(require("Modules.ConfigOptions")) do
		if data.section then
			current = { section = data.section, col = data.col, options = setmetatable({}, { __jsontype = "array" }) }
			sections[#sections + 1] = current
		elseif data.var and current then
			local control = tab.varControls[data.var]
			local shown = true
			if control and type(control.shown) == "function" then
				local ok, out = pcall(control.shown)
				shown = ok and out and true or false
			elseif control and control.shown == false then
				shown = false
			end
			if POE1_ONLY[data.var] then shown = false end
			local value = input[data.var]
			local default = tab:GetDefaultState(data.var, type(value))
			local hidden_set = value ~= nil and value ~= default and not shown
			if shown or hidden_set then
				local list
				if data.type == "list" then
					list = setmetatable({}, { __jsontype = "array" })
					for _, entry in ipairs(data.list or {}) do
						list[#list + 1] = { val = entry.val, label = StripEscapes(tostring(entry.label)) }
					end
				end
				local tip
				if control then
					tip = text_of(control.tooltipText)
				end
				tip = tip or text_of(data.tooltip)
				current.options[#current.options + 1] = {
					var = data.var,
					kind = data.type,
					label = StripEscapes(tostring(data.label or data.var)):gsub(":%s*$", ""),
					value = value,
					default = default,
					list = list,
					tooltip = tip and StripEscapes(tip) or nil,
					unused = hidden_set or nil,
				}
			end
		end
	end
	local kept = setmetatable({}, { __jsontype = "array" })
	for _, section in ipairs(sections) do
		if #section.options > 0 then kept[#kept + 1] = section end
	end
	-- Custom Modifiers: each group's lines, and whether PoB reads each
	-- (as its box colours them: a line it can't read does nothing).
	local groups = setmetatable({}, { __jsontype = "array" })
	for _, g in ipairs(tab.configSets[tab.activeConfigSetId].customModsList or {}) do
		local lines = setmetatable({}, { __jsontype = "array" })
		for line in (g.text or ""):gmatch("([^\n]*)\n?") do
			local plain = StripEscapes(line):match("^%s*(.-)%s*$")
			if plain ~= "" then
				local mods, extra = modLib.parseMod(plain)
				lines[#lines + 1] = { text = plain, ok = (mods ~= nil and not extra) }
			end
		end
		groups[#groups + 1] = {
			title = g.title or "Default",
			enabled = g.enabled ~= false,
			text = g.text or "",
			lines = lines,
		}
	end
	return build_facts(b, { ok = true, sections = kept, custom_mods = groups, patches = patch_report(b), edits = edit_state() })
end

-- The passive tree, as PoB lays it out: every node (where, what kind,
-- its name and lines; the build's ascendancy's only) and the links
-- between them (an arc's centre and radius when PoB draws an arc), and
-- what the build allocates. The layout is the tree version's, so the app
-- keeps it; `tree_alloc` gives only what changes with the build.
-- The allocated jewel sockets (by node: the jewel in it, the build's
-- jewels that fit it, its radius ring in tree units), and the jewels.
local function jewel_sockets(b)
	local itemsTab, spec = b.itemsTab, b.spec
	local sockets = setmetatable({}, { __jsontype = "object" })
	local jewels = setmetatable({}, { __jsontype = "array" })
	local listed = {}
	local mult = (data.gameConstants or {})["PassiveTreeJewelDistanceMultiplier"] or 1
	for nodeId, slot in pairs(itemsTab.sockets or {}) do
		if spec.allocNodes[nodeId] then
			local fits = setmetatable({}, { __jsontype = "array" })
			for _, id in ipairs(itemsTab.itemOrderList or {}) do
				local item = itemsTab.items[id]
				if item and itemsTab:IsItemValidForSlot(item, slot.slotName) then
					fits[#fits + 1] = id
					if not listed[id] then
						listed[id] = true
						-- Its "Limited to", counted as PoB's CalcSetup counts
						-- it (every Timeless jewel together as "Historic",
						-- any other by its title): PoB switches off a jewel
						-- past its limit, so the tree window greys it out
						-- (Ches, 2026-12-19).
						local key
						if item.limit then
							key = (item.base and item.base.subType == "Timeless") and "Historic"
								or StripEscapes(tostring(item.title or item.name or "?"))
						end
						jewels[#jewels + 1] = {
							id = id,
							name = StripEscapes(tostring(item.name or "?")),
							rarity = item.rarity,
							base = item.baseName,
							limit = item.limit,
							limit_key = key,
						}
					end
				end
			end
			local worn = itemsTab.items[spec.jewels[nodeId] or 0]
			local ring
			if worn and worn.jewelRadiusIndex then
				local rad = data.jewelRadius[spec:GetJewelRadiusIndex(worn)]
				if rad then ring = { rad.inner * mult, rad.outer * mult } end
			end
			sockets[tostring(nodeId)] = {
				slot = slot.slotName,
				jewel = worn and worn.id or nil,
				fits = fits,
				ring = ring,
			}
		end
	end
	return sockets, jewels
end

local function tree_alloc_facts(b)
	local spec = b.spec
	local alloc = setmetatable({}, { __jsontype = "array" })
	for id, node in pairs(spec.allocNodes or {}) do
		if node.type ~= "ClassStart" and node.type ~= "AscendClassStart" then
			alloc[#alloc + 1] = id
		end
	end
	table.sort(alloc)
	-- What each allocated attribute passive gives (its option's name).
	local chosen = setmetatable({}, { __jsontype = "object" })
	for id, node in pairs(spec.allocNodes or {}) do
		local over = spec.hashOverrides and spec.hashOverrides[id]
		if node.isAttribute and over and over.dn then chosen[tostring(id)] = StripEscapes(tostring(over.dn)) end
	end
	-- The passives allocated to one weapon set, by node id (PoB's
	-- allocMode: 1 or 2; a shared passive isn't listed).
	local sets = setmetatable({}, { __jsontype = "object" })
	for id, node in pairs(spec.allocNodes or {}) do
		local m = tonumber(node.allocMode) or 0
		if m > 0 then sets[tostring(id)] = m end
	end
	local used, ascUsed = spec:CountAllocNodes()
	local points = b.controls.pointDisplay or {}
	local sockets, jewels = jewel_sockets(b)
	return {
		alloc = alloc,
		chosen = chosen,
		weapon_sets = sets,
		sockets = sockets,
		jewels = jewels,
		used = used,
		asc_used = ascUsed,
		-- Passives, each weapon set's, the ascendancy's (PoB's colours).
		points = points.str and tostring(points.str) or nil,
		required = points.req and StripEscapes(tostring(points.req)) or nil,
		class = spec.curClassName,
		ascendancy = spec.curAscendClassName,
		version = spec.treeVersion,
	}
end

-- Whether a node is where the class `class` starts.
local function class_start(node, class)
	if node.type ~= "ClassStart" or not class then return false end
	for _, name in pairs(node.classesStart or {}) do
		if name == class or (type(name) == "table" and name.name == class) then return true end
	end
	return false
end

-- A quest's reward on the tree. PoB 0.27 moved the campaign's rewards
-- (Uhtred's Boon "+10 to Spirit", the tattoos...) from its Configuration
-- tab onto the tree as nodes of their own: `isQuestReward`, and
-- `isFreeAllocate` (allocated on their own, detached, and not counted by
-- CountAllocNodes as a point spent). They are the game's to give, not a
-- place to spend a passive point: offered as one, a quest node looked
-- like a free +10 Spirit (it costs no point by PoB's count), so Next
-- passives put it first and the optimizer would take it for nothing.
-- PoB 0.26 has neither field (its quests were Configuration options):
-- nothing is a quest reward there, as before.
local function is_quest_reward(node)
	return (node.isQuestReward or node.isFreeAllocate) and true or false
end

function ops.tree(req)
	local b = build()
	local spec = b.spec
	local asc = spec.curAscendClassName
	local nodes = setmetatable({}, { __jsontype = "array" })
	local keep = {}
	for id, node in pairs(spec.nodes) do
		local mine = not node.ascendancyName or node.ascendancyName == asc
		if node.type ~= "OnlyImage" and mine and node.x and node.y and node.group then
			keep[id] = node
			local stats = setmetatable({}, { __jsontype = "array" })
			for _, line in ipairs(node.sd or {}) do stats[#stats + 1] = StripEscapes(tostring(line)) end
			nodes[#nodes + 1] = {
				id = id,
				x = math.floor(node.x * 10 + 0.5) / 10,
				y = math.floor(node.y * 10 + 0.5) / 10,
				kind = node.type,
				name = StripEscapes(tostring(node.dn or "")),
				stats = stats,
				asc = node.ascendancyName and true or nil,
				attribute = node.isAttribute and true or nil,
				quest = is_quest_reward(node) or nil,
				start = class_start(node, spec.curClassName) or nil,
			}
		end
	end
	table.sort(nodes, function(x, y) return x.id < y.id end)
	local tree = spec.tree
	local links = setmetatable({}, { __jsontype = "array" })
	for id, node in pairs(keep) do
		for _, connection in pairs(node.connections or {}) do
			local other = keep[connection.id]
			if other and other.id ~= id and other.ascendancyName == node.ascendancyName
				and node.classesStart == nil and other.classesStart == nil then
				local link = { node.id, other.id }
				local orbit = math.abs(connection.orbit or 0)
				local radius = orbit ~= 0 and tree.orbitRadii[orbit + 1]
				if radius then
					local r = radius * tree.scaleImage
					local dx, dy = other.x - node.x, other.y - node.y
					local dist = math.sqrt(dx * dx + dy * dy)
					if dist > 0 and dist < r * 2 then
						local perp = math.sqrt(r * r - dist * dist / 4) * (connection.orbit > 0 and 1 or -1)
						link[3] = math.floor((node.x + dx / 2 + perp * (dy / dist)) * 10 + 0.5) / 10
						link[4] = math.floor((node.y + dy / 2 - perp * (dx / dist)) * 10 + 0.5) / 10
						link[5] = math.floor(r * 10 + 0.5) / 10
					end
				end
				links[#links + 1] = link
			end
		end
	end
	-- The tree's art, as PoB's tree view draws it: each node's icon, its
	-- frame by state, its glow when allocated, their half sizes (tree
	-- units); the sprites by name (sheet in the version's folder, place).
	local where = {}
	for file, names in pairs(tree.spriteCoords or {}) do
		for name, c in pairs(names) do where[name] = { file, c.x, c.y, c.w, c.h } end
	end
	-- PoB 0.27's art: zstd DDS texture arrays (`ddsCoords`), each sprite a
	-- layer (a number: PoB's layer, from 1, the whole layer) or a part of
	-- one ({ x, y, w, h, layer }), as Common.lua's applyDDSCoords reads
	-- them. The sheet is named `<file>#<layer>`, which the app decodes as
	-- a texture of its own (tree_art.rs). A whole layer's size is in the
	-- file's name (`skills_64_64_BC1.dds.zst`: 64 by 64).
	-- The same icon is in `skills_*` and `skills-disabled_*` (PoB's
	-- greyed look for passives out of reach): the plain ones first, the
	-- greyed only for a name no other file has.
	local dds_files = {}
	for file in pairs(tree.ddsCoords or {}) do dds_files[#dds_files + 1] = file end
	table.sort(dds_files, function(x, y)
		local dx, dy = x:find("%-disabled") ~= nil, y:find("%-disabled") ~= nil
		if dx ~= dy then return dy end
		return x < y
	end)
	for _, file in ipairs(dds_files) do
		local names = tree.ddsCoords[file]
		local w, h = file:match("_(%d+)_(%d+)_[^_]+%.dds")
		w, h = tonumber(w), tonumber(h)
		for name, c in pairs(names) do
			if where[name] == nil then
				if type(c) == "number" and w and h then
					where[name] = { file .. "#" .. c, 0, 0, w, h }
				elseif type(c) == "table" and c[5] then
					where[name] = { file .. "#" .. c[5], c[1], c[2], c[3], c[4] }
				end
			end
		end
	end
	local sprites = setmetatable({}, { __jsontype = "object" })
	local function use(name)
		if name and where[name] then
			sprites[name] = where[name]
			return name
		end
	end
	for _, n in ipairs(nodes) do
		local node = keep[n.id]
		local size = node.targetSize or {}
		local frame = size.overlay or size
		local a = {}
		if node.type == "AscendClassStart" then
			local middle = use("AscendancyMiddle")
			a.frames = { unalloc = middle, path = middle, alloc = middle }
		elseif node.type ~= "ClassStart" then
			local over = node.overlay or {}
			a.frames = { unalloc = use(over.unalloc), path = use(over.path), alloc = use(over.alloc) }
			if node.type ~= "Socket" and not node.containJewelSocket then
				a.icon = use(node.icon)
				a.effect = use(node.activeEffectImage)
			end
		end
		a.size = size.width
		a.frame_size = frame.width
		a.effect_size = size.effect and size.effect.width or nil
		n.art = a
	end
	local out = tree_alloc_facts(b)
	out.ok = true
	out.nodes = nodes
	out.links = links
	out.art_dir = "TreeData/" .. tostring(spec.treeVersion)
	out.sprites = sprites
	out.edits = edit_state()
	return out
end

function ops.tree_alloc(req)
	local b = build()
	pick_main(b, main_asked(req))
	local out = tree_alloc_facts(b)
	out.ok = true
	out.edits = edit_state()
	return build_facts(b, out)
end

-- PoB's tooltip for a passive, as its tree shows it: its name and lines,
-- then what allocating (or unallocating) it and the passives on the way
-- would change.
function ops.node_tooltip(req)
	local b = build()
	pick_main(b, main_asked(req))
	local node = node_of(b, req.id)
	local viewer = b.treeTab and b.treeTab.viewer
	if not viewer then error("Path of Building's tree view isn't loaded", 0) end
	local tip = setmetatable({ lines = {}, childTooltips = {} }, {
		__index = function(_, k)
			if type(k) == "string" and k:match("^%u") then return function() end end
		end,
	})
	function tip:AddLine(_, text) self.lines[#self.lines + 1] = tostring(text) end
	function tip:AddSeparator() self.lines[#self.lines + 1] = "" end
	function tip:CheckForUpdate() return true end
	-- As PoB's tree view works it out before drawing.
	local small = 0
	for _, n in pairs(b.spec.allocNodes) do
		if n.modList then small = small + n.modList:Sum("INC", nil, "SmallPassiveSkillEffect") end
	end
	viewer:AddNodeTooltip(tip, node, b, small)
	local lines = setmetatable({}, { __jsontype = "array" })
	for _, line in ipairs(tip.lines) do
		local plain = StripEscapes(line):match("^%s*(.-)%s*$")
		-- PoB's own key hints aren't the app's; one gap between parts.
		if plain:match("^Tip: ") or plain:match("Right%-Click") then
		elseif plain == "" then
			if #lines > 0 and lines[#lines] ~= "" then lines[#lines + 1] = "" end
		else
			lines[#lines + 1] = line
		end
	end
	while lines[#lines] == "" do lines[#lines] = nil end
	-- The passives allocating it takes (or taking it back drops).
	local path = setmetatable({}, { __jsontype = "array" })
	for _, n in ipairs(node.alloc and (node.depends or {}) or (node.path or {})) do
		path[#path + 1] = n.id
	end
	return { ok = true, lines = lines, path = path }
end

-- PoB's Items tab: each slot shown (what's worn), and every item the
-- build has, with the slots it can go in.
local function item_facts(item)
	return {
		id = item.id,
		name = StripEscapes(tostring(item.name or "?")),
		rarity = item.rarity,
		base = item.baseName,
		type = item.type,
	}
end
function ops.items(req)
	local b = build()
	pick_main(b, main_asked(req))
	local itemsTab = b.itemsTab
	local slots = setmetatable({}, { __jsontype = "array" })
	local shown = {}
	for _, slot in ipairs(itemsTab.orderedSlots or {}) do
		local name = slot.slotName
		local visible = not slot.inactive and (not slot.shown or slot.shown())
		-- Jewel sockets and abyssal sockets are for the tree's window.
		if visible and not name:match("^Jewel") and not slot.parentSlot then
			shown[#shown + 1] = name
			local worn = itemsTab.items[slot.selItemId]
			slots[#slots + 1] = {
				slot = name,
				item = worn and item_facts(worn) or nil,
			}
		end
	end
	local items = setmetatable({}, { __jsontype = "array" })
	for _, id in ipairs(itemsTab.itemOrderList or {}) do
		local item = itemsTab.items[id]
		if item then
			local facts = item_facts(item)
			local fits = setmetatable({}, { __jsontype = "array" })
			for _, name in ipairs(shown) do
				if itemsTab:IsItemValidForSlot(item, name) then fits[#fits + 1] = name end
			end
			facts.slots = fits
			-- Its text, as PoB's "Edit..." shows it.
			facts.raw = item:BuildRaw()
			items[#items + 1] = facts
		end
	end
	return build_facts(b, { ok = true, slots = slots, items = items, edits = edit_state() })
end

-- PoB's tooltip for an item (by id), as its Items tab shows it: the item,
-- then what wearing it in `slot` (or where it's worn) would change.
function ops.item_tooltip(req)
	local b = build()
	pick_main(b, main_asked(req))
	local itemsTab = b.itemsTab
	local item = itemsTab.items[tonumber(req.id) or 0]
	if not item then error("the build has no item " .. tostring(req.id), 0) end
	local slot = req.slot and itemsTab.slots[tostring(req.slot)] or nil
	-- PoB's methods it doesn't need here (they start with a capital) do
	-- nothing; its child tooltips (a granted skill's) aren't shown.
	local tip = setmetatable({ lines = {}, childTooltips = {} }, {
		__index = function(_, k)
			if type(k) == "string" and k:match("^%u") then return function() end end
		end,
	})
	function tip:AddLine(_, text) self.lines[#self.lines + 1] = tostring(text) end
	function tip:AddSeparator() self.lines[#self.lines + 1] = "" end
	function tip:CheckForUpdate() return true end
	itemsTab:AddItemTooltip(tip, item, slot)
	local lines = setmetatable({}, { __jsontype = "array" })
	for _, line in ipairs(tip.lines) do
		-- PoB's tip on its own key for stat differences isn't the app's.
		if not StripEscapes(line):match("^Tip: ") then lines[#lines + 1] = line end
	end
	while lines[#lines] == "" do lines[#lines] = nil end
	return { ok = true, lines = lines }
end

-- PoB's unique database or base lists, found by name, base or a line:
-- each entry's name, base, type, the slot it goes in and level needed.
function ops.item_db(req)
	local find = tostring(req.find or ""):lower()
	local kind = req.kind == "base" and "base" or "unique"
	local want = req.type and tostring(req.type) or nil
	local limit = tonumber(req.limit) or 100
	local found = {}
	local types = {}
	local function matches(...)
		if find == "" then return true end
		for i = 1, select("#", ...) do
			local text = select(i, ...)
			if text and tostring(text):lower():find(find, 1, true) then return true end
		end
		return false
	end
	if kind == "unique" then
		for name, item in pairs(unique_db()) do
			types[item.type or "?"] = true
			if (not want or item.type == want) then
				local lines = {}
				for _, l in ipairs(item.explicitModLines or {}) do lines[#lines + 1] = l.line end
				if matches(name, item.baseName, table.concat(lines, "\n")) then
					found[#found + 1] = {
						name = name,
						title = item.title,
						base = item.baseName,
						type = item.type,
						slot = item:GetPrimarySlot(),
						level = item.requirements and item.requirements.level or nil,
						source = item.source,
					}
				end
			end
		end
	else
		for type, list in pairs(data.itemBaseLists) do
			types[type] = true
			if not want or type == want then
				for _, entry in ipairs(list) do
					if matches(entry.label, type) then
						found[#found + 1] = {
							name = entry.label,
							base = entry.name,
							type = type,
							level = entry.base.req and entry.base.req.level or nil,
						}
					end
				end
			end
		end
	end
	table.sort(found, function(x, y) return x.name < y.name end)
	local out = setmetatable({}, { __jsontype = "array" })
	for i = 1, math.min(#found, limit) do out[i] = found[i] end
	local names = setmetatable({}, { __jsontype = "array" })
	for t in pairs(types) do names[#names + 1] = t end
	table.sort(names)
	return { ok = true, kind = kind, items = out, count = #found, types = names }
end

-- PoB's tooltip for an item not in the build (a unique, a base, a text),
-- as its item database shows it: the item, then what wearing it would do.
function ops.new_item_tooltip(req)
	local b = build()
	pick_main(b, main_asked(req))
	local item = new_item(b, req)
	local tip = setmetatable({ lines = {}, childTooltips = {} }, {
		__index = function(_, k)
			if type(k) == "string" and k:match("^%u") then return function() end end
		end,
	})
	function tip:AddLine(_, text) self.lines[#self.lines + 1] = tostring(text) end
	function tip:AddSeparator() self.lines[#self.lines + 1] = "" end
	function tip:CheckForUpdate() return true end
	-- PoB's database view shows a unique's or base's ranges; an item's
	-- own text (the editor's) shows its rolls, as its Items tab does.
	b.itemsTab:AddItemTooltip(tip, item, nil, req.source ~= "text")
	local lines = setmetatable({}, { __jsontype = "array" })
	for _, line in ipairs(tip.lines) do
		if not StripEscapes(line):match("^Tip: ") then lines[#lines + 1] = line end
	end
	while lines[#lines] == "" do lines[#lines] = nil end
	return { ok = true, lines = lines }
end

-- The mod an essence puts on an item. PoB's essences name the kinds as the
-- game does ("Warstaff", "TowerShield", "Buckler"), its bases don't:
-- up to 0.27 every shield was "Shield", so PoB offered none an essence;
-- 0.28 has "Tower Shield" with a space, and lost the quarterstaves'
-- ("Warstaff") too.
function hands.essence_mod(essence, item)
	local mods, base = essence.mods or {}, item.base or {}
	local tags = base.tags or {}
	local kind = hands.kind(base)
	local name = item.type
	if kind == "Quarterstaff" then
		name = "Warstaff"
	elseif kind == "Buckler" then
		name = "Buckler"
	elseif kind == "Shield" then
		name = tags.targe and "Targe" or tags.crest and "CrestShield" or "TowerShield"
	end
	return mods[name]
end

-- The mods PoB's "Add modifier..." offers for an item (from its text),
-- by source as its popup lists them: Prefix, Suffix (not on a crafted
-- item), Essence, Desecrated, Rune-Influenced. Each with its id within
-- its source, PoB's label, its lines, and its level.
local function item_mod_sources(b, item)
	local sources = {}
	local function mod_entry(id, mod, label)
		local lines = setmetatable({}, { __jsontype = "array" })
		for _, line in ipairs(mod) do lines[#lines + 1] = line end
		return { id = tostring(id), label = StripEscapes(label), lines = lines, type = mod.type, level = mod.level, mod = mod }
	end
	local function by_order(a, b2)
		local ma, mb = a.mod, b2.mod
		for i = 1, math.max(#(ma.statOrder or {}), #(mb.statOrder or {})) do
			local sa, sb = ma.statOrder and ma.statOrder[i], mb.statOrder and mb.statOrder[i]
			if not sa then return true elseif not sb then return false elseif sa ~= sb then return sa < sb end
		end
		if (ma.level or 0) ~= (mb.level or 0) then return (ma.level or 0) > (mb.level or 0) end
		return a.id < b2.id
	end
	local function add(id, label, list)
		table.sort(list, by_order)
		for _, e in ipairs(list) do e.mod = nil end
		if #list > 0 then
			sources[#sources + 1] = { id = id, label = label, mods = setmetatable(list, { __jsontype = "array" }) }
		end
	end
	local affixes = item.affixes or {}
	if not item.crafted then
		for _, kind in ipairs({ "Prefix", "Suffix" }) do
			local list = {}
			for id, mod in pairs(affixes) do
				if mod.type == kind and item:GetModSpawnWeight(mod) > 0 then
					list[#list + 1] = mod_entry(id, mod, mod.affix .. "   [" .. table.concat(mod, "/") .. "]")
				end
			end
			add(kind:upper(), kind, list)
		end
	end
	do
		local list = {}
		for name, essence in pairs((b.data or data).essences or {}) do
			local modId = hands.essence_mod(essence, item)
			local mod = modId and (affixes[modId] or data.itemMods.Exclusive[modId])
			if mod then
				list[#list + 1] = mod_entry(name, mod, essence.name .. "   [" .. table.concat(mod, "/") .. "] (" .. (mod.type or "Suffix") .. ")")
			end
		end
		add("ESSENCE", "Essence", list)
	end
	do
		local list = {}
		local desecrated = { ulaman_mod = true, amanamu_mod = true, kurgal_mod = true, unveiled_mod = true }
		for id, mod in pairs((b.data or data).itemMods.Desecrated or {}) do
			local special = false
			for _, tag in ipairs(mod.modTags or {}) do
				if desecrated[tag] then special = true end
			end
			if special and item:GetModSpawnWeight(mod) > 0 then
				list[#list + 1] = mod_entry(id, mod, mod.affix .. "   [" .. table.concat(mod, "/") .. "] (" .. (mod.type or "Suffix") .. ")")
			end
		end
		add("DESECRATED", "Desecrated", list)
	end
	if item.GetSocketedAugmentTypes then
		local list, seen = {}, {}
		local baseType, specificType = item:GetSocketedAugmentTypes()
		local tags = data.runeInfluences and (data.runeInfluences[specificType] or data.runeInfluences[baseType]) or {}
		for _, tag in ipairs(tags) do
			for id, mod in pairs(affixes) do
				local tagged = false
				for i, key in ipairs(mod.weightKey or {}) do
					if key == tag and (mod.weightVal[i] or 0) > 0 then tagged = true end
				end
				if tagged and not seen[id] and item:GetModSpawnWeight(mod, { [tag] = true }) > 0 then
					seen[id] = true
					list[#list + 1] = mod_entry(id, mod, mod.affix .. "   [" .. table.concat(mod, "/") .. "]")
				end
			end
		end
		add("RUNEINFLUENCED", "Rune-Influenced", list)
	end
	return sources
end

local function item_from_text(text)
	local item = new("Item"):Item(tostring(text or ""))
	if not item.base then
		error("Path of Building couldn't read the item: check its name and base lines", 0)
	end
	return item
end

function ops.item_mods(req)
	local b = build()
	local item = item_from_text(req.item)
	return { ok = true, sources = setmetatable(item_mod_sources(b, item), { __jsontype = "array" }) }
end

-- A socketable's limit: what it counts against, and how many of those a
-- character may have, or nil when it has none. The game's tooltip says
-- "Limited to: 1" (Ches's Panther Idol, 2026-12-19), and it means one
-- per CHARACTER, across everything worn, not one per item (guides and
-- 0.5's patch notes on Fox, Rabbit and Stag Idols say so, and PoB counts
-- it that way: CalcSetup's augmentCounts over every item worn). Most
-- count against their own name; some share a limit (`limitId`): every
-- "Ancient Augment" one between them, every Aldur's Legacy rune between
-- them. PoB's data (ModRunes.lua) has both, so they're read from there
-- rather than kept a second time here; PoB only warns when they're
-- broken (and still counts every one), so whoever places socketables
-- (the optimizer, the Items window) must keep to them.
local function augment_limit(name)
	if not name or name == "None" then return nil end
	local db = (data.itemMods.Runes or {})[name]
	if not db then return nil end
	-- Every slot's entry of a socketable carries the same limit (checked
	-- over PoB 0.26's ModRunes.lua: none differs), so the first will do.
	local _, mod = next(db)
	if not (mod and mod.limit) then return nil end
	return mod.limitId or name, mod.limit
end

-- Whether a socketable is socket-bound: in the game it "cannot be removed,
-- replaced or extracted by any means" once in a socket (Ches met it on
-- 2026-12-24, on a dagger with Astrid's Creativity). Read from PoB's data
-- by name, not with ItemsTab:IsSocketBoundRune, which only finds a rune on
-- its list for the item as it is: one it doesn't offer (a corrupted item's)
-- would read as free to replace. Any slot's entry will do, as its limit.
local function socket_bound(name)
	for _, mod in pairs((data.itemMods.Runes or {})[name or "None"] or {}) do
		if mod.isSocketBound then return true end
	end
	return false
end

-- An item's sockets that hold a socket-bound rune (index -> true).
local function bound_sockets(item)
	local bound = {}
	for at = 1, (item and item.itemSocketCount or 0) do
		if socket_bound(item.runes[at]) then bound[at] = true end
	end
	return bound
end

-- How many socketables of each limit (augment_limit's key) the build's
-- worn items hold: the slots in use (not the weapon swap set PoB isn't
-- counting, nor a hidden slot), as PoB counts them, and the runes the
-- character itself holds (PoB's rune slots, for builds that have them).
-- The item `except_id` is left out: the Items window's edited item,
-- whose own sockets it counts itself.
local function augments_worn(b, except_id)
	local counts = {}
	local function add(name)
		local key = augment_limit(name)
		if key then counts[key] = (counts[key] or 0) + 1 end
	end
	local itemsTab = b.itemsTab
	for _, slot in ipairs(itemsTab.orderedSlots or {}) do
		local visible = not slot.inactive and (not slot.shown or slot.shown())
		local worn = itemsTab.items[slot.selItemId or 0]
		if visible and worn and worn.id ~= except_id and not slot.slotName:match("Swap") then
			for i = 1, (worn.itemSocketCount or 0) do add(worn.runes[i]) end
		end
	end
	for _, slot in pairs(itemsTab.runeSlots or {}) do
		local ok, rune = pcall(slot.GetSelValue, slot)
		if ok and type(rune) == "table" then add(rune.name) end
	end
	return counts
end

-- What can go in the item's sockets, as PoB's rune lists offer it (each
-- rune, soul core or idol: name, label, lines, whether it is
-- socket-bound, and its limit, if any:
-- what it counts against, how many, how many the build's other worn
-- items hold already), and how many sockets its base can have. `id`, if
-- given, is the build's item being edited: its own sockets aren't
-- counted as "elsewhere" (the window counts them as it edits them).
function ops.item_runes(req)
	local b = build()
	local item = item_from_text(req.item)
	local runes = setmetatable({}, { __jsontype = "array" })
	local worn = augments_worn(b, tonumber(req.id))
	for _, rune in ipairs(b.itemsTab:GetValidRunesForItem(item)) do
		if rune.name ~= "None" then
			local lines = setmetatable({}, { __jsontype = "array" })
			for _, line in ipairs(rune.lines or {}) do lines[#lines + 1] = StripEscapes(line) end
			local key, limit = augment_limit(rune.name)
			runes[#runes + 1] = {
				name = rune.name,
				-- PoB's label is the effect alone; the name tells runes apart.
				label = rune.name .. ": " .. StripEscapes(tostring(rune.label or "")),
				lines = lines,
				type = rune.type,
				limit = limit,
				limit_key = key,
				elsewhere = key and (worn[key] or 0) or nil,
				bound = socket_bound(rune.name),
			}
		end
	end
	return {
		ok = true,
		runes = runes,
		socket_limit = item.base and item.base.socketLimit or 0,
	}
end

-- The item's text as PoB writes it again: lines that come from its
-- runes (and the rest) made anew, after a socket was changed.
function ops.item_text(req)
	local item = item_from_text(req.item)
	return { ok = true, text = item:BuildRaw() }
end

-- Anoints. PoB 0.26's 1.0 tree has no recipes (its 0.4 and 0.5 trees had
-- them on each notable as `recipe`), so the game's are put on its nodes,
-- by `stringId`, where a node has none: PoB's own anoint code then works.
-- PoB 0.27 exports the recipes again (its 1.0 tree has 960): there PoB's
-- own stand, and the game's fill only a node it left without one.
local anoint_recipes = nil
local function anoints_known()
	if anoint_recipes then return anoint_recipes end
	local text = POE2_PRICER_ANOINTS_JSON and POE2_PRICER_ANOINTS_JSON()
	if not text then return nil end
	local ok, t = pcall(json.decode, text)
	if ok and type(t) == "table" and next(t) then anoint_recipes = t end
	return anoint_recipes
end

local function give_recipes(tree)
	if not tree or tree.poe2pricerRecipes then return end
	local known = anoints_known()
	if not known then return end
	for _, node in pairs(tree.nodes or {}) do
		local recipe = node.stringId and known[node.stringId]
		if recipe and not node.recipe then
			node.recipe = {}
			for i, emotion in ipairs(recipe) do node.recipe[i] = emotion end
		end
	end
	tree.poe2pricerRecipes = true
end

-- Not a corrupted, mirrored or sanctified one: the game changes those no
-- more. PoB offers it all the same, though its own copying of an anoint
-- heeds it, and the optimizer told a corrupted amulet to be anointed
-- (audit, 2026-12-26).
local function is_anointable(item)
	if item.corrupted or item.mirrored or item.sanctified then return false end
	return item.canBeAnointed or (item.base and item.base.type == "Amulet") or false
end

-- The notables an anoint can give (PoB's tree for the build, the recipes
-- the game's), each with its emotions and lines, and whether the build
-- has it already; and what the item is anointed with now.
local function anointable_notables(b)
	give_recipes(b.spec.tree)
	local list = {}
	for _, node in pairs(b.spec.tree.nodes) do
		if node.recipe and #node.recipe >= 1 and node.isNotable and not node.ascendancyName and node.dn then
			list[#list + 1] = node
		end
	end
	table.sort(list, function(x, y)
		if x.dn ~= y.dn then return x.dn < y.dn end
		return x.id < y.id
	end)
	return list
end

function ops.item_anoints(req)
	local b = build()
	local item = item_from_text(req.item)
	local notables = setmetatable({}, { __jsontype = "array" })
	local seen = {}
	for _, node in ipairs(anointable_notables(b)) do
		if not seen[node.dn] then
			seen[node.dn] = true
			local lines = setmetatable({}, { __jsontype = "array" })
			for _, line in ipairs(node.sd or {}) do lines[#lines + 1] = StripEscapes(line) end
			local emotions = setmetatable({}, { __jsontype = "array" })
			for _, e in ipairs(node.recipe) do emotions[#emotions + 1] = e end
			notables[#notables + 1] = {
				name = node.dn,
				emotions = emotions,
				lines = lines,
				allocated = b.spec.allocNodes[node.id] and true or false,
			}
		end
	end
	local current = setmetatable({}, { __jsontype = "array" })
	for _, name in ipairs(b.itemsTab:getAnoint(item)) do current[#current + 1] = name end
	return {
		ok = true,
		anointable = is_anointable(item),
		-- Whether any recipe is known, PoB's tree's own (0.27 on) or the
		-- game's (read from its files): the Items window says the game's
		-- files are needed only when neither has one. Asking the game's
		-- file alone said so on PoB 0.27 even with every recipe there.
		recipes = #notables > 0 or anoints_known() ~= nil,
		current = current,
		notables = notables,
	}
end

-- The item's text anointed with a notable (by name), as PoB's "Anoint..."
-- makes it: the first enchant replaced. No name takes the anoint off.
local function anointed(item, name)
	local new_item = new("Item"):Item(item:BuildRaw())
	new_item.id = item.id
	if #new_item.enchantModLines >= 1 then table.remove(new_item.enchantModLines, 1) end
	if name and name ~= "" then
		table.insert(new_item.enchantModLines, 1, { enchant = true, line = "Allocates " .. name })
	end
	new_item:BuildAndParseRaw()
	return new_item
end

function ops.item_anoint(req)
	local b = build()
	local item = item_from_text(req.item)
	if not is_anointable(item) then error("this item can't be anointed (not an amulet, or corrupted or mirrored)", 0) end
	local name = req.notable and tostring(req.notable) or nil
	if name then
		local found = false
		for _, node in ipairs(anointable_notables(b)) do
			if node.dn == name then found = true break end
		end
		if not found then error("no anoint gives " .. name, 0) end
	end
	return { ok = true, text = anointed(item, name):BuildRaw() }
end

-- The item's text with one of those mods added, as PoB's popup's Add
-- makes it (a desecrated mod marked so).
function ops.item_add_mod(req)
	local b = build()
	local item = item_from_text(req.item)
	local source = tostring(req.source or "")
	local mod
	if source == "PREFIX" or source == "SUFFIX" or source == "RUNEINFLUENCED" then
		mod = (item.affixes or {})[tostring(req.id)]
	elseif source == "ESSENCE" then
		local essence = ((b.data or data).essences or {})[tostring(req.id)]
		local modId = essence and hands.essence_mod(essence, item)
		mod = modId and ((item.affixes or {})[modId] or data.itemMods.Exclusive[modId])
	elseif source == "DESECRATED" then
		mod = ((b.data or data).itemMods.Desecrated or {})[tostring(req.id)]
	end
	if not mod then error("Path of Building has no such mod for the item", 0) end
	for _, line in ipairs(mod) do
		local entry = { line = line, modTags = mod.modTags }
		if source == "DESECRATED" then
			entry.desecrated = true
			entry.custom = true
		end
		table.insert(item.explicitModLines, entry)
	end
	item:BuildAndParseRaw()
	return { ok = true, text = item:BuildRaw() }
end

-- PoB's Skills tab: each socket group (label, slot, on, in Full DPS,
-- whether it's an item's), its gems (level, quality, on, colour, PoB's
-- error), and its active skills; and every gem PoB knows, for adding.
local GEM_COLOUR = { [1] = "str", [2] = "dex", [3] = "int" }
function ops.skills(req)
	local b = build()
	pick_main(b, main_asked(req))
	local calcs = b.calcsTab.calcs
	local main = main_of(b)
	local groups = setmetatable({}, { __jsontype = "array" })
	local set_count = weapon_set_count(b)
	-- Has PoB list the skills of the groups in the other weapon set too
	-- (see skill_list): each group's `skills` below are read from them,
	-- and a group without any gets no "Use this skill" in the window.
	skill_list(b)
	for g, group in ipairs(b.skillsTab.socketGroupList or {}) do
		-- The weapon sets the group is on, and whether each set's weapon
		-- can use its skill (PoB works the build out in that set to tell,
		-- and keeps the answer until the build changes).
		local tab = b.skillsTab
		local sets = setmetatable({}, { __jsontype = "array" })
		for set = 1, set_count do
			sets[set] = {
				set = set,
				on = group["set" .. set] ~= false,
				fits = not tab.IsSocketGroupWeaponSetValid or tab:IsSocketGroupWeaponSetValid(group, set) or false,
			}
		end
		local gems = setmetatable({}, { __jsontype = "array" })
		for _, gem in ipairs(group.gemList or {}) do
			local ge = gem.grantedEffect or (gem.gemData and gem.gemData.grantedEffect)
			gems[#gems + 1] = {
				-- A skill a passive or an item gives may have no name of
				-- its own in the build: its skill's name then.
				name = (gem.nameSpec and gem.nameSpec ~= "") and StripEscapes(gem.nameSpec)
					or (ge and ge.name) or tostring(gem.skillId or ""),
				level = tonumber(gem.level) or 1,
				quality = tonumber(gem.quality) or 0,
				enabled = gem.enabled ~= false,
				support = (ge and ge.support) and true or false,
				colour = ge and GEM_COLOUR[ge.color] or nil,
				max_level = gem.gemData and gem.gemData.naturalMaxLevel or nil,
				error = gem.errMsg and StripEscapes(gem.errMsg) or nil,
			}
		end
		local actives = setmetatable({}, { __jsontype = "array" })
		for _, active in ipairs(group.displaySkillList or {}) do
			local ok, name = pcall(calcs.getActiveSkillDisplayName, active)
			if ok and type(name) == "string" then actives[#actives + 1] = StripEscapes(name) end
		end
		groups[#groups + 1] = {
			label = StripEscapes(tostring(group.displayLabel or group.label or "")),
			own_label = group.label or "",
			slot = group.slot,
			enabled = group.enabled ~= false,
			full_dps = group.includeInFullDPS and true or false,
			main = main.group == g,
			source = group.source and StripEscapes(tostring(group.source)) or nil,
			gems = gems,
			skills = actives,
			weapon_sets = sets,
			-- After the sets above: asking whether one fits is what has
			-- PoB note a skill that reserves Spirit in every set.
			sets_fixed = sets_fixed(b, group),
		}
	end
	local catalogue = setmetatable({}, { __jsontype = "array" })
	for _, gemData in pairs((b.data or data).gems) do
		local ge = gemData.grantedEffect
		if not gemData.uniqueTriggered and not ge.fromItem and not ge.fromTree and not ge.hidden then
			catalogue[#catalogue + 1] = {
				name = gemData.name,
				support = ge.support and true or false,
				colour = GEM_COLOUR[ge.color],
				tier = tonumber(gemData.Tier),
				lineage = ge.isLineage and true or nil,
				tags = gemData.tagString,
			}
		end
	end
	table.sort(catalogue, function(x, y) return x.name < y.name end)
	return build_facts(b, { ok = true, groups = groups, catalogue = catalogue, edits = edit_state() })
end

-- The next passive points: each passive the tree can reach within a few
-- points, with what allocating it and the passives on the way gives, by
-- PoB's own calculation (its tree's "Allocating this node and all nodes
-- leading to it will give you"). Nothing is allocated: the build in
-- memory stays as it was. Ascendancy passives, attribute passives (the
-- game asks which attribute) and jewel sockets are left out.
local PASSIVE_KINDS = { Normal = true, Notable = true, Keystone = true }
-- The Next passives list (ops.passives), once "crit recently" is decided.
local passives_of
-- The skill rotation's scorer for CALCULATOR tries: declared with the
-- Trader's ops (which score listings by it), defined before ops.optimize.
-- A normal monster's life at the build's enemy level (defined with
-- ops.rotation, which make_rotation_dps comes before: a local declared
-- after it would be a global nil inside it).
local normal_monster_life

-- "Have you Crit Recently?" for a list ranked by PoB's own numbers (Next
-- passives). PoB has no play-out of it: it's a Configuration tick, off
-- unless ticked, so "if you haven't dealt a Critical Hit Recently" (Moment
-- of Truth: 40% increased Critical Damage Bonus) counted on every hit of a
-- build that crits on most uses, and Next passives ranked Moment of Truth
-- near the top of Ches's list (2026-12-19). The skill rotation decides it
-- use by use (rotation.rs CRIT_RECENTLY); here the main skill is used on
-- its own, so: the chance one use crits (CritChance x HitChance), the uses
-- in the game's "recently" (4 s at the skill's speed), and the condition
-- on when a crit in that time is more likely than not (the rotation's
-- rule). It is turned on for the list only, never written to the build:
-- the returned function puts the build's own setting back. A build that
-- already ticks it is left alone, and so is one that never crits. One hit
-- a use is counted (a use with several hits crits more often), so a build
-- near the middle is if anything still given "haven't" a little too often.
local function crit_recently_for_list(b)
	local input = b.configTab.input
	local out = b.calcsTab.mainOutput or {}
	local function share(v, default)
		v = tonumber(v) or default
		if v ~= v then v = 0 end
		return math.max(0, math.min(v, 100)) / 100
	end
	local chance = share(out.CritChance, 0) * share(out.HitChance, 100)
	local speed = tonumber(out.HitSpeed) or tonumber(out.Speed) or 0
	if speed ~= speed or speed == math.huge then speed = 0 end
	local info = {
		chance = chance,
		uses = 4 * speed,
		ticked = input.conditionCritRecently == true,
		assumed = false,
	}
	local nothing = function() end
	if info.ticked or chance <= 0 or info.uses <= 0 then return info, nothing end
	if 1 - (1 - math.min(chance, 1)) ^ info.uses < 0.5 then return info, nothing end
	info.assumed = true
	local was = input.conditionCritRecently
	input.conditionCritRecently = true
	b.configTab:BuildModList()
	recalc(b)
	return info, function()
		input.conditionCritRecently = was
		b.configTab:BuildModList()
		recalc(b)
	end, function(fn)
		-- `fn` with the build's own setting: the skill rotation decides
		-- "crit recently" use by use and only names it for a step when it
		-- holds, so the list's guess leaking into the other steps gave
		-- them crits they haven't made yet. No recalc: the rotation works
		-- out each step from the Configuration's mods itself.
		return function(...)
			input.conditionCritRecently = was
			b.configTab:BuildModList()
			local ok, got = pcall(fn, ...)
			input.conditionCritRecently = true
			b.configTab:BuildModList()
			if not ok then error(got, 0) end
			return got
		end
	end
end

-- What passive `req.id` does to the skill rotation's DPS, for its tooltip
-- when the tree is ranked by a rotation: alone, and with the passives on
-- the way (or, for one allocated, taken back alone and with those that
-- hang on it), the same two asks as PoB's own tooltip makes. Asked for the
-- passive hovered rather than read from the Next passives list, which has
-- only the unallocated ones within a few points, and small ones' ways only
-- when they are listed. `skip` for one that isn't a passive with mods (a
-- socket, a class start) or that an item grants.
function ops.node_rotation(req)
	local b = build()
	pick_main(b, main_asked(req))
	local node = node_of(b, req.id)
	local granted = (b.calcsTab.mainEnv and b.calcsTab.mainEnv.grantedPassives) or {}
	if not PASSIVE_KINDS[node.type] or not node.modKey or node.modKey == "" or granted[node.id] then
		return { ok = true, skip = true }
	end
	local rotation = make_rotation_dps(b, req.rotation_steps)
	local what = node.alloc and "removeNodes" or "addNodes"
	local set, points = {}, 0
	for _, n in ipairs(node.alloc and (node.depends or {}) or (node.path or {})) do
		-- On the way: only what a point still has to buy.
		if node.alloc or not n.alloc then
			set[n] = true
			points = points + 1
		end
	end
	local after = rotation({ [what] = { [node] = true } })
	return {
		ok = true,
		after = after,
		with_way = points > 1 and rotation({ [what] = set }) or nil,
		points = points,
		taking_back = node.alloc and true or false,
	}
end

function ops.passives(req)
	local b = build()
	pick_main(b, main_asked(req))
	local crit_recently, put_back, without = crit_recently_for_list(b)
	-- Whatever goes wrong below, the build's own setting is put back
	-- before the error is passed on: the helper keeps the build loaded for
	-- every later ask.
	local ok, answer = pcall(passives_of, b, req, without)
	put_back()
	if not ok then error(answer, 0) end
	answer.crit_recently = crit_recently
	return build_facts(b, answer)
end

passives_of = function(b, req, without_crit_guess)
	local spec = b.spec
	local depth = math.max(1, math.min(tonumber(req.depth) or 5, 10))
	local granted = (b.calcsTab.mainEnv and b.calcsTab.mainEnv.grantedPassives) or {}
	local calcFunc, calcBase = b.calcsTab:GetMiscCalculator()
	local minion = is_minion(b)
	local base_stat = headline(calcBase, minion, b)
	-- PoB's power stats (Poison DPS, Bleed DPS, Armour...), each read as
	-- PoB's tree heat map reads it (higher is better), to rank by any.
	local power = {}
	local base_stats = {}
	for _, entry in ipairs(data.powerStatList) do
		if entry.stat and not entry.ignoreForNodes and not entry.combinedOffDef then
			local ok, v = pcall(data.powerStatList.GetFromOutput, calcBase, entry)
			if ok and type(v) == "number" and v == v then
				power[#power + 1] = entry
				base_stats[entry.stat] = v
			end
		end
	end
	-- Ranked by the skill rotation too, when the app sent its steps (the
	-- Rank by "Skill rotation" choice, node power by it): each passive's
	-- rotation DPS beside PoB's own numbers, worked out as the optimizer's
	-- rotation goal works a try out (make_rotation_dps: every step under
	-- the settings the app settled for the build as it is, the playing out
	-- done by the app). A rotation that can't be worked out (a step's
	-- skill gone from the build) leaves the list as it was, with the
	-- problem said, rather than failing the whole list.
	local rotation, rotation_base, rotation_problem
	if type(req.rotation_steps) == "table" and #req.rotation_steps > 0 then
		local ok, got = pcall(make_rotation_dps, b, req.rotation_steps)
		if ok then
			if without_crit_guess then got = without_crit_guess(got) end
			local ok_base, base = pcall(got, nil)
			if ok_base and base > 0 then
				rotation, rotation_base = got, base
			else
				rotation_problem = ok_base and "the rotation deals no damage" or tostring(base)
			end
		else
			rotation_problem = tostring(got)
		end
	end
	-- Which small passives get their rotation DPS (each costs one PoB pass
	-- per step and setting): `rotation_small` when the list shows them,
	-- `rotation_small_own` when only the tree's glow needs what each adds
	-- itself. Notables and keystones always get both.
	local small_way = rotation and req.rotation_small
	local small_own = rotation and (req.rotation_small or req.rotation_small_own)
	-- The passives a socketed radius jewel reaches: the jewel may change
	-- what they give, so two with the same words needn't be worth the same.
	local in_radius = {}
	for _, rad in pairs((b.calcsTab.mainEnv and b.calcsTab.mainEnv.radiusJewelList) or {}) do
		for id in pairs(rad.nodes or {}) do in_radius[id] = true end
	end
	-- What a passive adds by itself, with nothing on the way to it: the
	-- same single-node ask as PoB's tooltip's "allocating this node". Ches
	-- (2026-12-22) saw A Debt to Darkness lit up as his 2nd best passive
	-- while PoB said it changes nothing: all of its score was the four
	-- small passives before it. The tree now glows by this, and the list
	-- drops a passive that only its way makes look good. Alone rather than
	-- "with the way, less the way without it", so the number agrees with
	-- the tooltip under it and costs one pass, not two.
	-- Small passives come in runs with the same words, so their answers are
	-- kept by their words (and kind: some mods count notables), which
	-- spares most of the rotation's slow passes.
	local own_kept = {}
	local function own_of(id, node)
		local want_rotation = rotation and (small_own or node.type ~= "Normal")
		local key
		if not in_radius[id] then
			key = tostring(node.type) .. "\n" .. table.concat(node.sd or {}, "\n")
			if own_kept[key] then return own_kept[key] end
		end
		local ok, output = pcall(calcFunc, { addNodes = { [node] = true } })
		if not ok or not output then return nil end
		local after = minion and output.Minion or output
		local stats_after = setmetatable({}, { __jsontype = "object" })
		for _, entry in ipairs(power) do
			local got, v = pcall(data.powerStatList.GetFromOutput, output, entry)
			local was = base_stats[entry.stat]
			if got and type(v) == "number" and v == v and v ~= math.huge
				and math.abs(v - was) > 1e-9 * math.max(1, math.abs(was)) then
				stats_after[entry.stat] = v
			end
		end
		local own = {
			dps_after = base_stat and after and stat_value(after, base_stat) or nil,
			life_after = output.Life,
			energy_shield_after = output.EnergyShield,
			ehp_after = output.TotalEHP,
			stats_after = stats_after,
		}
		if want_rotation then
			local ok_rot, dps = pcall(rotation, { addNodes = { [node] = true } })
			if ok_rot then own.rotation_after = dps end
		end
		if key then own_kept[key] = own end
		return own
	end
	local changed = {}
	local nodes = setmetatable({}, { __jsontype = "array" })
	local considered = 0
	for id, node in pairs(spec.nodes) do
		local path = node.path
		if not node.alloc and not granted[id] and PASSIVE_KINDS[node.type] and not node.ascendancyName
			and not node.isAttribute and not is_quest_reward(node) and node.modKey and node.modKey ~= "" and type(path) == "table"
			and #path > 0 and #path <= depth then
			considered = considered + 1
			local set, via = {}, setmetatable({}, { __jsontype = "array" })
			local points = 0
			for i, p in ipairs(path) do
				if not p.alloc then
					set[p] = true
					points = points + 1
					if i > 1 then
						via[#via + 1] = { name = p.dn, kind = p.type }
					end
				end
			end
			local ok, output = pcall(calcFunc, { addNodes = set })
			if ok and output then
				local after = output
				if minion then after = output.Minion end
				local stats = setmetatable({}, { __jsontype = "array" })
				for _, line in ipairs(node.sd or {}) do
					stats[#stats + 1] = StripEscapes(tostring(line))
				end
				-- Only the stats it changes.
				local stats_after = setmetatable({}, { __jsontype = "object" })
				for _, entry in ipairs(power) do
					local got, v = pcall(data.powerStatList.GetFromOutput, output, entry)
					local was = base_stats[entry.stat]
					if got and type(v) == "number" and v == v and v ~= math.huge
						and math.abs(v - was) > 1e-9 * math.max(1, math.abs(was)) then
						stats_after[entry.stat] = v
						changed[entry.stat] = true
					end
				end
				-- Its rotation DPS: small passives only when the list shows
				-- them (each costs one PoB pass per step and setting).
				local rotation_after
				-- One a point away has no way: this is what it adds itself.
				if rotation and (small_way or (small_own and points == 1) or node.type ~= "Normal") then
					local ok_rot, dps = pcall(rotation, { addNodes = set })
					if ok_rot then rotation_after = dps end
				end
				nodes[#nodes + 1] = {
					-- One point away there's no way to it: the numbers above
					-- are its own already, and the app reads them so.
					own = points > 1 and own_of(id, node) or nil,
					rotation_after = rotation_after,
					stats_after = stats_after,
					id = tonumber(id) or id,
					name = node.dn,
					kind = node.type,
					stats = stats,
					points = points,
					via = via,
					dps_after = base_stat and after and stat_value(after, base_stat) or nil,
					life_after = output.Life,
					energy_shield_after = output.EnergyShield,
					ehp_after = output.TotalEHP,
					lines = compare_lines(b, calcBase, output),
				}
			end
		end
	end
	local used = spec.CountAllocNodes and spec:CountAllocNodes() or nil
	-- The stats some passive changes, in PoB's order, and their values now.
	local stat_list = setmetatable({}, { __jsontype = "array" })
	local stat_base = setmetatable({}, { __jsontype = "object" })
	for _, entry in ipairs(power) do
		if changed[entry.stat] then
			stat_list[#stat_list + 1] = { stat = entry.stat, label = entry.label }
			stat_base[entry.stat] = base_stats[entry.stat]
		end
	end
	return {
		ok = true,
		stat_list = stat_list,
		stat_base = stat_base,
		nodes = nodes,
		depth = depth,
		considered = considered,
		used = used,
		level = b.characterLevel,
		rotation_base = rotation_base,
		rotation_problem = rotation_problem,
		rotation_small = rotation_base and req.rotation_small and true or nil,
		rotation_small_own = rotation_base and small_own and true or nil,
	}
end

-- What a calculation's output changes against the base: the headline
-- damage, life, ES, EHP, the power stats that moved, and PoB's lines.
local function outcome(b, calcBase, output, base_stat, minion, power, base_stats, changed)
	local after = output
	if minion then after = output.Minion end
	local stats_after = setmetatable({}, { __jsontype = "object" })
	for _, entry in ipairs(power) do
		local got, v = pcall(data.powerStatList.GetFromOutput, output, entry)
		local was = base_stats[entry.stat]
		if got and type(v) == "number" and v == v and v ~= math.huge
			and math.abs(v - was) > 1e-9 * math.max(1, math.abs(was)) then
			stats_after[entry.stat] = v
			changed[entry.stat] = true
		end
	end
	return {
		dps_after = base_stat and after and stat_value(after, base_stat) or nil,
		life_after = output.Life,
		energy_shield_after = output.EnergyShield,
		ehp_after = output.TotalEHP,
		stats_after = stats_after,
		lines = compare_lines(b, calcBase, output),
	}
end

-- The rotation's settings PoB is listened to for (set with the skill
-- rotation's scorer, below; ops.gems asks it about a gem).
local heard

-- The skill gem planner: the main skill's socket group, what each of its
-- supports adds (the build worked out with it turned off), and each
-- support gem that can support the skill, tried in each support's place
-- and in a socket of its own, as PoB's gem list tries a gem for its DPS
-- sort. Nothing is kept: each gem is put back as it was.
function ops.gems(req)
	local b = build()
	-- A group named (the Skills window's): its own main skill, for now.
	local want = main_asked(req)
	local named = tonumber(req.group)
	if named then
		local g = (b.skillsTab.socketGroupList or {})[named]
		if not g then error("the build has no skill group " .. tostring(req.group), 0) end
		want = { group = named, active = tonumber(g.mainActiveSkill) or 1 }
	end
	pick_main(b, want)
	local at = main_of(b)
	local group = (b.skillsTab.socketGroupList or {})[at.group]
	if not group then error("the build has no main skill", 0) end
	local actives = group.displaySkillList or {}
	if not actives[1] then error("the main skill's group has no active skill", 0) end
	if group.noSupports then error("the main skill takes no support gems", 0) end
	local gemList = group.gemList
	local calcFunc, calcBase = b.calcsTab:GetMiscCalculator()
	local minion = is_minion(b)
	local base_stat = headline(calcBase, minion, b)
	local power, base_stats = {}, {}
	for _, entry in ipairs(data.powerStatList) do
		if entry.stat and not entry.combinedOffDef then
			local ok, v = pcall(data.powerStatList.GetFromOutput, calcBase, entry)
			if ok and type(v) == "number" and v == v then
				power[#power + 1] = entry
				base_stats[entry.stat] = v
			end
		end
	end
	local changed = {}
	local function calc()
		local displayGemList = group.displayGemList
		local ok, output = pcall(calcFunc, nil, base_stat == "FullDPS")
		group.displayGemList = displayGemList
		if ok and type(output) == "table" then return output end
		return nil
	end
	local function family(gemData)
		return gemData.gemFamily or gemData.name
	end
	local function level_of(gemData)
		local ok, level = pcall(b.skillsTab.ProcessGemLevel, b.skillsTab, gemData)
		if ok and tonumber(level) then return level end
		return gemData.naturalMaxLevel or 1
	end
	local function needs_level(gemData, level)
		local levels = gemData.grantedEffect and gemData.grantedEffect.levels or {}
		local l = levels[level] or levels[1]
		return l and l.levelRequirement or nil
	end
	-- The group's supports now, and what each adds.
	local supports = setmetatable({}, { __jsontype = "array" })
	local in_group = {}
	for i, gem in ipairs(gemList) do
		local gd = gem.gemData
		if gd and gd.grantedEffect and gd.grantedEffect.support then
			in_group[family(gd)] = i
			local entry = { index = i, name = gd.name, enabled = gem.enabled and true or false,
				lineage = gd.grantedEffect.isLineage and true or false, tags = gd.tagString }
			if gem.enabled then
				gem.enabled = false
				local output = calc()
				gem.enabled = true
				if output then
					entry.without = outcome(b, calcBase, output, base_stat, minion, power, base_stats, changed)
				end
			end
			supports[#supports + 1] = entry
		end
	end
	-- Lineage supports the build's other groups have: in 1.0 a Lineage
	-- support goes in one skill only (other supports can be in several).
	local elsewhere = {}
	for g, other in ipairs(b.skillsTab.socketGroupList or {}) do
		if g ~= at.group and other.enabled ~= false then
			local name = other.displayLabel or other.label
			for _, gem in ipairs(other.gemList or {}) do
				local gd = gem.gemData
				if gem.enabled and gd and gd.grantedEffect and gd.grantedEffect.support
					and gd.grantedEffect.isLineage then
					local first = other.gemList[1] and other.gemList[1].gemData
					elsewhere[gd.name] = (first and first.name) or name or ("group " .. g)
				end
			end
		end
	end
	-- Where a gem is tried: each enabled support's place, and a new socket.
	local targets = {}
	for _, s in ipairs(supports) do
		if s.enabled then targets[#targets + 1] = s.index end
	end
	local new_socket = #gemList + 1
	targets[#targets + 1] = new_socket
	local character = tonumber(b.characterLevel) or 100
	local candidates = setmetatable({}, { __jsontype = "array" })
	local tried = 0
	for _, gemData in pairs((b.data or data).gems) do
		local ge = gemData.grantedEffect
		if ge and ge.support and not ge.fromItem and not ge.fromTree and not ge.legacy
			and not ge.hidden then
			local supports_it = false
			for _, active in ipairs(actives) do
				local ok, yes = pcall(calcLib.canGrantedEffectSupportActiveSkill, ge, active)
				if ok and yes then supports_it = true break end
			end
			local own = in_group[family(gemData)]
			-- A gem already there is what the supports list shows.
			if supports_it and not (own and gemList[own].gemData == gemData) then
				local level = level_of(gemData)
				local tries = setmetatable({}, { __jsontype = "array" })
				-- A gem of a family the group has can only take its place.
				local where = own and { own } or targets
				for _, t in ipairs(where) do
					local old = gemList[t]
					gemList[t] = {
						level = level, quality = 0, count = 1, enabled = true,
						enableGlobal1 = true, enableGlobal2 = true,
						gemId = gemData.id, nameSpec = gemData.name,
						skillId = gemData.grantedEffectId, gemData = gemData,
					}
					local output = calc()
					gemList[t] = old
					tried = tried + 1
					if output then
						local o = outcome(b, calcBase, output, base_stat, minion, power, base_stats, changed)
						o.target = t
						tries[#tries + 1] = o
					end
				end
				local needs = needs_level(gemData, level)
				candidates[#candidates + 1] = {
					name = gemData.name,
					family = gemData.gemFamily,
					tier = gemData.Tier,
					tags = gemData.tagString,
					lineage = ge.isLineage and true or false,
					level_required = needs,
					used_by = ge.isLineage and elsewhere[gemData.name] or nil,
					-- Tier 0 and not Lineage: retired in 1.0 (Bleed, Poison
					-- I to III...), no longer engraved from Uncut Support Gems.
					retired = (tonumber(gemData.Tier) == 0 and not ge.isLineage) and true or false,
					by_rotation = heard.gem_asks(ge),
					description = ge.description,
					tries = tries,
				}
			end
		end
	end
	local stat_list = setmetatable({}, { __jsontype = "array" })
	local stat_base = setmetatable({}, { __jsontype = "object" })
	for _, entry in ipairs(power) do
		if changed[entry.stat] then
			stat_list[#stat_list + 1] = { stat = entry.stat, label = entry.label }
			stat_base[entry.stat] = base_stats[entry.stat]
		end
	end
	return build_facts(b, {
		ok = true,
		group = at.group,
		new_socket = new_socket,
		supports = supports,
		candidates = candidates,
		tried = tried,
		stat_list = stat_list,
		stat_base = stat_base,
		level = character,
	})
end

-- The build optimizer: a search over the main skill's support gems,
-- PoB's uniques in each slot and the passive tree (points to spend, and
-- passives to refund and spend again), for the most of one goal (the
-- skill's damage, defence, both, or one of PoB's power stats), by PoB's
-- own calculation, with what must not get worse kept (attribute
-- requirements, resistances, a share of the other side). Each step takes
-- the change that gains the most, as PoB's own comparisons work it out,
-- until none gains or the time is up. The build is put back as it was:
-- the answer is the changes, in order, as the edits that make them.
-- One skill's rotation numbers from a calculation (set with the skill
-- rotation's op, below).
local rotation_numbers_of
-- Whether a skill has a part, and setting one for a while (set with the
-- skill rotation's op, below).
local has_part, use_part
local parsed_uniques = nil
local function optimizer_uniques()
	if parsed_uniques then return parsed_uniques end
	local list = {}
	for name, db in pairs(unique_db()) do
		local ok, item = pcall(function()
			return unique_item(db)
		end)
		if ok and item and item.base then list[#list + 1] = { name = name, item = item } end
	end
	table.sort(list, function(x, y) return x.name < y.name end)
	parsed_uniques = list
	return list
end

-- Whether a second copy would do nothing in the game, though PoB's
-- numbers may say it does. Asked of anything about to be bought, by the
-- optimizer and the Trader alike. Two of a ring, a weapon or a jewel with
-- no limit all count, so those are never refused here.
-- (One table rather than locals: this file is near LuaJIT's limit of 200.)
local copies = {}
-- What a "Limited to" counts together, as PoB's CalcSetup does: every
-- Timeless jewel as "Historic", any other item by its title.
function copies.limit_key(item)
	return item.base and item.base.subType == "Timeless" and "Historic" or item.title
end
-- `item` put in `slot`, with what the build's other slots wear now.
function copies.useless(b, slot, item)
	local itemsTab = b.itemsTab
	local charm = item.base and item.base.type == "Charm"
	local limit = tonumber(item.limit)
	if not charm and not limit then return false end
	local key, held = copies.limit_key(item), 0
	for _, other in ipairs(itemsTab.orderedSlots or {}) do
		local worn = other ~= slot and itemsTab.items[other.selItemId or 0]
		-- What sits in a socket the tree doesn't reach isn't worn.
		if worn and (not other.nodeId or b.spec.allocNodes[other.nodeId]) then
			-- Charms of one base go off on the same thing, and never two
			-- at once: the second waits until the first has run out. As
			-- each is counted as kept up all the time, the second can add
			-- nothing. (A friend of Ches's, 2026-12-24, was told to buy a
			-- second For Utopia: an import leaves the worn one's slot
			-- unticked, so PoB counted that as nothing and the new one,
			-- tried ticked, as the whole gain.) By base rather than by
			-- name: a rare Stone Charm shares For Utopia's trigger too.
			if charm and worn.baseName == item.baseName then return true end
			-- Past its limit the game won't let it be worn. PoB switches
			-- one of them off, but which one goes by the slots' order, so
			-- a better roll could still read as a gain.
			if limit and copies.limit_key(worn) == key then held = held + 1 end
		end
	end
	return limit ~= nil and held >= limit
end

-- The uniques that help most in a slot, for the Trader's "Uniques too"
-- (Ches, 2026-12-24, asked for uniques in "Trade for items", ranked next
-- to the rares). PoB's weighted search can't find them: it asks the site
-- for nonunique items only, and dropping that filter wouldn't do, as the
-- site sums the weights of mods, and what a unique is worn for is often a
-- line no weight stands for. So PoB's own uniques are each tried in the
-- slot here, and the app then looks for real listings of the best few by
-- name (one search a name is all the site takes, so only a few).
--
-- Each is scored by trade_score_in, exactly as its listings will be (your
-- augments copied on, the rotation played out), so the order here is the
-- one the listings' own rolls then refine. PoB's uniques stand at the
-- middle of their rolls.
--
-- `kinds`: for a weapon slot, the kinds of item to look at, as in
-- hands.order (none: the kind worn, as a weighted search). `skip`: names
-- left out (too dear, by poe.ninja: the app knows the prices). `most`: how
-- many to answer.
function ops.trade_uniques(req)
	local b = build()
	pick_main(b, main_asked(req))
	return in_weapon_set(b, req.weapon_set, function()
		local itemsTab = b.itemsTab
		local slot = slot_named(b, req.slot)
		local out = setmetatable({}, { __jsontype = "array" })
		local skip = {}
		for _, name in ipairs(type(req.skip) == "table" and req.skip or {}) do skip[tostring(name)] = true end
		-- A jewel socket that takes no uniques lists the basic kinds only
		-- (jewel_kinds). The uniques with a kind of their own in the
		-- picker are left to it: their mods differ from one to the next,
		-- so PoB's copy says nothing about the ones for sale.
		local jewels = jewel_kinds(b, slot)
		if jewels then
			if #jewels <= 2 then return { ok = true, uniques = out } end
			for _, name in ipairs(JEWEL_UNIQUES) do skip[name] = true end
		end
		local kinds = nil
		if slot.slotName:match("^Weapon %d") and not slot.parentSlot then
			kinds = {}
			for _, kind in ipairs(type(req.kinds) == "table" and req.kinds or {}) do kinds[kind] = true end
			if not next(kinds) then
				local worn = itemsTab.items[slot.selItemId]
				local own = worn and hands.kind(worn.base)
				if not own then return { ok = true, uniques = out } end
				kinds[own] = true
			end
		end
		local level = tonumber(req.max_level)
		local found, texts = {}, {}
		for _, u in ipairs(optimizer_uniques()) do
			local title = u.item.title or u.name:match("^(.-),") or u.name
			local needs = u.item.requirements and u.item.requirements.level or 0
			if not skip[title] and (not level or needs <= level)
				and (not kinds or kinds[hands.kind(u.item.base)])
				and not copies.useless(b, slot, u.item)
				and itemsTab:IsItemValidForSlot(u.item, slot.slotName) then
				-- A copy: the optimizer's own items stay as PoB made them.
				local ok, text = pcall(function() return new_item(b, { source = "unique", name = u.name }):BuildRaw() end)
				if ok and text then
					found[#found + 1] = { name = title, base = u.item.baseName }
					texts[#texts + 1] = text
				end
			end
		end
		req.items = texts
		local scores = trade_score_in(b, req).scores
		local err
		for i, u in ipairs(found) do
			local s = scores[i] or {}
			err = err or s.error
			-- Less than the +0.1% the window would show isn't a gain.
			if s.score and s.score >= 0.05 then
				u.score, u.weight = s.score, s.weight
				out[#out + 1] = u
			end
		end
		-- One PoB can't read is passed over; all of them failing (a
		-- rotation that can't be played) is said.
		local scored = 0
		for _, s in ipairs(scores) do if s.score then scored = scored + 1 end end
		if err and scored == 0 then error(err, 0) end
		table.sort(out, function(x, y)
			if x.score ~= y.score then return x.score > y.score end
			return x.name < y.name
		end)
		for i = #out, (tonumber(req.most) or 3) + 1, -1 do out[i] = nil end
		return { ok = true, uniques = out, tried = #found }
	end)
end

-- Quest passive points (the Books of Specialisation) a character of
-- `level` is taken to have: those of every quest whose area is at or
-- below its level.
--
-- PoB can't tell which books a character has read: its build holds a
-- level and a tree, nothing of the campaign. It goes the other way
-- (Build.lua's EstimatePlayerProgress guesses a level from points spent).
-- This used to count every quest of the campaign (PoB's last act's
-- total, 24), so a character mid-campaign was told it had points it
-- hadn't earned yet: Ches, level 37 in act 3 with 46 allocated and none
-- left in game, was offered "all 14 you have unspent" (24 less the 10
-- its books gave). A character is almost always at or above an area's
-- level by the time it finishes the area's quest, so books up to its
-- level are the best guess from what PoB holds, and they match Ches's
-- in game. It can still be off by a book for a character far under- or
-- over-levelled for its act; the window's box can be changed by hand.
--
-- PoB 0.27 dropped `data.questRewards` (its quest rewards became tree
-- nodes) and keeps only Build.lua's `acts`: each act's starting level and
-- the books' points by then (4 by 16, 8 by 33, 12 by 46... 24 by 65).
-- Without the list this counted no book at all, so every character
-- looked 24 points short at the end of the campaign. Where the list is
-- gone the acts table stands in, coarser (a whole act's books at once)
-- but PoB's own reckoning, the same one its EstimatePlayerProgress uses.
local function quest_points_by(level, b)
	if data.questRewards then
		local points = 0
		for _, quest in ipairs(data.questRewards) do
			if quest.questPoints and (tonumber(quest.AreaLevel) or math.huge) <= level then
				points = points + quest.questPoints
			end
		end
		return points
	end
	local points = 0
	for _, act in ipairs(b and b.acts or {}) do
		if (tonumber(act.level) or math.huge) <= level then
			points = math.max(points, tonumber(act.questPoints) or 0)
		end
	end
	return points
end

-- How many passives each weapon set has that cost a point. Not PoB's own
-- CountAllocNodes for this: its three weapon set counts have the nodes
-- the game gives for free too (a Master at Arms's Weapon Mastery in each
-- set), which its count of points spent rightly leaves out. Taken as
-- points the sets share, each made a point the character hasn't got: a
-- friend of Ches's, with none left in game, was planned for as though he
-- had them (2026-12-24).
local function weapon_set_points(spec)
	local sets = { 0, 0, 0 }
	for _, node in pairs(spec.allocNodes or {}) do
		local n = sets[tonumber(node.allocMode) or 0]
		if n and not node.isFreeAllocate and not node.ascendancyName then
			sets[node.allocMode] = n + 1
		end
	end
	return sets
end

-- Passive points the character has to spend, by PoB's own reckoning
-- (Build.lua's EstimatePlayerProgress): points for its level, its quests'
-- books and anything granting extra points, less those spent. Returns
-- that and every passive allocated (the swaps' "of your N").
--
-- What's spent is PoB's "normal passives": every allocated node, less
-- the weapon set nodes that don't cost a point of their own. A weapon set
-- point is spent once for a node in each set, so only the most-used set
-- costs points (PoB's weaponSetPointsShared); counting every set's
-- nodes would make a character using both sets look overspent.
local function spare_points(b)
	local used = b.spec:CountAllocNodes() or 0
	local sets = weapon_set_points(b.spec)
	local shared = -math.max(sets[1], sets[2], sets[3])
	for _, n in ipairs(sets) do
		shared = shared + n
	end
	local extra = (b.calcsTab.mainOutput or {}).ExtraPoints or 0
	local level = tonumber(b.characterLevel) or 1
	local earned = level - 1 + quest_points_by(level, b) + extra
	return math.max(0, earned - (used - shared)), used
end

local OPT_RESISTS = { "FireResist", "ColdResist", "LightningResist", "ChaosResist" }
local OPT_ATTRS = { "Str", "Dex", "Int" }
local OPT_SKIP_SLOTS = { Flask = true, Charm = true }

-- A Bejewelled item (some swords: Twilight Longsword, Ornate Longsword...)
-- has jewel sockets, and can't take augments: no rune, soul core or idol
-- (Ches, 2026-12-19: "you can't socket normal runes on a bejeweled
-- item"). PoB 0.26 gives these bases a socketLimit and offers them every
-- weapon rune all the same, so the search would put runes in sockets the
-- game doesn't let one fill. Found by the base's implicit ("Bejewelled")
-- or, on an item read from text, the implicit line itself.
local function bejewelled(item)
	if not item then return false end
	local implicit = item.base and item.base.implicit
	if type(implicit) == "string" and implicit:find("Bejewelled", 1, true) then return true end
	for _, line in ipairs(item.implicitModLines or {}) do
		if line.line == "Bejewelled" then return true end
	end
	return false
end
-- The Check-up window: the facts about the build it judges
-- (pricer_core::checkup says what's wrong and how to put it right; nothing
-- is judged here). All of it is in the other windows already, a piece in
-- each: Ches was 3 Dexterity short for a day, with a support switched off,
-- before anyone looked in the right one (2026-12-25).
--
-- `gem_sockets`: how many support sockets each skill gem has, as the
-- character import noted it; PoB keeps no such number.
function ops.checkup(req)
	local b = build()
	pick_main(b, main_asked(req))
	local function list() return setmetatable({}, { __jsontype = "array" }) end
	local itemsTab, skillsTab, spec = b.itemsTab, b.skillsTab, b.spec
	local env = b.calcsTab.mainEnv or {}
	local player = env.player or {}
	local out = b.calcsTab.mainOutput or {}
	-- The weapon set PoB worked the numbers out in: the main skill's, not
	-- always the one in use.
	local in_use = tonumber(env.weaponSet) or tonumber(itemsTab.activeItemSet and itemsTab.activeItemSet.weaponSet) or 1
	local level = tonumber(b.characterLevel) or 1
	-- Read first: the skills' lists below have PoB work the build out
	-- again in the other weapon set, which writes its warnings anew.
	b:RefreshStatList()
	local warnings = list()
	for _, line in ipairs(b.controls.warnings.lines or {}) do
		warnings[#warnings + 1] = StripEscapes(tostring(line))
	end

	-- Everything worn, and each slot with nothing in it.
	local slots = list()
	-- What the build's own words say a slot is left empty for ("while your
	-- Off Hand is empty", the Hollow Palm Technique): read by the core.
	local bare = list()
	local function bare_line(text)
		local plain = StripEscapes(tostring(text))
		local low = plain:lower()
		if low:find("unarmed", 1, true) or low:find("empty", 1, true) or low:find("no equipped", 1, true)
			or low:find("not wearing", 1, true) then
			bare[#bare + 1] = plain
		end
	end
	for _, slot in ipairs(itemsTab.orderedSlots or {}) do
		local shown = not slot.inactive and (slot.weaponSet or not slot.shown or slot.shown())
		-- PoB knows a third weapon set only builds with a passive for it have.
		if (slot.weaponSet or 1) > weapon_set_count(b) then shown = false end
		-- The tree's jewel sockets are looked at below, by passive.
		if shown and not slot.nodeId and not slot.slotName:match("^Jewel ") then
			local item = itemsTab.items[slot.selItemId or 0]
			local fact = {
				slot = slot.slotName,
				weapon_set = slot.weaponSet,
				-- The jewel sockets of a Bejewelled item are slots of their own.
				within = slot.parentSlot and slot.parentSlot.slotName or nil,
			}
			if item then
				local tags = item.base and item.base.tags or {}
				local takes_runes = (tonumber(item.base and item.base.socketLimit) or 0) > 0 and not bejewelled(item)
				fact.name = StripEscapes(tostring(item.title or item.name or "?"))
				fact.base = item.baseName
				fact.type = item.type
				fact.two_handed = tags.twohand and true or false
				fact.gear = (item.base and (item.base.weapon or item.base.armour)) and true or false
				fact.corrupted = (item.corrupted or item.mirrored) and true or false
				fact.quality = tonumber(item.quality) or 0
				if takes_runes then
					fact.sockets = tonumber(item.itemSocketCount) or 0
					local empty = 0
					for i = 1, fact.sockets do
						if (item.runes[i] or "None") == "None" then empty = empty + 1 end
					end
					fact.empty_sockets = empty
					-- What Artificer's Orbs can bring it to, uncorrupted
					-- (rare_of, in the optimizer, says how that's known).
					fact.most_sockets = (tags.twohand or item.type == "Body Armour") and 2 or 1
				end
				if is_anointable(item) then
					fact.anointable = true
					fact.anointed = itemsTab:getAnoint(item)[1] ~= nil
				end
				for _, lines in ipairs({ item.implicitModLines, item.explicitModLines, item.enchantModLines }) do
					for _, l in ipairs(lines or {}) do bare_line(l.line or "") end
				end
			end
			slots[#slots + 1] = fact
		end
	end

	-- Attributes: how much there is, what's needed, and what needs more
	-- than there is, by PoB's own table (CalcPerform's requirements).
	local attributes = list()
	local names = { Str = "Strength", Dex = "Dexterity", Int = "Intelligence" }
	-- The attribute passives taken, by what each was set to: one can be set
	-- to another attribute, the cheapest way out of a small shortfall. A
	-- weapon set's own passives are left out: they help in one set only.
	local passives = {}
	local jewel_sockets_empty = 0
	local gives = 5
	for id, node in pairs(spec.allocNodes or {}) do
		for _, line in ipairs(node.sd or {}) do bare_line(line) end
		if node.isAttribute and (tonumber(node.allocMode) or 0) == 0 then
			local over = spec.hashOverrides and spec.hashOverrides[id]
			local name = over and over.dn and StripEscapes(tostring(over.dn)) or node.dn
			passives[tostring(name)] = (passives[tostring(name)] or 0) + 1
			local n = tostring((over and over.sd or node.sd or {})[1] or ""):match("%+(%d+) to %a+")
			gives = tonumber(n) or gives
		end
		local socket = itemsTab.sockets and itemsTab.sockets[id]
		if socket and not itemsTab.items[spec.jewels[id] or 0] then
			jewel_sockets_empty = jewel_sockets_empty + 1
		end
	end
	for _, a in ipairs({ "Str", "Dex", "Int" }) do
		local have = tonumber(out[a]) or 0
		local need = tonumber(out["Req" .. a]) or 0
		local needs = list()
		if need > have then
			for _, r in ipairs(env.requirementsTable or {}) do
				local want = tonumber(r[a]) or 0
				local entry
				if r.source == "Item" then
					local weapon = r.sourceItem.base and r.sourceItem.base.weapon
					want = want * (tonumber(weapon and out.GlobalWeaponAttributeRequirements or out.GlobalItemAttributeRequirements) or 1)
					entry = { kind = "item", name = StripEscapes(tostring(r.sourceItem.title or r.sourceItem.name or "?")) }
				elseif r.source == "Gem" then
					want = want * (tonumber(out.GlobalGemAttributeRequirements) or 1)
					entry = { kind = "gem", name = StripEscapes(tostring(r.sourceGem.nameSpec or "?")) }
				else
					entry = { kind = "supports", name = "" }
				end
				if entry and math.floor(want) > have then
					entry.need = math.floor(want)
					needs[#needs + 1] = entry
				end
			end
		end
		-- PoB counts the weapons of the set it works out only.
		local other = 0
		for _, slot in ipairs(itemsTab.orderedSlots or {}) do
			local item = itemsTab.items[slot.selItemId or 0]
			if item and slot.weaponSet and slot.weaponSet ~= in_use and not slot.parentSlot and not slot.inactive then
				local want = math.floor((tonumber((item.requirements or {})[a:lower() .. "Mod"]) or 0)
					* (tonumber(out.GlobalWeaponAttributeRequirements) or 1))
				other = math.max(other, want)
			end
		end
		attributes[#attributes + 1] = {
			name = names[a], have = have, need = need, needs = needs, other_set = other,
			passives = passives[names[a]] or 0,
			-- What one such passive comes to with "increased Dexterity".
			passive_gives = gives * (player.modDB and calcLib.mod(player.modDB, nil, a) or 1),
			flat = gives,
		}
	end

	local resists = list()
	for _, r in ipairs({ "Fire", "Cold", "Lightning", "Chaos" }) do
		resists[#resists + 1] = {
			name = r,
			have = tonumber(out[r .. "Resist"]) or 0,
			short = tonumber(out["Missing" .. r .. "Resist"]) or 0,
		}
	end

	-- The skill groups. A support's effect is only known for the groups of
	-- the weapon set PoB worked out (`read`), so this too comes before any
	-- other set is.
	local known = {}
	for _, s in ipairs(type(req.gem_sockets) == "table" and req.gem_sockets or {}) do
		local n = tonumber(s.sockets)
		-- Two gems of one name: the fewer, so no socket is made up.
		if s.name and n and (not known[s.name] or n < known[s.name]) then known[s.name] = n end
	end
	local skills = list()
	local groups = skillsTab.socketGroupList or {}
	local usable_of = {}
	for g, group in ipairs(groups) do
		if group.enabled ~= false then
			local set = skillsTab.GetSocketGroupWeaponSet and skillsTab:GetSocketGroupWeaponSet(group) or in_use
			local read = set == in_use and #(group.displaySkillList or {}) > 0
			local first
			local supports, idle = 0, list()
			for _, gem in ipairs(group.gemList or {}) do
				local ge = gem.grantedEffect or (gem.gemData and gem.gemData.grantedEffect)
				local name = gem.gemData and gem.gemData.name or gem.nameSpec
				if ge and ge.support then
					supports = supports + 1
					local shown = gem.displayEffect
					if read and gem.enabled ~= false and shown then
						-- A support that brings a skill of its own (Impaling
						-- Blade, Reprieve) changes nothing on the skill it is
						-- in: PoB counts it as no help, and it works all the
						-- same.
						local brings = gem.gemData and gem.gemData.tags and gem.gemData.tags.grants_active_skill
						local why = shown.superseded and "superseded"
							or not brings and (not shown.isSupporting or not next(shown.isSupporting)) and "no_effect" or nil
						if why then idle[#idle + 1] = { name = StripEscapes(tostring(name)), why = why } end
					end
				elseif name and name ~= "" then
					first = first or gem
				end
			end
			if first and not group.source then
				local ge = first.grantedEffect or (first.gemData and first.gemData.grantedEffect)
				local name = StripEscapes(tostring(first.gemData and first.gemData.name or first.nameSpec))
				-- The highest level of the gem the character can use, up to
				-- where a gem gets without corruption: by the character's
				-- level and attributes, as a gem that needs Dexterity the
				-- build doesn't have is no improvement (Ches, 2026-12-26).
				local eased = tonumber(out.GlobalGemAttributeRequirements) or 1
				local function meets(at)
					for _, a in ipairs({ "Str", "Dex", "Int" }) do
						local multi = first.gemData and tonumber(first.gemData["req" .. a]) or 0
						local need = calcLib.getGemStatRequirement(at, multi, false)
						if math.floor(need * eased) > (tonumber(out[a]) or 0) then return false end
					end
					return true
				end
				local best = 0
				for n, l in pairs(ge and ge.levels or {}) do
					local at = tonumber(l.levelRequirement) or 0
					if n <= (first.gemData and tonumber(first.gemData.naturalMaxLevel) or 0)
						and at <= level and meets(at) then
						best = math.max(best, n)
					end
				end
				-- With what gear and passives add, the level the game shows.
				local shown = read and first.displayEffect and tonumber(first.displayEffect.level)
				local types = ge and ge.skillTypes or {}
				local fact = {
					name = name, level = tonumber(first.level) or 0, best_level = best,
					shown_level = shown or nil,
					reserves = types[SkillType.HasReservation] and not types[SkillType.ReservationBecomesCost] or nil,
					main = tonumber(b.mainSocketGroup) == g or nil,
					supports = supports, sockets = known[name], idle = idle, usable = true,
				}
				skills[#skills + 1] = fact
				usable_of[#usable_of + 1] = { fact = fact, group = group }
			end
		end
	end

	-- Points: as the optimizer and PoB's tree count them.
	local spare = spare_points(b)
	local _, ascendancy_used = spec:CountAllocNodes()
	local sets = weapon_set_points(spec)
	local answer = {
		ok = true,
		level = level,
		class = spec.curClassName,
		ascendancy = spec.curAscendClassName,
		weapon_set = in_use,
		slots = slots,
		bare = bare,
		attributes = attributes,
		resists = resists,
		chaos_immune = out.ChaosInoculation and true or false,
		-- Not `skills`: build_facts puts the skill picker's list there.
		gems = skills,
		spirit_free = json_number(tonumber(out.SpiritUnreserved)),
		empty_charms = tonumber(out.EmptyCharms) or 0,
		empty_jewel_sockets = jewel_sockets_empty,
		spare_points = spare,
		ascendancy_used = tonumber(ascendancy_used) or 0,
		set_points = { sets[1], sets[2] },
		warnings = warnings,
		edits = edit_state(),
	}
	-- Whether any of the weapons worn can use each skill. Last: PoB works
	-- the build out in the other set to tell.
	if skillsTab.IsSocketGroupWeaponSetValid then
		for _, u in ipairs(usable_of) do
			local usable = false
			for set = 1, weapon_set_count(b) do
				usable = usable or skillsTab:IsSocketGroupWeaponSetValid(u.group, set) and true or false
			end
			u.fact.usable = usable
		end
	end
	return build_facts(b, answer)
end

-- Damage over time, and life regeneration and leech: goals worth asking
-- for just when a build has none.
local OPT_FROM_NOTHING = {
	PoisonDPS = true, BleedDPS = true, IgniteDPS = true, TotalDot = true,
	LifeRegen = true, LifeLeechRateTotal = true,
}

-- The rotation asks for most steps under several settings few builds have
-- a line for: twice when its enemies die, as an Opening Blow and not
-- (rotation/opening.rs), and under each count of Poisons inflicted
-- recently, of Poisons on the enemy and of Combo it is used with
-- (rotation/mechanics/recently.rs, play.rs, mechanics/combo.rs; Escalating
-- Toxins, Arakaali's Lust and Culmination ask). Working every step out under each for the rest would
-- make a passive's tooltip and each of the optimizer's tries many times
-- slower for the same numbers. So PoB's own look-ups are listened to: a
-- variant worked out without PoB once asking for such a setting has the
-- same numbers whatever it is, and the variants that differ only in it
-- are given them. Listening, rather than searching the build for such
-- lines, holds for whatever can bring one (a passive being tried, an
-- item, a gem).
-- One table, not locals of their own: Lua allows a chunk 200 locals.
heard = {
	-- The settings listened for, by the name PoB's modifiers look up.
	setting = {
		OpeningBlow = "conditionOpeningBlow",
		PoisonAppliedRecently = "multiplierPoisonAppliedRecently",
		PoisonStacks = "multiplierPoisonOnEnemy",
		ComboStacks = "multiplierCombo",
		ImpaleExtractedPast8Sec = "conditionImpaleExtractedPast8Sec",
		ImpalesOnTarget = "impalesOnEnemyPatched",
		-- A trap's place as Stealth breaks (patches/trap_order.lua): one
		-- setting, a condition for each place.
		FirstTrap = "stealthTrapOrder",
		SecondTrap = "stealthTrapOrder",
		ThirdTrap = "stealthTrapOrder",
	},
	-- Those looked up since the variant being worked out began.
	asked = {},
}
heard.quiet = {}
for _, var in pairs(heard.setting) do heard.quiet[var] = true end

-- PoB's classes copy what they inherit when they are made, so ModDB and
-- ModList each have a GetCondition and a GetMultiplier of their own to
-- wrap.
function heard.listen()
	if heard.listening then return end
	heard.listening = true
	for _, class in pairs(common.classes) do
		for _, name in ipairs({ "GetCondition", "GetMultiplier" }) do
			local look_up = rawget(class, name)
			if look_up then
				class[name] = function(self, var, cfg, no_mod)
					local setting = heard.setting[var]
					if setting then heard.asked[setting] = true end
					local got = look_up(self, var, cfg, no_mod)
					-- The Poisons on the enemy (heard.tell), once: a store
					-- adds its parent's look-up, asked with no_mod.
					if var == "PoisonStacks" and heard.poisons and not no_mod and name == "GetMultiplier" then
						local a = self.actor
						if a and a.enemy and a.enemy == a.player then return got + heard.poisons end
					end
					return got
				end
			end
		end
	end
end

-- What goes in the Configuration for a rotation's setting `var`: its
-- `value`, but for the Poisons on the enemy. PoB reads that option twice:
-- as the count its modifiers ask for (Arakaali's Lust), which is what the
-- rotation means, and as "ailment stacks config override", how many Poisons
-- the skill itself keeps up (CalcOffence's configStacks). The rotation
-- takes each use's own Poisons back out of that, so telling PoB of 5 on the
-- enemy through the option would make a use that lands one land however
-- many hold 5 up (found 2026-12-24, the day it was first told). So the
-- option is kept empty (the build's own number too) and the count is
-- answered where modifiers look it up, on the enemy only: "for each Poison
-- on you" asks the player's store by the same name.
function heard.tell(var, value)
	if var ~= "multiplierPoisonOnEnemy" then return value end
	heard.poisons = tonumber(value)
	return 0
end

-- Whether a gem's own stats ask for one of those settings (Arakaali's
-- Lust the Poisons on the enemy, Culmination the Combo): PoB's own numbers,
-- worked out with none, then show no gain from it, and only the rotation
-- can judge it. Read from the gem's stats as PoB maps them, not heard while
-- it is tried: a passive that asks for the same would be heard too.
--
-- The same goes for a gem whose stats become mods only the rotation plays
-- out (the app's patches map them, PoB's numbers never use them): Impale's
-- and Bursting Plague's. The Impale support was third best for the test
-- build's rotation (+26%), but as PoB has no Impale it showed only its cost
-- there, came 75th by promise and was never worked out (2026-12-24).
-- What the impale patch makes of its lines, and the withered patch of
-- Withered from hits, all of it for the rotation alone: a passive with one
-- gives PoB's own numbers nothing (W.unseen).
heard.impale_mods = {
	ImpaleEffect = true, ImpaleMaxStacks = true, ImpaleExtraExtractChance = true, SpectralImpale = true,
	ImpaleOnCrit = true, ImpaleEffectPerNecrotic = true, ImpaleEffectNecroticMost = true,
	ImpaleEffectPerExtracted = true, ImpaleEffectExtractedMost = true,
	WitherOnHitChance = true, WitherOnHitPerNecrotic = true,
}
heard.rotation_mods = { ImpaleTimesOnHit = true, ImpaleExtraExtractChance = true, SpectralImpale = true, BurstingPlagueStore = true }
function heard.gem_asks(granted)
	for _, set in ipairs(granted.statSets or {}) do
		local names = {}
		for _, stat in ipairs(set.constantStats or {}) do names[#names + 1] = stat[1] end
		for _, stat in ipairs(set.stats or {}) do names[#names + 1] = stat end
		for _, name in ipairs(names) do
			for _, m in ipairs((set.statMap or {})[name] or {}) do
				if type(m) == "table" and heard.rotation_mods[m.name] then return true end
				for _, tag in ipairs(type(m) == "table" and m or {}) do
					if type(tag) == "table" and heard.setting[tag.var] then return true end
				end
			end
		end
	end
	return false
end

-- Whether a gem's own stats reach past the skill it supports (a buff on
-- you, a debuff or curse on the enemy, as PoB maps them): trying it moves
-- the numbers of the rotation's other skills too.
function heard.gem_reaches(granted)
	for _, set in ipairs(granted.statSets or {}) do
		for _, mods in pairs(set.statMap or {}) do
			for _, m in ipairs(type(mods) == "table" and mods or {}) do
				for _, tag in ipairs(type(m) == "table" and m or {}) do
					if type(tag) == "table" and tag.type == "GlobalEffect" then return true end
				end
			end
		end
	end
	return false
end

-- The numbers of a variant already worked out (`done`: each its settings,
-- what was looked up, its numbers) that `overrides` would only repeat:
-- they differ in nothing but settings PoB never looked up for it.
function heard.twin(done, overrides)
	for _, was in ipairs(done) do
		local same = true
		for var in pairs(heard.quiet) do
			if was.asked[var] and was.overrides[var] ~= overrides[var] then same = false end
		end
		for var, value in pairs(overrides) do
			if not heard.quiet[var] and was.overrides[var] ~= value then same = false end
		end
		for var in pairs(was.overrides) do
			if not heard.quiet[var] and overrides[var] == nil then same = false end
		end
		if same then return was.numbers end
	end
	return nil
end

-- One calculation of the build as `override` has it (PoB's calculator
-- mode: `mainSocketGroup` the group whose picked skill is told), its
-- environment. All a rotation's step needs.
--
-- Not `recalc`: that is a whole frame of PoB's. It works out every skill
-- of the build for the sidebar's warnings, all of it again with
-- breakdowns for the Calcs tab, and once more for the calculator, and a
-- rotation asks for each step under many settings. One rotation took over
-- a minute with the game open, and every other window waited for it
-- (Ches, 2026-12-24: the Character window never came).
function heard.work_out(b, override)
	local calcs = b.calcsTab.calcs
	local env = calcs.initEnv(b, "CALCULATOR", override)
	calcs.perform(env)
	return env
end

-- A scorer of the skill rotation for tries made in CALCULATOR mode (the
-- optimizer's tries, Next passives' passives): `rot_steps` are the steps
-- the app settled once (`rotation_steps`: each step's group, skill, part
-- and the settings it is used under), and the function returned works
-- every step out under a try's `override` and asks the app for the
-- rotation's DPS. Shared since Next passives ranked by the rotation (Ches,
-- 2026-12-20: "an option to have the increases and the power highlighting
-- from the rotation"): one copy of how a try's steps are worked out.
make_rotation_dps = function(b, rot_steps)
	local rot_input, rot_expect, rot_effect = nil, {}, {}
	if rot_steps then
		local tab = b.configTab
		rot_input = tab.configSets[tab.activeConfigSetId].input
		for i, step in ipairs(rot_steps) do
			local g = b.skillsTab.socketGroupList[tonumber(step.group) or 0]
			local display = g and g.displaySkillList and g.displaySkillList[tonumber(step.active) or 1]
			if not display then error("the rotation's step " .. i .. " has no skill in the build", 0) end
			rot_expect[i] = display.activeEffect.grantedEffect.name
			-- A part the skill doesn't have (the rotation asks for Viper's
			-- Bite's serpent, part 2, whatever PoB's version): no name
			-- matches, so the step counts as dealing nothing.
			if not has_part(display.activeEffect.grantedEffect, step.part) then rot_expect[i] = false end
			rot_effect[i] = display.activeEffect
		end
	end
	-- `reuse` (the optimizer's screening of support gems): only the steps of
	-- the group `reuse.at` are worked out, the others' numbers taken from
	-- `reuse.answers`, a whole answer worked out before (the second thing
	-- returned).
	return function(override, reuse)
		local tab = b.configTab
		local groups = b.skillsTab.socketGroupList
		local answers = setmetatable({}, { __jsontype = "array" })
		local actives_were = {}
		quiet_hooks.extra_ailments = true
		-- The rotation spends and builds each Glory skill's Glory itself
		-- (rotation.rs): PoB's Speed must be the skill's own, not lowered
		-- by the glory patch's single-skill guess.
		quiet_hooks.glory_speed = true
		local ok, err = pcall(function()
			for i, step in ipairs(rot_steps) do
				local g = tonumber(step.group) or 0
				local grp = groups[g]
				if reuse and g ~= reuse.at then
					answers[i] = reuse.answers[i]
					goto next_step
				end
				local variants = setmetatable({}, { __jsontype = "array" })
				local put_back = use_part(rot_effect[i], step.part)
				if grp and actives_were[g] == nil then actives_were[g] = grp.mainActiveSkill or false end
				if grp then grp.mainActiveSkill = tonumber(step.active) or 1 end
				local list = step.variants
				if type(list) ~= "table" or #list == 0 then list = { {} } end
				local done = {}
				heard.listen()
				for v, overrides in ipairs(list) do
					local twin = heard.twin(done, overrides)
					if twin then
						variants[v] = twin
						goto next_variant
					end
					heard.asked = {}
					local was, changed = {}, false
					for var, value in pairs(overrides) do
						if pcall(config_var, var) then
							was[var] = { value = rot_input[var] }
							rot_input[var] = heard.tell(var, value)
							changed = true
						end
					end
					if changed then tab:BuildModList() end
					local o = {}
					for k, val in pairs(override or {}) do o[k] = val end
					o.mainSocketGroup = g
					-- The optimizer over both weapon sets asks for set 1
					-- (its rotation is set 1's goal), but a step whose skill
					-- is locked to another set is used there, with that
					-- set's weapons and passives, as the Skill rotation
					-- window works it out (ops.rotation lets PoB pick the
					-- set from the group). Forcing set 1 had a set 2 only
					-- Cyclone worked out with set 1's weapon, or as nothing
					-- (Ches, 2026-12-21). With no set asked, PoB picks the
					-- group's own set already.
					if o.weaponSet then o.weaponSet = group_weapon_set(grp, o.weaponSet) end
					local env = heard.work_out(b, o)
					local skill = env.player and env.player.mainSkill
					local name = skill and skill.activeEffect and skill.activeEffect.grantedEffect
						and skill.activeEffect.grantedEffect.name
					if grp and name == rot_expect[i] then
						variants[v] = rotation_numbers_of(env, env.player.output)
						-- The enemies' life when the rotation's enemies die
						-- and it gives none (rotation.rs Rotation::kills), as
						-- ops.rotation sends it. Without it the play-out was
						-- refused and every try scored 0: Next passives said
						-- "the rotation deals no damage" for Ches's mapping
						-- rotation (2026-12-21), and the optimizer's rotation
						-- goal found nothing better for it.
						variants[v].enemy_life = normal_monster_life(b)
					else
						variants[v] = { name = "(gone)", use_time = 0, hit = 0,
							ailments = setmetatable({}, { __jsontype = "array" }) }
					end
					for var, old in pairs(was) do rot_input[var] = old.value end
					heard.poisons = nil
					if changed then tab:BuildModList() end
					done[#done + 1] = { overrides = overrides, asked = heard.asked, numbers = variants[v] }
					::next_variant::
				end
				put_back()
				answers[i] = { variants = variants }
				::next_step::
			end
		end)
		quiet_hooks.extra_ailments = nil
		quiet_hooks.glory_speed = nil
		heard.poisons = nil
		for g, active in pairs(actives_were) do groups[g].mainActiveSkill = active or nil end
		if not ok then error(err, 0) end
		reply({ ok = true, rotation_numbers = true, steps = answers })
		local line = io.read("l")
		local got = line and json.decode(line)
		return tonumber(type(got) == "table" and got.dps) or 0, answers
	end
end

-- Full Rage for a build with Berserk that has none set, while life back is
-- looked at. Berserk drains life by the Rage there is, and PoB has none
-- until its Rage option is set, which most people don't know to do: the
-- answer would hide the very loss they tick "Look for life regen" for (a
-- friend of Ches's, 2026-12-25: 87 life a second of it, left out). Full,
-- because the drain runs for as long as Rage isn't being lost, which is a
-- whole fight. The damage and leech Rage gives count with it: the drain
-- alone would be as wrong the other way.
-- Put on for one request only, never written to the build. `on` while it is.
local full_rage = { on = false }

-- Whether there is any to assume: Berserk turned on, and no Rage set or had.
local function lacks_rage(b)
	if (tonumber(b.configTab.input.multiplierRage) or 0) > 0 then return false end
	if (tonumber((b.calcsTab.mainOutput or {}).Rage) or 0) > 0 then return false end
	for _, group in ipairs(b.skillsTab.socketGroupList or {}) do
		for _, gem in ipairs(group.enabled and group.gemList or {}) do
			if gem.enabled and gem.skillId == "BerserkPlayer" then return true end
		end
	end
	return false
end

-- `fn` with full Rage where it's lacking; not run at all where it isn't,
-- unless `anyway`.
function full_rage.during(b, fn, anyway)
	if not lacks_rage(b) then return anyway and fn() or nil end
	local input = b.configTab.input
	full_rage.was, full_rage.on = input.multiplierRage, true
	-- PoB holds it to the build's maximum, whatever a try makes that.
	full_rage.most = 999
	input.multiplierRage = full_rage.most
	local ok, got = pcall(function()
		b.configTab:BuildModList()
		recalc(b)
		return fn()
	end)
	input.multiplierRage, full_rage.on = full_rage.was, false
	b.configTab:BuildModList()
	recalc(b)
	if not ok then error(got, 0) end
	return got
end

-- The skill rotation plays Rage out itself, and takes a number set as the
-- user's own word for it: it must see the build as it is set, or its DPS
-- wouldn't be the Skill rotation window's.
function full_rage.without(b, fn)
	if not full_rage.on then return fn end
	return function(...)
		local input = b.configTab.input
		input.multiplierRage = full_rage.was
		b.configTab:BuildModList()
		local ok, got, more = pcall(fn, ...)
		input.multiplierRage = full_rage.most
		b.configTab:BuildModList()
		if not ok then error(got, 0) end
		return got, more
	end
end

function ops.optimize(req)
	if req.dry or not req.balance or (tonumber(req.recovery) or 0) <= 0 then return full_rage.optimize(req) end
	return full_rage.during(build(), function() return full_rage.optimize(req) end, true)
end

function full_rage.optimize(req)
	-- Helpers of the optimizer's rare and long searches, kept as fields
	-- of one table rather than as locals of their own: Lua refuses a
	-- function with more than 200 local variables ("function at line ...
	-- has more than 200 local variables"), and ops.optimize passed that
	-- when the long search (PR 147) and the radius jewels (PR 157) met on
	-- main, so the driver didn't load at all. Each of these is called in
	-- one place, from inside ops.optimize, after it is defined.
	local long_fns = {}
	local b = build()
	pick_main(b, main_asked(req))
	local minion = is_minion(b)
	local calcFunc, calcBase = b.calcsTab:GetMiscCalculator()
	local base_stat = headline(calcBase, minion, b)
	-- The goals offered: PoB's power stats the build has some of.
	local goals = setmetatable({}, { __jsontype = "array" })
	local power_of = {}
	for _, entry in ipairs(data.powerStatList) do
		if entry.stat and not entry.combinedOffDef then
			local ok, v = pcall(data.powerStatList.GetFromOutput, calcBase, entry)
			if ok and type(v) == "number" and v == v and v ~= math.huge then
				power_of[entry.stat] = entry
				-- Some are offered from nothing: a build may have none yet
				-- (no chance to poison, no life regeneration: a friend of
				-- Ches's couldn't ask for the very thing he lacked) and be
				-- searched for it.
				if v ~= 0 or OPT_FROM_NOTHING[entry.stat] then
					goals[#goals + 1] = { stat = entry.stat, label = entry.label }
				end
			end
		end
	end
	local spare, used = spare_points(b)
	local facts = build_facts(b, {
		ok = true, goals = goals, spare_points = spare, used_points = used,
		level = b.characterLevel, edits = edit_state(),
		-- For the window to say beside "count it": where it stands now.
		life_back = life_back(calcBase),
		-- The Rage that stands on where the build gave none (nil: none
		-- had to be assumed).
		rage_assumed = full_rage.on and tonumber(calcBase.Rage) or nil,
	})
	if req.dry then
		if not full_rage.on then
			-- What's lost at full Rage, for the window's sum, though the
			-- rest of these facts are the build's as it is set.
			full_rage.during(b, function()
				local _, out = b.calcsTab:GetMiscCalculator()
				facts.life_back, facts.rage_assumed = life_back(out), tonumber(out.Rage) or nil
			end)
		end
		-- The passives that can be asked for (always had).
		local list = setmetatable({}, { __jsontype = "array" })
		for id, node in pairs(b.spec.nodes) do
			if PASSIVE_KINDS[node.type] and not node.ascendancyName and not node.isAttribute
				and not is_quest_reward(node) and node.dn and node.dn ~= "" then
				local stats = setmetatable({}, { __jsontype = "array" })
				for _, line in ipairs(node.sd or {}) do stats[#stats + 1] = line end
				list[#list + 1] = {
					id = tonumber(id) or id, name = node.dn, kind = node.type,
					alloc = node.alloc and true or false, stats = stats,
				}
			end
		end
		table.sort(list, function(x, y)
			if x.name ~= y.name then return x.name < y.name end
			return x.id < y.id
		end)
		facts.passives = list
		return facts
	end

	-- Both weapon sets at once (Ches, 2026-12-19: "set one for mapping,
	-- set two for single target"). Weapon set 1 keeps the goal and main
	-- skill asked for; `weapon_sets` names set 2's skill ({group, active}),
	-- its goal, and how much set 1 counts (`weight`, 0 to 1; set 2 gets
	-- the rest). Every try is then worked out twice, once per set, by
	-- PoB's own calculator: its initEnv takes `weaponSet` and
	-- `mainSocketGroup` in the override, so set 2's weapons, its main
	-- skill and the passives marked for it (PoB's node.allocMode, which
	-- turns a passive's mods into "Condition: WeaponSet2") come in as the
	-- game has them, with nothing put in the build.
	-- Why two calculations and not PoB's FullDPS over both: FullDPS adds
	-- up skills of the set in use only, and a sum would let one set's
	-- big numbers drown the other's; each set is scored against its own
	-- start instead (see `score`), so a 20% gain counts the same in
	-- either.
	-- Weapon sets' state and helpers live in this one table: a Lua
	-- function holds at most 200 locals, and optimize() was near that already.
	local W = {}
	W.dual = type(req.weapon_sets) == "table" and req.weapon_sets or nil
	W.groups_all = b.skillsTab.socketGroupList or {}
	W.g1 = main_of(b).group
	-- (W.g2, W.group2, W.active2, W.minion2, W.base_stat2, W.skill2_name: kept in W)
	-- Set 2's group was turned off for set 2 in the build (its Skills tab
	-- "II" box): the search works it out in set 2 all the same (the
	-- override names the group), and adds the edit that turns it on.
	W.group2_off = false
	if W.dual then
		local want2 = type(W.dual.main) == "table" and W.dual.main or {}
		W.g2 = tonumber(want2.group) or 0
		W.group2 = W.groups_all[W.g2]
		if not W.group2 then
			error("the build has no skill group " .. tostring(want2.group) .. " for weapon set 2", 0)
		end
		local group1 = W.groups_all[W.g1]
		-- Set 1's goal is told by set 1's skill: a skill locked to
		-- another set (a Duelist's Cyclone kept for set 2) has nothing in
		-- set 1 to tell it by. Said plainly, with what to pick instead:
		-- the window's first skill is the build's main one, which may be
		-- just that skill.
		if group1 and group1.set1 == false then
			error((main_skill_name(b) or "The main skill") .. " is used in weapon set "
				.. group_weapon_set(group1, 1) .. " only (its group is off for set 1 in the Skills tab):"
				.. " pick a weapon set 1 skill above, and it as weapon set 2's", 0)
		end
		-- One group, one main skill in it: PoB keeps a group's pick in
		-- the group, so the same group in both sets uses the same skill.
		W.active2 = W.g2 == W.g1 and (tonumber(group1 and group1.mainActiveSkill) or 1) or (tonumber(want2.active) or 1)
		W.group2_off = W.group2.set2 == false
		-- PoB's main view worked out in set 2 with that skill, once: which
		-- damage number tells set 2 (headline reads PoB's main skill: an
		-- attack's per-second DPS, a minion's), and the skill's name. Put
		-- back right after, whatever happens: the helper keeps the build
		-- loaded between requests.
		local itemSet = b.itemsTab.activeItemSet
		local was = {
			set2 = W.group2.set2, active = W.group2.mainActiveSkill,
			weapon_set = itemSet.weaponSet, main = b.mainSocketGroup,
		}
		local ok_probe, err_probe = pcall(function()
			W.group2.set2 = true
			W.group2.mainActiveSkill = W.active2
			itemSet.weaponSet = 2
			b.mainSocketGroup = W.g2
			b.buildFlag = true
			runCallback("OnFrame")
			W.minion2 = is_minion(b)
			W.base_stat2 = headline(b.calcsTab.mainOutput, W.minion2, b)
			W.skill2_name = main_skill_name(b)
		end)
		W.group2.set2, W.group2.mainActiveSkill = was.set2, was.active
		itemSet.weaponSet, b.mainSocketGroup = was.weapon_set, was.main
		b.buildFlag = true
		runCallback("OnFrame")
		if not ok_probe then error(err_probe, 0) end
		-- A fresh calculator on the build as it was (the old one's cached
		-- base pass was made before the probe; same build, but no reason
		-- to lean on that).
		calcFunc, calcBase = b.calcsTab:GetMiscCalculator()
		-- Set 1's start, worked out as set 1 whatever set the build's item
		-- set has in use (the search always tells set 1 by set 1).
		local ok1, out1 = pcall(calcFunc, { weaponSet = 1 }, base_stat == "FullDPS")
		if ok1 and type(out1) == "table" then calcBase = out1 end
	end

	local goal = tostring(req.goal or "damage")
	local entry = power_of[goal]
	-- The skill rotation's DPS: each step's skill worked out as the
	-- rotation op does (the app sends what to ask), the app playing it out.
	local rot_steps = goal == "rotation" and req.rotation_steps or nil
	if goal == "rotation" and (type(rot_steps) ~= "table" or #rot_steps == 0) then
		error("no skill rotation is kept for this build", 0)
	end
	-- Each calculation's rotation DPS (outputs of changes the guards allow).
	-- A side table, not a field in the output: PoB's comparison lines go
	-- through every output field, and weak keys let old outputs go.
	local rot_of = setmetatable({}, { __mode = "k" })
	if goal ~= "damage" and goal ~= "defence" and goal ~= "both" and goal ~= "rotation" and not entry then
		error("Path of Building shows no " .. goal .. " for this build", 0)
	end
	if (goal == "damage" or goal == "both") and not base_stat then
		error("Path of Building shows no damage for this skill", 0)
	end
	local function dps_of(output)
		local out = minion and output.Minion or output
		return out and base_stat and tonumber(stat_value(out, base_stat)) or 0
	end
	local function ehp_of(output)
		return tonumber(output.TotalEHP) or ((tonumber(output.Life) or 0) + (tonumber(output.EnergyShield) or 0))
	end
	local dps0, ehp0 = dps_of(calcBase), ehp_of(calcBase)
	-- The goal's own value; the score adds a tie-break (below).
	local function raw(output)
		if entry then
			local ok, v = pcall(data.powerStatList.GetFromOutput, output, entry)
			if ok and type(v) == "number" and v == v and v ~= math.huge then return v end
			return 0
		end
		return nil
	end
	-- Set 1's score (the only one, with one weapon set): see `score`
	-- below for both.
	function W.score_one(output)
		if goal == "damage" then return dps_of(output) end
		if goal == "rotation" then
			local v = rot_of[output]
			if not v then return -math.huge end
			if dps0 > 0 then v = v + 1e-6 * dps_of(output) / dps0 end
			return v
		end
		if goal == "defence" then return ehp_of(output) end
		if goal == "both" then
			local s = 0
			if dps0 > 0 then s = s + dps_of(output) / dps0 end
			if ehp0 > 0 then s = s + ehp_of(output) / ehp0 end
			return s
		end
		local ok, v = pcall(data.powerStatList.GetFromOutput, output, entry)
		if ok and type(v) == "number" and v == v and v ~= math.huge then
			-- Damage breaks ties, by a hair: a stat that is nothing yet
			-- (poison before any chance to poison) has a way to grow.
			if dps0 > 0 then v = v + 1e-6 * dps_of(output) / dps0 end
			return v
		end
		return -math.huge
	end
	-- What mustn't get worse.
	local keep = tonumber(req.keep) or 0
	local keep_resists = req.keep_resists ~= false
	local function short(output, attr)
		return math.max(0, (tonumber(output["Req" .. attr]) or 0) - (tonumber(output[attr]) or 0))
	end
	-- What the weapons of the weapon set not worked out need, by attribute.
	-- PoB counts the requirements of the set in use only, so a search of
	-- one set could give up the dexterity the other set's weapon needs
	-- (Ches throws his traps from set 2) with nothing said. By output, as
	-- a try may put another weapon there (calc notes it). Not with both
	-- sets searched: each is then worked out, and held to its own needs.
	W.other_needs = setmetatable({}, { __mode = "k" })
	function W.note_other_needs(output, override)
		if W.dual then return end
		local needs = {}
		for _, slot in ipairs(b.itemsTab.orderedSlots or {}) do
			local name = slot.slotName
			if slot.weaponSet and not slot.parentSlot and not slot.inactive then
				local item = b.itemsTab.items[slot.selItemId or 0]
				if override and override.repSlotName == name then item = override.repItem end
				local r = item and item.requirements
				local counted = false
				for _, a in ipairs(OPT_ATTRS) do
					counted = counted or output[a .. "RequirementsOn" .. name] ~= nil
				end
				if r and not counted then
					local mult = tonumber(output.GlobalWeaponAttributeRequirements) or 1
					for _, a in ipairs(OPT_ATTRS) do
						local need = math.floor((tonumber(r[a:lower() .. "Mod"]) or 0) * mult)
						needs[a] = math.max(needs[a] or 0, need)
					end
				end
			end
		end
		W.other_needs[output] = needs
	end
	-- How short of those it is. Kept apart from `short`, and only ever kept
	-- from growing, never made up for (W.meet): it's measured against this
	-- set's attributes, and the other set's weapon or passives may give
	-- some of their own.
	local function other_short(output, attr)
		local needs = W.other_needs[output]
		return math.max(0, (needs and needs[attr] or 0) - (tonumber(output[attr]) or 0))
	end
	local keep_speed = req.keep_speed ~= false
	-- Mana while attacking nonstop: what comes back each second (regen,
	-- leech, on hit) less what the skill costs; and how long the pool
	-- lasts when that's short (nil: it keeps up).
	local keep_mana = req.keep_mana ~= false
	local function mana_net(output)
		local regen = tonumber(output.NetManaRegen) or tonumber(output.ManaRegenRecovery) or 0
		return regen + (tonumber(output.ManaLeechGainRate) or 0) - (tonumber(output.ManaPerSecondCost) or 0)
	end
	local function mana_seconds(output)
		local net = mana_net(output)
		if net >= 0 then return nil end
		return math.max(0, tonumber(output.ManaUnreserved) or tonumber(output.Mana) or 0) / -net
	end
	-- How easily enemy hits stun: PoB's chance for an average hit of the
	-- build's configured enemy (what gets through armour and resistances
	-- against the stun threshold, less the chance to avoid stuns). A stun
	-- stops whatever is being done, and EHP leaves it out: a friend of
	-- Ches's was stunned out of every Cyclone after a plan sold his armour,
	-- life and threshold for damage (2026-12-24).
	-- Not SelfStunChance itself: PoB calls anything under 15% nothing and
	-- caps it at 100%, so with a weak or a strong enemy set nearly any
	-- loss would look like none. Nor the threshold alone: half the armour
	-- stuns as surely as half the threshold. Evasion is left out, as PoB
	-- leaves it out (a hit evaded can't stun).
	-- Nil: this PoB doesn't say.
	W.keep_stuns = req.keep_stuns ~= false
	function W.stun_load(output)
		local threshold = tonumber(output.StunThreshold)
		local hit = tonumber(output.totalTakenHit)
		if not threshold or not hit then return nil end
		-- Physical counts a quarter more, as in PoB's own sum (CalcDefence).
		hit = hit + 0.25 * (tonumber(output.PhysicalTakenHit) or 0)
		local avoid = math.min(100, tonumber(output.StunAvoidChance) or 0)
		return data.misc.StunBaseMult * hit / math.max(1, threshold) * (1 - avoid / 100)
	end
	-- The guards, against `base` (where that weapon set started): each
	-- weapon set has its own start (set 2's weapons give their own
	-- resistances, attributes, speed), and you'll wear either, so each
	-- must hold against its own. `goal_of` is the set's goal (what `keep`
	-- guards depends on it), `dps_fn` its damage.
	-- How much more Spirit the skills reserve than there is. PoB shows it as
	-- negative Spirit left and counts every skill all the same; the game
	-- turns one off. So an amulet with Spirit, a passive cutting what
	-- Heralds reserve, or a support that makes a minion cost more was
	-- swapped as if it gave or took nothing (audit, 2026-12-26).
	function W.spirit_short(output)
		return math.max(0, -(tonumber(output.SpiritUnreserved) or 0))
	end
	function W.guard_for(base, goal_of, dps_fn)
	-- (A build may start short of it, as PoB sees it: never by more.)
	local spirit0 = W.spirit_short(base)
	local dps0, ehp0 = dps_fn(base), ehp_of(base)
	local mana_net0, mana_seconds0 = mana_net(base), mana_seconds(base)
	local speed0 = tonumber(base.EffectiveMovementSpeedMod)
	-- The most it may come to: 1% over the start, for rounding (PoB rounds
	-- life and armour). Immune at the start is 0, so it must stay immune.
	local stun0 = W.keep_stuns and W.stun_load(base) or nil
	if stun0 then stun0 = stun0 * 1.01 end
	local short0, resist0, other0 = {}, {}, {}
	for _, a in ipairs(OPT_ATTRS) do short0[a], other0[a] = short(base, a), other_short(base, a) end
	for _, r in ipairs(OPT_RESISTS) do resist0[r] = tonumber(base[r]) or 0 end
	local function allowed(output)
		for _, a in ipairs(OPT_ATTRS) do
			if short(output, a) > short0[a] + 1e-9 then return false, "attributes" end
			if other_short(output, a) > other0[a] + 1e-9 then return false, "attributes" end
		end
		if W.spirit_short(output) > spirit0 + 1e-9 then return false, "Spirit" end
		if keep_resists then
			for _, r in ipairs(OPT_RESISTS) do
				if (tonumber(output[r]) or 0) < resist0[r] - 0.5 then return false, "resistances" end
			end
		end
		if keep_speed and speed0 and (tonumber(output.EffectiveMovementSpeedMod) or speed0) < speed0 - 1e-6 then
			return false, "movement speed"
		end
		if keep_mana then
			-- Kept up: it must still keep up. Short: the pool may not run
			-- dry sooner.
			local secs = mana_seconds(output)
			if mana_seconds0 == nil then
				if secs ~= nil then return false, "mana" end
			elseif secs ~= nil and secs < mana_seconds0 - 0.05 then
				return false, "mana"
			end
		end
		if stun0 and (W.stun_load(output) or 0) > stun0 + 1e-9 then return false, "stun protection" end
		if keep > 0 then
			if goal_of == "defence" then
				if dps0 > 0 and dps_fn(output) < dps0 * keep then return false, "damage" end
			elseif goal_of ~= "both" then
				if ehp0 > 0 and ehp_of(output) < ehp0 * keep then return false, "defence" end
			end
		end
		return true
	end
	-- How far a build is from what mustn't get worse (0: nowhere). A rare
	-- is built from a blank base, which at first loses whatever the worn
	-- item gave (resistances above all), so `allowed` would refuse every
	-- partial rare; this measures how far off it is instead, so the
	-- greedy fill can close that gap first and then go after the goal.
	local function shortfall(output)
		local v = 0
		for _, a in ipairs(OPT_ATTRS) do
			v = v + math.max(0, short(output, a) - short0[a], other_short(output, a) - other0[a])
		end
		v = v + math.max(0, W.spirit_short(output) - spirit0)
		if keep_resists then
			for _, r in ipairs(OPT_RESISTS) do v = v + math.max(0, resist0[r] - 0.5 - (tonumber(output[r]) or 0)) end
		end
		if keep_speed and speed0 then
			v = v + 100 * math.max(0, speed0 - 1e-6 - (tonumber(output.EffectiveMovementSpeedMod) or speed0))
		end
		if keep_mana then
			local secs = mana_seconds(output)
			if mana_seconds0 == nil then
				if secs ~= nil then v = v + 1 + -mana_net(output) end
			elseif secs ~= nil then
				v = v + math.max(0, mana_seconds0 - 0.05 - secs)
			end
		end
		-- In percent over the limit, as a resistance is in points. Immune
		-- at the start has no share to take: its chance itself, and 1.
		if stun0 then
			local over = math.max(0, (W.stun_load(output) or 0) - stun0)
			if over > 1e-9 then v = v + (stun0 > 0 and 100 * over / stun0 or 1 + over) end
		end
		if keep > 0 then
			if goal_of == "defence" then
				if dps0 > 0 then v = v + 100 * math.max(0, keep - dps_fn(output) / dps0) end
			elseif goal_of ~= "both" and ehp0 > 0 then
				v = v + 100 * math.max(0, keep - ehp_of(output) / ehp0)
			end
		end
		return v
	end
	-- How far a build is from each guard, one number each in units of
	-- about "a little" (0 or more: kept), always in the same order, the
	-- attributes first. The deeper passive search adds up what each
	-- passive does to these, to guess whether a tree of many changes
	-- would still pass before PoB works it out (tree_search.lua).
	local function slacks(output)
		local v = {}
		for _, a in ipairs(OPT_ATTRS) do
			local needs = W.other_needs[output]
			v[#v + 1] = ((tonumber(output[a]) or 0) - math.max((tonumber(output["Req" .. a]) or 0) - short0[a],
				(needs and needs[a] or 0) - other0[a])) / 10
		end
		for _, r in ipairs(OPT_RESISTS) do
			v[#v + 1] = keep_resists and ((tonumber(output[r]) or 0) - resist0[r] + 0.5) / 5 or 0
		end
		v[#v + 1] = keep_speed and speed0
			and ((tonumber(output.EffectiveMovementSpeedMod) or speed0) - speed0) * 50 or 0
		local secs = keep_mana and mana_seconds(output)
		v[#v + 1] = secs and mana_seconds0 and (secs - mana_seconds0 + 0.05) or (secs and -1) or 0
		-- Always one number, kept or not: set 2's are found by the count.
		local stun = stun0 and W.stun_load(output)
		v[#v + 1] = stun and (stun0 > 0 and (stun0 - stun) / stun0 * 20 or -stun) or 0
		local held = 0
		if keep > 0 and goal_of == "defence" and dps0 > 0 then
			held = (dps_fn(output) / dps0 - keep) * 50
		elseif keep > 0 and goal_of ~= "defence" and goal_of ~= "both" and ehp0 > 0 then
			held = (ehp_of(output) / ehp0 - keep) * 50
		end
		v[#v + 1] = held
		v[#v + 1] = ((tonumber(output.SpiritUnreserved) or 0) + spirit0) / 10
		return v
	end
	-- What the search has met stays met: an attribute `output` has enough
	-- of may not fall short again. Only what's met in full is held, as in
	-- W.meet: being 25 short rather than 74 turns nothing back on in the
	-- game, and holding that much refused the long search every pair of
	-- uniques that gave a little less of it than the one it had put on.
	local function tighten(output)
		for _, a in ipairs(OPT_ATTRS) do
			if short(output, a) <= 1e-9 then short0[a] = 0 end
			if other_short(output, a) <= 1e-9 then other0[a] = 0 end
		end
		spirit0 = math.min(spirit0, W.spirit_short(output))
	end
	return allowed, shortfall, slacks, tighten
	end
	W.note_other_needs(calcBase)
	W.allowed_one, W.shortfall_one, W.slacks_one, W.tighten_one = W.guard_for(calcBase, goal, dps_of)
	-- Set 2's guards: set below, once set 2's start is known.
	W.allowed_two, W.shortfall_two = nil, nil
	-- Weapon set 2's calculation of each output set 1's is (see `calc`).
	-- A side table like rot_of: weak keys, so old outputs go.
	W.pair_of = setmetatable({}, { __mode = "k" })

	-- Weapon set 2's goal: damage (its skill's own number, as headline
	-- picked it in the probe above) or one of PoB's power stats. Not the
	-- rotation: a rotation is kept per build for its main skill, set 1's.
	W.goal2 = W.dual and tostring(W.dual.goal or "damage") or nil
	W.entry2 = nil
	if W.dual then
		if W.goal2 ~= "damage" then
			for _, e in ipairs(data.powerStatList) do
				if e.stat == W.goal2 and not e.combinedOffDef then W.entry2 = e break end
			end
			if not W.entry2 then error("Path of Building has no " .. W.goal2 .. " to search weapon set 2 for", 0) end
		elseif not W.base_stat2 then
			error("Path of Building shows no damage for weapon set 2's skill"
				.. (W.skill2_name and (" (" .. W.skill2_name .. ")") or ""), 0)
		end
	end
	W.useFull2 = W.base_stat2 == "FullDPS"
	function W.dps2_of(output)
		local out = W.minion2 and output.Minion or output
		return out and W.base_stat2 and tonumber(stat_value(out, W.base_stat2)) or 0
	end
	-- Set 2's goal value as is (score_two adds the tie-break).
	function W.raw_two(output)
		if W.entry2 then
			local ok, v = pcall(data.powerStatList.GetFromOutput, output, W.entry2)
			if ok and type(v) == "number" and v == v and v ~= math.huge then return v end
			return 0
		end
		return W.dps2_of(output)
	end
	W.dps2_0 = 0
	function W.score_two(output)
		if not W.entry2 then return W.dps2_of(output) end
		local ok, v = pcall(data.powerStatList.GetFromOutput, output, W.entry2)
		if ok and type(v) == "number" and v == v and v ~= math.huge then
			-- As for set 1: damage breaks ties, so a stat that's nothing
			-- yet has a way to grow.
			if W.dps2_0 > 0 then v = v + 1e-6 * W.dps2_of(output) / W.dps2_0 end
			return v
		end
		return -math.huge
	end
	-- A try worked out as weapon set 2: set 2's weapons and passives, its
	-- skill the main one. The skill picked in its group is set for the
	-- calculation only (PoB's initEnv reads the group's mainActiveSkill),
	-- and the group's gem display list put back, as calc does for set 1's.
	function W.calc_two(override)
		local o = {}
		for k, v in pairs(override or {}) do o[k] = v end
		o.weaponSet, o.mainSocketGroup = 2, W.g2
		local was, display = W.group2.mainActiveSkill, W.group2.displayGemList
		W.group2.mainActiveSkill = W.active2
		local ok, output = pcall(calcFunc, o, W.useFull2)
		W.group2.mainActiveSkill, W.group2.displayGemList = was, display
		if ok and type(output) == "table" then return output end
		return nil
	end
	W.base2 = nil
	-- Said in the answer's notes (set below, once the notes exist).
	W.set2_empty = false
	if W.dual then
		W.base2 = W.calc_two(nil)
		if not W.base2 then error("Path of Building couldn't work out weapon set 2", 0) end
		W.dps2_0 = W.dps2_of(W.base2)
		-- Set 2 deals nothing as it stands: most likely no weapon there
		-- (Ches's Poison Shadow has none in set 2; the PC run scored half
		-- of every change on a set that could only ever be 0). Only a
		-- weapon can change that, so without uniques or rares to try
		-- the search would be set 1's at half weight: refused, saying
		-- why. With them, it goes on and says so.
		if W.dps2_0 <= 0 and W.raw_two(W.base2) <= 0 then
			local weapon = b.itemsTab.items[(b.itemsTab.slots["Weapon 1 Swap"] or {}).selItemId or 0]
			if not (req.items or req.rares) then
				error("Weapon set 2 deals no damage as it stands"
					.. (weapon and "" or " (it has no weapon)")
					.. ": tick Uniques or Rares so the search can find it one, or put one in it in the Items window", 0)
			end
			W.set2_empty = not weapon
		end
		W.pair_of[calcBase] = W.base2
		W.allowed_two, W.shortfall_two, W.slacks_two, W.tighten_two = W.guard_for(W.base2, W.goal2, W.dps2_of)
	end
	local function allowed(output)
		local ok, why = W.allowed_one(output)
		if not ok then return false, why end
		if W.dual then
			local o2 = W.pair_of[output]
			if not o2 then return false, "weapon set 2" end
			ok, why = W.allowed_two(o2)
			if not ok then return false, why .. " (weapon set 2)" end
		end
		return true
	end

	-- The long search (Ches, 2026-12-19: "I could leave it running for
	-- days ... there might be some secret combination out there"): `long`
	-- in the request turns it on. The greedy search below runs first, as
	-- ever (its answer is the long search's "seed"); long_search (after
	-- the phases) then tries combinations of uniques around it for as
	-- long as the app lets it. See long_search for the stages.
	-- `long_hook` is set by the long search: time_up calls it, and it
	-- reports where the search stands to the app (which keeps it on disk,
	-- for a resume) and asks whether to go on (the app holds its answer
	-- while the game is in front: a pause). Stopping is the app's answer,
	-- not optimize.stop: that file is the optimizer window's Stop, and
	-- pressing it must not end a long search the user left running.
	local long_req = type(req.long) == "table" and req.long or nil
	local long_hook = nil
	-- The long search's rares come from where its set-up says, as the
	-- optimizer's do. It once crafted them always (Ches, 2026-12-19: the
	-- ideal rare for each combination); on 2026-12-20 he found those
	-- ideal rares carried every build so no unique pairing could win, and
	-- asked for buying within each slot's budget as an option. The trade
	-- site's limits are kept by the app's limiter (one for every worker)
	-- and by searching each slot once a run (listings_for), a held-back
	-- slot again a minute later.
	-- It runs until nothing gains, its time (if given) is up, or the app
	-- asks it to stop (a file in our folder), the best so far kept.
	local seconds = tonumber(req.seconds) or 0
	local started = os.clock()
	local out_of_time, stopped = false, false
	local stop_file = SANDBOX .. "/optimize.stop"
	-- Skip: Ches (2026-12-19) wanted to cut short the kind of change being
	-- tried (the passives' long climb, say) and go on to the next, not
	-- stop the whole search. The app writes the phases to skip into this
	-- file, one name per line ("passives"), the phase it saw running when
	-- Skip was pressed. Named, not a bare "skip now", so a press that
	-- lands just as the search moves on can't skip the phase after the
	-- one Ches meant: a name already past is skipped next round instead.
	-- A skipped phase stays skipped for the rest of this search (the
	-- next round would otherwise start the same long climb again, and
	-- he'd have to press Skip every round). The file is only read, never
	-- removed here (the helper may write only its own folder, and the
	-- app clears it when a search starts and ends, like the stop file).
	local skip_file = SANDBOX .. "/optimize.skip"
	-- (Named skipped_phases: the slot picker's `skipped`, further down,
	-- is a table of slots, and a shared name had the rounds' loop reading
	-- that one instead.)
	local skipped_phases, skipped_list = {}, {}
	-- Focus: Ches (2026-12-24) asked for "a button for each step ... have
	-- it all only passives for a while, if it never finishes, you could
	-- press equipment for a while, and then switch back". The kinds of
	-- change are many; the buttons are few, so each stands for the phases
	-- a player would call by one word (the app's steps.rs has the same
	-- names). While one is on (W.focus), only its phases run; once a round
	-- of them gains nothing it's over, and the search goes on with every
	-- kind, as if none had been pressed ("Auto").
	W.FOCUS = {
		passives = { passives = true },
		gear = { uniques = true, rares = true, jewels = true, flasks = true },
		gems = { gems = true },
		runes = { anoints = true, socketables = true },
	}
	-- The file the app writes the focus into, for the window's own search
	-- (a long search is started again for its focus: see long_req.focus).
	-- "passives 1766595600000": the kind (or "auto") and the time pressed,
	-- so pressing a kind again after it was over is seen as a new press.
	W.focus_file = SANDBOX .. "/optimize.focus"
	function W.look_at_focus()
		local f = raw_open(W.focus_file, "rb")
		if not f then return end
		local text = f:read("*a") or ""
		f:close()
		if text == W.focus_text then return end
		W.focus_text = text
		local name = text:match("^%a+")
		W.focus = W.FOCUS[name] and name or nil
		W.focus_over = nil
		-- What it had gained by when it was pressed isn't its doing.
		W.focus_from, W.focus_seconds = nil, nil
		-- The round going on is cut short: that it gained nothing says
		-- nothing then.
		W.refocused = true
	end
	local phase = nil
	local looked = started
	-- (Sooner when a test asks for quicker ticks: a small build's whole
	-- seed can take less than half a second, and no tick fell in it.)
	local look_every = math.min(0.5, tonumber(long_req and long_req.tick_seconds) or 0.5)
	-- Stopped or out of time: the whole search ends (the rounds' loop
	-- looks at this alone, so a skipped last phase doesn't end it).
	local function halted()
		if out_of_time or stopped then return true end
		local now = os.clock()
		if seconds > 0 and now - started > seconds then out_of_time = true end
		if now - looked > look_every then
			looked = now
			if long_req then
				-- The long search's own stop (the app's answer to a tick);
				-- the window's stop and skip files are its own search's.
				if long_hook and long_hook(now) then stopped = true end
			else
				local f = raw_open(stop_file, "rb")
				if f then f:close() stopped = true end
				local k = raw_open(skip_file, "rb")
				if k then
					local text = k:read("*a") or ""
					k:close()
					for name in text:gmatch("[%w_]+") do
						if not skipped_phases[name] then
							skipped_phases[name] = true
							skipped_list[#skipped_list + 1] = name
						end
					end
				end
				W.look_at_focus()
			end
		end
		return out_of_time or stopped
	end
	-- What every phase's own loops ask: stop trying now. True as well
	-- when the phase running was skipped, so it returns with what it has
	-- (each phase keeps only moves that already gained, so whatever it
	-- found before the skip stays in the build).
	local function time_up()
		if halted() then return true end
		return phase ~= nil and not W.runs(phase)
	end
	-- Whether a phase is to run now: with a focus on, its phases and no
	-- others, one skipped before too (pressing Passives after "Skip
	-- passives" asks for them again); else whatever wasn't skipped.
	function W.runs(name)
		if W.focus then return W.FOCUS[W.focus][name] == true end
		return skipped_phases[name] ~= true
	end
	local tried = 0
	local at = main_of(b)
	local group = (b.skillsTab.socketGroupList or {})[at.group]
	local useFull = base_stat == "FullDPS"
	-- The rotation's DPS with a change (`override`, as for calcFunc, or
	-- made in the build already): each step's skill made the main one for
	-- a calculation under each of its settings, the numbers sent to the
	-- app, which plays the rotation out and answers its DPS. A step whose
	-- skill a change took away (Cloud of Vipers when its support goes)
	-- deals nothing.
	-- Why this way:
	-- * calcFunc (PoB's misc calculator) works out the main skill only,
	--   so each step needs its own calculation with that step's group as
	--   the main one: PoB's initEnv takes `mainSocketGroup` in the override
	--   for exactly that, and the try's own override (a unique in a slot,
	--   passives) goes in the same table, so nothing is put in the build.
	-- * The playing out (poison limit, Necrotic, cooldowns) lives only in
	--   pricer-core's rotation.rs; doing it again here in Lua would be a
	--   second copy to keep in step. So the numbers go to the app on
	--   stdout and its answer comes back on stdin, the same pipe the
	--   request came on (the app waits for these lines while it reads the
	--   search's progress).
	-- * Which settings each step is used under was settled by the app
	--   once, on the build as it is (`rotation_steps`), not asked again
	--   round by round for each try: that would multiply the calculations,
	--   and one change rarely moves when a condition is on.
	-- * The skill each step expects is noted now, from PoB's display list:
	--   in CALCULATOR mode PoB doesn't refresh that list, so after a try
	--   took a skill away (its granting support replaced) the step would
	--   quietly work out the group's first skill instead. The name check
	--   below catches that and counts the step as dealing nothing.
	local rotation_dps = rot_steps and full_rage.without(b, make_rotation_dps(b, rot_steps))
	-- The weapon sets the goal's skills are used in: the main skill's
	-- (PoB works the main skill out in its group's set, so a skill locked
	-- to weapon set 2 is told by set 2's weapons and passives), and each
	-- rotation step's. With both sets searched, set 1's goal is set 1's,
	-- but a rotation step locked to set 2 is still used in set 2 (see
	-- make_rotation_dps). Which weapon slots count (W.in_play) and whether
	-- a set 2 passive can move the rotation (calc's `only`) go by these.
	W.sets_used = {}
	if W.dual then
		W.sets_used[1] = true
	else
		W.sets_used[b.skillsTab:GetSocketGroupWeaponSet(group)] = true
	end
	for _, step in ipairs(rot_steps or {}) do
		local grp = (b.skillsTab.socketGroupList or {})[tonumber(step.group) or 0]
		if grp then
			local set = W.dual and group_weapon_set(grp, 1) or b.skillsTab:GetSocketGroupWeaponSet(grp)
			W.sets_used[set] = true
		end
	end
	-- Where the search stands: its output (set 1's, with set 2's in
	-- pair_of when both are searched) and score (set below).
	local current
	-- A try worked out: set 1's output, set 2's beside it in pair_of.
	-- `only` (1 or 2), for a passive marked for one weapon set: the other
	-- set can't see it (its mods are "Condition: WeaponSet<n>"), so that
	-- set's calculation is the current one's, not done again. It halves
	-- the cost of trying every passive as each set's.
	function W.shallow_copy(t)
		local c = {}
		for k, v in pairs(t) do c[k] = v end
		return c
	end
	local function calc(override, only)
		-- What the build shows of each group's gems, which a calculation
		-- fills in with the try's.
		local display = {}
		for n, g in ipairs(W.gem_groups or {}) do display[n] = g.group.displayGemList end
		tried = tried + 1
		local o1 = override
		if W.dual then
			o1 = {}
			for k, v in pairs(override or {}) do o1[k] = v end
			o1.weaponSet = 1
		end
		local ok, output
		-- As it could be worn (W.wear_as): what the change takes out of the
		-- hands or switches off is out for the calculation too.
		local put_back = W.wear_as(override)
		if not put_back then return nil end
		if W.dual and only == 2 then
			-- A fresh table, not `current` itself: pair_of and rot_of are
			-- keyed by output, and this one pairs with a new set 2.
			ok, output = true, W.shallow_copy(current)
			rot_of[output] = rot_of[current]
		else
			ok, output = pcall(calcFunc, o1, useFull)
		end
		if ok and type(output) == "table" then W.note_other_needs(output, override) end
		if ok and type(output) == "table" and W.dual then
			local o2
			if only == 1 then
				o2 = W.pair_of[current]
			else
				tried = tried + 1
				o2 = W.calc_two(override)
			end
			if o2 then W.pair_of[output] = o2 else ok = false end
		end
		-- Only tries the guards allow get the rotation worked out: each is
		-- a calculation per step and setting (10 or more for a real
		-- rotation), and one the guards refuse is never taken anyway.
		-- (W.unguarded: the deeper passive search asks what one passive is
		-- worth whether or not it alone breaks a guard; another passive
		-- may make up for it.)
		-- It's done here, inside calc, because the gem search puts its
		-- gem back right after calling calc: later would see the old gem.
		-- A passive for weapon set 2 alone can't move set 1's numbers, but
		-- it does move a rotation step locked to set 2: then the rotation
		-- is worked out again for it.
		if ok and type(output) == "table" and rot_steps
			and not (W.dual and only == 2 and not W.sets_used[2]) and (W.unguarded or allowed(output)) then
			local ok_rot, dps, answers = pcall(rotation_dps, o1, W.reuse)
			if ok_rot then rot_of[output], W.rot_answers = dps, answers end
		end
		put_back()
		for n, g in ipairs(W.gem_groups or {}) do g.group.displayGemList = display[n] end
		if ok and type(output) == "table" then return output end
		return nil
	end
	if rot_steps then rot_of[calcBase] = rotation_dps(W.dual and { weaponSet = 1 } or nil) end
	-- With both weapon sets, each set's score is taken against its own
	-- start and the two added by their weights: a 20% gain counts the
	-- same in either set, whatever its numbers (a mapping skill's DPS and
	-- a boss skill's poison can be worlds apart). A goal that starts at
	-- nothing (poison with no chance to poison yet) is taken against the
	-- set's damage instead, so it still counts for something.
	W.w1, W.norm1, W.norm2 = 1, 1, 1
	if W.dual then
		W.w1 = math.max(0, math.min(1, tonumber(W.dual.weight) or 0.5))
		local v1 = raw(calcBase) or W.score_one(calcBase)
		W.norm1 = (v1 and v1 > 0 and v1) or (dps0 > 0 and dps0) or 1
		local v2 = W.raw_two(W.base2)
		-- Set 2 at nothing, not even damage (no weapon in set 2: Ches's
		-- build, tried on his PC 2026-12-19): taken against set 1's
		-- start, so a weapon found for it counts as much as the same
		-- number in set 1, not as raw DPS that would drown set 1.
		W.norm2 = (v2 > 0 and v2) or (W.dps2_0 > 0 and W.dps2_0) or W.norm1
	end
	-- The goal's side of a try, before EHP is weighed in: the goal's value,
	-- or with both weapon sets the two sets' gains added.
	function W.goal_side(output)
		local s1 = W.score_one(output)
		if not W.dual then return s1 end
		local o2 = W.pair_of[output]
		if not o2 then return -math.huge end
		return W.w1 * s1 / W.norm1 + (1 - W.w1) * W.score_two(o2) / W.norm2
	end
	-- EHP against the build's at the start (1: the same). With both weapon
	-- sets, each set's own, by the sets' weights: you're hit in either (a
	-- shield in set 2 protects only there). Capped: PoB says math.huge for
	-- an EHP nothing gets through, and an infinite score would end the
	-- search at the first such change.
	-- The seconds of a fight whose life back counts as EHP (life_back,
	-- above; nil: it isn't counted). It only makes sense where EHP is
	-- weighed at all, so it goes with the slider.
	W.recovery = req.balance and tonumber(req.recovery) or nil
	if W.recovery and W.recovery <= 0 then W.recovery = nil end
	-- `with`: the life back in it, as the score has it. Without, EHP alone,
	-- as every row and headline names it.
	function W.ehp_side(output, with)
		local function ratio(out, base)
			local of = ehp_of
			if with and W.recovery then
				of = function(o) return ehp_with_recovery(o, W.recovery) end
			end
			local e0 = of(base)
			return e0 > 0 and math.min(of(out) / e0, 1e6) or 1
		end
		local e = ratio(output, calcBase)
		local o2 = W.dual and W.pair_of[output]
		if o2 then e = W.w1 * e + (1 - W.w1) * ratio(o2, W.base2) end
		return e
	end
	-- The DPS to EHP slider (req.balance, Ches 2026-12-24: "all the way
	-- right for full DPS and all the way left for full EHP"): the goal's
	-- share, 1 to 0. The score is goal^share * EHP^(1 - share), each
	-- against where the build started: at 0.75, 1% more DPS counts as much
	-- as 3% more EHP. A product, not a sum: it needs no common unit, and
	-- a sum would let one side run away (triple the damage would pay for
	-- losing nearly all the EHP). Not for the "defence" and "both" goals,
	-- which only searches kept from before the slider still ask for.
	-- `survival` is what came before it (goal * EHP^k), also only in kept
	-- searches: the same order of tries as a share of 1 / (1 + k).
	-- (Fields of W: ops.optimize is near LuaJIT's 200 locals.)
	W.share = tonumber(req.balance) or 1 / (1 + math.max(0, tonumber(req.survival) or 0))
	-- At full EHP the goal still counts by a hair (0.002: ten times the
	-- damage is worth half a percent of EHP), so of two changes with the
	-- same EHP the one that hurts damage less is taken. Measured on a copy
	-- of Ches's build: full EHP ended at 1,973 EHP and +7% Poison DPS with
	-- it, 1,792 and -10% without. Full DPS has no such hair: it gained no
	-- damage there, and on the test build it filled slots early with items
	-- worth nothing to damage, which ended at 279 DPS instead of 482.
	if req.balance then W.share = math.max(0.002, W.share) end
	W.share = math.max(0, math.min(1, W.share))
	if goal == "defence" or goal == "both" or ehp0 <= 0 then W.share = 1 end
	-- Whether moves say what they did to EHP beside the goal: always with
	-- the slider (at full DPS too: what the damage cost is the thing to
	-- know there), not for a kept search of the goal alone.
	W.two_sides = req.balance ~= nil and goal ~= "defence" and goal ~= "both" and ehp0 > 0 or W.share < 1
	W.goal_start = W.goal_side(calcBase)
	-- What the goal is measured against: its start, or 1 when it starts at
	-- nothing (a stat the build has none of; only its tie-break's hair).
	W.goal_norm = W.goal_start > 1e-3 and W.goal_start < math.huge and W.goal_start or 1
	local function score(output)
		local s = W.goal_side(output)
		-- -huge: a try the guards refused (no rotation worked out) or one
		-- PoB couldn't tell, whatever its EHP.
		if W.share >= 1 or s == -math.huge then return s end
		local e = W.ehp_side(output, true)
		if e <= 0 then return -math.huge end
		-- Times goal_norm, so a score still reads in the goal's units. The
		-- goal's ratio has a floor just over nothing: a build whose goal is
		-- 0 would score 0 whatever its EHP, and full EHP find nothing.
		return W.goal_norm * math.max(s / W.goal_norm, 1e-9) ^ W.share * e ^ (1 - W.share)
	end
	-- Where the build stands on both sides of the slider after a move, for
	-- its row in the window ("DPS -3%, EHP +12%"): the goal and EHP, each
	-- against the start. Nil where the goal starts at nothing
	-- (no share of that to give) or W.two_sides is off.
	function W.sides(output)
		if not W.two_sides or W.goal_start <= 1e-3 then return nil end
		local s = W.goal_side(output)
		if s == -math.huge then return nil end
		return {
			goal = s / W.goal_start, ehp = W.ehp_side(output),
			-- Per second, not against the start, which may be nothing or a
			-- loss. Weapon set 1's, as the numbers beside it.
			life_back = W.recovery and life_back(output).net or nil,
		}
	end
	current = calcBase
	local current_score = score(calcBase)
	local start_score = current_score
	local moves = setmetatable({}, { __jsontype = "array" })
	-- Set 2's skill turned on for set 2, when the build has it off there
	-- (its group's "II" in PoB's Skills tab): the first change, so the
	-- plan has the skill where the search worked it out. Its other sets
	-- stay as they were.
	if W.dual and W.group2_off then
		local sets = setmetatable({}, { __jsontype = "array" })
		for i = 1, 3 do
			if i == 2 or W.group2["set" .. i] ~= false then sets[#sets + 1] = i end
		end
		moves[1] = {
			kind = "skill", text = "Use " .. (W.skill2_name or "the skill") .. " in weapon set 2",
			change = { kind = "group", group = W.g2, weapon_sets = sets },
			gain = "", score_after = current_score,
		}
	end
	local function pct_text(before, after)
		if before > 0 then return string.format("%+.1f%%", (after / before - 1) * 100) end
		return string.format("%+.4g", after - before)
	end
	function W.gain_one(before_out, after_out)
		if goal == "both" then
			return string.format("%+.1f%%", (W.score_one(after_out) - W.score_one(before_out)) * 100 / 2)
		end
		if entry then
			local b, a = raw(before_out), raw(after_out)
			if math.abs(a - b) <= 1e-9 * math.max(1, math.abs(b)) then
				-- Nothing toward the stat: what it did for damage, if
				-- anything (the stat may be nothing yet).
				local db, da = dps_of(before_out), dps_of(after_out)
				if db > 0 and math.abs(da / db - 1) >= 0.0005 then
					return pct_text(db, da) .. " damage"
				end
				return "0%"
			end
			return pct_text(b, a)
		end
		return pct_text(W.score_one(before_out), W.score_one(after_out))
	end
	-- Set 2's gain, as gain_one tells set 1's.
	function W.gain_two(before_out, after_out)
		if W.entry2 then
			local b, a = W.raw_two(before_out), W.raw_two(after_out)
			if math.abs(a - b) <= 1e-9 * math.max(1, math.abs(b)) then
				local db, da = W.dps2_of(before_out), W.dps2_of(after_out)
				if db > 0 and math.abs(da / db - 1) >= 0.0005 then
					return pct_text(db, da) .. " damage"
				end
				return "0%"
			end
			return pct_text(b, a)
		end
		return pct_text(W.dps2_of(before_out), W.dps2_of(after_out))
	end
	-- What a move gained: with both weapon sets, each set's own ("set 1
	-- +4.2%, set 2 0%"), so a change that serves one set at the other's
	-- cost reads as that.
	local function gain_text(before_out, after_out)
		local one = W.gain_one(before_out, after_out)
		-- A change may be taken for its EHP alone, so that is said too.
		local ehp = ""
		if W.two_sides then
			local b, a = W.ehp_side(before_out), W.ehp_side(after_out)
			ehp = ", EHP " .. (math.abs(a - b) < 0.0005 * b and "0%" or pct_text(b, a))
		end
		if W.recovery then
			local more = life_back(after_out).net - life_back(before_out).net
			if math.abs(more) >= 0.05 then ehp = ehp .. string.format(", life %+.1f/s", more) end
		end
		if not W.dual then return one .. ehp end
		local b2, a2 = W.pair_of[before_out], W.pair_of[after_out]
		local two = (b2 and a2) and W.gain_two(b2, a2) or "?"
		return "set 1 " .. one .. ", set 2 " .. two .. ehp
	end
	function W.numbers_of(output, raw_fn, score_fn, dps_fn, stat)
		local o = {
			score = raw_fn(output) or score_fn(output), dps = stat and dps_fn(output) or nil,
			life = output.Life, energy_shield = output.EnergyShield, ehp = output.TotalEHP,
		}
		for _, r in ipairs(OPT_RESISTS) do o[r] = output[r] end
		o.mana_net = mana_net(output)
		o.mana_seconds = mana_seconds(output)
		if W.recovery then
			o.life_back = life_back(output).net
			-- (The app scores builds between the start and the end by
			-- these numbers: next_buys.rs.)
			o.ehp_counted = ehp_with_recovery(output, W.recovery)
		end
		o.stun_threshold = output.StunThreshold
		o.stun_chance = output.SelfStunChance
		o.stun_immune = (tonumber(output.StunAvoidChance) or 0) >= 100 or nil
		-- (An object, or none at all: an empty table is written as a list.)
		for _, a in ipairs(OPT_ATTRS) do
			local by = short(output, a)
			if by > 1e-9 then o.short = o.short or {} o.short[a] = by end
		end
		return o
	end
	-- An output's numbers for the window; with both weapon sets, set 2's
	-- in `set2` (its own goal's value, damage, defences: its weapons give
	-- their own).
	local function numbers(output)
		local o = W.numbers_of(output, raw, W.score_one, dps_of, base_stat)
		local o2 = W.dual and W.pair_of[output]
		if o2 then o.set2 = W.numbers_of(o2, W.raw_two, W.score_two, W.dps2_of, W.base_stat2) end
		return o
	end
	local before = numbers(calcBase)
	-- The search's best so far, for the app to show while it runs: only
	-- when it stands (not while refunded points are out).
	-- What the search is trying now (a kind of change, and which round),
	-- for the window's progress line: Ches couldn't tell what a long
	-- search was doing, or whether it had stopped early.
	local round = 0
	-- The long search's tries each change the build many times over; their
	-- progress lines aren't the search's best (each try starts from the
	-- seed again), so once the seed stands it reports finds instead.
	local quiet_progress = false
	local function committed()
		if quiet_progress then return end
		reply({
			ok = true, progress = true, goal = goal, before = before, after = numbers(current),
			two_sides = W.two_sides, goal_start = W.goal_start,
			moves = moves, tried = tried, seconds = os.clock() - started,
			phase = phase, round = round, skipped = skipped_list,
			focus = W.focus, focus_over = W.focus_over, focus_gain = W.focus_gain(),
			focus_seconds = W.focus_seconds,
		})
	end
	-- What the focus gained since it was pressed, as a share of the score
	-- then (nil: none on, or a score of nothing to take a share of). Notes
	-- when it last grew, for the window to say how long ago that was.
	function W.focus_gain()
		if not W.focus then return nil end
		if not W.focus_from then W.focus_from, W.focus_last = current_score, current_score end
		if current_score > W.focus_last + 1e-9 * math.max(1, math.abs(W.focus_last)) then
			W.focus_last, W.focus_seconds = current_score, os.clock() - started
		end
		if W.focus_from <= 0 then return nil end
		return current_score / W.focus_from - 1
	end
	-- Where each move started from (its gain is against it).
	local move_from = {}
	-- An item's move: PoB's own comparison of the build with it and
	-- without, as PoB's item tooltips show it ("Equipping this item will
	-- give you"). Ches (2026-12-19) asked the optimizer's item tooltips
	-- to say what makes the new item better than the one it replaces:
	-- the mods alone don't (a lower-tier mod may win on this build), and
	-- the move's gain is only the goal's number. Kept only for items (a
	-- gem's or a passive's row has its own picture and short text), and
	-- worked out once per move made, not per try, so it costs a few
	-- lookups beside a calculation's thousands. A field of W, not a
	-- local: ops.optimize is near Lua's 200-locals limit (see long_fns).
	-- A unique's text as PoB holds it (its mods at the variant PoB
	-- picked): the move names the unique only, and the tooltip lists its
	-- mods beside those of the item it replaces (the app has no text for
	-- a unique by name). Nil if PoB can't write it.
	function W.raw_of(item)
		local ok, raw = pcall(function() return item:BuildRaw() end)
		return ok and raw or nil
	end
	function W.item_lines(change, before_out, after_out)
		local k = change and change.kind
		if k ~= "add_item" and k ~= "edit_item" and k ~= "equip" then return nil end
		local ok, lines = pcall(compare_lines, b, before_out, after_out)
		return ok and lines or nil
	end
	local function record(kind, text, change, output, quiet, back)
		local s = score(output)
		-- A gem's place or a slot filled again: the earlier change is
		-- superseded (the later one's gain counts from where it stood).
		for i = #moves, 1, -1 do
			local c = moves[i].change
			-- (A gem in an empty socket has no `replace`: gem_phase_for takes
			-- the one it supersedes out itself.)
			if (c.kind == change.kind and ((c.kind == "add_gem" and change.replace and c.replace == change.replace
					and c.group == change.group)
				or (c.kind == "add_item" and c.slot == change.slot)))
				or (c.kind == "edit_item" and change.kind == "add_item" and c.slot == change.slot)
				-- An off-hand taken off (W.take_off), its hand filled again.
				or (c.kind == "unequip" and change.kind == "add_item" and c.slot == change.slot) then
				table.remove(moves, i)
			end
		end
		-- Put back as it was at the start: no change to make.
		if back then
			current, current_score = output, s
			if not quiet then committed() end
			return
		end
		W.take_off()
		moves[#moves + 1] = {
			kind = kind, text = text, change = change,
			gain = gain_text(current, output),
			score_after = s, sides = W.sides(output),
			lines = W.item_lines(change, current, output),
		}
		move_from[moves[#moves]] = current
		current, current_score = output, s
		if not quiet then committed() end
	end
	local function better(s)
		return s > current_score + 1e-9 * math.max(1, math.abs(current_score))
	end

	-- Things the search changes, to put back after.
	-- The skill groups whose supports are searched (each with its place in
	-- the build, its gems and a copy of them): the main skill's; weapon set
	-- 2's skill's, when that's another group (judged on both sets' scores,
	-- like everything: a group used in set 1 as well counts there too); and
	-- with the skill rotation as the goal, every skill a step uses. Only the
	-- main skill's were tried for a rotation at first, so a better support
	-- on its second skill was never found (Ches's Support gems tab could
	-- show it; the tab went on 2026-12-24 as this does its job).
	W.gem_groups = {}
	do
		-- How many support sockets a group's skill gem has, as the character
		-- import noted it (`gem_sockets`: PoB itself keeps no such number),
		-- by the gem's name. Two groups of one name with different counts:
		-- the fewer, so no socket is made up. Nil: not known, and then only
		-- the supports there now are swapped.
		function W.sockets_of(grp)
			local name = grp.gemList[1] and ((grp.gemList[1].gemData or {}).name or grp.gemList[1].nameSpec)
			local least
			for _, s in ipairs(type(req.gem_sockets) == "table" and req.gem_sockets or {}) do
				local n = tonumber(s.sockets)
				if s.name == name and n and (not least or n < least) then least = n end
			end
			return least
		end
		local seen = {}
		local function add(grp, gi)
			gi = tonumber(gi)
			if not grp or not gi or not grp.gemList or seen[gi] then return end
			seen[gi] = true
			local first = (grp.displaySkillList or {})[1]
			local effect = first and first.activeEffect and first.activeEffect.grantedEffect
			local g = { group = grp, at = gi, list = grp.gemList, saved = {},
				name = effect and effect.name or grp.gemList[1] and grp.gemList[1].nameSpec or "a skill" }
			for i, gem in ipairs(grp.gemList) do g.saved[i] = gem end
			g.sockets = W.sockets_of(grp)
			W.gem_groups[#W.gem_groups + 1] = g
		end
		if group then add(group, at.group) end
		if W.dual and W.group2 then add(W.group2, W.g2) end
		for _, step in ipairs(rot_steps or {}) do
			add((b.skillsTab.socketGroupList or {})[tonumber(step.group) or 0], step.group)
		end
	end
	function W.put_gems(copies)
		for n, g in ipairs(W.gem_groups) do
			for i = #g.list, 1, -1 do g.list[i] = nil end
			for i, gem in ipairs(copies and copies[n] or g.saved) do g.list[i] = gem end
		end
	end
	-- Each place's gem at the start: what a change there takes out.
	local function gem_name(g)
		return g and ((g.gemData and g.gemData.name) or g.nameSpec) or "a gem"
	end
	local itemsTab = b.itemsTab
	local slots_saved = {}
	local actives_saved = {}
	local temp_items = {}
	local spec = b.spec
	local tree_saved = spec:CreateUndoState()
	local tree_changed = false
	local function restore()
		W.put_gems()
		for name, id in pairs(slots_saved) do itemsTab.slots[name].selItemId = id end
		for name, active in pairs(actives_saved) do itemsTab.slots[name].active = active end
		for id in pairs(temp_items) do itemsTab.items[id] = nil end
		if tree_changed then
			spec:RestoreUndoState(tree_saved)
			spec:BuildAllDependsAndPaths()
		end
	end
	local notes = setmetatable({}, { __jsontype = "array" })
	if facts.rage_assumed then
		notes[#notes + 1] = string.format("Your Rage isn't set in Configuration, so this counts full Rage (%d):"
			.. " Berserk's drain, and the damage and leech Rage gives.", facts.rage_assumed)
	end
	if W.set2_empty then
		notes[#notes + 1] = "Weapon set 2 has no weapon: the search looks for one among the uniques"
			.. (req.rares and " and rares" or "") .. ", judged on set 2's goal."
	end
	local character = tonumber(b.characterLevel) or 100
	local allow_higher = req.higher_level and true or false
	-- The kinds a weapon slot may take (req.slot_kinds, Ches 2026-12-19:
	-- "lock the main hand to daggers only, but the off-hand could freely
	-- switch between whatever"). By "Weapon 1"/"Weapon 2"; a weapon set's
	-- own slots ("Weapon 1 Swap", "Weapon 2 Set 3") follow theirs. nil: the
	-- kind worn (a dagger stays a dagger: the build's skills may need it,
	-- as it always was); "any": whatever PoB lets the slot hold; else the
	-- set of PoB base types named.
	local slot_kinds_req = type(req.slot_kinds) == "table" and req.slot_kinds or {}
	local function kinds_for(name)
		local hand = name:match("^(Weapon %d)")
		local list = hand and slot_kinds_req[hand]
		if type(list) ~= "table" or #list == 0 then return nil end
		local set = {}
		for _, k in ipairs(list) do
			if k == "any" then return "any" end
			set[k] = true
		end
		return set
	end
	-- Whether a base type may go in a weapon slot (with `worn`, what it
	-- holds now). Whether PoB lets it be held there at all (a shield
	-- beside a one-handed weapon, a quiver only with a bow, nothing beside
	-- a two-handed one) is IsItemValidForSlot's to say, checked beside it.
	local function kind_ok(name, worn_base, base)
		if not name:match("^Weapon") then return true end
		local kinds = kinds_for(name)
		if kinds == "any" then return true end
		-- By the picker's kinds, not PoB's types: PoB 0.28 has no "Shield"
		-- type, so a hand locked to shields would have taken none, and a
		-- worn targe would have ruled out every tower shield.
		local kind = base and hands.type(hands.kind(base))
		if kinds then return kind ~= nil and kinds[kind] == true end
		if not worn_base then return true end
		return kind ~= nil and hands.type(hands.kind(worn_base)) == kind
	end
	local function weapon_kind_ok(name, worn, item)
		return kind_ok(name, worn and worn.base, item.base)
	end
	-- poe.ninja's prices, by unique name, and the most one may cost.
	local prices = type(req.prices) == "table" and req.prices or {}
	local budget = tonumber(req.budget) or 0
	local function unique_title(u)
		return u.item.title or u.name:match("^(.-),") or u.name
	end
	-- The equipment slots the search may change, and the most an item in
	-- each may cost (Ches, 2026-12-19: pick them on the inventory in the
	-- window's set-up). A slot in `skip_slots` is left alone by every kind
	-- of item change: no unique, no rare, no anoint, no socketable. A
	-- slot's budget covers whatever is bought for it, a unique (by
	-- poe.ninja's price) and a bought rare (by its listing's) alike: Ches
	-- asked that uniques have no budget of their own. A slot with no
	-- budget of its own falls back on `budget` (what the CLI's --budget
	-- sets; 0: any price). The tree's jewel sockets aren't slots of the
	-- inventory and there can be many: they go as one, named "Jewels".
	local skipped = {}
	for _, name in ipairs(type(req.skip_slots) == "table" and req.skip_slots or {}) do
		skipped[tostring(name)] = true
	end
	local slot_budgets = type(req.slot_budgets) == "table" and req.slot_budgets or {}
	local function slot_key(name)
		if name:match("^Jewel") then return "Jewels" end
		return name
	end
	-- With one set searched, the window's inventory shows set 1's weapon
	-- slots only; for a skill locked to weapon set 2 they stand for set
	-- 2's (W.in_play), so a weapon slot left out there leaves its set 2
	-- twin out too. With both sets searched, set 2's slots are shown and
	-- picked on their own.
	local function searched(name)
		if skipped[slot_key(name)] then return false end
		local twin = not W.dual and name:match("^(Weapon %d) Swap$")
		return not (twin and skipped[twin])
	end
	-- Slots a long search's try holds to its combination of uniques: the
	-- phases that would put another item there (uniques, crafted rares)
	-- leave them alone while the try is polished. The rest still may
	-- change the item (a rune in its sockets, an anoint on its amulet).
	local locked = {}
	-- ===== What the game lets be worn together =====
	-- A try only puts an item in its slot, or a passive in the tree, and
	-- asks PoB's calculator. What else the game would then do, PoB does (if
	-- at all) only once the plan is really made: an off-hand drops when the
	-- weapon beside it needs both hands, a skill goes with the item that
	-- granted it. So a try's numbers held things the finished build lost,
	-- as with Giant's Blood (hands.holds); the audit of 2026-12-26 found
	-- the same with items. Every calculation now goes through W.wear_as,
	-- which makes the build what it would be, or refuses the try.

	-- What `name` holds in a try.
	function W.item_in(name, override)
		if override and override.repSlotName == name then return override.repItem end
		local slot = itemsTab.slots[name]
		return slot and itemsTab.items[slot.selItemId or 0]
	end
	-- The passives of the tree that let an off-hand be held (hands.RULES),
	-- by flag. Looked for once: the tree's passives don't change.
	W.rule_nodes = {}
	for flag in pairs(hands.RULES) do
		W.rule_nodes[flag] = {}
		for _, node in pairs(spec.nodes) do
			if node.modList and node.modList:Flag(nil, flag) then table.insert(W.rule_nodes[flag], node) end
		end
	end
	-- Which of those hold in a try, from its tree and its items (The
	-- Bringer of Rain does what Giant's Blood does), as
	-- IsItemValidForSlot takes them.
	W.rule_always = {}
	function W.rules(override)
		local add, remove = override and override.addNodes or {}, override and override.removeNodes or {}
		local state = {}
		for flag, field in pairs(hands.RULES) do
			local on = W.rule_always[flag] or false
			for _, node in ipairs(W.rule_nodes[flag]) do
				on = on or add[node] or (node.alloc and not remove[node]) or false
			end
			for _, slot in ipairs(on and {} or itemsTab.orderedSlots) do
				local item = not slot.slotName:match("^Weapon") and W.item_in(slot.slotName, override)
				if item and item.baseModList and item.baseModList:Flag(nil, flag) then on = true break end
			end
			state[field] = on and true or false
		end
		return state
	end
	-- One the build has from elsewhere (its Configuration's own lines)
	-- isn't the search's to lose.
	do
		local state, db = W.rules(), b.calcsTab.mainEnv.modDB
		for flag, field in pairs(hands.RULES) do
			W.rule_always[flag] = not state[field] and db:Flag(nil, flag) or false
		end
	end
	-- A Smith of Kitava's Smith's Masterwork: "Can only use a Normal Body
	-- Armour". PoB reads the line as nothing.
	W.normal_body = false
	for _, node in pairs(spec.allocNodes) do
		for _, line in ipairs(node.sd or {}) do
			if line:find("Can only use a Normal Body Armour", 1, true) then W.normal_body = true end
		end
	end
	-- Whether an item can be in a slot, by what the try has in the others.
	-- PoB's IsItemValidForSlot, asked with those: by itself it goes by its
	-- item set, which the search's changes aren't in.
	W.NO_RULES = {}
	for _, field in pairs(hands.RULES) do W.NO_RULES[field] = false end
	function W.fits(item, name, override)
		if name == "Body Armour" and W.normal_body and item.rarity ~= "NORMAL" then return false end
		local new = override and override.repItem
		-- (-1: PoB looks its set's items up by number, and an item tried
		-- has none yet.)
		itemsTab.items[-1] = new
		local worn = setmetatable({}, { __index = function(_, n)
			if new and override.repSlotName == n then return { selItemId = -1 } end
			local slot = itemsTab.slots[n]
			return { selItemId = slot and slot.selItemId or 0 }
		end })
		-- Nearly everything fits without any of the rules: they're only
		-- looked for when it doesn't.
		local ok = itemsTab:IsItemValidForSlot(item, name, worn, W.NO_RULES)
			or name:match("^Weapon 2") and itemsTab:IsItemValidForSlot(item, name, worn, W.rules(override))
		itemsTab.items[-1] = nil
		return ok and true or false
	end
	-- The slots whose item has to come off in a try: an off-hand no hand is
	-- left for, a flask only the belt let in there (Waistgate). One that
	-- didn't fit to begin with is how the build is, and stays.
	W.never_fit = {}
	function W.falls(override)
		local list
		for _, slot in ipairs(itemsTab.orderedSlots or {}) do
			local name = slot.slotName
			if not slot.parentSlot and (name:match("^Weapon 2") or name:match("^Flask")) then
				local item = W.item_in(name, override)
				if item and W.never_fit[name] ~= item and not W.fits(item, name, override) then
					list = list or {}
					list[#list + 1] = slot
				end
			end
		end
		return list
	end
	for _, slot in ipairs(W.falls() or {}) do
		W.never_fit[slot.slotName] = itemsTab.items[slot.selItemId or 0]
	end
	-- The skills an item grants, as a group of the build has them: which of
	-- them `group` is, if `item` grants it.
	function W.granted_by(item, group)
		local gem = group.gemList and group.gemList[1]
		for _, skill in ipairs(gem and item and item.grantedSkills or {}) do
			if skill.skillId == gem.skillId then return skill end
		end
		return nil
	end
	-- The build's groups that are an item's or a passive's skill, as it
	-- started.
	W.granted = {}
	for _, group in ipairs(b.skillsTab.socketGroupList or {}) do
		local slot = group.sourceItem and group.slot and itemsTab.slots[group.slot]
		if slot and W.granted_by(itemsTab.items[slot.selItemId or 0], group) then
			W.granted[#W.granted + 1] = { group = group, slot = group.slot }
		elseif group.sourceNode and spec.nodes[group.sourceNode.id] and spec.nodes[group.sourceNode.id].alloc then
			W.granted[#W.granted + 1] = { group = group, node = spec.nodes[group.sourceNode.id] }
		end
	end
	-- A group for a skill an item being tried grants, as PoB makes one when
	-- the item is really put on: what it does counts (an aura), and so does
	-- the Spirit it reserves.
	W.new_groups = setmetatable({}, { __mode = "k" })
	function W.group_of(item, skill, name)
		local kept = W.new_groups[item] or {}
		W.new_groups[item] = kept
		local key = name .. "/" .. skill.skillId
		if kept[key] == nil then
			local ok, group = pcall(function()
				local effect = data.skills[skill.skillId]
				local g = {
					label = "", enabled = true, source = skill.source, slot = name, sourceItem = item,
					noSupports = skill.noSupports,
					gemList = { {
						skillId = skill.skillId, nameSpec = effect and effect.name, fromItem = true,
						level = skill.level, sourceLevel = skill.level, quality = 0, enabled = true, count = 1,
						corrupted = false, corruptLevel = 0, enableGlobal1 = true, enableGlobal2 = true,
						noSupports = skill.noSupports, noReservation = skill.noReservation, triggered = skill.triggered,
					} },
				}
				b.skillsTab:ProcessSocketGroup(g)
				return g
			end)
			kept[key] = ok and group or false
		end
		return kept[key]
	end
	-- How many copies of one lineage support the build may have beside the
	-- one everyone may, by its items (Solus Ipse), and how many it has. PoB
	-- only warns of one too many.
	function W.lineage_room(override)
		local n = 0
		for _, slot in ipairs(itemsTab.orderedSlots or {}) do
			local item = W.item_in(slot.slotName, override)
			if item and item.baseModList then n = n + item.baseModList:Sum("BASE", nil, "MaxLineageCount") end
		end
		return n
	end
	W.lineage_start = W.lineage_room()
	function W.lineage_copies()
		local count, most = {}, 0
		for _, group in ipairs(b.skillsTab.socketGroupList or {}) do
			for _, gem in ipairs(group.enabled ~= false and group.gemList or {}) do
				local gd = gem.gemData
				if gem.enabled and gd and gd.grantedEffect and gd.grantedEffect.isLineage then
					count[gd.name] = (count[gd.name] or 0) + 1
					most = math.max(most, count[gd.name])
				end
			end
		end
		return most
	end
	-- The build made what it would be in a try, for one calculation; a
	-- function that puts it back, or nil when the try can't be: it would
	-- take off what's to be left alone, or away a skill searched for.
	function W.wear_as(override)
		local undo = {}
		local function put_back()
			for i = #undo, 1, -1 do undo[i]() end
		end
		local function refuse()
			put_back()
			return nil
		end
		if W.lineage_start > 0 and W.lineage_copies() > 1 + W.lineage_room(override)
			and W.lineage_room(override) < W.lineage_start then return refuse() end
		for _, slot in ipairs(W.falls(override) or {}) do
			local name = slot.slotName
			-- (The very item tried: it doesn't go there.)
			if not searched(name) or locked[name] or override and override.repSlotName == name then return refuse() end
			local was = slot.selItemId
			slot.selItemId = 0
			undo[#undo + 1] = function() slot.selItemId = was end
		end
		local held = {}
		for _, g in ipairs(W.granted) do
			local group = g.group
			if g.node then
				if not g.node.alloc or override and override.removeNodes and override.removeNodes[g.node] then
					if W.searched_group(group) then return refuse() end
					local was = group.enabled
					group.enabled = false
					undo[#undo + 1] = function() group.enabled = was end
				end
			else
				local skill = W.granted_by(W.item_in(g.slot, override), group)
				local gem = group.gemList[1]
				if not skill then
					if W.searched_group(group) then return refuse() end
					local was = group.enabled
					group.enabled = false
					undo[#undo + 1] = function() group.enabled = was end
				else
					held[g.slot .. "/" .. skill.skillId] = true
					-- The same skill at the new item's level.
					local own = W.granted_by(group.sourceItem, group)
					if own and skill ~= own and skill.level ~= own.level then
						-- (sourceLevel is the one PoB works an item's skill
						-- out from; level what it shows.)
						local was, was_source = gem.level, gem.sourceLevel
						gem.level, gem.sourceLevel = skill.level, skill.level
						undo[#undo + 1] = function() gem.level, gem.sourceLevel = was, was_source end
					end
				end
			end
		end
		-- The skills the items the search put on (or tries) bring.
		local groups = b.skillsTab.socketGroupList
		for _, slot in ipairs(itemsTab.orderedSlots or {}) do
			local name = slot.slotName
			local item = W.item_in(name, override)
			local tried = override and override.repSlotName == name
			if item and item.grantedSkills and item.grantedSkills[1] and (tried or temp_items[slot.selItemId or 0]) then
				for _, skill in ipairs(item.grantedSkills) do
					if skill.source ~= "Default Attack" and not held[name .. "/" .. skill.skillId] then
						local group = W.group_of(item, skill, name)
						if group then
							-- Last, so that no other group's number moves.
							groups[#groups + 1] = group
							undo[#undo + 1] = function() groups[#groups] = nil end
						end
					end
				end
			end
		end
		return put_back
	end
	-- Whether a group's skill is one the search is for: the main skill,
	-- weapon set 2's, or one of the rotation's.
	function W.searched_group(group)
		for _, g in ipairs(W.gem_groups) do if g.group == group then return true end end
		return false
	end
	-- What a change just made takes off for good, each a row of its own
	-- before the change's: the player should know, not find it out. One the
	-- search itself had put there is just not bought.
	function W.take_off()
		for _, slot in ipairs(W.falls() or {}) do
			local name = slot.slotName
			local item = itemsTab.items[slot.selItemId or 0]
			if slots_saved[name] == nil then slots_saved[name] = slot.selItemId or 0 end
			slot.selItemId = 0
			W.spent[name] = nil
			for i = #moves, 1, -1 do
				local c = moves[i].change
				if (c.kind == "add_item" or c.kind == "edit_item") and c.slot == name then table.remove(moves, i) end
			end
			local own = itemsTab.items[slots_saved[name]]
			if own then
				moves[#moves + 1] = {
					kind = "item", text = string.format("Take off %s (%s)", own.name or (item and item.name) or name,
						name:match("^Flask") and "only the old belt let it go in that slot" or "no hand is left for it"),
					change = { kind = "unequip", slot = name }, gain = "", score_after = current_score,
				}
			end
		end
	end
	-- Passives of the tree that are only joined to it by the jewel in this
	-- socket (Controlled Metamorphosis, From Nothing: "Passives in Radius
	-- can be Allocated without being connected to your tree"). Without the
	-- jewel the game takes them away, which the advice didn't say.
	function W.jewel_holds(slot)
		local socket = slot.nodeId and spec.nodes[slot.nodeId]
		if not socket or (slot.selItemId or 0) == 0 then return false end
		for _, node in pairs(spec.allocNodes) do
			if not node.connectedToStart then
				for _, by in ipairs(node.intuitiveLeapLikesAffecting or {}) do
					if by == socket then
						W.note_once(string.format("The jewel in socket %s stays: passives of your tree are only joined through it.",
							slot.nodeId))
						return true
					end
				end
			end
		end
		return false
	end

	-- A weapon set 2 slot ("Weapon 1 Swap") with no budget of its own
	-- takes its set 1 twin's ("Weapon 1"): a budget set for "the weapon"
	-- before set 2 was searched shouldn't leave set 2's weapon unlimited.
	local function budget_of(name)
		local own = tonumber(slot_budgets[slot_key(name)])
		if own and own > 0 then return own end
		local twin = name:match("^(Weapon %d) Swap$")
		local theirs = twin and tonumber(slot_budgets[twin])
		if theirs and theirs > 0 then return theirs end
		return budget
	end
	-- Whether a slot is in play: shown in PoB as the build stands, or,
	-- with both weapon sets searched, weapon set 2's own weapon slots
	-- ("Weapon 1 Swap", "Weapon 2 Swap"), which PoB shows only while set
	-- 2 is the set in use. An item there counts in set 2's calculation
	-- only (PoB's initEnv skips a slot of another weapon set), so it is
	-- judged on set 2's goal, while armour and jewellery count in both.
	-- With one set searched, the weapon slots in play are those of the
	-- set(s) the goal's skills are used in (W.sets_used), not the ones PoB
	-- shows: a skill locked to weapon set 2 (a Duelist's Cyclone) is told
	-- by set 2's weapons only, so set 1's can't change it and set 2's are
	-- the ones worth trying (Ches, 2026-12-21: the search tried set 1's).
	-- The jewels socketed in a weapon (slot.parentSlot) follow it.
	function W.in_play(slot)
		if slot.inactive then return false end
		if W.dual and slot.weaponSet then return slot.weaponSet == 1 or slot.weaponSet == 2 end
		if slot.weaponSet then return W.sets_used[slot.weaponSet] == true end
		if slot.slotName:match("Swap") then return false end
		return not slot.shown or slot.shown()
	end
	-- Uniques whose copies aren't alike: some roll which mods they have
	-- (Pale Sovereign's Demand its affinities, Megalomaniac its notables,
	-- Mageblood its legacies), which PoB writes as variants. PoB's own copy
	-- has one pick of them, the one every number here is of. Until
	-- 2026-12-24 a row named only the unique, priced as poe.ninja has it:
	-- the cheapest copy, whatever it rolled. A friend of Ches was told to
	-- buy "Pale Sovereign's Demand", not which, where the copy worked out
	-- cost 10 to 40 divines. So a row names the mods that make the copy
	-- (W.named), and its price is a real listing's with those mods, asked
	-- of the trade site (W.copy_of).
	-- (Fields of W, not locals: ops.optimize is near LuaJIT's limit of 200.)

	-- The mods that make `item` the copy it is, as rolled in PoB's copy
	-- (the trade site is searched by them). Not the lines an item only had
	-- in an older patch: those variants are versions of it ("Pre 0.4.0",
	-- "Current"), and every copy sold is alike in them.
	function W.traits(item)
		local list = setmetatable({}, { __jsontype = "array" })
		local names = item.variantList or {}
		-- The variants that are picks, not versions.
		local picks = {}
		for v, name in ipairs(names) do
			name = tostring(name)
			if not (name:match("^Pre ") or name:match("^Post ") or name:match("^Current") or name:match("^%d+%.%d")
				or name:find("(Pre ", 1, true)) then picks[#picks + 1] = v end
		end
		if #picks < 2 then return list end
		for _, kind in ipairs({ "enchantModLines", "implicitModLines", "explicitModLines" }) do
			for _, line in ipairs(item[kind] or {}) do
				if line.variantList and line.line ~= "" and item:CheckModLineVariant(line) then
					-- A line every pick has tells no copy from another.
					local some, all = false, true
					for _, v in ipairs(picks) do
						if line.variantList[v] then some = true else all = false end
					end
					if some and not all then
						list[#list + 1] = StripEscapes(itemLib.applyRange(line.line, line.range or 0.5))
					end
				end
			end
		end
		return list
	end
	-- What tells the copy of a unique PoB means from others of its name:
	-- its mods (W.traits), and its base for a name several bases share
	-- (Grand Spectrum's Ruby, Emerald and Sapphire, each its own price).
	-- False when a copy is as good as another.
	W.copy_facts = {}
	function W.copy(u)
		local facts = W.copy_facts[u]
		if facts ~= nil then return facts end
		if not W.same_title then
			W.same_title = {}
			for _, other in ipairs(optimizer_uniques()) do
				local title = unique_title(other)
				W.same_title[title] = (W.same_title[title] or 0) + 1
			end
		end
		local ok, traits = pcall(W.traits, u.item)
		if not ok then traits = setmetatable({}, { __jsontype = "array" }) end
		local shared = (W.same_title[unique_title(u)] or 0) > 1
		facts = (shared or #traits > 0) and { traits = traits, shared = shared } or false
		W.copy_facts[u] = facts
		return facts
	end
	-- A unique's name for a row, with what makes the copy: "Pale
	-- Sovereign's Demand (Lesser Agility Affinity, Moderate ...)".
	function W.named(u)
		local copy, title = W.copy(u), unique_title(u)
		if not copy then return title end
		local what = {}
		if copy.shared then what[1] = u.item.baseName end
		for _, t in ipairs(copy.traits) do what[#what + 1] = (t:gsub("^Grants ", "")) end
		return string.format("%s (%s)", title, table.concat(what, ", "))
	end
	-- The cheapest listing of the copy PoB means: { price, ref } (`ref`:
	-- the listing, for the move), or without a price when none is known.
	-- The app searches the trade site as it does for a slot's rares (one
	-- line always comes back). Once a unique and run, and only for one
	-- about to be picked: each is a search, and the site allows few.
	W.copies = {}
	function W.copy_known(u)
		local c = W.copies[u]
		if c and c.again and os.clock() >= c.again then return nil end
		return c
	end
	function W.copy_of(u)
		local copy, known = W.copy(u), W.copy_known(u)
		if not copy or known then return known end
		local c = {}
		W.copies[u] = c
		if W.copies_off then return c end
		reply({ ok = true, trade_search = true, slot = "", query = { copy_of = {
			name = unique_title(u), base = u.item.baseName, traits = copy.traits,
			status = type(req.trade_status) == "string" and req.trade_status ~= "" and req.trade_status or "securable",
		} } })
		local line = io.read("l")
		local got = line and json.decode(line)
		if type(got) == "table" and got.ok then
			for _, l in ipairs(type(got.listings) == "table" and got.listings or {}) do
				local price = tonumber(l.price)
				if price and (not c.price or price < c.price) then c.price, c.ref = price, l.ref end
			end
			if not c.price then
				-- (Told from a price not known for want of an answer.)
				c.none = true
				W.note_once(string.format("%s: no copy with these mods was found for sale, so what it costs isn't known.",
					W.named(u)))
			end
		else
			local why = type(got) == "table" and tostring(got.error or "no answer") or "no answer"
			if type(got) == "table" and got.again then
				-- Held back by the site's limits, this one only. A long
				-- search asks again later, as for a slot's rares.
				if req.long then c.again = os.clock() + 60 end
			else
				-- Any other failure would meet every one alike.
				W.copies_off = why
			end
			W.note_once(string.format("%s: its price couldn't be looked up (%s).", W.named(u), why))
		end
		return c
	end
	-- What a unique costs: the listing's price of the copy PoB means,
	-- else poe.ninja's by its name (nil: not known).
	function W.unique_price(u)
		if W.copy(u) then return W.copy_of(u).price end
		return tonumber(prices[unique_title(u)])
	end
	-- A unique may go in `name` at its price (with a budget, a unique
	-- poe.ninja has no price for isn't tried: it may be dear). Where
	-- copies differ, poe.ninja's price is only the least it can cost, so
	-- one that passes here is looked at again before it's picked
	-- (W.sure); once its own price is known, that is what counts.
	-- `least`: by poe.ninja alone, whatever has been looked up since.
	local function affordable(u, name, least)
		local most = budget_of(name)
		if most <= 0 then return true end
		local price = tonumber(prices[unique_title(u)])
		if price == nil or price > most then return false end
		local known = not least and W.copy(u) and W.copy_known(u)
		if known then return known.price ~= nil and known.price <= most end
		return true
	end
	-- The same, sure: the copy's own price looked up where copies differ.
	function W.sure(u, name)
		if budget_of(name) <= 0 or not affordable(u, name) then return affordable(u, name) end
		local copy = W.copy(u) and W.copy_of(u)
		if not copy then return true end
		if copy.price and copy.price > budget_of(name) then
			W.note_once(string.format("%s left out: the cheapest like it costs %.4g%s, over the budget (%.4g).",
				W.named(u), copy.price, req.currency and req.currency ~= "" and " " .. tostring(req.currency) or "",
				budget_of(name)))
		end
		return affordable(u, name)
	end
	-- The unique just picked, on its move: its price, and the listing it
	-- is the price of.
	function W.priced_move(u)
		local m = moves[#moves]
		m.price = W.unique_price(u)
		m.trade_ref = W.copy(u) and W.copy_of(u).ref or nil
		m.item_text = W.raw_of(u.item)
	end
	-- What's been spent on each slot so far in this search: the item bought
	-- for it (a unique, a bought rare; its price, or 0 when it has none),
	-- plus each rune, soul core or idol put in it since. An item bought
	-- for the slot starts it again (the earlier item, its runes with it,
	-- is gone). Ches (2026-12-19): "if my budget for gloves is 50ex, it
	-- shouldn't suggest a rune on it worth divs": socketables count
	-- against their slot's budget like anything else bought for it.
	local spent = {}
	W.spent = spent
	-- A socketable named `name` may go in the slot `slot_name` at its
	-- price, on top of what's spent there (with a budget, one poe.ninja
	-- has no price for isn't tried, as for a unique). Its price back too.
	local function socketable_fits(slot_name, name)
		local price = tonumber(prices[name])
		local most = budget_of(slot_name)
		if most <= 0 then return true, price end
		return price ~= nil and (spent[slot_name] or 0) + price <= most, price
	end
	-- Each emotion's price by the recipes' short name ("Isolation"). The
	-- item, as poe.ninja lists it, has its strength in front: "Diluted
	-- Liquid Ire", "Liquid Paranoia", "Potent Liquid Contempt",
	-- "Concentrated Liquid Isolation". The strength is matched as any
	-- word rather than listed, so an emotion a league moves to another
	-- keeps its price. The "Ancient ..." version of each is another item
	-- at another price, not what a recipe takes, so it's left out.
	-- (This looked for "Distilled Isolation" until 2026-12-23: no such
	-- item, so no anoint had a price and none was tried under a budget.)
	W.emotion_prices = {}
	for item_name, price in pairs(prices) do
		local strength, emotion = tostring(item_name):match("^(.-)Liquid (%a+)$")
		if emotion and not strength:find("Ancient", 1, true) then
			W.emotion_prices[emotion] = tonumber(price)
		end
	end
	-- An anoint's price: its three emotions, or nil when one isn't
	-- priced. Ches (2026-12-19) asked that an anoint count against the
	-- amulet's budget, as runes do.
	local function anoint_price(node)
		local total = 0
		for _, emotion in ipairs(node.recipe or {}) do
			local price = W.emotion_prices[emotion]
			if price == nil then return nil end
			total = total + price
		end
		return total
	end
	-- The notable an anoint allocates, by its name ("Allocates <name>").
	local anoint_nodes = nil
	local function anoint_node(dn)
		if not anoint_nodes then
			anoint_nodes = {}
			for _, node in ipairs(anointable_notables(b)) do
				anoint_nodes[node.dn] = anoint_nodes[node.dn] or node
			end
		end
		return anoint_nodes[dn]
	end
	-- What copying the worn item's runes and anoint onto a bought one
	-- (`before` -> `after`) costs: each socket now holding a socketable it
	-- didn't, and an anoint it didn't have, at poe.ninja's prices. nil when
	-- one of them isn't priced. A rune the listing already had in that
	-- socket costs nothing more: its price is in the listing's.
	local function copied_cost(before, after)
		local cost = 0
		local had = before.runes or {}
		for i, rune in ipairs(after.runes or {}) do
			if rune ~= "None" and rune ~= had[i] then
				local price = tonumber(prices[rune])
				if price == nil then return nil end
				cost = cost + price
			end
		end
		local anointed = {}
		for _, n in ipairs(itemsTab:getAnoint(before)) do anointed[n] = true end
		for _, n in ipairs(itemsTab:getAnoint(after)) do
			if not anointed[n] then
				local node = anoint_node(n)
				local price = node and anoint_price(node)
				if price == nil then return nil end
				cost = cost + price
			end
		end
		return cost
	end
	-- An anoint may go on the item in `slot_name` at its price, on top of
	-- what's spent there (with a budget, one not priced isn't tried).
	local function anoint_fits(slot_name, node)
		local price = anoint_price(node)
		local most = budget_of(slot_name)
		if most <= 0 then return true, price end
		return price ~= nil and (spent[slot_name] or 0) + price <= most, price
	end

	-- The supports that may go in a skill's group: each one PoB says works
	-- with its skill, at the level the character can use.
	function W.gem_candidates(g)
		local gi = g.at
		local actives = g.group.displaySkillList or {}
		local elsewhere = {}
		for g, other in ipairs(b.skillsTab.socketGroupList or {}) do
			if g ~= gi and other.enabled ~= false then
				for _, gem in ipairs(other.gemList or {}) do
					local gd = gem.gemData
					if gem.enabled and gd and gd.grantedEffect and gd.grantedEffect.isLineage then
						elsewhere[gd.name] = true
					end
				end
			end
		end
		local candidates = {}
		for _, gemData in pairs((b.data or data).gems) do
			local ge = gemData.grantedEffect
			if ge and ge.support and not ge.fromItem and not ge.fromTree and not ge.legacy and not ge.hidden
				and not (tonumber(gemData.Tier) == 0 and not ge.isLineage) and not elsewhere[gemData.name] then
				local fits = false
				for _, active in ipairs(actives) do
					local ok, yes = pcall(calcLib.canGrantedEffectSupportActiveSkill, ge, active)
					if ok and yes then fits = true break end
				end
				if fits then
					local ok, level = pcall(b.skillsTab.ProcessGemLevel, b.skillsTab, gemData)
					level = (ok and tonumber(level)) or gemData.naturalMaxLevel or 1
					local lv = ge.levels and (ge.levels[level] or ge.levels[1])
					local needs = lv and lv.levelRequirement or 0
					if allow_higher or needs <= character then
						candidates[#candidates + 1] = { data = gemData, level = level, wide = heard.gem_reaches(ge) }
					end
				end
			end
		end
		table.sort(candidates, function(x, y) return x.data.name < y.data.name end)
		return candidates
	end
	function W.new_gem(c)
		return {
			level = c.level, quality = 0, count = 1, enabled = true,
			enableGlobal1 = true, enableGlobal2 = true,
			gemId = c.data.id, nameSpec = c.data.name,
			skillId = c.data.grantedEffectId, gemData = c.data,
		}
	end
	-- Support gems: each enabled support's place in a skill's group, and
	-- a socket with nothing in it, when the skill gem has one (`sockets`).
	--
	-- A gem in an empty socket goes at the end of the group's list, as the
	-- edit that makes it (add_gem with no `replace`) puts it. So the moves
	-- that fill sockets, in order, are the gems past the ones there at the
	-- start, in order: which move put a gem there is told by that alone
	-- (the moves of a seed come back through the app, which keeps only the
	-- edits). Swapping such a gem takes it and its move out and puts the
	-- new ones last, which keeps the two in step.
	--
	-- For the skill rotation each try would work out every step's skill,
	-- though a support changes its own skill's steps only: with a gem tried
	-- on each of three skills, a search took over 2.5 times as long as on
	-- one (Ches's build, 2026-12-24). So a round goes through the gems with
	-- the other skills' numbers as they stand, then works the best few out
	-- in full, and only a full number is ever taken. A gem that reaches
	-- past its skill (heard.gem_reaches) is worked out in full from the
	-- first.
	function W.gem_phase_for(g)
		local group, gi, gemList, gems_saved = g.group, g.at, g.list, g.saved
		if not req.gems or not gemList or group.noSupports or group.source then return false end
		local actives = group.displaySkillList or {}
		if not actives[1] then return false end
		local candidates = W.gem_candidates(g)
		local function family(gd) return gd.gemFamily or gd.name end
		local new_gem = W.new_gem
		local improved = false
		-- A skill beside the main one goes through every gem once a search;
		-- the rounds after (and each of the long search's tries) go by the
		-- gems that did best then. The main skill's are gone through again
		-- each time, as before the others were tried.
		local shortlist = g ~= W.gem_groups[1] and g.shortlist or nil
		local swap = false
		for _ = 1, 24 do
			if time_up() then break end
			local places, families = {}, {}
			for i, gem in ipairs(gemList) do
				local gd = gem.gemData
				if gd and gd.grantedEffect and gd.grantedEffect.support then
					families[family(gd)] = i
					if gem.enabled then places[#places + 1] = i end
				end
			end
			-- (Every gem but the skill's own takes a socket, one turned off
			-- too, and a meta gem's skills.)
			-- Filled before anything is swapped: a gem added beside the rest
			-- beats the same gem in place of one, but for the rules (mana,
			-- attributes), so swaps are tried once no gem gains in there.
			local empty = not swap and g.sockets and #gemList - 1 < g.sockets
			if empty then places = { #gemList + 1 } end
			local best, best_out, best_score
			local gains = {}
			-- The build as it stands, for the steps not worked out again.
			local reuse, screened
			local others = false
			for _, step in ipairs(rot_steps or {}) do others = others or tonumber(step.group) ~= gi end
			if others then
				W.rot_answers = nil
				if calc() and W.rot_answers then
					reuse, screened = { at = gi, answers = W.rot_answers }, {}
				end
			end
			local function try(c, t, rough)
				local old = gemList[t]
				gemList[t] = new_gem(c)
				W.reuse = rough and reuse or nil
				local output = calc()
				W.reuse = nil
				gemList[t] = old
				if not output or not allowed(output) then return end
				local s = score(output)
				if not gains[c] or s > gains[c] then gains[c] = s end
				if not better(s) then return end
				if rough and reuse then
					screened[#screened + 1] = { c = c, t = t, s = s }
				elseif not best_score or s > best_score then
					best, best_out, best_score = { c = c, t = t }, output, s
				end
			end
			for _, c in ipairs(shortlist or candidates) do
				if time_up() then break end
				local own = families[family(c.data)]
				local where = own and { own } or places
				for _, t in ipairs(where) do
					if not gemList[t] or gemList[t].gemData ~= c.data then
						try(c, t, not c.wide)
					end
				end
			end
			-- The best of the screened in full, best first, until one's full
			-- number holds up against the next one's rough one.
			if screened then
				table.sort(screened, function(x, y) return x.s > y.s end)
				for i = 1, math.min(#screened, 8) do
					if time_up() or (best_score and best_score >= screened[i].s) then break end
					try(screened[i].c, screened[i].t, false)
				end
			end
			if not shortlist then
				-- Later rounds try only the gems that did best on their own.
				local ranked = {}
				for c, s in pairs(gains) do ranked[#ranked + 1] = { c = c, s = s } end
				table.sort(ranked, function(x, y) return x.s > y.s end)
				shortlist = {}
				for i = 1, math.min(#ranked, 30) do shortlist[i] = ranked[i].c end
				g.shortlist = shortlist
			end
			if not best and empty then
				-- (Every gem again: the list is of those the rules let in
				-- beside the rest, maybe none.)
				swap, shortlist, g.shortlist = true, nil, nil
				goto next_round
			end
			if not best then break end
			swap = false
			local filled = best.t - #gems_saved
			local was = filled < 1 and gem_name(gems_saved[best.t]) or nil
			if was then
				gemList[best.t] = new_gem(best.c)
				record("gem", string.format("%s in place of %s", best.c.data.name, was),
					{ kind = "add_gem", group = gi, name = best.c.data.name, replace = best.t }, best_out,
					nil, best.c.data.name == was)
			else
				if gemList[best.t] then
					table.remove(gemList, best.t)
					local nth = 0
					for i, m in ipairs(moves) do
						local c = m.change
						if c.kind == "add_gem" and tonumber(c.group) == gi and not tonumber(c.replace) then
							nth = nth + 1
							if nth == filled then table.remove(moves, i) break end
						end
					end
				end
				best.t = #gemList + 1
				gemList[best.t] = new_gem(best.c)
				record("gem", string.format("%s in an empty socket", best.c.data.name),
					{ kind = "add_gem", group = gi, name = best.c.data.name }, best_out)
			end
			-- The gem's own text, for its row's tooltip (the move just
			-- made is the last; none when it put back what was there).
			local made = moves[#moves]
			if best.c.data.name ~= was and made and made.change.kind == "add_gem" then
				made.tip = gem_tip_lines(b, gemList[best.t])
				made.lineage = best.c.data.grantedEffect.isLineage and true or nil
				if #W.gem_groups > 1 then made.skill = g.name end
			end
			improved = true
			::next_round::
		end
		return improved
	end
	local function gem_phase()
		local improved = false
		for _, g in ipairs(W.gem_groups) do
			if time_up() then break end
			improved = W.gem_phase_for(g) or improved
		end
		return improved
	end

	-- PoB's uniques in each slot (a weapon only of the kind worn).
	-- PoB's uniques in these slots, `kind` naming the moves (item, jewel).
	local function unique_phase(slots, move_kind, labels, kept_up)
		-- (Only a jewel goes in a jewel socket, and those need a look first:
		-- see W.real_copy.)
		local uniques = move_kind == "jewel" and W.jewel_uniques() or optimizer_uniques()
		local improved = false
		local shortlist = nil
		for _ = 1, 12 do
			if time_up() then break end
			local best, best_out, best_score
			local wins = {}   -- every try that gains, for the next best
			local per_slot = {}
			for _, slot in ipairs(slots) do
				local name = slot.slotName
				local worn = itemsTab.items[slot.selItemId]
				local list = shortlist and shortlist[name] or uniques
				-- What the flask or charm worn here would add if it were
				-- counted as kept up, as the ones tried in its place are.
				-- An import leaves its slot unticked, so PoB counts it as
				-- nothing: without this, every unique looked better than
				-- the one worn, and one was put over a good charm while
				-- the slot beside it was empty.
				local loses = 0
				if kept_up and worn and not slot.active then
					slot.active = true
					local up = calc({ repSlotName = name, repItem = worn })
					slot.active = false
					local s = up and score(up)
					if s and s > current_score and s < math.huge then loses = s - current_score end
				end
				for _, u in ipairs(list) do
					if time_up() then break end
					local item = u.item
					local level = item.requirements and item.requirements.level or 0
					local weapon_ok = weapon_kind_ok(name, worn, item)
					if weapon_ok and (allow_higher or level <= character) and affordable(u, name)
						and (not worn or worn.name ~= item.name)
						and not copies.useless(b, slot, item)
						and W.fits(item, name) then
						local was_active = slot.active
						if kept_up then slot.active = true end
						local output = calc({ repSlotName = name, repItem = item })
						slot.active = was_active
						if output and allowed(output) then
							local s = score(output) - loses
							per_slot[name] = per_slot[name] or {}
							table.insert(per_slot[name], { u = u, s = s })
							if better(s) then
								wins[#wins + 1] = { u = u, slot = slot, s = s }
								if not best_score or s > best_score then
									best, best_out, best_score = wins[#wins], output, s
								end
							end
						end
					end
				end
			end
			if not shortlist then
				shortlist = {}
				for name, list in pairs(per_slot) do
					table.sort(list, function(x, y) return x.s > y.s end)
					shortlist[name] = {}
					for i = 1, math.min(#list, 8) do shortlist[name][i] = list[i].u end
				end
			end
			-- The best whose own copy is within the budget (see W.sure):
			-- one found too dear gives way to the next best, rather than
			-- to another round of every unique in every slot.
			if best and not W.sure(best.u, best.slot.slotName) then
				table.sort(wins, function(x, y) return x.s > y.s end)
				best = nil
				for _, w in ipairs(wins) do
					if W.sure(w.u, w.slot.slotName) then best = w break end
				end
				if best then
					-- (Its numbers weren't kept: a whole output each.)
					local was_active = best.slot.active
					if kept_up then best.slot.active = true end
					best_out = calc({ repSlotName = best.slot.slotName, repItem = best.u.item })
					best.slot.active = was_active
					if not best_out then break end
				end
			end
			if not best then break end
			local slot = best.slot
			local name = slot.slotName
			if slots_saved[name] == nil then slots_saved[name] = slot.selItemId or 0 end
			local id = 1000000 + #moves + 1
			while itemsTab.items[id] do id = id + 1 end
			local item = best.u.item
			item.id = id
			itemsTab.items[id] = item
			temp_items[id] = true
			slot.selItemId = id
			if kept_up then
				if actives_saved[name] == nil then actives_saved[name] = slot.active or false end
				slot.active = true
			end
			local worn = slots_saved[name] and itemsTab.items[slots_saved[name]]
			record(move_kind, string.format("%s in %s%s", W.named(best.u), labels and labels[name] or name,
				kept_up and " (counted as kept up)" or ""),
				W.put_on(best.u, name, kept_up or nil), best_out)
			W.priced_move(best.u)
			spent[name] = moves[#moves].price or 0
			if shortlist[name] then
				for i, u in ipairs(shortlist[name]) do
					if u == best.u then table.remove(shortlist[name], i) break end
				end
			end
			improved = true
		end
		return improved
	end

	local function item_phase()
		if not req.items then return false end
		local slots = {}
		for _, slot in ipairs(itemsTab.orderedSlots or {}) do
			local name = slot.slotName
			local kind = name:match("^(%a+)")
			if W.in_play(slot) and not name:match("^Jewel") and not slot.parentSlot and not slot.nodeId
				and not OPT_SKIP_SLOTS[kind] and searched(name) and not locked[name] then
				slots[#slots + 1] = slot
			end
		end
		-- Weapon set 2's slots named as the window shows them.
		local labels = {
			["Weapon 1 Swap"] = "weapon set 2's main hand",
			["Weapon 2 Swap"] = "weapon set 2's off hand",
		}
		return unique_phase(slots, "item", labels)
	end

	-- PoB's unique flasks and charms in their slots, each counted as kept
	-- up while tried (its slot ticked active, as PoB's own tick does: PoB
	-- has no uptime), and so when put in the plan.
	local function flask_phase()
		if not req.flasks then return false end
		local slots = {}
		for _, slot in ipairs(itemsTab.orderedSlots or {}) do
			local name = slot.slotName
			local visible = not slot.inactive and (not slot.shown or slot.shown())
			local kind = name:match("^(%a+)")
			if visible and OPT_SKIP_SLOTS[kind] and not slot.parentSlot and not name:match("Swap")
				and searched(name) then
				slots[#slots + 1] = slot
			end
		end
		if #slots == 0 then return false end
		return unique_phase(slots, "flask", nil, true)
	end

	-- Radius jewels and where they go (Ches, 2026-12-19: "that'll be kind
	-- of a big deal for late game optimization"). A radius jewel's worth
	-- is the passives around its socket, so where it sits matters as much
	-- as which one it is. Until then the search tried PoB's unique jewels
	-- only in the sockets the tree already had, and never moved the
	-- build's own: the best place for a jewel may be a socket the tree
	-- doesn't reach yet, or another one it has. Now:
	--   * jewel_phase: uniques in allocated sockets (as before), then the
	--     build's own radius jewels moved to an allocated empty socket;
	--   * spend (the passives' points): every socket within reach, not yet
	--     allocated, with each jewel that may go in it (a unique, or one of
	--     the build's own radius jewels moved there), the socket and the
	--     way to it bought together, gain per point against the passives'.
	-- PoB does the radius work itself (CalcSetup: a socket's jewel counts
	-- only while the socket is allocated, an override's addNodes counting
	-- as allocated, so one calc gives "this jewel, there, with the way").

	-- Every jewel socket slot of the tree the search may fill. PoB makes a
	-- slot for each socket node, allocated or not (ItemsTab: an
	-- unallocated one is `inactive`, and what it holds counts for
	-- nothing). Ascendancy sockets (containJewelSocket) take only some
	-- jewels and aren't reached with points: left out.
	local function tree_sockets()
		local list = {}
		for _, slot in ipairs(itemsTab.orderedSlots or {}) do
			local node = slot.nodeId and spec.nodes[slot.nodeId]
			if node and node.type == "Socket" and not node.ascendancyName and not slot.parentSlot
				and slot.slotName:match("^Jewel") and searched(slot.slotName) then
				list[#list + 1] = slot
			end
		end
		return list
	end
	-- The build's own radius jewels that may be moved: each worn in an
	-- allocated socket (`from`), or in the build's items and worn nowhere
	-- (a spare one; `from` nil). Only the build's own items: a move names
	-- one by its id in the build, which an item this search added has
	-- only once the plan is replayed. A jewel without a radius does the
	-- same in any socket, so moving one would gain nothing.
	local function own_radius_jewels()
		local list = {}
		local worn = {}
		for _, slot in ipairs(itemsTab.orderedSlots or {}) do
			if (slot.selItemId or 0) ~= 0 then worn[slot.selItemId] = slot end
		end
		for _, slot in ipairs(tree_sockets()) do
			local id = slot.selItemId or 0
			local item = id ~= 0 and itemsTab.items[id]
			if item and not temp_items[id] and item.jewelRadiusIndex and spec.allocNodes[slot.nodeId]
				and not W.jewel_holds(slot) then
				list[#list + 1] = { item = item, from = slot }
			end
		end
		for id, item in pairs(itemsTab.items) do
			if not temp_items[id] and not worn[id] and item.type == "Jewel" and item.jewelRadiusIndex then
				list[#list + 1] = { item = item }
			end
		end
		return list
	end
	-- A copy the game can drop, in place of one PoB made up. PoB's own
	-- copy of a unique with rolled mods is just the first of them by name,
	-- and Heart of the Well's has a critical hit chance the game's own
	-- table gives a weight of 0: no jewel has it. Ches's find of
	-- 2026-12-25 counted some 10% of damage from such a jewel, at the
	-- price of any Heart. So where PoB's copy has a mod like that, the
	-- copy tried is made of what the build gains from:
	--   * every mod that can roll is tried alone in a jewel socket, and
	--     the best kept, as many of each kind (prefix, suffix) as PoB's
	--     copy has;
	--   * only mods that gain: a real copy has others beside them, and
	--     asking the trade site for ones that do nothing here would find
	--     hardly a jewel;
	--   * one nobody sells within the budget loses its weakest mod and is
	--     asked for again: what's suggested can be bought, at the price
	--     shown. With no answer from the trade site it isn't tried at all:
	--     the best mods there are, together, would beat every jewel that
	--     does exist.
	-- Uniques whose mods PoB has no weights for are left as they are.

	-- What the game's table says of a rolled mod, by its line as PoB's
	-- uniques write it: { side, group, rolls }. Those tables are the
	-- desecrated mods' ("Data/ModVeiled"), the only rolled mods of a
	-- unique that come with weights in PoB 0.28; the rest list none,
	-- which says nothing about whether they roll.
	function W.roll_facts(line)
		if not W.rolled_mods then
			W.rolled_mods = {}
			for _, mod in pairs(data.itemMods and data.itemMods.Desecrated or {}) do
				local side = type(mod) == "table" and mod.weightKey and mod.weightKey[1]
				if side and side:find("unique", 1, true) and mod[1] then
					local rolls = false
					for _, weight in ipairs(mod.weightVal or {}) do rolls = rolls or weight > 0 end
					W.rolled_mods[mod[1]] = { side = side, group = mod.group, rolls = rolls }
				end
			end
		end
		return W.rolled_mods[line]
	end
	-- `u` with only these of its mods, at PoB's middle rolls.
	function W.copy_with(u, lines)
		local text = { "Rarity: UNIQUE", unique_title(u), u.item.baseName }
		if u.item.limit then text[#text + 1] = "Limited to: " .. u.item.limit end
		text[#text + 1] = "Implicits: 0"
		for _, line in ipairs(lines) do text[#text + 1] = "{desecrated}{range:0.5}" .. line end
		return new_item(b, { source = "text", item = table.concat(text, "\n") })
	end
	-- The unique to try for `u`: itself, a copy that can exist, or nil
	-- when none that helps does. Worked out once a run, on the build as it
	-- is then (dozens of calculations): the list every round goes by has
	-- to hold still, the long search's above all.
	W.real_copies = {}
	-- The copy still to be found for sale: its mods (`lines`, the best
	-- first), and the one last asked for (`copy`).
	W.real_wanted = {}
	function W.real_copy(u)
		local kept = W.real_copies[u]
		if kept ~= nil then return kept or nil end
		if W.real_wanted[u] then return W.real_for_sale(u, W.real_wanted[u]) end
		local options, places, made_up = {}, {}, false
		for _, line in ipairs(u.item.explicitModLines or {}) do
			local facts = line.variantList and W.roll_facts(line.line)
			if facts then
				if facts.rolls then options[#options + 1] = { line = line.line, facts = facts } end
				if u.item:CheckModLineVariant(line) then
					places[facts.side] = (places[facts.side] or 0) + 1
					made_up = made_up or not facts.rolls
				end
			end
		end
		if not made_up then
			W.real_copies[u] = u
			return u
		end
		-- Too dear at its cheapest: nothing to work out.
		if not affordable(u, "Jewels", true) then
			W.real_copies[u] = false
			return nil
		end
		-- Any socket will do, as these mods have no radius: one the tree
		-- has, else one counted as allocated for the try.
		local slot
		for _, s in ipairs(tree_sockets()) do
			if itemsTab:IsItemValidForSlot(u.item, s.slotName)
				and (not slot or spec.allocNodes[s.nodeId] and not spec.allocNodes[slot.nodeId]) then slot = s end
		end
		if not slot then return nil end
		local node = spec.nodes[slot.nodeId]
		local add = not node.alloc and { [node] = true } or nil
		-- (Guards aside: another change may make up for what one mod
		-- breaks. The jewel itself is held to them when it's tried.)
		local was_unguarded = W.unguarded
		W.unguarded = true
		local function worth(lines)
			local out = calc({ repSlotName = slot.slotName, repItem = W.copy_with(u, lines), addNodes = add })
			return out and score(out)
		end
		local bare = worth({})
		for _, o in ipairs(options) do
			-- (Stopped half way, the run ends: what's here isn't kept.)
			if time_up() then
				W.unguarded = was_unguarded
				return nil
			end
			o.gain = (bare and worth({ o.line }) or -math.huge) - (bare or 0)
		end
		W.unguarded = was_unguarded
		table.sort(options, function(x, y)
			if x.gain ~= y.gain then return x.gain > y.gain end
			return x.line < y.line
		end)
		local lines, groups = {}, {}
		for _, o in ipairs(options) do
			local f = o.facts
			-- An item never has two mods of one group.
			if o.gain > 1e-4 * math.max(1, math.abs(bare or 0)) and (places[f.side] or 0) > 0
				and not groups[f.group or o.line] then
				places[f.side] = places[f.side] - 1
				groups[f.group or o.line] = true
				lines[#lines + 1] = o.line
			end
		end
		W.real_wanted[u] = { lines = lines }
		return W.real_for_sale(u, W.real_wanted[u])
	end
	-- The copy with the most of those mods that somebody sells within the
	-- budget. Nil too while that isn't known: a long search held back by
	-- the site's limits asks again later (W.copy_of), so that isn't kept.
	function W.real_for_sale(u, wanted)
		local lines = wanted.lines
		while #lines > 0 do
			local copy = wanted.copy
			if not copy then
				copy = { name = u.name, item = W.copy_with(u, lines), made = true }
				local traits = setmetatable({}, { __jsontype = "array" })
				for _, line in ipairs(copy.item.explicitModLines) do
					traits[#traits + 1] = StripEscapes(itemLib.applyRange(line.line, line.range or 0.5))
				end
				W.copy_facts[copy] = { traits = traits, shared = false }
				wanted.copy = copy
			end
			local told = #notes
			local sold = W.copy_of(copy)
			local most = budget_of("Jewels")
			if sold.price and (most <= 0 or sold.price <= most) then
				W.real_copies[u] = copy
				return copy
			end
			if not sold.price and not sold.none then return nil end
			lines[#lines], wanted.copy = nil, nil
			-- What's said of it is only worth reading of the last one.
			while #lines > 0 and #notes > told do notes[#notes] = nil end
		end
		W.real_copies[u] = false
		return nil
	end
	-- PoB's uniques as the search tries them: jewels only as copies that
	-- can exist.
	function W.jewel_uniques()
		local list = {}
		for _, u in ipairs(optimizer_uniques()) do
			local level = u.item.requirements and u.item.requirements.level or 0
			if u.item.type == "Jewel" and (allow_higher or level <= character) then
				list[#list + 1] = W.real_copy(u)
			end
		end
		return list
	end
	-- The edit that puts a unique on in the plan: PoB's own by its name,
	-- a copy made here by its text (by name the plan would get PoB's, with
	-- the mods that can't be had).
	function W.put_on(u, name, active)
		local change = { kind = "add_item", source = "unique", name = u.name, wear = true, slot = name, active = active }
		if u.made then change.source, change.name, change.item = "text", nil, u.item:BuildRaw() end
		return change
	end

	-- What may go in a socket not yet allocated: PoB's unique jewels (the
	-- character's level, the Jewels budget; one already worn left out, as
	-- PoB's item objects are shared between tries) and the build's own
	-- radius jewels.
	local function jewel_candidates()
		local list = {}
		local worn = {}
		for _, slot in ipairs(itemsTab.orderedSlots or {}) do
			if (slot.selItemId or 0) ~= 0 then worn[slot.selItemId] = true end
		end
		for _, u in ipairs(W.jewel_uniques()) do
			local item = u.item
			local level = item.requirements and item.requirements.level or 0
			if item.type == "Jewel" and not (item.id and worn[item.id] and itemsTab.items[item.id] == item)
				and (allow_higher or level <= character) and affordable(u, "Jewels")
				-- (No slot yet: these go in sockets still to be allocated,
				-- so every copy worn now is worn elsewhere.)
				and not copies.useless(b, nil, item) then
				list[#list + 1] = { u = u, item = item }
			end
		end
		for _, own in ipairs(own_radius_jewels()) do list[#list + 1] = own end
		return list
	end
	-- PoB's numbers with `cand` in `slot` (and the passives `add` allocated
	-- too): a jewel being moved is taken out of its socket for the try.
	local function try_jewel(slot, cand, add)
		local from = cand.from
		local was = from and from.selItemId
		if from then from.selItemId = 0 end
		local output = calc({ repSlotName = slot.slotName, repItem = cand.item, addNodes = add })
		if from then from.selItemId = was end
		return output
	end
	-- A socket's item changed by the search, kept on the move as an edit
	-- (slot, before, after, what was spent there): a respec batch the
	-- search keeps is worked out again row by row (restate_respec), and
	-- one it gives up is undone; both need the jewels as they were.
	-- Kept beside the moves, not in them: a move goes to the app as JSON,
	-- and a slot is one of PoB's objects (functions and all).
	local slot_edits = setmetatable({}, { __mode = "k" })
	local function slot_edit(slot, id)
		local name = slot.slotName
		if slots_saved[name] == nil then slots_saved[name] = slot.selItemId or 0 end
		local e = { slot = slot, before = slot.selItemId or 0, after = id, spent = spent[name] }
		slot.selItemId = id
		return e
	end
	-- Puts `cand` in `slot` and records it (`output`: PoB's numbers then;
	-- `label`: the socket as the row names it). A unique is added to the
	-- build as unique_phase adds one; one of the build's own jewels is
	-- worn there (by its id), taken out of its old socket first as a row
	-- of its own (that row's loss and this one's gain add up to the move).
	local function place_jewel(slot, cand, output, quiet, label)
		if cand.u then
			local id = 1000000 + #moves + 1
			while itemsTab.items[id] do id = id + 1 end
			local item = cand.item
			item.id = id
			itemsTab.items[id] = item
			temp_items[id] = true
			local e = slot_edit(slot, id)
			record("jewel", string.format("%s in %s", W.named(cand.u), label),
				W.put_on(cand.u, slot.slotName),
				output, quiet)
			W.priced_move(cand.u)
			spent[slot.slotName] = moves[#moves].price or 0
			slot_edits[moves[#moves]] = { e }
			return
		end
		local name = cand.item.title or cand.item.name or "the jewel"
		if cand.from then
			local e = slot_edit(cand.from, 0)
			local bare = calc({})
			record("jewel", string.format("Take %s out of the jewel socket %s", name, cand.from.nodeId),
				{ kind = "unequip", slot = cand.from.slotName }, bare or output, true)
			slot_edits[moves[#moves]] = { e }
		end
		local e = slot_edit(slot, cand.item.id)
		record("jewel", string.format("%s %s %s", name, cand.from and "moved to" or "(from the build's items) in", label),
			{ kind = "wear", slot = slot.slotName, id = tonumber(cand.item.id) or cand.item.id }, output, quiet)
		slot_edits[moves[#moves]] = { e }
	end
	-- The build's own radius jewels moved to an allocated socket that's
	-- empty (one worn nowhere put in one), while that gains. A socket
	-- not yet allocated costs points: `spend` tries those.
	local function move_own_jewels()
		local improved = false
		for _ = 1, 8 do
			if time_up() then break end
			local best, best_slot, best_out, best_score
			local sockets = tree_sockets()
			for _, cand in ipairs(own_radius_jewels()) do
				for _, slot in ipairs(sockets) do
					if slot ~= cand.from and spec.allocNodes[slot.nodeId] and (slot.selItemId or 0) == 0
						and itemsTab:IsItemValidForSlot(cand.item, slot.slotName) then
						local output = try_jewel(slot, cand, nil)
						if output and allowed(output) then
							local s = score(output)
							if better(s) and (not best_score or s > best_score) then
								best, best_slot, best_out, best_score = cand, slot, output, s
							end
						end
					end
				end
			end
			if not best then break end
			place_jewel(best_slot, best, best_out, false, "the jewel socket " .. best_slot.nodeId)
			improved = true
		end
		return improved
	end

	-- PoB's unique jewels (radius ones too: PoB works out what they do to
	-- the passives around) in the tree's allocated jewel sockets, then the
	-- build's own radius jewels moved to an allocated socket that's empty
	-- (see move_own_jewels). Sockets not yet allocated are tried by the
	-- passives' spending (jewel_spots, in `spend`): reaching one costs
	-- points, so it competes per point with the passives themselves.
	local function jewel_phase()
		if not req.jewels then return false end
		local slots, labels = {}, {}
		for _, slot in ipairs(itemsTab.orderedSlots or {}) do
			if slot.nodeId and spec.allocNodes[slot.nodeId] and slot.slotName:match("^Jewel")
				and not slot.parentSlot and searched(slot.slotName) and not W.jewel_holds(slot) then
				slots[#slots + 1] = slot
				labels[slot.slotName] = "the jewel socket " .. slot.nodeId
			end
		end
		if #slots == 0 then return false end
		local placed = unique_phase(slots, "jewel", labels)
		local moved = move_own_jewels()
		return placed or moved
	end

	-- Changes to an item the build wears (an anoint, socketables): tried
	-- as a copy in its slot; the edit is of the build's own item, its whole
	-- text each time (so later edits of it carry the earlier ones). An
	-- item the search put in (a unique) is changed in its own move: that
	-- move puts in the item's text as edited, its gain counted again.
	local edit_origin = {}
	local function own_item(slot)
		local id = slot.selItemId
		if not id or id == 0 then return nil end
		if temp_items[id] then return edit_origin[id] end
		return id
	end
	-- Whether the build's item `origin` is also worn in a slot other than
	-- `slot` (as the search started: a slot it changed counts by what it
	-- held). PoB lets one item sit in two slots: the test build wears its
	-- crossbow in Weapon 1 and Weapon 1 Swap, both item 13. The search
	-- tries an edit in one slot (PoB's repSlotName: that slot alone), so
	-- the other keeps the item as it was; an edit of item 13 played back
	-- changed both. Found on PoB 0.27 (2026-12-20): set 2's crossbow got
	-- Greater Tempered Runes in place of Greater Iron Runes, which as an
	-- edit of item 13 also took set 1's Farrul's and Fenumus' runes out
	-- (set 1 1,349 as searched, 1,145 put in the plan).
	local function worn_elsewhere(slot, origin)
		for other_name, other in pairs(itemsTab.slots) do
			if other ~= slot then
				local held = slots_saved[other_name]
				if held == nil then held = other.selItemId end
				if held == origin then return true end
			end
		end
		return false
	end
	local function wear_edited(slot, item, kind, text, output, added)
		local name = slot.slotName
		local origin = own_item(slot)
		-- An item worn in another slot too: the edit is a copy of its own
		-- for this slot (put in, worn there), the other slot's left as it
		-- is, as the search counted it.
		local twin = origin and worn_elsewhere(slot, origin)
		local put_in
		if not origin or twin then
			for i = #moves, 1, -1 do
				local c = moves[i].change
				if c.kind == "add_item" and c.slot == name then put_in = moves[i] break end
			end
			if not put_in and not twin then return false end
		end
		if slots_saved[name] == nil then slots_saved[name] = slot.selItemId or 0 end
		-- (A bought item with a rune put in is still that listing.)
		local was = itemsTab.items[slot.selItemId or 0]
		item.poe2_listing = was and was.poe2_listing
		item.poe2_bound = was and was.poe2_bound
		local id = 1000000 + #moves + 1
		while itemsTab.items[id] do id = id + 1 end
		item.id = id
		itemsTab.items[id] = item
		temp_items[id] = true
		edit_origin[id] = origin
		slot.selItemId = id
		if put_in then
			local c = put_in.change
			c.source, c.name, c.item = "text", nil, item:BuildRaw()
			put_in.text = put_in.text .. added
			put_in.gain = gain_text(move_from[put_in] or current, output)
			put_in.score_after, put_in.sides = score(output), W.sides(output)
			put_in.lines = W.item_lines(c, move_from[put_in] or current, output)
			current, current_score = output, score(output)
			committed()
			return put_in
		end
		if twin then
			record(kind, text, { kind = "add_item", source = "text", item = item:BuildRaw(), wear = true, slot = name }, output)
		else
			record(kind, text, { kind = "edit_item", id = origin, item = item:BuildRaw(), slot = name }, output)
		end
		-- The move made (or changed), for its price.
		return moves[#moves]
	end
	-- The slots worn with an item of the build's own, for `edit`.
	local function own_slots(fits)
		local list = {}
		for _, slot in ipairs(itemsTab.orderedSlots or {}) do
			local name = slot.slotName
			local worn = itemsTab.items[slot.selItemId or 0]
			local ours = own_item(slot) or temp_items[slot.selItemId]
			-- A slot left alone keeps its item as it is (no anoint, no rune).
			if W.in_play(slot) and worn and ours and searched(name) and fits(worn, slot) then
				list[#list + 1] = slot
			end
		end
		return list
	end

	-- Says once why a kind of change wasn't tried (the phases run every
	-- round). A search that tried nothing otherwise read as one where
	-- nothing was worth having: Ches, 2026-12-23, with only Anoints ticked,
	-- a budget on the amulet and no emotion priced.
	W.why_not = {}
	function W.note_once(text)
		if W.why_not[text] then return end
		W.why_not[text] = true
		notes[#notes + 1] = text
	end
	-- What a budget left out, in words: `cheapest` is the lowest price of
	-- those that were priced (nil: none was).
	function W.over_budget(what, slot_name, cheapest)
		local most, had = budget_of(slot_name), spent[slot_name] or 0
		if not cheapest then
			return string.format("%s weren't tried on %s: it has a budget, and poe.ninja's prices for them are missing.",
				what, slot_name)
		end
		-- In the prices' currency, which the budgets came converted to.
		local currency = req.currency and req.currency ~= "" and (" " .. req.currency) or ""
		return string.format("%s weren't tried on %s: the cheapest costs %.4g%s, over the slot's budget (%.4g%s%s).",
			what, slot_name, cheapest, currency, most, currency,
			had > 0 and string.format(", %.4g of it spent", had) or "")
	end

	-- Anoints: each notable the game's recipes give, on each item that
	-- can be anointed (an amulet), the best one kept.
	local function anoint_phase()
		if not req.anoints then return false end
		local notables = anointable_notables(b)
		if #notables == 0 then
			if not anoints_known() then
				notes[#notes + 1] = "Anoints weren't tried: the game's recipes weren't found (the game's files are read for them)."
			end
			return false
		end
		local improved = false
		local slots = own_slots(function(worn) return is_anointable(worn) end)
		if #slots == 0 then
			W.note_once(searched("Amulet")
				and "Anoints weren't tried: the build wears no amulet to anoint."
				or "Anoints weren't tried: the Amulet slot is set to be left alone.")
		end
		for _, slot in ipairs(slots) do
			if time_up() then break end
			-- Whether any notable was open to it, whether the budget let one
			-- be tried, and the cheapest it turned away (for the note).
			local open, in_budget, cheapest = false, false, nil
			local worn = itemsTab.items[slot.selItemId]
			local now = {}
			for _, n in ipairs(itemsTab:getAnoint(worn)) do now[n] = true end
			local best, best_out, best_score
			for _, node in ipairs(notables) do
				if time_up() then break end
				local fits, price = false, nil
				if not spec.allocNodes[node.id] and not now[node.dn] then
					fits, price = anoint_fits(slot.slotName, node)
					open = true
					in_budget = in_budget or fits
					if not fits and price then cheapest = math.min(cheapest or price, price) end
				end
				if fits then
					local item = anointed(worn, node.dn)
					local output = calc({ repSlotName = slot.slotName, repItem = item })
					if output and allowed(output) then
						local s = score(output)
						if better(s) and (not best_score or s > best_score) then
							best, best_out, best_score = { node = node, item = item, price = price }, output, s
						end
					end
				end
			end
			-- Not once this search has anointed it: a later round finding
			-- the rest of the budget too small is no news.
			if open and not in_budget and not edit_origin[slot.selItemId] then
				W.note_once(W.over_budget("Anoints", slot.slotName, cheapest))
			end
			local move = best and wear_edited(slot, best.item, "anoint",
					string.format("Anoint %s with %s (%s)", worn.name or slot.slotName, best.node.dn,
						table.concat(best.node.recipe, ", ")),
					best_out,
					string.format(", anointed with %s (%s)", best.node.dn, table.concat(best.node.recipe, ", ")))
			if move then
				-- Its emotions' price, on its own move or added to the bought
				-- amulet's, and counted against the slot (as a rune's).
				if best.price then move.price = (move.price or 0) + best.price end
				spent[slot.slotName] = (spent[slot.slotName] or 0) + (best.price or 0)
				improved = true
			end
		end
		return improved
	end

	-- Socketables: each rune, soul core or idol PoB lets go in an item, in
	-- each socket the build's own items have, as PoB's rune lists set them
	-- (sockets holding the same thing are tried once). The best one at a
	-- time, while one gains.
	-- The sockets that can't be touched: those with a socket-bound rune on
	-- the item as it really is, the build's own item or the listing bought
	-- (`poe2_bound`, noted when it was). One this search put in, or copied
	-- onto a listing, isn't in the game yet, so a better one may still
	-- take its place.
	local function fixed_sockets(slot, worn)
		if worn.poe2_bound then return worn.poe2_bound end
		local origin = own_item(slot)
		return origin and bound_sockets(itemsTab.items[origin]) or {}
	end
	local function socketed(worn, at, name)
		local item = new("Item"):Item(worn:BuildRaw())
		item.id = worn.id
		item.runes[at] = name
		item:UpdateRunes()
		item:BuildAndParseRaw()
		return item
	end
	local function socket_phase()
		if not req.socketables then return false end
		local improved = false
		local valid = {}
		-- For the note when a slot's budget let none be tried, as anoints'.
		-- By slot, over the first pass only: later ones have spent some.
		local turned_away, let_in = {}, {}
		for pass = 1, 24 do
			if time_up() then break end
			local best, best_out, best_score
			-- Limited socketables worn now (each round: the last move may
			-- have added one). One whose limit is reached isn't tried,
			-- unless it goes in place of one counting against the same
			-- limit (that frees its place). Ches (2026-12-19): the
			-- optimizer put two of a "Limited to: 1" in one item.
			local worn_limited = augments_worn(b)
			local function within_limit(name, now)
				local key, limit = augment_limit(name)
				if not key then return true end
				local n = worn_limited[key] or 0
				if augment_limit(now) == key then n = n - 1 end
				return n < limit
			end
			-- A socketable the character can wear: PoB raises an item's
			-- level requirement to its runes' own (Item.lua, runeLevel),
			-- so a level 50 rune made Ches's level 46 dagger unwearable
			-- (2026-12-19). With "above the character's level" ticked,
			-- any.
			local function rune_wearable(name)
				if allow_higher then return true end
				local needs = 0
				for _, slot_data in pairs(data.itemMods.Runes[name] or {}) do
					needs = math.max(needs, tonumber(slot_data.levelReq) or 0)
				end
				return needs <= character
			end
			local slots = own_slots(function(worn, slot)
				return (worn.itemSocketCount or 0) > 0 and not slot.nodeId
					and not OPT_SKIP_SLOTS[slot.slotName:match("^(%a+)") or ""]
					and not bejewelled(worn)
			end)
			for _, slot in ipairs(slots) do
				local worn = itemsTab.items[slot.selItemId]
				local runes = valid[worn.name]
				if not runes then
					runes = {}
					for _, r in ipairs(itemsTab:GetValidRunesForItem(worn)) do
						if r.name ~= "None" then runes[#runes + 1] = r.name end
					end
					valid[worn.name] = runes
				end
				local tried_with = {}
				local fixed = fixed_sockets(slot, worn)
				for at = 1, worn.itemSocketCount do
					local now = worn.runes[at] or "None"
					if not fixed[at] and not tried_with[now] then
						tried_with[now] = true
						for _, name in ipairs(runes) do
							if time_up() then break end
							local fits, price = false, nil
							if name ~= now and within_limit(name, now) and rune_wearable(name) then
								fits, price = socketable_fits(slot.slotName, name)
								if fits then
									let_in[slot.slotName] = true
								elseif pass == 1 then
									local t = turned_away[slot.slotName] or {}
									turned_away[slot.slotName] = t
									if price then t.cheapest = math.min(t.cheapest or price, price) end
								end
							end
							if fits then
								local item = socketed(worn, at, name)
								local output = calc({ repSlotName = slot.slotName, repItem = item })
								if output and allowed(output) then
									local s = score(output)
									if better(s) and (not best_score or s > best_score) then
										best = { slot = slot, item = item, name = name, now = now, worn = worn, price = price }
										best_out, best_score = output, s
									end
								end
							end
						end
					end
				end
			end
			-- In the inventory's order, not `pairs`', so two runs read alike.
			if pass == 1 and round <= 1 then
				if #slots == 0 then
					W.note_once("Socketables weren't tried: no item in a slot being searched has a socket.")
				end
				for _, slot in ipairs(slots) do
					local away = turned_away[slot.slotName]
					if away and not let_in[slot.slotName] then
						W.note_once(W.over_budget("Socketables", slot.slotName, away.cheapest))
					end
				end
			end
			if not best then break end
			local text = best.now == "None"
				and string.format("%s in an empty socket of %s", best.name, best.worn.name)
				or string.format("%s in place of %s in %s", best.name, best.now, best.worn.name)
			local move = wear_edited(best.slot, best.item, "socket", text, best_out,
				best.now == "None" and string.format(", %s in an empty socket", best.name)
					or string.format(", %s in place of %s", best.name, best.now))
			if not move then
				break
			end
			-- Its price: on its own move (an edit of an item worn), or added
			-- to the bought item's it went in. Counted against the slot.
			if best.price then
				move.price = (move.price or 0) + best.price
			end
			local slot_name = best.slot.slotName
			spent[slot_name] = (spent[slot_name] or 0) + (best.price or 0)
			improved = true
		end
		return improved
	end

	-- Rare items: for each slot, the bases a rare can be on (the one worn,
	-- and the best of each kind the character can wear), each filled one
	-- mod at a time with the base's own prefixes and suffixes (three of
	-- each, one of a family, as the game rolls them), each at the highest
	-- tier the character can wear (an item asks for 80% of its highest
	-- mod's level), rolled mid-range. What's added first is what the build
	-- is short of (resistances, attributes... that must not drop), then
	-- what gains most. The best rare of a slot is worn if it beats what's
	-- there.
	-- Mid-range rolls: a rare you'd buy rarely has every mod at the top
	-- of its range, and the price check searches from the rolls down, so
	-- a middle roll finds items that are actually listed. PoB's own
	-- default for a crafted affix is 0.5 too.
	local RARE_ROLL = 0.5
	-- The highest mod level the character can wear: PoB (Item:Craft)
	-- and the game ask for floor(0.8 * the highest mod level), so a mod of
	-- level L fits a character of level floor(0.8 * L) or more. With
	-- "above the character's level" ticked, any tier.
	local rare_tier_cap = allow_higher and 1000 or math.floor((character + 1) / 0.8 - 1e-9)
	-- How far a build is from what mustn't get worse (0: nowhere). A rare
	-- is built from a blank base, which at first loses whatever the worn
	-- item gave (resistances above all), so `allowed` would refuse every
	-- partial rare; this measures how far off it is instead, so the
	-- greedy fill can close that gap first and then go after the goal.
	local function shortfall(output)
		local v = W.shortfall_one(output)
		if W.dual then
			local o2 = W.pair_of[output]
			if not o2 then return math.huge end
			v = v + W.shortfall_two(o2)
		end
		return v
	end
	-- A base's mods on offer: each family's highest tier the character can
	-- wear, of those its base can roll.
	function long_fns.rare_offer(item)
		local best = {}
		for id, mod in pairs(item.affixes or {}) do
			if (mod.type == "Prefix" or mod.type == "Suffix") and mod.group and mod[1]
				and (mod.level or 0) <= rare_tier_cap and item:GetModSpawnWeight(mod) > 0 then
				local had = best[mod.group]
				if not had or (mod.level or 0) > (had.mod.level or 0) then
					best[mod.group] = { id = id, mod = mod }
				end
			end
		end
		local list = {}
		for _, m in pairs(best) do list[#list + 1] = m end
		table.sort(list, function(x, y) return x.id < y.id end)
		return list
	end
	-- A rare of the base with these mods.
	local function rare_of(entry, picks)
		local item = new_item(b, { source = "base", name = entry.label })
		item.rarity = "RARE"
		-- The sockets the game lets an uncorrupted item of its kind have
		-- (Artificer's Orbs add up to it): two on a two-handed weapon or a
		-- body armour, one on anything else that takes them. PoB's blank
		-- base gets its base's socketLimit (3 or 4 in 0.26: the most with
		-- a Vaal Orb's extra and more), and the socket phase then filled
		-- them all: Ches's long search (2026-12-19) crafted a dagger with
		-- three runes, which no one-handed weapon can hold uncorrupted.
		local tags = entry.base.tags or {}
		local most = (tags.twohand or entry.base.type == "Body Armour") and 2 or 1
		while #item.sockets > most do item.sockets[#item.sockets] = nil end
		if item.itemSocketCount and item.itemSocketCount > #item.sockets then
			item.itemSocketCount = #item.sockets
		end
		-- A made-up name: the item isn't a real listing, and the app
		-- (inventory, price check) shows this name for it.
		item.title = "Optimizer's Pick"
		local level = entry.base.req and entry.base.req.level or 0
		local top = level
		for _, p in ipairs(picks) do
			local mod = p.mod
			top = math.max(top, mod.level or 0)
			level = math.max(level, math.floor((mod.level or 0) * 0.8))
			for _, line in ipairs(mod) do
				local modLine = { line = line, range = RARE_ROLL, modTags = mod.modTags or {} }
				modLine[mod.type:lower()] = true
				item.explicitModLines[#item.explicitModLines + 1] = modLine
			end
		end
		item.itemLevel = math.max(1, top)
		item.requirements.level = level
		item:BuildAndParseRaw()
		return item
	end
	-- The bases a rare is tried on in a slot: the worn one's, and of its
	-- kind the best of each sort (armour, evasion... the highest level
	-- the character can wear); every one for jewellery (their implicits
	-- differ). A weapon is of the kind worn.
	function long_fns.rare_bases(slot, worn)
		local list, seen = {}, {}
		local function add(entry)
			if entry and not seen[entry.label] then
				seen[entry.label] = true
				list[#list + 1] = entry
			end
		end
		-- (The worn base only if the slot may still take its kind:
		-- slot_kinds can lock a crossbow hand to bows.)
		if worn and worn.base and worn.baseName and kind_ok(slot.slotName, nil, worn.base) then
			for _, l in pairs(data.itemBaseLists) do
				for _, entry in ipairs(l) do
					if entry.base == worn.base then add(entry) end
				end
			end
		end
		local name = slot.slotName
		local weapon = name:match("^Weapon")
		-- A weapon slot with kinds set (slot_kinds) looks at every base
		-- list of those kinds (IsItemValidForSlot below keeps those it can
		-- hold); without, at the kind worn, its sub-type too (nothing worn:
		-- nothing to go by).
		local kinds = weapon and kinds_for(name)
		if weapon and not kinds and not (worn and worn.base) then return list end
		local per_kind = {}
		for kind, l in pairs(data.itemBaseLists) do
			for _, entry in ipairs(l) do
				local base = entry.base
				local tags = base.tags or {}
				local req = base.req and base.req.level or 0
				local same
				if not weapon then
					same = true
				elseif kinds then
					same = kind_ok(name, nil, base)
				else
					same = worn.base.type == base.type and worn.base.subType == base.subType
				end
				if same and not tags.not_for_sale and not tags.demigods and (allow_higher or req <= character) then
					per_kind[kind] = per_kind[kind] or {}
					table.insert(per_kind[kind], entry)
				end
			end
		end
		for _, l in pairs(per_kind) do
			table.sort(l, function(x, y)
				local lx, ly = x.base.req and x.base.req.level or 0, y.base.req and y.base.req.level or 0
				if lx ~= ly then return lx > ly end
				return x.label < y.label
			end)
			local first = l[1]
			if first then
				local probe = rare_of(first, {})
				if W.fits(probe, name) then
					local jewellery = first.base.type == "Ring" or first.base.type == "Amulet" or first.base.type == "Belt"
					local keep_n = jewellery and #l or (weapon and 3 or 1)
					for i = 1, math.min(keep_n, #l) do add(l[i]) end
				end
			end
		end
		return list
	end
	-- The best rare of a base for a slot, as PoB works it out, and its
	-- output: mods added one at a time, the most needed first.
	function long_fns.best_rare(slot, entry)
		local name = slot.slotName
		local blank = rare_of(entry, {})
		if not W.fits(blank, name) then return nil end
		local offer = long_fns.rare_offer(blank)
		local picks, used = {}, {}
		local counts = { Prefix = 0, Suffix = 0 }
		local out = calc({ repSlotName = name, repItem = blank })
		if not out then return nil end
		local at_short, at_score = shortfall(out), score(out)
		local item = blank
		local shortlist = nil
		for _ = 1, 6 do
			if time_up() then break end
			local best, best_item, best_out, best_short, best_score
			local ranked = {}
			for _, m in ipairs(shortlist or offer) do
				if time_up() then break end
				if not used[m.mod.group] and counts[m.mod.type] < 3 then
					picks[#picks + 1] = m
					local candidate = rare_of(entry, picks)
					picks[#picks] = nil
					local o = calc({ repSlotName = name, repItem = candidate })
					if o then
						local sh, s = shortfall(o), score(o)
						ranked[#ranked + 1] = { m = m, short = sh, s = s }
						local wins = not best_short or sh < best_short - 1e-9
							or (math.abs(sh - best_short) <= 1e-9 and s > best_score)
						if wins then best, best_item, best_out, best_short, best_score = m, candidate, o, sh, s end
					end
				end
			end
			-- Later mods only from the first step's best (by gain, and by
			-- what they make up for): a slot offers 30-60 families and each
			-- try is a full PoB calculation (~6 ms), so trying every family
			-- at all six steps costs minutes per base. Mods rarely gain
			-- much more next to others than on their own; the shortfall
			-- list keeps resistances and attributes in reach.
			if not shortlist then
				shortlist = {}
				local seen = {}
				local function take(list, n)
					for i = 1, math.min(n, #list) do
						if not seen[list[i].m] then seen[list[i].m] = true shortlist[#shortlist + 1] = list[i].m end
					end
				end
				table.sort(ranked, function(x, y) return x.s > y.s end)
				take(ranked, 14)
				table.sort(ranked, function(x, y) return x.short < y.short end)
				take(ranked, 10)
			end
			if not best then break end
			local gains = best_short < at_short - 1e-9
				or (best_short <= at_short + 1e-9 and best_score > at_score + 1e-9 * math.max(1, math.abs(at_score)))
			if not gains then break end
			picks[#picks + 1] = best
			used[best.mod.group] = true
			counts[best.mod.type] = counts[best.mod.type] + 1
			item, out, at_short, at_score = best_item, best_out, best_short, best_score
		end
		if #picks == 0 then return nil end
		return { item = item, out = out, picks = picks, entry = entry }
	end
	-- What the app needs to search the trade site for one like it: the
	-- base, levels, and each mod's lines as rolled.
	function long_fns.rare_facts(r)
		local function rolled(line, range)
			return StripEscapes(itemLib.applyRange(line, range or RARE_ROLL))
		end
		local implicits = setmetatable({}, { __jsontype = "array" })
		for _, modLine in ipairs(r.item.implicitModLines or {}) do
			implicits[#implicits + 1] = rolled(modLine.line, modLine.range)
		end
		local mods = setmetatable({}, { __jsontype = "array" })
		-- Prefixes first, as the game lists them.
		local ordered = {}
		for _, p in ipairs(r.picks) do if p.mod.type == "Prefix" then ordered[#ordered + 1] = p end end
		for _, p in ipairs(r.picks) do if p.mod.type ~= "Prefix" then ordered[#ordered + 1] = p end end
		for _, p in ipairs(ordered) do
			local lines = setmetatable({}, { __jsontype = "array" })
			for _, line in ipairs(p.mod) do lines[#lines + 1] = rolled(line) end
			mods[#mods + 1] = { kind = p.mod.type:lower(), lines = lines }
		end
		return {
			base = r.item.baseName,
			item_level = r.item.itemLevel,
			level = r.item.requirements.level,
			implicits = implicits,
			mods = mods,
		}
	end
	local rare_kept = {}
	function long_fns.crafted_phase()
		local improved = false
		local done = {}
		for _ = 1, 12 do
			if time_up() then break end
			local best, best_score
			for _, slot in ipairs(itemsTab.orderedSlots or {}) do
				if time_up() then break end
				local name = slot.slotName
				local kind = name:match("^(%a+)")
				if W.in_play(slot) and not done[name] and not name:match("^Jewel") and not slot.parentSlot
					and not slot.nodeId and not OPT_SKIP_SLOTS[kind] and searched(name)
					and not locked[name] then
					local worn = itemsTab.items[slot.selItemId or 0]
					-- After the first look, a slot's best two bases only: later
					-- rounds (after gems, passives... changed) rebuild the rare,
					-- and looking at every base again would repeat most of the
					-- first round's cost for little change in which base wins.
					local bases = rare_kept[name] or long_fns.rare_bases(slot, worn)
					local found = {}
					for _, entry in ipairs(bases) do
						if time_up() then break end
						local r = long_fns.best_rare(slot, entry)
						if r then
							found[#found + 1] = { entry = entry, s = score(r.out), ok = allowed(r.out) }
							if r.out and allowed(r.out) and better(score(r.out)) then
								local s = score(r.out)
								if not best_score or s > best_score then best, best_score = { r = r, slot = slot }, s end
							end
						end
					end
					if not rare_kept[name] and not time_up() then
						table.sort(found, function(x, y)
							if x.ok ~= y.ok then return x.ok end
							return x.s > y.s
						end)
						local keep_list = {}
						for i = 1, math.min(2, #found) do keep_list[i] = found[i].entry end
						rare_kept[name] = keep_list
					end
				end
			end
			if not best then break end
			local slot, r = best.slot, best.r
			local name = slot.slotName
			if slots_saved[name] == nil then slots_saved[name] = slot.selItemId or 0 end
			local id = 1000000 + #moves + 1
			while itemsTab.items[id] do id = id + 1 end
			r.item.id = id
			itemsTab.items[id] = r.item
			temp_items[id] = true
			slot.selItemId = id
			record("rare", string.format("A rare %s in %s", r.item.baseName, name),
				{ kind = "add_item", source = "text", item = r.item:BuildRaw(), wear = true, slot = name }, r.out)
			moves[#moves].rare = long_fns.rare_facts(r)
			-- Crafted: no price known (its runes start the slot's count).
			spent[name] = 0
			done[name] = true
			improved = true
		end
		return improved
	end

	-- Rares bought on the trade site (the default since 2026-12-18: Ches
	-- found a crafted dagger took 7 minutes and asked for the Trader's
	-- way instead, keeping crafting as a choice). For each slot, PoB's own
	-- weighted search (its Trader's "Find best", made on the build as the
	-- search has it then) goes to the app, which sends it to the trade
	-- site and answers with the listings' texts; each is then tried in
	-- the slot like any other change, and the best that keeps the guards
	-- is bought.
	-- Why each slot is searched once a run and its listings kept: the
	-- trade site's limits allow a few searches a minute, and a search
	-- round after round would spend them on near-identical answers. The
	-- kept listings are tried again each round (cheap: one calculation
	-- each), so a later round's gems or passives still change the pick.
	local trade_listings = {}  -- slot name -> its listings, or false: none
	local trade_off = nil      -- why the trade site is asked no more this run
	-- slot name -> CPU time it may be searched again (long search); a table
	-- field, not a local: ops.optimize is near LuaJIT's 200-locals limit.
	long_fns.trade_retry = {}
	-- The slot wearing a listing (the site's id), or nil. Read from the
	-- items worn now, each bought one marked with its listing: a list kept
	-- beside them went wrong whenever something else took the slot or the
	-- long search went back to its seed (2026-12-24: one ring bought for
	-- both slots, and one kept from a slot by a try long over).
	function long_fns.wears_listing(id)
		for _, slot in ipairs(itemsTab.orderedSlots or {}) do
			local item = itemsTab.items[slot.selItemId or 0]
			if item and item.poe2_listing == id then return slot.slotName end
		end
		return nil
	end
	-- What the search is weighted by: the goal, as PoB's Trader weighs.
	function long_fns.trade_weights()
		-- The slider's shares are the weights: PoB adds up each stat's
		-- ratio to the build's times its weight. (A kept search from
		-- before the slider goes on searching as it did.)
		if req.balance and goal ~= "defence" and goal ~= "both" then
			local list = {}
			local share = math.max(0, math.min(1, tonumber(req.balance) or 1))
			if share > 0 then list[1] = { stat = entry and goal or "FullDPS", weight = share } end
			if share < 1 then
				list[#list + 1] = {
					stat = W.recovery and RECOVERY_STAT or "TotalEHP", weight = 1 - share, seconds = W.recovery,
				}
			end
			return list
		end
		if goal == "defence" then return { { stat = "TotalEHP", weight = 1 } } end
		if goal == "both" then
			return { { stat = "FullDPS", weight = 1 }, { stat = "TotalEHP", weight = 1 } }
		end
		if entry then return { { stat = goal, weight = 1 } } end
		-- damage and the rotation: PoB's own default (Full DPS, EHP at half).
		return {}
	end
	-- The kinds to search the trade site for in a slot: one search each, as
	-- the site has a category for each. `false`: the kind worn, whatever
	-- the slot. A weapon slot whose kinds are set (slot_kinds) looks for
	-- those: until 2026-12-24 the worn kind was searched for whatever was
	-- set, so "Any kind" found no focus for a shield's place, and an
	-- off-hand locked to focuses threw out every shield it had asked for.
	-- "Any" is held to TRADE_KINDS_MOST searches a slot (the site allows
	-- few a minute): the kind worn, then the likeliest, by what a blank
	-- one of each scores in the build.
	long_fns.trade_kinds_most = 5
	function long_fns.trade_kinds(slot)
		local name = slot.slotName
		local asked = kinds_for(name)
		if not asked then
			-- An empty off-hand nothing can go in (beside a crossbow).
			if name:match("^Weapon 2") and slot.selItemId == 0 and #hands.kinds(b, slot) == 0 then return {} end
			return { false }
		end
		local worn = itemsTab.items[slot.selItemId]
		local own = worn and hands.kind(worn.base)
		local list = {}
		for _, kind in ipairs(hands.kinds(b, slot)) do
			if asked == "any" or asked[hands.type(kind)] then list[#list + 1] = kind end
		end
		if asked ~= "any" or #list <= long_fns.trade_kinds_most then
			-- The kind worn first, if it's among them.
			for i, kind in ipairs(list) do
				if kind == own then table.insert(list, 1, table.remove(list, i)) break end
			end
			return list
		end
		local worth = {}
		for _, kind in ipairs(list) do
			worth[kind] = -math.huge
			for _, blank in ipairs(hands.blanks(kind, not allow_higher and character or 100)) do
				local out = kind ~= own and calc({ repSlotName = name, repItem = blank })
				if out then worth[kind] = math.max(worth[kind], score(out)) end
			end
			if kind == own then worth[kind] = math.huge end
		end
		table.sort(list, function(x, y)
			if worth[x] ~= worth[y] then return worth[x] > worth[y] end
			return x < y
		end)
		local left = {}
		while #list > long_fns.trade_kinds_most do table.insert(left, 1, table.remove(list)) end
		notes[#notes + 1] = string.format("%s: the trade site was searched for %s only, the likeliest kinds. Not for: %s.",
			name, table.concat(list, ", "), table.concat(left, ", "))
		return list
	end
	-- slot name -> the kinds held back, to ask again (long search).
	long_fns.trade_held = {}
	-- The listings to try in a slot, of every kind it may take.
	function long_fns.listings_for(slot)
		local name = slot.slotName
		local had = trade_listings[name]
		local kinds
		-- Kinds held back in a long search (`trade_retry`) are asked again
		-- once their wait is over; anything else stands for the run.
		if had ~= nil and long_fns.trade_retry[name] and os.clock() >= long_fns.trade_retry[name] then
			kinds = long_fns.trade_held[name]
			long_fns.trade_retry[name], long_fns.trade_held[name] = nil, nil
		elseif had ~= nil then
			return had or nil
		end
		if trade_off then return had or nil end
		-- Searched once, whatever comes of it (a failure isn't retried).
		trade_listings[name] = had or false
		kinds = kinds or long_fns.trade_kinds(slot)
		local list, answered = had or {}, had and true or false
		for i, kind in ipairs(kinds) do
			local more, held = long_fns.listings_of(slot, kind)
			if more then
				answered = true
				for _, l in ipairs(more) do list[#list + 1] = l end
			elseif held then
				-- A long search has all the time there is: the other kinds
				-- wait too rather than ask a limiter that has just refused,
				-- and are asked for together a minute later. One that ends
				-- by itself has only this go, and weighing the next kind
				-- may take long enough for the site to allow it.
				if long_req then
					local wait = {}
					for j = i, #kinds do wait[#wait + 1] = kinds[j] end
					long_fns.trade_held[name] = wait
					break
				end
			end
			if trade_off then break end
		end
		if not answered then return nil end
		trade_listings[name] = list
		if #list == 0 then
			notes[#notes + 1] = string.format("%s: the trade site had no listing to try.", name)
		end
		return list
	end
	-- One search: a slot's listings of one kind (`false`: the kind worn).
	-- nil when none came, and then whether it was only held back.
	function long_fns.listings_of(slot, kind)
		local name = slot.slotName
		local what = kind and name .. " (" .. kind .. ")" or name
		local status = type(req.trade_status) == "string" and req.trade_status ~= "" and req.trade_status
			or "securable"
		-- Only what the character can wear now (PoB's Trader's "Max Level"),
		-- as the uniques and crafted rares are held to: Ches's long search on
		-- v0.1.149 bought rares needing level 52-76 for his level 50
		-- character, so every score stood on gear he couldn't equip. "Items
		-- above my level" (higher_level) lifts it, as it does for uniques.
		local level_cap = not allow_higher and character or nil
		local ok, query = pcall(weighted_query, b, slot, {
			status = status, weights = long_fns.trade_weights(), corrupted = true, augments = "Copy Current",
			max_level = level_cap, kind = kind or nil,
		})
		if not ok then
			notes[#notes + 1] = string.format("%s: Path of Building made no trade search (%s).", what, tostring(query))
			return nil
		end
		-- The app searches and fetches; this waits on stdin for its answer
		-- (one line always comes back, as for the rotation's numbers).
		-- The slot's own budget goes with it (0: any price): the app caps
		-- the search's price and leaves out listings over it.
		reply({ ok = true, trade_search = true, slot = name, query = query, budget = budget_of(name) })
		local line = io.read("l")
		local got = line and json.decode(line)
		if type(got) ~= "table" or not got.ok then
			local why = type(got) == "table" and tostring(got.error or "no answer") or "no answer"
			if type(got) == "table" and got.again then
				-- Only this search was held back (the app pacing itself
				-- under the site's limits): the next slot may still go.
				notes[#notes + 1] = string.format("%s: no rare bought (%s).", what, why)
				-- A long search runs for days: a slot held back once would
				-- otherwise never get its rares. It is asked again after a
				-- minute of this helper's CPU time (the long search's own
				-- clock; it stops while paused), never sooner, so the app's
				-- limiter, which refuses rather than waits, sees at most one
				-- search a minute per slot and worker from this.
				if long_req then long_fns.trade_retry[name] = os.clock() + 60 end
				return nil, true
			else
				-- Anything else (not signed in, a challenge page, the site
				-- down) would refuse every slot alike: ask no more.
				trade_off = why
				notes[#notes + 1] = string.format("No rares bought: the trade site search failed (%s).", why)
			end
			return nil
		end
		local list = {}
		local most = budget_of(name)
		for _, l in ipairs(type(got.listings) == "table" and got.listings or {}) do
			local made, item = pcall(new_item, b, { source = "text", item = l.text })
			local listed = tonumber(l.price)
			local price = listed
			-- The site's level filter reads the listing as it is; the
			-- listing as PoB reads it is checked too (a requirement the
			-- site's filter misses, say a socketed rune's own).
			local wearable = not level_cap or not (item and item.requirements)
				or (tonumber(item.requirements.level) or 0) <= level_cap
			if made and item and item.base and wearable and W.fits(item, name)
				and kind_ok(name, nil, item.base) then
				-- "Copy Current": the worn item's anoint and augments go on
				-- the listing, as the Trader (and PoB's own) does by default.
				-- Not onto a Bejewelled item: it takes no augments.
				-- In the game what's copied must be bought again (a rune
				-- can't be moved, an anoint is new emotions), so its price
				-- counts with the listing's (Ches, 2026-12-19). Copied onto
				-- a fresh copy, so the listing as it comes stays at hand:
				-- when the two together are over the slot's budget, or what's
				-- copied can't be priced under one, the listing is tried bare.
				-- (PoB leaves the listing's own socket-bound runes where they
				-- are when it copies: those sockets stay as they are for good.)
				local bound = bound_sockets(item)
				if itemsTab.CopyAnointsAndAugments and not bejewelled(item) then
					local worn = itemsTab.items[slots_saved[name] or slot.selItemId or 0]
					local fresh_ok, fresh = pcall(new_item, b, { source = "text", item = l.text })
					if worn and fresh_ok and fresh then
						pcall(itemsTab.CopyAnointsAndAugments, itemsTab, fresh, true, true, name)
						local again, copied = pcall(new_item, b, { source = "text", item = fresh:BuildRaw() })
						if again and copied and copied.base then
							local extra = copied_cost(item, copied)
							local fits = most <= 0
								or (extra ~= nil and listed ~= nil and listed + extra <= most)
							-- A copied rune can raise the item's requirement
							-- past what the character can wear: then bare.
							if fits and level_cap and copied.requirements
								and (tonumber(copied.requirements.level) or 0) > level_cap then
								fits = false
							end
							if fits then
								item = copied
								if listed and extra then price = listed + extra end
							end
						end
					end
				end
				list[#list + 1] = {
					ref = l.ref, id = tostring(l.id or l.ref), item = item, price = price, title = l.title,
					bound = bound,
				}
			end
		end
		return list
	end
	local explained = {}       -- slot name -> its "none did better" note given
	local gains = {}           -- slot name -> a listing did better there
	function long_fns.bought_phase()
		local improved = false
		local done = {}
		for _ = 1, 12 do
			if time_up() then break end
			local best, best_score
			for _, slot in ipairs(itemsTab.orderedSlots or {}) do
				if time_up() then break end
				local name = slot.slotName
				local kind = name:match("^(%a+)")
				-- Only slots PoB's Trader searches (its weighted search
				-- refuses others, such as 0.26's Arm and Leg slots), and
				-- of the weapon slots those of the set the goal's skills
				-- are used in (W.in_play: set 2's for a skill locked to it).
				if W.in_play(slot) and not done[name] and TRADER_SLOT_SET[name] and not slot.parentSlot
					and not slot.nodeId and not OPT_SKIP_SLOTS[kind]
					-- Nor a slot holding a unique the long search is trying:
					-- a better rare took it, and the find still said it held
					-- the unique (2026-12-24).
					and searched(name) and not locked[name] then
					local tried, refused = 0, nil
					for _, l in ipairs(long_fns.listings_for(slot) or {}) do
						if time_up() then break end
						-- One listing is one item: not in two slots at once.
						local where = long_fns.wears_listing(l.id)
						-- (Listed when the slot was first searched: a weapon
						-- put on since may leave no hand for it.)
						if (not where or where == name) and W.fits(l.item, name) then
							local out = calc({ repSlotName = name, repItem = l.item })
							tried = tried + 1
							local ok_out, why = false, nil
							if out then ok_out, why = allowed(out) end
							if out and not ok_out then refused = refused or {} refused[why] = (refused[why] or 0) + 1 end
							if out and ok_out then
								local s = score(out)
								-- Equal gains: the cheaper listing.
								local wins = better(s) and (not best_score or s > best_score
									or (s == best_score and (l.price or math.huge) < (best.l.price or math.huge)))
								if wins then best, best_score = { l = l, slot = slot, out = out }, s end
								if better(s) then gains[name] = true end
							end
						end
					end
					-- Once a run, why a slot's listings bought nothing (the
					-- guards they broke): else an empty answer reads as
					-- the search not having looked.
					if tried > 0 and not gains[name] and not explained[name] then
						explained[name] = true
						local whys = {}
						for why, n in pairs(refused or {}) do whys[#whys + 1] = string.format("%d would lower %s", n, why) end
						table.sort(whys)
						notes[#notes + 1] = string.format("%s: none of the %d listings did better%s.", name, tried,
							#whys > 0 and " (" .. table.concat(whys, ", ") .. ")" or "")
					end
				end
			end
			if not best then break end
			local slot, l = best.slot, best.l
			local name = slot.slotName
			if slots_saved[name] == nil then slots_saved[name] = slot.selItemId or 0 end
			local id = 1000000 + #moves + 1
			while itemsTab.items[id] do id = id + 1 end
			-- A copy goes in the build: the listing's own item stays as it
			-- was, to be tried again (in a later round) as found.
			local item = new_item(b, { source = "text", item = l.item:BuildRaw() })
			item.id = id
			itemsTab.items[id] = item
			temp_items[id] = true
			slot.selItemId = id
			item.poe2_listing = l.id
			item.poe2_bound = l.bound
			record("rare", string.format("Buy %s for %s", l.title or item.name or "a rare", name),
				{ kind = "add_item", source = "text", item = item:BuildRaw(), wear = true, slot = name }, best.out)
			moves[#moves].trade_ref = l.ref
			moves[#moves].price = l.price
			spent[name] = l.price or 0
			done[name] = true
			improved = true
		end
		return improved
	end
	local function rare_phase()
		if not req.rares then return false end
		if req.rares_from == "craft" then return long_fns.crafted_phase() end
		return long_fns.bought_phase()
	end

	-- The passive tree: points spent where they gain most per point.
	local respecing = false
	-- Each passive move's nodes (its own and the path's), by move.
	local passive_taken = setmetatable({}, { __mode = "k" })
	-- Each passive move's weapon set (0: shared), and each refund's
	-- passive's, by move (side tables: the moves go to the app as JSON).
	W.passive_mode = setmetatable({}, { __mode = "k" })
	W.refund_mode = setmetatable({}, { __mode = "k" })
	-- Weapon set passives. In PoE2 a passive can be allocated to one
	-- weapon set only: its mods then count only while that set is in use
	-- (PoB: node.allocMode 1 or 2, its mods made "Condition: WeaponSet<n>").
	-- The game's rule for points, as PoB's Build.lua reckons it: each
	-- weapon set may have up to the quest books' points (24 in 0.26, plus
	-- "passive points become weapon set points"), and a set 1 passive and
	-- a set 2 passive share one point: what the tree costs is the shared
	-- passives plus the bigger of the two sets' counts. So set 2's first
	-- passives are free up to as many as set 1 has, and the other way
	-- round: that's where searching both sets at once finds most.
	-- Keystones, jewel sockets and ascendancy passives are never one
	-- set's (PoB's AllocNode makes them shared; the game too).
	W.ws_cap = (tonumber(b.maxWeaponSets) or 24) + (tonumber(calcBase.PassivePointsToWeaponSetPoints) or 0)
	--
	-- A Master at Arms has a third set, whose passives share those points
	-- too (the biggest of the three counts). The search allocates none to
	-- it, but a point refunded in set 1 frees nothing while set 3 has as
	-- many (audit, 2026-12-26: a build of 9 points was told to spend 14).
	function W.set_counts()
		local sets = weapon_set_points(spec)
		return sets[1], sets[2], sets[3]
	end
	-- The points allocating `k` passives in weapon set `mode` costs (0:
	-- shared, a point each), from counts n1, n2; nil past the set's cap.
	function W.set_cost(mode, k, n1, n2, n3)
		if mode == 0 then return k end
		local a1 = n1 + (mode == 1 and k or 0)
		local a2 = n2 + (mode == 2 and k or 0)
		if (mode == 1 and a1 or a2) > W.ws_cap then return nil end
		return math.max(a1, a2, n3) - math.max(n1, n2, n3)
	end
	-- The points refunding an allocated passive gives back.
	function W.refund_value(node, n1, n2, n3)
		local m = node.allocMode or 0
		if m == 0 then return 1 end
		local a1 = n1 - (m == 1 and 1 or 0)
		local a2 = n2 - (m == 2 and 1 or 0)
		local a3 = n3 - (m == 3 and 1 or 0)
		return math.max(n1, n2, n3) - math.max(a1, a2, a3)
	end
	-- The weapon sets a new path (its passives not yet allocated) may be
	-- allocated as: the game joins a shared passive only to shared ones,
	-- and a set's passive to shared ones or its own set's. PoB's paths
	-- don't heed that (they run to the nearest allocated passive of any
	-- set), so it's checked here by what the path joins on to. Without
	-- both sets searched, shared only (and a build with no set passives,
	-- as every build the search made before, joins only shared ones, so
	-- nothing changes there).
	function W.modes_for(new_nodes)
		local joins = {}
		for _, p in ipairs(new_nodes) do
			for _, l in ipairs(p.linked or {}) do
				if l.alloc then joins[l.allocMode or 0] = true end
			end
		end
		local list = {}
		if joins[0] then list[#list + 1] = 0 end
		if W.dual then
			for _, p in ipairs(new_nodes) do
				if p.type == "Keystone" or p.type == "Socket" or p.containJewelSocket or p.ascendancyName then
					return list
				end
			end
			for m = 1, 2 do
				if joins[0] or joins[m] then list[#list + 1] = m end
			end
		end
		return list
	end
	function W.set_note(mode)
		if mode and mode ~= 0 then return " (weapon set " .. mode .. ")" end
		return ""
	end
	-- The ids of the passives a row took on the way to the one it names
	-- (`taken`: a set or a list of nodes, the named one among them), or nil
	-- for none. The row's words only count them ("+3 on the way"); the
	-- window's tooltip says what each gives (Ches, 2026-12-24). In order of
	-- id, not of the walk: a set has no order, and the same find should
	-- read the same each time. A field of W: ops.optimize is near Lua's
	-- 200-locals limit.
	function W.way_ids(taken, target)
		local ids = {}
		for k, v in pairs(taken or {}) do
			local node = type(k) == "table" and k or v
			local id = tonumber(node.id)
			if id and id ~= tonumber(target) then ids[#ids + 1] = id end
		end
		table.sort(ids)
		return #ids > 0 and ids or nil
	end
	-- What a socket's passive row says after its name ("for the jewel
	-- below"), kept when restate_respec writes the row's text again.
	local alloc_suffix = setmetatable({}, { __mode = "k" })
	-- A kept respec batch, worked out again row by row from where it
	-- started (Ches, 2026-12-18: "Allocate Ambush Damage" showed +13,580,
	-- +184% of start, for a passive worth +10%). While the search swaps,
	-- it refunds passives first, so the score drops (to 7,482 from 9,165
	-- in one run), and then each passive bought gains from that low
	-- point; a path through refunded passives ("+3 on the way") buys them
	-- back too, inside that row, while their refund rows stay. The window
	-- adds rows up from where each starts (step_gains), so a row bought
	-- through refunds carried their whole value.
	-- So: refunds bought back (as a row's node or on a path) aren't
	-- changes at all and go; the rest of the batch is worked out again
	-- from the tree before the batch, in order: the refunds that stand
	-- first, then each passive with the nodes it took that the tree
	-- before didn't have. Each row's gain is then its own; the last ends
	-- where the search stands (the same tree), so the total is unchanged.
	local function restate_respec(snapshot, before_out, from)
		local after_state = spec:CreateUndoState()
		local rows = {}
		for i = from, #moves do rows[#rows + 1] = moves[i] end
		local kept_rows = {}
		for _, m in ipairs(rows) do
			local c = m.change
			local node = c.kind == "dealloc" and spec.nodes[tonumber(c.node)]
			-- A refund whose passive is allocated at the end: bought back.
			if not (node and node.alloc) then kept_rows[#kept_rows + 1] = m end
		end
		spec:RestoreUndoState(snapshot)
		spec:BuildAllDependsAndPaths()
		-- Jewels the batch put in sockets (or moved), as before the batch:
		-- each goes back in at its own row, so the socket's row and the
		-- jewel's each show their own gain (without this, every row would
		-- be worked out with the batch's jewels already in, and the
		-- socket's passive row would carry the jewel's whole gain).
		for i = #kept_rows, 1, -1 do
			local edits = slot_edits[kept_rows[i]] or {}
			for j = #edits, 1, -1 do edits[j].slot.selItemId = edits[j].before end
		end
		local remove, add = {}, {}
		-- The nodes each passive row added (for its worth in the plan).
		local row_nodes = {}
		local prev = before_out
		-- Guards aside: the plan as a whole keeps them, but a step on its
		-- way may not (a refund before the passive that makes up for it),
		-- and the skill rotation isn't played out for a build a guard
		-- refuses: every row of a find then read "nan" (2026-12-24).
		local was_unguarded = W.unguarded
		W.unguarded = true
		local ok = pcall(function()
			-- Refunds first: the batch made them before buying anything.
			local ordered = {}
			for _, m in ipairs(kept_rows) do
				if m.change.kind == "dealloc" then ordered[#ordered + 1] = m end
			end
			for _, m in ipairs(kept_rows) do
				if m.change.kind ~= "dealloc" then ordered[#ordered + 1] = m end
			end
			for _, m in ipairs(ordered) do
				local c = m.change
				if c.kind == "dealloc" then
					remove[spec.nodes[tonumber(c.node)]] = true
				else
					local extra = 0
					local mode = W.passive_mode[m] or 0
					local mine = {}
					row_nodes[m] = mine
					for n in pairs(passive_taken[m] or {}) do
						-- Already in the tree before the batch (a refund
						-- bought back on the way): not part of this move.
						if not n.alloc and not add[n] then
							add[n] = true
							mine[n] = true
							-- As it was taken: shared or one weapon set's.
							n.allocMode = mode
							if tonumber(n.id) ~= tonumber(c.node) then extra = extra + 1 end
						end
					end
					if c.kind == "alloc" then
						local node = spec.nodes[tonumber(c.node)]
						local name = node and node.dn or "?"
						m.text = string.format("Allocate %s%s%s%s", name,
							extra > 0 and string.format(" (+%d on the way)", extra) or "", alloc_suffix[m] or "",
							W.set_note(mode))
						-- Without those bought back: the words' count.
						m.way = W.way_ids(mine, c.node)
					end
				end
				-- A jewel the batch put in or moved: in its socket from
				-- its own row on (all were taken back out above).
				for _, e in ipairs(slot_edits[m] or {}) do e.slot.selItemId = e.after end
				local output = calc({ addNodes = add, removeNodes = remove })
				if not output then error("no output", 0) end
				m.gain = gain_text(prev, output)
				m.score_after, m.sides = score(output), W.sides(output)
				prev = output
			end
			-- Each row's worth in the plan: the batch as kept, with the row
			-- against without it (Ches, 2026-12-20). The rows above add up
			-- from the tree before the batch, so a passive bought after
			-- refunds is measured from the low point they leave: on his
			-- build, refunding one Attack Damage dropped the Viper's Bite
			-- serpent under its threshold (pack DPS -42%), and the Poison
			-- Duration path after it "gained" +84% for lifting it back,
			-- where the swap as a whole was worth under 1%. Leaving one
			-- row out of the finished plan shows what it really adds.
			local final = score(prev)
			for _, m in ipairs(ordered) do
				local c = m.change
				local without_add, without_remove = add, remove
				if c.kind == "dealloc" then
					without_remove = {}
					for n in pairs(remove) do
						if tonumber(n.id) ~= tonumber(c.node) then without_remove[n] = true end
					end
				else
					without_add = {}
					local mine = row_nodes[m] or {}
					for n in pairs(add) do
						if not mine[n] then without_add[n] = true end
					end
				end
				local out = calc({ addNodes = without_add, removeNodes = without_remove })
				local base = out and score(out)
				if base and final and base ~= 0 and base == base and final == final then
					m.net = (final - base) / math.abs(base) * 100
				end
			end
		end)
		W.unguarded = was_unguarded
		spec:RestoreUndoState(after_state)
		spec:BuildAllDependsAndPaths()
		-- The jewels as the batch left them, whether or not that worked.
		for _, m in ipairs(kept_rows) do
			for _, e in ipairs(slot_edits[m] or {}) do e.slot.selItemId = e.after end
		end
		if not ok then return end
		for i = #moves, from, -1 do moves[i] = nil end
		-- Back in the order worked out: refunds, then passives.
		for _, m in ipairs(kept_rows) do
			if m.change.kind == "dealloc" then moves[#moves + 1] = m end
		end
		for _, m in ipairs(kept_rows) do
			if m.change.kind ~= "dealloc" then moves[#moves + 1] = m end
		end
	end
	-- Spends up to `points` passive points, a passive (and the way to it)
	-- at a time, the one gaining most per point first. With both weapon
	-- sets searched, each passive is tried shared and as each set's own:
	-- a set's passive is worked out in that set only (calc's `only`), and
	-- the one picked worked out again in both before it's taken. One that
	-- costs nothing (set 2's while set 1 has more) is tried even with no
	-- points left.
	local function spend(points, depth_cap)
		local spent = 0
		-- One set's passives the exact check turned down, by node and set.
		local refused = {}
		while not time_up() do
			local left = points - spent
			local n1, n2, n3 = W.set_counts()
			local best, best_out, best_per, best_cost, best_set, best_mode, best_new
			-- The two best tries of each weapon set's own, for pairs (below).
			local tops = { [1] = {}, [2] = {} }
			local function keep_top(mode, t)
				local list = tops[mode]
				list[#list + 1] = t
				table.sort(list, function(x, y) return x.gain > y.gain end)
				list[3] = nil
			end
			for id, node in pairs(spec.nodes) do
				if time_up() then break end
				local path = node.path
				if not node.alloc and PASSIVE_KINDS[node.type] and not node.ascendancyName
					and not node.isAttribute and not is_quest_reward(node) and node.modKey and node.modKey ~= "" and type(path) == "table"
					and #path > 0 and #path <= depth_cap then
					local set, new = {}, {}
					for _, p in ipairs(path) do
						if not p.alloc then set[p] = true new[#new + 1] = p end
					end
					if #new > 0 then
						for _, mode in ipairs(W.modes_for(new)) do
							local cost = W.set_cost(mode, #new, n1, n2, n3)
							if cost and cost <= left and not (refused[node] and refused[node][mode]) then
								-- Every new passive marked as this try has it: an
								-- unallocated passive keeps whatever mode it last
								-- had (PoB doesn't clear it on a refund).
								for _, p in ipairs(new) do p.allocMode = mode end
								local output = calc({ addNodes = set }, mode ~= 0 and mode or nil)
								if output and allowed(output) then
									local gain = score(output) - current_score
									if gain > 1e-9 * math.max(1, math.abs(current_score)) then
										-- Per point; a free one as if half a point,
										-- so it comes first among equals.
										local per = gain / math.max(cost, 0.5)
										if not best_per or per > best_per then
											best, best_out, best_per, best_cost = node, output, per, cost
											best_set, best_mode, best_new = set, mode, new
										end
										if mode ~= 0 then
											keep_top(mode, { node = node, gain = gain, out = output, cost = cost,
												set = set, new = new })
										end
									end
								end
							end
						end
						for _, p in ipairs(new) do p.allocMode = 0 end
					end
				end
			end
			-- A pair: set 1's best passive and set 2's best, for the points
			-- the two cost together. With as many passives in each set, one
			-- of them costs a point and the other nothing, so the pair's
			-- gain is both sets' best for one point: more than a shared
			-- passive gives, whenever each set wants a different one. The
			-- greedy can't see that one move at a time (a set 1 passive
			-- alone gains less than a shared one), so pairs are weighed
			-- here: the one that costs is taken now, and its twin comes
			-- free next time round (its gain then counts at half a point).
			-- Its gains are added as if apart: each was worked out in its
			-- own set, which the other's passive doesn't reach.
			if W.dual then
				local pick
				for _, a in ipairs(tops[1]) do
					for _, b2 in ipairs(tops[2]) do
						if a.node ~= b2.node then
							local overlap = false
							for p in pairs(a.set) do
								if b2.set[p] then overlap = true break end
							end
							local a1, a2 = n1 + #a.new, n2 + #b2.new
							if not overlap and a1 <= W.ws_cap and a2 <= W.ws_cap then
								local cost = math.max(a1, a2, n3) - math.max(n1, n2, n3)
								if cost > 0 and cost <= left then
									local per = (a.gain + b2.gain) / cost
									if (not best_per or per > best_per) and (not pick or per > pick.per) then
										pick = { a = a, b = b2, per = per }
									end
								end
							end
						end
					end
				end
				if pick then
					-- The one of the two that costs points goes first.
					local first, mode = pick.a, 1
					if (W.set_cost(1, #pick.a.new, n1, n2, n3) or 0) == 0 then first, mode = pick.b, 2 end
					best, best_out, best_per, best_cost = first.node, first.out, pick.per, first.cost
					best_set, best_mode, best_new = first.set, mode, first.new
				end
			end
			-- Jewel sockets not yet allocated, each with every jewel that
			-- may go in it: the socket, the way to it and the jewel in
			-- one try, its gain per point weighed against the passives'
			-- (so a radius jewel's socket is bought when the jewel there
			-- is worth more per point than any passive). A socket gets a
			-- few more points of reach than a passive (`depth_cap` + 4):
			-- sockets sit off the main paths, and a radius jewel can be
			-- worth the walk; the per-point gain keeps that honest.
			local best_spot
			if req.jewels then
				local candidates
				for _, slot in ipairs(tree_sockets()) do
					if time_up() then break end
					local node = spec.nodes[slot.nodeId]
					local path = node.path
					if not node.alloc and (slot.selItemId or 0) == 0 and type(path) == "table" and #path > 0
						and #path <= math.min(left, depth_cap + 4) then
						local set, cost = {}, 0
						for _, p in ipairs(path) do
							if not p.alloc then set[p] = true cost = cost + 1 end
						end
						candidates = candidates or jewel_candidates()
						for _, cand in ipairs(cost > 0 and cost <= left and candidates or {}) do
							if itemsTab:IsItemValidForSlot(cand.item, slot.slotName) then
								local output = try_jewel(slot, cand, set)
								if output and allowed(output) then
									local gain = (score(output) - current_score) / cost
									if gain > 1e-9 * math.max(1, math.abs(current_score))
										and (not best_per or gain > best_per) then
										best, best_out, best_per, best_cost, best_set = node, output, gain, cost, set
										-- Shared (a socket's way too): the
										-- passives' one-set tries don't
										-- reach sockets.
										best_mode, best_new = 0, {}
										for p in pairs(set) do best_new[#best_new + 1] = p end
										best_spot = { slot = slot, cand = cand }
									end
								end
							end
						end
					end
				end
			end
			if not best then break end
			local take = true
			-- A jewel whose own copy turns out too dear: looked at again
			-- without it (it isn't among the candidates any more).
			if best_spot and best_spot.cand.u and not W.sure(best_spot.cand.u, "Jewels") then
				take = false
			elseif best_mode ~= 0 then
				-- Worked out in both sets now: the one-set try took the
				-- other set's numbers as they stood, which a passive
				-- counting allocated passives (not their mods) could move.
				for _, p in ipairs(best_new) do p.allocMode = best_mode end
				local exact = calc({ addNodes = best_set })
				for _, p in ipairs(best_new) do p.allocMode = 0 end
				if exact and allowed(exact) and better(score(exact)) then
					best_out = exact
				else
					refused[best] = refused[best] or {}
					refused[best][best_mode] = true
					take = false
				end
			end
			if take then
				local was_mode = spec.allocMode
				spec.allocMode = best_mode
				spec:AllocNode(best)
				spec.allocMode = was_mode
				if not best.alloc then break end
				tree_changed = true
				-- The try counted an attribute passive on the way as
				-- nothing (PoB gives it its attribute once it's taken):
				-- worked out again as taken, or the next change tried would
				-- be credited with it, and the answer said too little.
				for _, p in ipairs(best_new) do
					if p.isAttribute and not best_spot then
						local taken = calc({})
						if taken and allowed(taken) then best_out = taken end
						break
					end
				end
				if best_spot then
					-- The socket (and the way) as a passive row of its own, the
					-- socket empty (what a plan replays: alloc, then the jewel),
					-- then the jewel's row with the gain. (A socket is always
					-- shared: PoB's AllocNode makes it so in any weapon set.)
					local via = best_cost > 1 and string.format(" (+%d on the way)", best_cost - 1) or ""
					local bare = calc({})
					record("passive", string.format("Allocate %s %s%s, for the jewel below", best.dn or "Jewel Socket",
						best.id, via), { kind = "alloc", node = tonumber(best.id) or best.id }, bare or best_out, true)
					alloc_suffix[moves[#moves]] = ", for the jewel below"
					passive_taken[moves[#moves]] = best_set
					moves[#moves].way = W.way_ids(best_set, best.id)
					place_jewel(best_spot.slot, best_spot.cand, best_out, respecing,
						"a new jewel socket " .. best_spot.slot.nodeId)
					spent = spent + best_cost
				else
					local via = #best_new > 1 and string.format(" (+%d on the way)", #best_new - 1) or ""
					record("passive", string.format("Allocate %s%s%s", best.dn or "?", via, W.set_note(best_mode)),
						{ kind = "alloc", node = tonumber(best.id) or best.id,
							weapon_set = best_mode ~= 0 and best_mode or nil }, best_out, respecing)
					-- The nodes this move took (the node and its path): a kept
					-- respec batch works each row out again from them (see
					-- restate_respec).
					passive_taken[moves[#moves]] = best_set
					moves[#moves].way = W.way_ids(best_set, best.id)
					W.passive_mode[moves[#moves]] = best_mode
					spent = spent + best_cost
				end
			end
		end
		return spent
	end
	local start_alloc = {}
	for id in pairs(spec.allocNodes) do start_alloc[id] = true end
	-- Passives asked for: never refunded, taken first when not had.
	local wanted, wanted_list = {}, {}
	for _, id in ipairs(type(req.always) == "table" and req.always or {}) do
		local node = spec.nodes[tonumber(id)]
		if node and not wanted[node] then
			wanted[node] = true
			wanted_list[#wanted_list + 1] = node
		end
	end
	-- Whether a worn off-hand can only be held thanks to `node`: never
	-- refunded (hands.holds says why). A field of W: ops.optimize is near
	-- Lua's 200-locals limit.
	function W.holds_off_hand(node) return hands.holds(b, node) end
	-- Or that does something no number here shows, so that it would be the
	-- first to go for giving nothing (Ches, 2026-12-26: "telling you to
	-- refund something because it doesn't understand the effects that it
	-- has"):
	--   * one with a line PoB can't read, whole or in part;
	--   * one with a line only the skill rotation can count (Impale's, which
	--     PoB has no numbers for), when the goal is one of PoB's own numbers.
	--     Until the app could read Necrosectomy and Weak Points at all,
	--     being unread kept them; now that it can (2026-12-26), a search
	--     for Poison DPS would have refunded both for giving nothing;
	--   * one of a weapon set whose skills aren't searched for.
	-- Nor refunded, whatever the rest of it is worth: the player took it
	-- for a reason, and letting it go is theirs to decide. Said in a note.
	function W.other_set(node)
		local set = node.allocMode or 0
		return set ~= 0 and not (W.sets_used[set] or W.dual and set == 2)
	end
	function W.unseen(node)
		if W.other_set(node) then return true end
		for i in ipairs(node.sd or {}) do
			local mod = node.mods and node.mods[i]
			if mod and (mod.extra or not mod.list) then return true end
			if mod and not rot_steps then
				for _, m in ipairs(mod.list) do
					if heard.impale_mods[m.name] then return true end
					for _, tag in ipairs(m) do
						if type(tag) == "table" and (tag.var == "ImpaleExtractedPast8Sec" or tag.var == "ImpalesOnTarget") then return true end
					end
				end
			end
		end
		return false
	end
	function W.keeps(node) return W.holds_off_hand(node) or W.unseen(node) end
	function W.say_unseen()
		local names, sets = {}, {}
		for id, node in pairs(spec.allocNodes) do
			if start_alloc[id] and not node.ascendancyName and node.type ~= "ClassStart" and node.type ~= "Socket"
				and node.isFreeAllocate == nil then
				if W.other_set(node) then
					sets[node.allocMode] = (sets[node.allocMode] or 0) + 1
				elseif W.unseen(node) then
					names[#names + 1] = node.dn or "?"
				end
			end
		end
		table.sort(names)
		if #names > 0 then
			W.note_once("Not refunded, as the app can't count all they do: " .. table.concat(names, ", ") .. ".")
		end
		for set, n in pairs(sets) do
			W.note_once(string.format("Weapon set %d's own passives (%d) aren't refunded: no skill used in that set is searched for.",
				set, n))
		end
	end
	-- The allocated passive that gives least, of those with nothing
	-- hanging from them (a refund takes only it).
	local function cheapest_leaf()
		local best, best_out, best_score
		for id, node in pairs(spec.allocNodes) do
			if time_up() then break end
			if start_alloc[id] and not wanted[node] and node.type ~= "ClassStart" and node.type ~= "AscendClassStart"
				and node.type ~= "Socket" and not node.ascendancyName and node.isFreeAllocate == nil
				and node.depends and #node.depends == 1 and not W.keeps(node) then
				local output = calc({ removeNodes = { [node] = true } })
				if output and allowed(output) then
					local s = score(output)
					if not best_score or s > best_score then best, best_out, best_score = node, output, s end
				end
			end
		end
		return best, best_out
	end
	local points = math.max(0, math.floor(tonumber(req.points) or 0))
	local respec = math.max(0, math.floor(tonumber(req.respec) or 0))
	-- A build that starts short of what its gems or gear need: made up for
	-- before anything else is searched, and never given up again.
	--
	-- The search only kept a build from falling shorter than it was, so
	-- everything found for one that started short was short as well. Ches's
	-- was 3 Dexterity under what his supports need (2026-12-25), which
	-- switches a support off in the game though PoB counts it as working:
	-- the numbers of every find were of a build he couldn't play. He asked
	-- for finds that keep every requirement.
	--
	-- First, and not as one more thing to score: the fix gains nothing by
	-- PoB's numbers (often it costs a hair), so no phase would take it, and
	-- worked out last it could find the points and sockets spent already.
	-- What it may do, each tried and the best kept (what makes up for most,
	-- then what scores best):
	--   * an attribute passive the build has gives the missing attribute
	--     instead (a refund in the game, so it counts as one);
	--   * an attribute passive close by is taken, with points to spend;
	--   * a support that needs the attribute makes way for one that doesn't.
	-- Not gear: which copy to buy is a search of its own. The phases after
	-- this still can't make it worse, and what they happen to make up for
	-- is held from the next round on (W.settle).
	-- (Fields of W, not locals: ops.optimize is near LuaJIT's limit of 200.)

	-- The build's own attribute passives made to give something else:
	-- passive -> which (PoB's order). The whole trees go by the build's own
	-- tree, where they'd give what they did (deep_index, deep_adopt).
	W.switched = {}
	-- How many points of attribute `a` a build is short of, in both sets.
	function W.lacking(output, a)
		local o2 = W.dual and W.pair_of[output]
		return short(output, a) + (o2 and short(o2, a) or 0)
	end
	--
	-- An attribute is met in full or left alone: half of what's missing
	-- turns nothing back on in the game, and a build far short (a tree
	-- hardly begun) would have every point spent on attributes for
	-- nothing. What's left short is said in the notes.
	function W.meet()
		local any = false
		for _, a in ipairs(OPT_ATTRS) do
			if W.lacking(current, a) > 1e-9 and not time_up() then
				local before, switched = long_fns.save_state(), {}
				for id, index in pairs(W.switched) do switched[id] = index end
				local attribute = spec.attributeIndex
				W.meet_one(a)
				if W.lacking(current, a) > 1e-9 then
					long_fns.load_state(before)
					W.switched, spec.attributeIndex = switched, attribute
				else
					any = true
				end
			end
		end
		W.settle()
		-- Told once it stands: not while it may still be taken back.
		if any then committed() end
	end
	function W.meet_one(a)
		local ATTRS = { Str = "Strength", Dex = "Dexterity", Int = "Intelligence" }
		-- (deep_near_jewel's sockets; the whole trees note them afresh.)
		long_fns.deep_slot = {}
		for _, slot in ipairs(tree_sockets()) do long_fns.deep_slot[slot.nodeId] = slot end
		-- Each fix: how to take it (`take`, returning its row) and how it came out.
		while not time_up() do
			local lacks = W.lacking(current, a)
			if lacks <= 1e-9 then break end
			local best
			-- One that meets it all beats one that doesn't; of those that do,
			-- the fewest points (they're worth more spent elsewhere), of the
			-- rest the most made up for a point; then the score. (`cost`: the
			-- points it takes; a switch or a gem takes none.)
			local function weigh(output, cost, take)
				if not output or not allowed(output) then return end
				local left, s = W.lacking(output, a), score(output)
				if left >= lacks - 1e-9 or not long_fns.finite(s) then return end
				local full = left <= 1e-9
				local rank = full and 1e6 - cost or (lacks - left) / math.max(cost, 0.5)
				if not best or rank > best.rank + 1e-9 or (rank >= best.rank - 1e-9 and s > best.s) then
					best = { left = left, rank = rank, s = s, take = take }
				end
			end
			if req.passives and respec > 0 then
				-- (Passives that give the same are the same but for a
				-- radius jewel's reach: one of each is enough.)
				local seen = {}
				local ids = {}
				for id in pairs(start_alloc) do ids[#ids + 1] = id end
				table.sort(ids)
				for _, id in ipairs(ids) do
					local node = spec.nodes[id]
					local own = spec.hashOverrides[id]
					if node and node.alloc and node.isAttribute and own and not wanted[node] then
						local was = spec:GetAttributeIndexForNodeId(id, own.dn)
						local key = long_fns.deep_near_jewel(node) and id or was .. "/" .. (node.allocMode or 0)
						if was > 0 and was ~= spec:GetAttributeIndexForNodeId(id, ATTRS[a]) and not seen[key] then
							seen[key] = true
							local to = spec:GetAttributeIndexForNodeId(id, ATTRS[a])
							tree_changed = true
							long_fns.deep_attribute(id, to)
							local output = calc({})
							long_fns.deep_attribute(id, was)
							weigh(output, 0, function()
								long_fns.deep_attribute(id, to)
								W.switched[id] = to
								respec = respec - 1
								return "passive", string.format("Change a %s passive to %s, to meet requirements", StripEscapes(tostring(own.dn)),
									ATTRS[a]), { kind = "alloc", node = id, attribute = ATTRS[a] }
							end)
						end
					end
				end
			end
			if req.passives and points > 0 then
				-- (In order of id: of two that do the same, always the same one.)
				local ids = {}
				for id, node in pairs(spec.nodes) do if node.isAttribute then ids[#ids + 1] = id end end
				table.sort(ids)
				for _, id in ipairs(ids) do
					local node = spec.nodes[id]
					local path = node.path
					if not node.alloc and not node.ascendancyName
						and type(path) == "table" and #path > 0 and #path <= math.min(points, 4) then
						local add, given, cost = {}, {}, 0
						for _, p in ipairs(path) do
							if not p.alloc then
								add[p], cost = true, cost + 1
								if p.isAttribute then given[#given + 1] = p.id end
							end
						end
						tree_changed = true
						for _, g in ipairs(given) do
							long_fns.deep_attribute(g, spec:GetAttributeIndexForNodeId(g, ATTRS[a]))
						end
						local output = calc({ addNodes = add })
						for _, g in ipairs(given) do long_fns.deep_attribute(g, nil) end
						weigh(output, cost, function()
							local way = W.way_ids(add, id)
							spec.attributeIndex = spec:GetAttributeIndexForNodeId(id, ATTRS[a])
							spec:AllocNode(node)
							points = points - cost
							return "passive", string.format("Allocate %s%s, to meet requirements", ATTRS[a],
								cost > 1 and string.format(" (+%d on the way)", cost - 1) or ""),
								{ kind = "alloc", node = id, attribute = ATTRS[a] }, way
						end)
					end
				end
			end
			-- Gems only when no passive makes up for all of it: a support
			-- given up costs damage, and finding the one to put in takes
			-- hundreds of calculations.
			if req.gems and not (best and best.left <= 1e-9) then
				local ok = W.meet_by_gem(a, weigh)
				if not ok and not best then break end
			end
			if not best then break end
			-- (`way`: the passives on the way; `new`, `skill`: a gem's.)
			local kind, text, change, way, new, skill = best.take()
			local output = calc({})
			if not output then break end
			record(kind, text, change, output, true)
			local made = moves[#moves]
			if made then
				made.way = way
				if kind == "gem" then
					made.tip = gem_tip_lines(b, new)
					if #W.gem_groups > 1 then made.skill = skill end
				else
					-- (One of the build's own, not one taken.)
					made.switched = way == nil and start_alloc[change.node] or nil
				end
			end
		end
	end
	-- Which support makes way: of the groups searched, the one whose place
	-- costs the least to leave empty, then every gem that fits there and
	-- doesn't need what's missing. (Every gem in every place would be
	-- thousands of calculations, times the steps of a rotation.) Its own
	-- group's rules on what fits are gem_candidates', as the gem phase's.
	function W.meet_by_gem(a, weigh)
		local place
		for _, g in ipairs(W.gem_groups) do
			if not g.group.noSupports and not g.group.source then
				for t, gem in ipairs(g.list) do
					local ge = gem.gemData and gem.gemData.grantedEffect
					-- (Of the gems there at the start: one a seed put in an
					-- empty socket has a row of its own, told by its place.)
					if ge and t <= #g.saved and ge.support and gem.enabled and not time_up() then
						local before = W.lacking(current, a)
						table.remove(g.list, t)
						local output = calc({})
						table.insert(g.list, t, gem)
						if output and allowed(output) and W.lacking(output, a) < before - 1e-9 then
							local s = score(output)
							if not place or s > place.s then place = { g = g, t = t, gem = gem, s = s } end
						end
					end
				end
			end
		end
		if not place then return false end
		local g, t = place.g, place.t
		for _, c in ipairs(W.gem_candidates(g)) do
			if time_up() then break end
			local taken = false
			for i, gem in ipairs(g.list) do
				local gd = gem.gemData
				if i ~= t and gd and (gd.gemFamily or gd.name) == (c.data.gemFamily or c.data.name) then taken = true end
			end
			-- (Only a gem of another colour can make up for anything: a
			-- support adds to the attribute of its colour.)
			if not taken and c.data.grantedEffect.color ~= place.gem.gemData.grantedEffect.color then
				local new = W.new_gem(c)
				g.list[t] = new
				local output = calc({})
				g.list[t] = place.gem
				weigh(output, 0, function()
					g.list[t] = new
					return "gem", string.format("%s in place of %s, to meet requirements", c.data.name, gem_name(place.gem)),
						{ kind = "add_gem", group = g.at, name = c.data.name, replace = t }, nil, new, g.name
				end)
			end
		end
		return true
	end
	-- What's met now is held from here on.
	function W.settle()
		W.tighten_one(current)
		local o2 = W.dual and W.pair_of[current]
		if o2 then W.tighten_two(o2) end
	end
	-- The passives asked for, each with the way to it, whatever it adds:
	-- from the points to spend, then from refunds (the least giving
	-- first) when those run out.
	local function take_wanted()
		for _, node in ipairs(wanted_list) do
			if time_up() then break end
			if not node.alloc then
				local path = type(node.path) == "table" and node.path or {}
				local cost = 0
				for _, p in ipairs(path) do if not p.alloc then cost = cost + 1 end end
				if cost == 0 then
					notes[#notes + 1] = string.format("%s can't be reached from the tree as it is.", node.dn or "?")
				else
					local short_by = math.max(0, cost - points)
					local refunds = {}
					if short_by > 0 and short_by <= respec then
						local on_path = {}
						for _, p in ipairs(path) do on_path[p] = true end
						for _ = 1, short_by do
							local leaf, output = cheapest_leaf()
							if not leaf or on_path[leaf] then break end
							spec:DeallocNode(leaf)
							tree_changed = true
							refunds[#refunds + 1] = { node = leaf, output = output }
						end
					end
					if #refunds < short_by then
						-- Not enough: put back what was refunded for it.
						for i = #refunds, 1, -1 do spec:AllocNode(refunds[i].node) end
						if #refunds > 0 then spec:BuildAllDependsAndPaths() end
						notes[#notes + 1] = string.format(
							"Not enough points for %s (%d needed): allow more points or refunds.", node.dn or "?", cost)
					else
						for _, r in ipairs(refunds) do
							moves[#moves + 1] = {
								kind = "respec", text = "Refund " .. (r.node.dn or "?") .. " (to make room)",
								change = { kind = "dealloc", node = tonumber(r.node.id) or r.node.id },
								gain = gain_text(current, r.output), score_after = score(r.output),
								sides = W.sides(r.output),
							}
							current, current_score = r.output, score(r.output)
						end
						respec = respec - #refunds
						points = points - (cost - #refunds)
						-- Read before it's allocated: after, nothing on
						-- the path tells what was new.
						local taken = {}
						for _, p in ipairs(path) do if not p.alloc then taken[p] = true end end
						local way = W.way_ids(taken, node.id)
						spec:AllocNode(node)
						tree_changed = true
						local output = calc({})
						if node.alloc and output then
							local via = cost > 1 and string.format(" (+%d on the way)", cost - 1) or ""
							record("passive", string.format("Allocate %s%s (always)", node.dn or "?", via),
								{ kind = "alloc", node = tonumber(node.id) or node.id }, output, true)
							moves[#moves].wanted = true
							moves[#moves].way = way
						else
							notes[#notes + 1] = string.format("%s couldn't be allocated.", node.dn or "?")
						end
					end
				end
			end
		end
		committed()
	end
	local function passive_phase()
		if not req.passives then return false end
		if respec > 0 then W.say_unseen() end
		local improved = false
		local depth_cap = math.max(1, math.min(tonumber(req.depth) or 6, 10))
		-- Points and refunds are a budget for the whole search (this runs
		-- again each round, after gems and items change what's worth most).
		if points > 0 then
			local spent = spend(points, depth_cap)
			points = points - spent
			if spent > 0 then improved = true end
		end
		-- Refund the passives that give least, spend the points again, and
		-- keep it only if the build comes out ahead; fewer if not.
		-- Swaps keep coming while they gain (each batch as big as the last
		-- that worked), up to `respec` passives refunded in all.
		local n = respec
		while n > 0 and respec > 0 and not time_up() do
			n = math.min(n, respec)
			local snapshot = spec:CreateUndoState()
			local before_score, before_out, before_moves = current_score, current, #moves
			local refunded, freed = 0, 0
			for _ = 1, n do
				local node, output = cheapest_leaf()
				if not node then break end
				-- The points it gives back: a weapon set's passive may give
				-- none (the other set has as many or more).
				freed = freed + W.refund_value(node, W.set_counts())
				local mode = node.allocMode or 0
				spec:DeallocNode(node)
				tree_changed = true
				-- The search's standing while points are out.
				moves[#moves + 1] = {
					kind = "respec", text = "Refund " .. (node.dn or "?") .. W.set_note(mode),
					change = { kind = "dealloc", node = tonumber(node.id) or node.id },
					gain = gain_text(current, output), score_after = score(output),
					sides = W.sides(output),
				}
				W.refund_mode[moves[#moves]] = mode
				current, current_score = output, score(output)
				refunded = refunded + 1
			end
			if refunded == 0 then break end
			respecing = true
			spend(freed, depth_cap)
			respecing = false
			if current_score > before_score + 1e-9 * math.max(1, math.abs(before_score)) then
				-- A passive refunded and then bought back is no change:
				-- both moves go.
				local bought = {}
				for i = before_moves + 1, #moves do
					local c = moves[i].change
					if c.kind == "alloc" then bought[c.node] = i end
				end
				local drop = {}
				for i = before_moves + 1, #moves do
					local c = moves[i].change
					local j = c.kind == "dealloc" and bought[c.node]
					-- Bought back as another weapon set's (shared to set
					-- 1's, say) is a change: both moves stay.
					if j and j > i and (W.refund_mode[moves[i]] or 0) == (moves[j].change.weapon_set or 0) then
						drop[i], drop[j] = true, true
					end
				end
				for i = #moves, before_moves + 1, -1 do
					if drop[i] then table.remove(moves, i) end
				end
				-- Each row's gain its own, not from the refunds' low point.
				restate_respec(snapshot, before_out, before_moves + 1)
				improved = true
				respec = respec - refunded
				committed()
			else
				spec:RestoreUndoState(snapshot)
				spec:BuildAllDependsAndPaths()
				-- Jewels the batch put in sockets (or moved): back as
				-- they were, with what was spent on their sockets.
				for i = #moves, before_moves + 1, -1 do
					local edits = slot_edits[moves[i]] or {}
					for j = #edits, 1, -1 do
						edits[j].slot.selItemId = edits[j].before
						spent[edits[j].slot.slotName] = edits[j].spent
					end
					moves[i] = nil
				end
				current, current_score = before_out, before_score
				n = math.floor(n / 2)
			end
		end
		return improved
	end

	-- ===== The long search =====
	-- Ches (2026-12-19) asked for an optimizer to leave running for days,
	-- trying uniques in every slot and every combination of unique
	-- jewellery, in case "some secret combination" beats what the greedy
	-- search finds. The greedy search takes one change at a time, the one
	-- that gains most on its own, so it never finds two items that only
	-- pay off together (a ring that converts damage and an amulet that
	-- scales the converted kind). Every combination of every slot is far
	-- too many (some 30 uniques a slot over ten slots is 30^10 builds),
	-- so the long search goes in stages, each resumable:
	--   first    whole passive trees for the build as it stands
	--            (long_fns.trees_first), before anything else: with a skill
	--            rotation the seed alone took more than 24 minutes on
	--            Ches's build, with nothing to show meanwhile, while whole
	--            trees beat it on another build in under half its time.
	--   seed     the greedy search, as above: the starting point, and the
	--            answer every find is measured against.
	--   trees    whole passive trees for the seed's items (deep_trees),
	--            and again for each combination that becomes the best.
	--   jewelry  every combination of unique rings, amulet and belt (each
	--            slot also "as the seed has it"): a few hundred thousand
	--            calculations at most, done in full.
	--   pairs    every two uniques in two different slots.
	--   triples  every three uniques in three different slots.
	--   explore  simulated annealing over the combinations, for good: a
	--            few slots changed at random from where it stands, kept
	--            when better and now and then when a little worse (less
	--            often as it cools; it warms up again when cold), so it
	--            doesn't sit on the first hill it climbs.
	-- A combination is first worked out "raw" (its items in the seed's
	-- build, one calculation). The best few of each batch are then
	-- "polished": the seed's gems, passives, runes and other slots are
	-- searched again around them with the greedy phases (the combination's
	-- slots held, `locked`), since a combination may need other supports
	-- or passives to pay off. A polished try near the best so far is
	-- polished once more with crafted rares in the other slots (Ches: "an
	-- idealized idea of what the perfect rares in combination with these
	-- uniques would be"), as crafting costs minutes a try.
	-- Each polished try good enough to be among this worker's ten best is
	-- reported to the app (`long_find`), which keeps the overall best ten,
	-- distinct, and the tally of each that beat the best before it.
	-- Several workers (helpers) can share the work: each takes every
	-- `workers`-th combination of the stages, and explores from its own
	-- random start.
	-- What the search state holds, sent to the app with each tick and
	-- given back to resume: the stage, the next combination (its index
	-- tuple, and the count before it), the annealing's state, the random
	-- number generator's state, the best score and its combination.
	local L = {
		stage = "seed", k = nil, index = nil, counter = 0, done = 0, total = nil,
		anneal = nil, best = nil, best_combo = nil, seed_score = nil,
		-- The uniques the stages go through, as a signature: the index
		-- tuples point into that list, so a resume over another list (the
		-- build changed: a level up lets more uniques in, gear worn changed)
		-- starts the stages again rather than skip or repeat combinations.
		pool_sig = nil,
		rng = 1, last_tick = os.clock(), tops = {},
		-- What it's doing now (L.stage is where a resume goes on from: a
		-- resumed search runs its seed first, while L.stage says "pairs").
		doing = "seed",
	}
	local worker = math.max(0, math.floor(tonumber(long_req and long_req.worker) or 0))
	local workers = math.max(1, math.floor(tonumber(long_req and long_req.workers) or 1))
	-- Seconds of the helper's CPU time between ticks (a resume loses no
	-- more than that, and a pause or stop waits no longer).
	local tick_every = tonumber(long_req and long_req.tick_seconds) or 10
	L.rng = 12345 + worker * 7919
	local resumed = long_req and type(long_req.resume) == "table" and long_req.resume or nil
	if resumed then
		for _, k in ipairs({ "stage", "k", "index", "counter", "done", "anneal", "best", "best_combo", "rng", "pool_sig", "synergy", "plain", "trees", "start_score" }) do
			if resumed[k] ~= nil then L[k] = resumed[k] end
		end
	end
	-- A combination: slot name -> unique name; an object even when empty
	-- (dkjson writes an empty table as an array).
	local function new_combo()
		return setmetatable({}, { __jsontype = "object" })
	end
	local function copy_combo(c)
		local n = new_combo()
		for k, v in pairs(c or {}) do n[k] = v end
		return n
	end
	function long_fns.combo_key(c)
		local parts = {}
		for k, v in pairs(c) do parts[#parts + 1] = k .. "=" .. v end
		table.sort(parts)
		return table.concat(parts, ";")
	end
	-- Park and Miller's generator: its whole state is one number, kept
	-- in the checkpoint, so a resumed search goes on as it would have
	-- (math.random's state can't be saved). Exact in doubles: the product
	-- stays under 2^53.
	local function rand()
		L.rng = (L.rng * 48271) % 2147483647
		if L.rng <= 0 then L.rng = 1 end
		return (L.rng - 1) / 2147483646
	end
	local function cursor()
		return {
			stage = L.stage, k = L.k, index = L.index, counter = L.counter, done = L.done, total = L.total,
			anneal = L.anneal, best = L.best, best_combo = L.best_combo, rng = L.rng,
			-- The step it's on, for the window to name (none between).
			step = phase, focus = L.focus,
			doing = L.doing, seed_score = L.seed_score, pool_sig = L.pool_sig,
			synergy = L.synergy, plain = L.plain, trees = L.trees,
			-- The build as it stands: what the finds before the seed are
			-- shown against.
			start_score = L.start_score,
			-- What this helper holds, for telling a search that grows over
			-- its days from a PC that is short: Lua's memory, and the items
			-- in PoB's list.
			held = { lua_mb = math.floor(collectgarbage("count") / 1024), items = long_fns.items_held() },
		}
	end
	-- Names the step the search is on, and has the next look at the time
	-- tell the app at once: a step can be over before a tick falls in it,
	-- and the window would say the one before for ten seconds.
	function long_fns.step(name)
		phase = name
		L.last_tick = -math.huge
	end
	function long_fns.items_held()
		local n = 0
		for _ in pairs(itemsTab.items) do n = n + 1 end
		return n
	end
	-- time_up's hook: every `tick_every` CPU seconds, where it stands
	-- goes to the app, and the app's answer says whether to go on. The
	-- helper waits on stdin for it (the app holds it while paused).
	long_hook = function(now)
		if now - L.last_tick < tick_every then return false end
		L.last_tick = now
		reply({ ok = true, long_tick = true, cursor = cursor(), tried = tried,
			seconds = now - started })
		local line = io.read("l")
		local ok_json, got = pcall(json.decode, line or "")
		if not line or not ok_json or type(got) ~= "table" or got.stop then return true end
		return false
	end

	-- The search's state, to go back to the seed after each try. Slots
	-- and items the tries change are put back at the very end by
	-- restore(), through slots_saved and temp_items.
	local function deep(t)
		if type(t) ~= "table" then return t end
		local c = {}
		for k, v in pairs(t) do c[k] = deep(v) end
		return setmetatable(c, getmetatable(t))
	end
	function long_fns.save_state()
		local s = {
			gems = {}, slots = {}, tree = spec:CreateUndoState(), moves = deep(moves),
			current = current, score = current_score, spent = {}, points = points, respec = respec,
		}
		-- Every group searched, not only the main skill's: a try's supports
		-- on weapon set 2's stayed on for every try after it, whose scores
		-- then stood on supports their moves didn't name (2026-12-24).
		for n, g in ipairs(W.gem_groups) do
			s.gems[n] = {}
			for i, gem in ipairs(g.list) do s.gems[n][i] = gem end
		end
		for name, slot in pairs(itemsTab.slots) do
			s.slots[name] = { id = slot.selItemId, active = slot.active }
		end
		for k, v in pairs(spent) do s.spent[k] = v end
		s.temp = {}
		for id in pairs(temp_items) do s.temp[id] = true end
		return s
	end
	function long_fns.load_state(s)
		W.put_gems(s.gems)
		for name, v in pairs(s.slots) do
			local slot = itemsTab.slots[name]
			if slot then slot.selItemId, slot.active = v.id, v.active end
		end
		-- The items put in since: nothing wears them now, and a try is
		-- never gone back to, so they'd only pile up in PoB's list for as
		-- long as the search runs. (From RAW_ID up: one per unique, worn
		-- again by the next raw calculation.)
		for id in pairs(temp_items) do
			if id < long_fns.RAW_ID and not s.temp[id] then
				itemsTab.items[id], temp_items[id], edit_origin[id] = nil, nil, nil
			end
		end
		spec:RestoreUndoState(s.tree)
		spec:BuildAllDependsAndPaths()
		tree_changed = true
		for i = #moves, 1, -1 do moves[i] = nil end
		for i, m in ipairs(deep(s.moves)) do moves[i] = m end
		current, current_score = s.current, s.score
		for k in pairs(spent) do spent[k] = nil end
		for k, v in pairs(s.spent) do spent[k] = v end
		points, respec = s.points, s.respec
		for k in pairs(locked) do locked[k] = nil end
	end

	-- The slots a combination may fill (the equipment the greedy's unique
	-- phase searches; not flasks or jewels) and each slot's uniques, by
	-- the same rules as unique_phase (level, budget, weapon kind, valid for
	-- the slot, not what the seed wears there).
	local by_name = {}
	function long_fns.long_slots()
		local list = {}
		local worn_names = {}
		for _, slot in ipairs(itemsTab.orderedSlots or {}) do
			local worn = itemsTab.items[slot.selItemId or 0]
			if worn then worn_names[slot.slotName] = worn.name end
		end
		for _, slot in ipairs(itemsTab.orderedSlots or {}) do
			local name = slot.slotName
			local kind = name:match("^(%a+)")
			-- The weapon slots of the set the goal's skills are used in
			-- (W.in_play), as the window's search tries them.
			if W.in_play(slot) and not name:match("^Jewel") and not slot.parentSlot and not slot.nodeId
				and not OPT_SKIP_SLOTS[kind] and searched(name) then
				local worn = itemsTab.items[slot.selItemId or 0]
				local us = {}
				for _, u in ipairs(optimizer_uniques()) do
					local item = u.item
					local level = item.requirements and item.requirements.level or 0
					local weapon_ok = weapon_kind_ok(name, worn, item)
					-- (By poe.ninja's price alone: what the trade site has
					-- of a copy comes and goes, and a list that changed
					-- would start the pairs from the first again.)
					if weapon_ok and (allow_higher or level <= character) and affordable(u, name, true)
						and (not worn or worn.name ~= item.name)
						-- (An off-hand by whether any main hand of the
						-- combination could leave a hand for it, which is
						-- looked at with both on: here by PoB's own set.)
						and W.fits(item, name) then
						us[#us + 1] = u
						by_name[u.name] = u
					end
				end
				if #us > 0 then
					list[#list + 1] = {
						slot = slot, name = name, uniques = us,
						jewelry = (kind == "Ring" or kind == "Amulet" or kind == "Belt"),
					}
				end
			end
		end
		return list, worn_names
	end

	-- A unique worn for a raw calculation: one id per unique, kept.
	-- (Items put in for good are numbered from 1000000.)
	long_fns.RAW_ID = 2000000
	local raw_ids = {}
	function long_fns.raw_id(u)
		local id = raw_ids[u]
		if id and itemsTab.items[id] == u.item then return id end
		id = long_fns.RAW_ID
		while itemsTab.items[id] do id = id + 1 end
		itemsTab.items[id] = u.item
		temp_items[id] = true
		raw_ids[u] = id
		return id
	end
	-- Whether a combination's uniques, all put on, can be worn together: a
	-- shield beside a two-hander can't, and would be scored as neither.
	function W.combo_fits(combo)
		for name, uname in pairs(combo) do
			if not W.fits(by_name[uname].item, name) then return false end
		end
		return true
	end
	-- One calculation of the combination in the seed's build (nil: it
	-- can't be worked out, or a guard refuses it).
	function long_fns.raw_score(combo)
		-- A copy found too dear since the list was made.
		for name, uname in pairs(combo) do
			if not affordable(by_name[uname], name) then return nil end
		end
		local undo = {}
		for name, uname in pairs(combo) do
			local slot = itemsTab.slots[name]
			if slots_saved[name] == nil then slots_saved[name] = slot.selItemId or 0 end
			undo[#undo + 1] = { slot = slot, id = slot.selItemId }
			slot.selItemId = long_fns.raw_id(by_name[uname])
		end
		local out = W.combo_fits(combo) and calc({})
		for i = #undo, 1, -1 do undo[i].slot.selItemId = undo[i].id end
		if out and allowed(out) then return score(out) end
		return nil
	end
	-- The combination put in for good (from the seed), as moves like the
	-- unique phase's; its slots locked. False if it can't be worked out.
	function long_fns.apply_combo(combo)
		local names = {}
		for name in pairs(combo) do names[#names + 1] = name end
		table.sort(names)
		-- Each at its own copy's price, before anything is put on.
		for _, name in ipairs(names) do
			local u = by_name[combo[name]]
			if not u or not W.sure(u, name) then return false end
		end
		for _, name in ipairs(names) do
			local slot = itemsTab.slots[name]
			local u = by_name[combo[name]]
			if not slot or not u then return false end
			if slots_saved[name] == nil then slots_saved[name] = slot.selItemId or 0 end
			local id = 1000000 + #moves + 1
			while itemsTab.items[id] do id = id + 1 end
			u.item.id = id
			itemsTab.items[id] = u.item
			temp_items[id] = true
			slot.selItemId = id
			local out = calc({})
			if not out then return false end
			record("item", string.format("%s in %s", W.named(u), name),
				{ kind = "add_item", source = "unique", name = u.name, wear = true, slot = name }, out, true)
			W.priced_move(u)
			spent[name] = moves[#moves].price or 0
			locked[name] = true
		end
		if not W.combo_fits(combo) then return false end
		return true
	end
	-- The greedy phases again around what's locked, a few rounds, until a
	-- round gains nothing; `rares` adds crafted rares (minutes a try).
	local polish_phases = { gem_phase, item_phase, jewel_phase, flask_phase, anoint_phase,
		socket_phase, passive_phase }
	local function polish(rares)
		for _ = 1, 4 do
			if time_up() then return end
			local any = false
			-- (With a focus on gear, only the phases that change gear: the
			-- rest is what was asked to be left for now, and would take
			-- most of each try's time.)
			for _, f in ipairs(long_fns.focus_phases or polish_phases) do
				if f() then any = true end
			end
			if rares and rare_phase() then any = true end
			if not any then break end
		end
	end
	function long_fns.near_best(s)
		-- Against the best without the deeper passive search: a try is
		-- polished by the greedy, and the seed's items with a searched
		-- tree could be out of reach of every combination's greedy one,
		-- though its own deeper search would pass it.
		local best = L.plain or L.best
		return best == nil or s >= best - 0.02 * math.abs(best)
	end
	-- A polished try reported to the app if it's among this worker's ten
	-- best (the app keeps the overall ten, distinct, and the tally).
	local function report(combo, stage, s)
		local tops = L.tops
		-- (The seed always: the app measures every find against it.)
		if stage ~= "seed" and #tops >= 10 and s <= tops[#tops] then return end
		tops[#tops + 1] = s
		table.sort(tops, function(x, y) return x > y end)
		if #tops > 10 then tops[#tops] = nil end
		local tree = tree_alloc_facts(b)
		reply({
			ok = true, long_find = true,
			find = {
				-- (With a focus on, what it found is told as its own: the
				-- app counts it for that button, and goes on from it.)
				combo = long_fns.with_base(combo), stage = L.focus or stage, score = s, worker = worker,
				after = numbers(current), moves = moves, tried = tried, start = L.start_score,
				-- The build's own numbers, for the window to say what the
				-- find does to DPS and to EHP (the app keeps one copy).
				before = before,
				tree_alloc = tree.alloc, tree_chosen = tree.chosen, tree_weapon_sets = tree.weapon_sets,
			},
		})
	end
	-- A combination with the uniques of the find the search started from
	-- (long_req.base_combo) that are still worn: what the build found is
	-- made of, which is what's tried again once the character changes. One
	-- the search has since put something else over is left out.
	function long_fns.with_base(combo)
		local c = copy_combo(combo)
		for name, uname in pairs(L.base_combo or {}) do
			local slot = itemsTab.slots[name]
			local worn = slot and itemsTab.items[slot.selItemId or 0]
			if c[name] == nil and worn and worn.name == L.base_worn[name] then c[name] = uname end
		end
		return c
	end
	local seed_state = nil
	-- One try: the combination, polished, from the seed; its score (or
	-- nil: refused, or stopped), the seed's state put back after.
	local function try_combo(combo, stage)
		local s = nil
		if long_fns.apply_combo(combo) then
			polish(false)
			if not stopped and allowed(current) then
				s = current_score
				if req.rares and long_fns.near_best(s) then
					polish(true)
					if not stopped and allowed(current) then s = math.max(s, current_score) end
				end
			end
		end
		-- A score PoB couldn't put a figure on (NaN after a 0/0, or
		-- infinite: a unique that leaves the skill unusable can do it)
		-- isn't a find: JSON can't carry it, and it compares with nothing.
		if s and (s ~= s or s == math.huge or s == -math.huge) then s = nil end
		if s and not stopped then
			if L.best == nil or s > L.best then L.best, L.best_combo = s, copy_combo(combo) end
			report(combo, stage, s)
			-- The best combination so far (by the greedy's passives): its
			-- own tree searched too. Only then, as it takes minutes.
			local lead = L.plain == nil or s > L.plain + 1e-9 * math.max(1, math.abs(L.plain))
			if lead then L.plain = s end
			-- (Not with a focus on gear: minutes of passives each time a
			-- better piece is found is what the button is pressed against.)
			if lead and long_fns.deep_on() and not L.focus then
				long_fns.deep_trees({ combo = combo, stage = stage, rounds = 3 })
			end
		end
		long_fns.load_state(seed_state)
		return s
	end

	-- The combinations of `k` options from `pool` (options: a slot and one
	-- of its uniques), in order of their index tuples i1 < i2 < ... < ik:
	-- combos.lua, tested without PoB.
	local worn_names
	function long_fns.combo_of(pool, idx)
		local c = new_combo()
		for _, i in ipairs(idx) do c[pool[i].slot.name] = pool[i].u.name end
		return c
	end
	-- How many combinations of k this worker gets (shown as progress).
	local function count(pool, k, only_mixed)
		local total = POE2_PRICER_COMBOS.count(pool, k, worn_names, only_mixed)
		return math.floor((total + workers - 1 - worker) / workers)
	end
	-- Raw calculations in a batch before its best few are polished: about
	-- as long as polishing them takes, so both kinds of work get time.
	local BATCH, POLISH_PER_BATCH = 1500, 3
	local function enumerate(stage, pool, k, only_mixed, all_raw)
		local n = #pool
		if k > n then return true end
		if not (L.stage == stage and L.k == k and type(L.index) == "table" and #L.index == k) then
			L.stage, L.k, L.counter, L.done = stage, k, 0, 0
			L.index = setmetatable({}, { __jsontype = "array" })
			for i = 1, k do L.index[i] = i end
		end
		L.doing = stage
		L.total = count(pool, k, only_mixed)
		local idx = L.index
		local batch, in_batch = {}, 0
		local function polish_batch()
			table.sort(batch, function(x, y) return x.s > y.s end)
			for i = 1, math.min(POLISH_PER_BATCH, #batch) do
				if time_up() then break end
				try_combo(batch[i].combo, stage)
			end
			batch, in_batch = {}, 0
		end
		local more = true
		while more do
			if time_up() then return false end
			local mine = false
			local combo, parts
			if POE2_PRICER_COMBOS.valid(pool, idx, worn_names, only_mixed) then
				mine = L.counter % workers == worker
				L.counter = L.counter + 1
				-- `all_raw` (the pairs): every worker works out every
				-- combination's raw number, so all find the same synergies
				-- (long_fns.note_synergy) and build the same candidates
				-- for the triples without talking to each other; each
				-- still polishes only its own share. A raw number is one
				-- calculation; the polish is most of the time.
				if mine or all_raw then
					combo = long_fns.combo_of(pool, idx)
					parts = {}
					for i, at in ipairs(idx) do parts[i] = pool[at] end
				end
			end
			-- Moved on before the work: what the checkpoint holds is always
			-- the next combination to look at (the counter counting this).
			more = POE2_PRICER_COMBOS.next_index(idx, n)
			if combo and not mine then
				local s = long_fns.raw_score(combo)
				long_fns.note_synergy(parts, s)
			end
			if mine then
				local s = long_fns.raw_score(combo)
				if all_raw then long_fns.note_synergy(parts, s) end
				L.done = (tonumber(L.done) or 0) + 1
				in_batch = in_batch + 1
				if s then
					batch[#batch + 1] = { combo = combo, s = s }
					if #batch > POLISH_PER_BATCH * 4 then
						table.sort(batch, function(x, y) return x.s > y.s end)
						for i = #batch, POLISH_PER_BATCH + 1, -1 do batch[i] = nil end
					end
				end
				if in_batch >= BATCH then polish_batch() end
			end
		end
		if not time_up() then polish_batch() end
		if time_up() then return false end
		-- Done with k: a resume starts on the next (the stage's caller
		-- moves the stage on when it has no more).
		L.k, L.index, L.counter, L.done, L.total = k + 1, nil, 0, 0, nil
		return true
	end

	-- Annealing: a few slots changed at random (each to one of its uniques
	-- or back to the seed's item), polished, kept when better, or when
	-- worse with a chance that shrinks with how much worse and how cold it
	-- is. A tenth of the time it starts again from the best found.
	function long_fns.neighbour(slots_list, from)
		local c = copy_combo(from)
		local changes = 1 + math.floor(rand() * 3)
		-- Guided (Ches, 2026-12-20: "more intelligent, not just brute
		-- force"): a third of the steps put in a pair found to work
		-- together (L.synergy); the rest pick a slot's unique by how it
		-- did on its own (long_fns.ranked: best first), rand()^2 leaning
		-- to the top of the list without ever ruling the rest out.
		local syn = type(L.synergy) == "table" and L.synergy or {}
		if #syn > 0 and rand() < 1 / 3 then
			local pick = syn[1 + math.floor(rand() ^ 2 * #syn)]
			for _, key in ipairs({ pick.a, pick.b }) do
				local slot_name, uname = key:match("^(.-)=(.*)$")
				if slot_name then c[slot_name] = uname end
			end
		else
			for _ = 1, changes do
				local sl = slots_list[1 + math.floor(rand() * #slots_list)]
				local list = long_fns.ranked and long_fns.ranked[sl.name] or sl.uniques
				-- One chance in (n + 1) to put back the seed's item.
				if rand() * (#list + 1) < 1 then
					c[sl.name] = nil
				else
					c[sl.name] = list[1 + math.floor(rand() ^ 2 * #list)].name
				end
			end
		end
		-- The same rules as the stages' (rings alike, no unique twice).
		local used = {}
		for _, uname in pairs(c) do
			if used[uname] then return nil end
			used[uname] = true
		end
		for slot_name, worn in pairs(worn_names) do
			if used[worn] and not c[slot_name] then return nil end
		end
		if next(c) == nil then return nil end
		return c
	end
	local function explore(slots_list)
		L.stage, L.k, L.index, L.total, L.doing = "explore", nil, nil, nil, "explore"
		local a = L.anneal
		if type(a) ~= "table" then
			a = { combo = new_combo(), score = L.seed_score or 0, temp = 0.05, step = 0 }
			L.anneal = a
		end
		a.combo = copy_combo(a.combo)
		-- A walk kept from before the build changed may hold uniques this
		-- build can't take now (or slots it doesn't search): they're
		-- dropped, else every step from it would fail to apply.
		local searched_slot = {}
		for _, sl in ipairs(slots_list) do searched_slot[sl.name] = true end
		for name, uname in pairs(copy_combo(a.combo)) do
			if not searched_slot[name] or not by_name[uname] then a.combo[name] = nil end
		end
		if L.best_combo then
			for name, uname in pairs(L.best_combo) do
				if not searched_slot[name] or not by_name[uname] then L.best_combo = nil break end
			end
		end
		a.temp = tonumber(a.temp) or 0.05
		local tried_keys, kept = {}, 0
		while not time_up() do
			a.step = (tonumber(a.step) or 0) + 1
			if L.best_combo and rand() < 0.1 then
				a.combo, a.score = copy_combo(L.best_combo), L.best
			end
			local c = long_fns.neighbour(slots_list, a.combo)
			local key = c and long_fns.combo_key(c)
			if c and not tried_keys[key] then
				-- Remembered while it runs, so the same try isn't polished
				-- twice; forgotten past a size (and on a resume).
				if kept > 200000 then tried_keys, kept = {}, 0 end
				tried_keys[key] = true
				kept = kept + 1
				local s = try_combo(c, "explore")
				if s then
					local cur = tonumber(a.score) or s
					local scale = math.max(math.abs(cur), 1e-9) * a.temp
					if s >= cur or rand() < math.exp((s - cur) / scale) then
						a.combo, a.score = c, s
					end
				end
			end
			a.temp = a.temp * 0.99
			if a.temp < 0.002 then a.temp = 0.05 end
		end
	end

	-- The stages (Ches, 2026-12-20, asked for a search smarter than trying
	-- every combination): every unique alone first (singles), every pair,
	-- noting the pairs worth more together than apart (synergy), then
	-- threes and fours only from the candidates: the best singles and the
	-- pieces of those pairs. Every set of three rings, amulets and belts
	-- (32,130 sets of four on Ches's set-up) was most of the first day,
	-- spent on pieces that did nothing on their own and nothing in pairs.
	-- "jewelry" is the old first stage: a cursor kept from it starts again.
	local STAGE_ORDER = { seed = 0, rescore = 0, jewelry = 1, singles = 1, pairs = 2, triples = 3, quads = 4, explore = 5 }
	-- How many candidates the threes and fours are made from: C(40, 3) is
	-- about 9,900 threes, C(24, 4) about 10,600 fours (fewer: one per slot).
	long_fns.CANDIDATES = { triples = 40, quads = 24 }
	-- The best singles always among the candidates, synergy or not.
	long_fns.TOP_SINGLES = 20
	-- The best singles polished in full (each worker its share).
	long_fns.POLISH_SINGLES = 6
	-- Pairs kept as synergies (most first), and how much more than its two
	-- singles a pair must be worth to count: 1% of the seed's score.
	long_fns.SYNERGY_KEEP, long_fns.SYNERGY_MIN = 40, 0.01
	-- A pair worth more together than its pieces apart: kept in L.synergy
	-- (best first, the strongest few), so the threes and fours are made
	-- from pieces that work together and the exploring leans to them.
	-- Raw numbers, measured against the seed: gain(a, b) - gain(a) - gain(b).
	function long_fns.note_synergy(parts, s)
		if not s or #parts ~= 2 then return end
		local seed = L.seed_score or 0
		local a, b = parts[1], parts[2]
		if not (a.gain and b.gain) or a.gain == -math.huge or b.gain == -math.huge then return end
		local extra = (s - seed) - a.gain - b.gain
		if s <= seed or extra <= long_fns.SYNERGY_MIN * math.max(math.abs(seed), 1) then return end
		local list = type(L.synergy) == "table" and L.synergy or setmetatable({}, { __jsontype = "array" })
		L.synergy = list
		local ka, kb = a.slot.name .. "=" .. a.u.name, b.slot.name .. "=" .. b.u.name
		for _, e in ipairs(list) do
			if e.a == ka and e.b == kb then return end
		end
		list[#list + 1] = { a = ka, b = kb, extra = extra }
		table.sort(list, function(x, y)
			if x.extra ~= y.extra then return x.extra > y.extra end
			return x.a .. x.b < y.a .. y.b
		end)
		for i = #list, long_fns.SYNERGY_KEEP + 1, -1 do list[i] = nil end
	end
	-- Every unique alone in its slot, one raw calculation each (about 150
	-- on Ches's set-up: seconds): its gain over the seed (-inf: a guard
	-- refuses it). Every worker works them all out, so all order the pool
	-- alike. The pool is then ordered best first, so the pairs come in
	-- order of promise; each slot's list too, for the exploring.
	function long_fns.score_singles(pool, slots_list)
		local seed = L.seed_score or 0
		L.doing = "singles"
		for _, e in ipairs(pool) do
			local c = new_combo()
			c[e.slot.name] = e.u.name
			local s = long_fns.raw_score(c)
			e.gain = s and (s - seed) or -math.huge
		end
		local function better(x, y)
			if x.gain ~= y.gain then return x.gain > y.gain end
			if x.slot.name ~= y.slot.name then return x.slot.name < y.slot.name end
			return x.u.name < y.u.name
		end
		table.sort(pool, better)
		long_fns.ranked = {}
		for _, sl in ipairs(slots_list) do
			local list = {}
			for _, e in ipairs(pool) do
				if e.slot == sl then list[#list + 1] = e.u end
			end
			long_fns.ranked[sl.name] = list
		end
	end
	-- The candidates for the threes and fours: the pieces of the synergy
	-- pairs (strongest first), then the best singles, at most `cap`; a
	-- piece no guard allows alone and in no synergy pair is dead weight,
	-- left out. The same on every worker (the same singles and pairs).
	function long_fns.candidates(pool, cap)
		local by_key, list, seen = {}, {}, {}
		for _, e in ipairs(pool) do by_key[e.slot.name .. "=" .. e.u.name] = e end
		local function add(e)
			if e and not seen[e] and #list < cap then
				seen[e] = true
				list[#list + 1] = e
			end
		end
		for _, pair in ipairs(type(L.synergy) == "table" and L.synergy or {}) do
			add(by_key[pair.a])
			add(by_key[pair.b])
		end
		local singles = 0
		for _, e in ipairs(pool) do
			if singles >= long_fns.TOP_SINGLES then break end
			if e.gain ~= -math.huge then
				add(e)
				singles = singles + 1
			end
		end
		return list
	end
	-- ===== Whole passive trees (the deeper passive search) =====
	-- Ches (2026-12-23) asked whether the optimizer tries different paths
	-- through the passives; it didn't (see passive_phase), and he wanted a
	-- deeper search in the long search. tree_search.lua says how trees are
	-- picked; this is the part that works them out with PoB:
	--   1. around one tree, what every passive in reach is worth, alone
	--      (one calculation each; passives alike share one), and which
	--      only pay off together (long_fns.deep_pairs);
	--   2. tens of thousands of whole trees guessed from that, without PoB;
	--   3. the best few dozen worked out by PoB in full, guards and all;
	--   4. the best of those join a small pool of different trees, and the
	--      best not yet searched around is next, until none is left.
	-- A pool, not only the best: the best tree's neighbourhood may be a
	-- dead end where the third best's isn't.
	-- Runs before the seed, on the build as it stands, after it, on its
	-- items, and again on each combination of uniques that becomes the
	-- best.
	long_fns.DEEP = { POOL = 6, STEPS = 5000, GUESS_SECONDS = 8, LOTS = 5, LOT = 10, ROUNDS = 12,
		-- Rounds before the seed (trees_first): the first few find most of the
		-- gain; the seed and the other workers, who wait for it, come next.
		FIRST_ROUNDS = 4 }
	-- What the search counts, for the window ("12,300 trees weighed").
	function long_fns.deep_on()
		return req.passives and req.deep_passives ~= false and long_req ~= nil
			and ((tonumber(req.points) or 0) > 0 or (tonumber(req.respec) or 0) > 0)
	end
	-- The tree as tree_search.lua takes it. Built once per search from
	-- PoB's spec: which passives there are and how they join doesn't
	-- change while it runs (a socket the greedy bought is fixed, below).
	function long_fns.deep_graph()
		local links, global, named, flex, fixed, free, roots = {}, {}, {}, {}, {}, {}, {}
		local start, now = {}, {}
		local sets = tree_saved.weaponSets or {}
		for _, id in ipairs(tree_saved.hashList) do
			local node = spec.nodes[id]
			if node and not node.ascendancyName and node.type ~= "ClassStart" and node.type ~= "AscendClassStart" then
				start[id] = tonumber(sets[id]) or 0
			end
		end
		local function unlocked(node)
			for _, id in ipairs(node.unlockConstraint and node.unlockConstraint.nodes or {}) do
				if not (spec.nodes[id] and spec.nodes[id].alloc) then return false end
			end
			return true
		end
		-- What a tree may take: what `spend` may, plus what its paths go
		-- through (attribute passives and empty sockets).
		local function takes(node)
			return (PASSIVE_KINDS[node.type] or node.type == "Socket") and not is_quest_reward(node)
				and not node.isOnlyWeaponSet and not node.isMultipleChoice and not node.isMultipleChoiceOption
				and not node.isMultipleChoiceVariant and not node.containJewelSocket
				and unlocked(node)
				and (not node.variantRequirement
					or (node.variantRequirement.effectId and spec:IsNodeVariantVisible(node)))
		end
		local inside = {}
		for id, node in pairs(spec.nodes) do
			if not node.ascendancyName and node.type ~= "Mastery" and node.type ~= "AscendClassStart" then
				if node.type == "ClassStart" then
					if node.alloc then roots[#roots + 1] = id inside[id] = node end
				elseif node.alloc or start[id] or takes(node) then
					inside[id] = node
					if node.alloc then now[id] = tonumber(node.allocMode) or 0 end
					if node.type == "Keystone" or node.type == "Socket" or node.containJewelSocket then
						global[id] = true
					end
					if node.type ~= "Normal" then named[id] = true end
					if node.isAttribute then flex[id] = true end
					if node.isFreeAllocate ~= nil then free[id], fixed[id] = true, true end
					-- Never refunded: what the greedy never refunds. A
					-- socket holds a jewel (the greedy's own finds among
					-- them), a wanted passive is Ches's to keep, and one a
					-- worn off-hand needs would empty the hand.
					if node.alloc and (wanted[node] or node.type == "Socket" or not takes(node)
						or W.keeps(node)) then
						fixed[id] = true
					end
				end
			end
		end
		for id, node in pairs(inside) do
			local list = {}
			for _, o in ipairs(node.linked or {}) do
				if inside[o.id] == o then list[#list + 1] = o.id end
			end
			table.sort(list)
			links[id] = list
		end
		table.sort(roots)
		-- The refunds that gave some of the build's own another attribute.
		local switched = 0
		for _ in pairs(W.switched) do switched = switched + 1 end
		-- Weapon sets: as the greedy (W.modes_for), new passives go to one
		-- set only when both are searched; the build's own may come back.
		local modes, back = { 0 }, {}
		local has = {}
		for _, m in pairs(start) do has[m] = true end
		for m = 1, 2 do
			if W.dual or has[m] then modes[#modes + 1] = m end
			if not W.dual then back[m] = true end
		end
		-- (A Master at Arms's third: its own, never new ones.)
		if has[3] then modes[#modes + 1], back[3] = 3, true end
		return {
			links = links, global = global, named = named, flex = flex, fixed = fixed, free = free,
			roots = roots, start = start, now = now, modes = modes, back = back, cap = W.ws_cap,
			points = math.max(0, math.floor(tonumber(req.points) or 0)),
			respec = math.max(0, math.floor(tonumber(req.respec) or 0) - switched),
			rand = rand,
		}
	end
	-- An attribute passive made to give attribute `index` (PoB's order),
	-- or put back as the tree has it (nil).
	function long_fns.deep_attribute(id, index)
		if index then
			spec:SwitchAttributeNode(id, index)
			-- PoB only notes the pick there, and puts it in the node when
			-- it next rebuilds the tree: a calculation with the node added
			-- (deep_score, deep_measure) counted it as nothing, and a tree
			-- with two of them came out 1.5% under what it is.
			local own = spec.hashOverrides[id]
			if own then spec:ReplaceNode(spec.nodes[id], own) end
		else
			spec.hashOverrides[id] = nil
			spec:ReplaceNode(spec.nodes[id], spec.tree.nodes[id])
		end
	end
	-- A pool entry: a tree, the jewels in the sockets it buys (socket's
	-- passive -> which jewel: long_fns.deep_jewels) and the attribute each
	-- attribute passive it buys gives. All plain data: it's in the
	-- checkpoint (deep_write), to go on from after a restart.
	function long_fns.deep_write(e)
		local ids = {}
		for id, m in pairs(e.tree) do ids[#ids + 1] = m == 0 and tostring(id) or (id .. ":" .. m) end
		table.sort(ids)
		local jewels, attrs = new_combo(), new_combo()
		for id, key in pairs(e.jewels) do jewels[tostring(id)] = key end
		for id, i in pairs(e.attrs) do attrs[tostring(id)] = i end
		return { tree = table.concat(ids, ","), jewels = jewels, attrs = attrs, score = e.score, done = e.done or false }
	end
	function long_fns.deep_read(w)
		local e = { tree = {}, jewels = {}, attrs = {}, score = tonumber(w.score), done = w.done and true or false }
		for part in tostring(w.tree or ""):gmatch("[^,]+") do
			local id, m = part:match("^(%d+):?(%d*)$")
			if id then e.tree[tonumber(id)] = tonumber(m) or 0 end
		end
		for id, key in pairs(type(w.jewels) == "table" and w.jewels or {}) do e.jewels[tonumber(id) or 0] = key end
		for id, i in pairs(type(w.attrs) == "table" and w.attrs or {}) do e.attrs[tonumber(id) or 0] = tonumber(i) end
		return e
	end
	-- The jewels a bought socket may hold, by a name that means the same
	-- in the next run: a unique's, or the id of one of the build's own.
	-- Not one that would be moved out of another socket: a tree's worth
	-- would then hang on what that socket loses; jewel_phase moves those.
	function long_fns.deep_jewels()
		local by_key = {}
		if not req.jewels then return by_key end
		for _, cand in ipairs(jewel_candidates()) do
			-- (Only those the budget is sure to cover: a whole tree is
			-- grown around the jewels it buys, so one found too dear at
			-- the end would throw the tree away.)
			if cand.u then
				if W.sure(cand.u, "Jewels") then by_key["u:" .. cand.u.name] = cand end
			elseif not cand.from then by_key["own:" .. tostring(cand.item.id)] = cand end
		end
		return by_key
	end
	-- `f` run with an entry's jewels in their sockets, put back after.
	function long_fns.deep_with_jewels(jewels, by_key, f)
		local undo = {}
		for id, key in pairs(jewels) do
			local cand, slot = by_key[key], long_fns.deep_slot[id]
			if cand and slot then
				if slots_saved[slot.slotName] == nil then slots_saved[slot.slotName] = slot.selItemId or 0 end
				undo[#undo + 1] = { slot = slot, id = slot.selItemId }
				slot.selItemId = cand.u and long_fns.raw_id(cand.u) or cand.item.id
			end
		end
		local r = f()
		for _, u in ipairs(undo) do u.slot.selItemId = u.id end
		return r
	end
	-- Whether an allocated passive is one a tree lists (deep_graph's).
	function long_fns.deep_ours(node)
		return not node.ascendancyName and node.type ~= "ClassStart" and node.type ~= "AscendClassStart"
			and node.type ~= "Mastery"
	end
	-- The build's tree made an entry's, in PoB's spec (its jewels too),
	-- and the search's standing worked out on it. False if PoB can't, or
	-- drops one of its passives (it checks how they join itself).
	function long_fns.deep_put(e, by_key)
		for id, node in pairs(spec.allocNodes) do
			if long_fns.deep_ours(node) and e.tree[id] == nil then
				if node.isAttribute then long_fns.deep_attribute(id, nil) end
				spec:DeallocSingleNode(node)
			end
		end
		for id, m in pairs(e.tree) do
			local node = spec.nodes[id]
			if not node.alloc then
				node.alloc = true
				spec.allocNodes[id] = node
				if node.isAttribute then
					long_fns.deep_attribute(id, long_fns.deep_index(e, id))
				end
			end
			node.allocMode = m
		end
		spec:BuildAllDependsAndPaths()
		tree_changed = true
		for id in pairs(e.tree) do
			if not spec.allocNodes[id] then return false end
		end
		for id, key in pairs(e.jewels) do
			local cand, slot = by_key[key], long_fns.deep_slot[id]
			if not cand or not slot then return false end
			if slots_saved[slot.slotName] == nil then slots_saved[slot.slotName] = slot.selItemId or 0 end
			slot.selItemId = cand.u and long_fns.raw_id(cand.u) or cand.item.id
		end
		local out = calc({})
		if not out then return false end
		current, current_score = out, score(out)
		return true
	end
	function long_fns.finite(v)
		return type(v) == "number" and v == v and v ~= math.huge and v ~= -math.huge
	end
	-- One calculation with passives added and taken out: how much the
	-- score moved, as a share of where it stands, and how far each guard
	-- moved. Guards aside (W.unguarded): see calc.
	function long_fns.deep_try(add, remove, only)
		W.unguarded = true
		local out = calc({ addNodes = add, removeNodes = remove }, only)
		W.unguarded = false
		if not out then return nil end
		local s = score(out)
		if not long_fns.finite(s) then return nil end
		return (s - current_score) / math.max(math.abs(current_score), 1e-9), long_fns.deep_slack(out), out
	end
	function long_fns.deep_slack(out)
		local v = W.slacks_one(out)
		if W.dual then
			for _, x in ipairs(W.slacks_two(W.pair_of[out])) do v[#v + 1] = x end
		end
		return v
	end
	-- What each passive in reach is worth around the tree PoB holds (an
	-- entry just put in). `skip` (from the first tree measured): passives
	-- that did nothing there aren't measured again around the next (most
	-- of the tree is other builds' passives), so later rounds are quick.
	function long_fns.deep_measure(ts, e, by_key, skip)
		local m = {
			base = e.tree, worth = { [0] = {}, {}, {}, {} }, pairs = {}, once = {}, moves = {},
			slack = long_fns.deep_slack(current), flex_n = #OPT_ATTRS, flex_by = 0.5, flex_each = {}, jewel = {},
			nothing = {},
		}
		local function note(id, mode, gain, slack, sign)
			m.worth[mode][id] = gain
			local mv
			for i, s in ipairs(slack) do
				local d = (s - m.slack[i]) * sign
				if math.abs(d) > 1e-9 then mv = mv or {} mv[i] = d end
			end
			if mode == 0 or not m.moves[id] then m.moves[id] = mv end
			return math.abs(gain) > 1e-7 or mv ~= nil
		end
		-- What the tree has: what's lost without each.
		for id, mode in pairs(e.tree) do
			if time_up() then return nil end
			local node = spec.nodes[id]
			if not ts.fixed[id] and (node.modKey or "") ~= "" then
				local gain, slack = long_fns.deep_try(nil, { [node] = true }, W.dual and mode ~= 0 and mode or nil)
				if gain then note(id, mode, -gain, slack, -1) end
			end
		end
		-- An attribute passive gives what's picked: the pick that does
		-- most counts for all of them.
		m.attribute = spec.attributeIndex or 1
		-- What's in reach. Passives alike (the same mods) do the same, so
		-- one calculation is enough for all of them; but a radius jewel's
		-- reach makes two alike differ, so those near one are on their own.
		local seen = {}
		local attr_worth, attr_move
		local ids = {}
		for id in pairs(ts:in_reach(e.tree)) do ids[#ids + 1] = id end
		table.sort(ids)
		for _, id in ipairs(ids) do
			local node = spec.nodes[id]
			if time_up() then return nil end
			if node.isAttribute then
				if not attr_worth then
					attr_worth = 0
					for i = 1, #OPT_ATTRS do
						long_fns.deep_attribute(id, i)
						local gain, slack = long_fns.deep_try({ [node] = true }, nil)
						if gain and gain > attr_worth then attr_worth, m.attribute = gain, i end
						if gain then
							-- (Each its own: "% increased Dexterity" makes
							-- that one's bigger.)
							m.flex_each[i] = slack[i] - m.slack[i]
							attr_move = math.max(attr_move or 0, m.flex_each[i])
						end
					end
					long_fns.deep_attribute(id, nil)
					if attr_move and attr_move > 0 then m.flex_by = attr_move end
				end
				m.worth[0][id] = attr_worth
			elseif node.type == "Socket" then
				local slot = long_fns.deep_slot[id]
				if slot and (slot.selItemId or 0) == 0 and not (skip and skip[id]) then
					local best, best_key
					for key, cand in pairs(by_key) do
						if itemsTab:IsItemValidForSlot(cand.item, slot.slotName) then
							W.unguarded = true
							local out = try_jewel(slot, cand, { [node] = true })
							W.unguarded = false
							local s = out and score(out)
							if s and long_fns.finite(s) and allowed(out) and (not best or s > best) then
								best, best_key = s, key
							end
						end
						if time_up() then return nil end
					end
					local gain = best and (best - current_score) / math.max(math.abs(current_score), 1e-9)
					if gain and gain > 1e-7 then
						m.worth[0][id], m.once[id], m.jewel[id] = gain, best_key, best_key
					else
						m.nothing[id] = true
					end
				end
			elseif (node.modKey or "") ~= "" and not (skip and skip[id]) then
				local near = next(node.conqueredBy or {}) ~= nil or long_fns.deep_near_jewel(node)
				local key = near and id or (node.modKey .. "|" .. node.type)
				local same = seen[key]
				if not same then
					same = { any = false }
					for _, mode in ipairs(ts.g.modes) do
						if (mode == 0 or not ts.g.global[id]) and (not ts.g.back[mode] or ts.g.start[id] == mode) then
							node.allocMode = mode
							local gain, slack = long_fns.deep_try({ [node] = true }, nil, W.dual and mode ~= 0 and mode or nil)
							node.allocMode = 0
							if gain then same[mode] = { gain, slack } end
						end
					end
					-- One of the build's set passives, torn out: only it
					-- can come back to its set.
					if ts.g.start[id] == nil then seen[key] = same end
				end
				local any = false
				for mode, r in pairs(same) do
					if type(mode) == "number" and note(id, mode, r[1], r[2], 1) then any = true end
				end
				if not any then m.nothing[id] = true end
			end
		end
		return m
	end
	-- Whether a radius jewel the tree wears reaches a passive.
	function long_fns.deep_near_jewel(node)
		for _, slot in pairs(long_fns.deep_slot) do
			local item = itemsTab.items[slot.selItemId or 0]
			local socket = item and item.jewelRadiusIndex and spec.nodes[slot.nodeId]
			local at = socket and socket.nodesInRadius and socket.nodesInRadius[item.jewelRadiusIndex]
			if at and at[node.id] then return true end
		end
		return false
	end
	-- Passives worth nothing alone that pay off with another (more damage
	-- for each poison needs a second poison allowed): the greedy never
	-- takes the first of two. Trying every two is far too many (300
	-- passives make 45,000 pairs), so they're looked for as a group: with
	-- every passive that helps at all allocated at once, does taking out
	-- a handful that do nothing alone lose anything? If so, which of the
	-- handful; and for each of those, halving the rest finds its partner
	-- in about 20 calculations.
	function long_fns.deep_pairs(ts, m)
		local all, idle = {}, {}
		for _, id in ipairs(m.ids_nothing) do
			local node = spec.nodes[id]
			-- (Keystones take as much as they give: a tree with every one
			-- of them says nothing.)
			if node.type == "Notable" or node.type == "Normal" then idle[#idle + 1] = node all[#all + 1] = node end
		end
		local reach = ts:in_reach(m.base)
		for id, gain in pairs(m.worth[0]) do
			local node = spec.nodes[id]
			if reach[id] and gain > 0 and (node.type == "Notable" or node.type == "Normal") and not node.isAttribute then
				all[#all + 1] = node
			end
		end
		table.sort(all, function(x, y) return x.id < y.id end)
		table.sort(idle, function(x, y) return x.id < y.id end)
		-- The score with a list of passives added, some left out.
		local function with(list, out)
			local add = {}
			for _, n in ipairs(list) do if not (out and out[n]) then add[n] = true end end
			return long_fns.deep_try(add, nil)
		end
		local full = with(all)
		if not full then return end
		local found = {}
		local function search(from, to)
			if time_up() or #found >= 12 then return end
			local out = {}
			for i = from, to do out[idle[i]] = true end
			local s = with(all, out)
			-- 0.2% of the whole: less isn't worth the walk to two places.
			if not s or full - s <= 0.002 * (1 + math.max(0, full)) then return end
			if from == to then
				found[#found + 1] = idle[from]
				return
			end
			local mid = math.floor((from + to) / 2)
			search(from, mid)
			search(mid + 1, to)
		end
		for i = 1, #idle, 16 do search(i, math.min(#idle, i + 15)) end
		for _, x in ipairs(found) do
			local list = {}
			for _, n in ipairs(all) do if n ~= x then list[#list + 1] = n end end
			-- What x adds beside a list of others.
			local function adds(l)
				local add = {}
				for _, n in ipairs(l) do add[n] = true end
				local without_x = long_fns.deep_try(add, nil)
				add[x] = true
				local with_x = long_fns.deep_try(add, nil)
				return with_x and without_x and with_x - without_x or 0
			end
			while #list > 1 and not time_up() do
				local half, rest = {}, {}
				for i, n in ipairs(list) do
					local l = i <= #list / 2 and half or rest
					l[#l + 1] = n
				end
				local a, b2 = adds(half), adds(rest)
				if math.max(a, b2) <= 0.001 then list = {} break end
				list = a >= b2 and half or rest
			end
			local y = list[1]
			if y then
				local both = long_fns.deep_try({ [x] = true, [y] = true }, nil)
				local extra = both and both - (m.worth[0][x.id] or 0) - (m.worth[0][y.id] or 0) or 0
				if extra > 0.002 then
					m.pairs[#m.pairs + 1] = { a = x.id, b = y.id, extra = extra }
					-- Alike ones pay off with it as well, but one of each
					-- is enough to lead a tree there.
				end
			end
		end
	end
	-- A guessed tree made an entry: its sockets' jewels, and what each
	-- attribute passive it takes gives: whatever the tree falls short of
	-- (the refunds may have taken the dexterity a dagger needs), else
	-- what does most.
	function long_fns.deep_entry(ts, m, tree, base)
		local e = { tree = tree, jewels = {}, attrs = {}, done = false }
		local used = {}
		for id, key in pairs(base.jewels) do
			if tree[id] then e.jewels[id], used[key] = key, true end
		end
		local ids = {}
		for id in pairs(tree) do ids[#ids + 1] = id end
		table.sort(ids)
		local _, _, slack = ts:guess(m, tree)
		slack = slack or m.slack
		local short = {}
		for i = 1, #OPT_ATTRS do
			short[i] = math.max(0, -slack[i], W.dual and -slack[i + #slack / 2] or 0)
		end
		for _, id in ipairs(ids) do
			if m.jewel[id] and not e.jewels[id] and not used[m.jewel[id]] then
				e.jewels[id], used[m.jewel[id]] = m.jewel[id], true
			end
			if ts.g.flex[id] and ts.g.start[id] == nil then
				if base.tree[id] and base.attrs[id] then
					e.attrs[id] = base.attrs[id]
				elseif base.tree[id] == nil then
					local pick, most = m.attribute, 0
					for i = 1, #OPT_ATTRS do if short[i] > most + 1e-9 then pick, most = i, short[i] end end
					if most > 0 then short[pick] = short[pick] - m.flex_by end
					e.attrs[id] = pick
				end
			end
		end
		return e
	end
	-- Which attribute a passive an entry takes gives: the entry's pick, or
	-- for one of the build's own come back, the build's.
	function long_fns.deep_index(e, id)
		local own = tree_saved.hashOverrides[id]
		-- (The build's own, but for one W.meet gave another attribute.)
		local index = e.attrs[id] or W.switched[id] or (own and spec:GetAttributeIndexForNodeId(id, own.dn))
		return (index and index > 0 and index) or spec.attributeIndex or 1
	end
	-- How much of an entry's slack on each attribute comes from the
	-- attribute passives it takes beyond `base` (ts:learn's `given`).
	function long_fns.deep_given(ts, m, e, base)
		local given = {}
		for id in pairs(e.tree) do
			if ts.g.flex[id] and base.tree[id] == nil then
				local i = long_fns.deep_index(e, id)
				local by = m.flex_each[i] or 0
				given[i] = (given[i] or 0) + by
				-- Both weapon sets have it; set 2's slacks follow set 1's.
				if W.dual then
					local two = i + #m.slack / 2
					given[two] = (given[two] or 0) + by
				end
			end
		end
		return given
	end
	-- An entry worked out by PoB against the tree in the spec (`base`): its
	-- score (nil when a guard refuses it), and how far it is from each
	-- guard.
	function long_fns.deep_score(e, base, by_key)
		local add, remove, switched = {}, {}, {}
		for id, m in pairs(e.tree) do
			if base.tree[id] == nil then
				local node = spec.nodes[id]
				node.allocMode = m
				add[node] = true
				if node.isAttribute then
					long_fns.deep_attribute(id, long_fns.deep_index(e, id))
					switched[#switched + 1] = id
				end
			end
		end
		for id in pairs(base.tree) do
			if e.tree[id] == nil then remove[spec.nodes[id]] = true end
		end
		local gone = {}
		for id in pairs(base.jewels) do
			local slot = long_fns.deep_slot[id]
			if not e.jewels[id] and slot then gone[#gone + 1] = { slot, slot.selItemId } slot.selItemId = 0 end
		end
		local slack
		local s = long_fns.deep_with_jewels(e.jewels, by_key, function()
			local out = calc({ addNodes = add, removeNodes = remove })
			if not out then return nil end
			slack = long_fns.deep_slack(out)
			if not allowed(out) then return nil end
			local v = score(out)
			return long_fns.finite(v) and v or nil
		end)
		for _, g in ipairs(gone) do g[1].selItemId = g[2] end
		for _, id in ipairs(switched) do long_fns.deep_attribute(id, nil) end
		for node in pairs(add) do node.allocMode = 0 end
		return s, slack
	end
	-- The best tree found, made the search's own: its moves told as the
	-- optimizer tells them. The greedy's passive rows go (the tree is no
	-- longer theirs), its other rows stay, and the tree's own rows follow:
	-- what's refunded, then what's taken, each worked out on the way
	-- (restate_respec, as for the greedy's swaps).
	function long_fns.deep_adopt(ts, e, by_key)
		local kept, tree_rows = {}, { alloc = true, dealloc = true }
		for _, m in ipairs(moves) do
			-- (An attribute passive of the build's own that gives another
			-- attribute stays in the tree, so its row does too; one the
			-- tree gives up has only its refund to tell.)
			local id = tonumber(m.change.node)
			if not tree_rows[m.change.kind] or (W.switched[id] and m.change.kind == "alloc" and e.tree[id]) then
				kept[#kept + 1] = m
			end
		end
		-- Without the passives: where the kept rows' gains end now.
		spec:RestoreUndoState(tree_saved)
		for id, index in pairs(W.switched) do long_fns.deep_attribute(id, index) end
		spec:BuildAllDependsAndPaths()
		tree_changed = true
		local before_out = calc({})
		local snapshot = spec:CreateUndoState()
		-- The kept rows' gains, scaled to add up to where they leave the
		-- build's own tree (each was measured on the greedy's tree); what
		-- the passives add then shows on the passives' rows.
		local last, sum = start_score, 0
		local steps = {}
		for i, m in ipairs(moves) do
			steps[m] = (tonumber(m.score_after) or last) - last
			last = tonumber(m.score_after) or last
		end
		for _, m in ipairs(kept) do sum = sum + steps[m] end
		local stand = before_out and score(before_out) or start_score
		if not long_fns.finite(stand) then stand = start_score end
		local at = start_score
		for i, m in ipairs(kept) do
			local step = steps[m]
			if math.abs(sum) > 1e-9 then step = step * (stand - start_score) / sum end
			at = i == #kept and stand or at + step
			m.score_after = at
		end
		for i = #moves, 1, -1 do moves[i] = nil end
		for i, m in ipairs(kept) do moves[i] = m end
		-- The tree itself, then its rows against the build's own.
		if not long_fns.deep_put(e, by_key) then return false end
		local after = current
		local function row(kind, text, change, set_of, set)
			moves[#moves + 1] = {
				kind = kind, text = text, change = change, gain = gain_text(before_out or after, after),
				score_after = current_score,
			}
			set_of[moves[#moves]] = set
			return moves[#moves]
		end
		local from = #moves + 1
		local refunds, rows = ts:rows(e.tree)
		for _, id in ipairs(refunds) do
			local set = ts.g.start[id]
			row("respec", "Refund " .. (tree_saved.names[id] or "?") .. W.set_note(set), { kind = "dealloc", node = id },
				W.refund_mode, set)
		end
		for _, r in ipairs(rows) do
			local node = spec.nodes[r.id]
			local via = #r.ids > 1 and string.format(" (+%d on the way)", #r.ids - 1) or ""
			local m = row("passive", string.format("Allocate %s%s%s", node.dn or "?", via, W.set_note(r.set)),
				{ kind = "alloc", node = r.id, weapon_set = r.set ~= 0 and r.set or nil }, W.passive_mode, r.set)
			local taken = {}
			for _, id in ipairs(r.ids) do taken[spec.nodes[id]] = true end
			passive_taken[m] = taken
			m.way = W.way_ids(taken, r.id)
			if wanted[node] then m.wanted, alloc_suffix[m] = true, " (always)" end
			if e.jewels[r.id] then alloc_suffix[m] = ", for the jewel below" end
		end
		if before_out and #moves >= from then restate_respec(snapshot, before_out, from) end
		-- The jewels in the sockets just bought, as rows of their own.
		for id, key in pairs(e.jewels) do
			local slot = long_fns.deep_slot[id]
			slot.selItemId = 0
		end
		for id, key in pairs(e.jewels) do
			local slot, cand = long_fns.deep_slot[id], by_key[key]
			local out = try_jewel(slot, cand, nil)
			if not out then return false end
			place_jewel(slot, cand, out, true, "a new jewel socket " .. slot.nodeId)
		end
		local out = calc({})
		if not out or not allowed(out) then return false end
		current, current_score = out, score(out)
		if #moves > 0 then moves[#moves].score_after = current_score end
		points = math.max(0, ts.start_used + ts.g.points - ts:used(e.tree))
		respec = math.max(0, ts.g.respec - ts:refunds(e.tree))
		return true
	end
	-- The search over whole trees, from where the build stands (a seed or a
	-- combination, polished). True if it found better; the build is then
	-- left as found, and reported. `o`: combo, stage (what it's reported
	-- as), rounds (the most trees searched around), kept (its pool is the
	-- checkpoint's), again (once more around the pool), quick (the gems
	-- and the rest not searched again around the best tree).
	function long_fns.deep_trees(o)
		local D = long_fns.DEEP
		local was_doing = L.doing
		L.doing = "trees"
		local plain = long_fns.save_state()
		local from_score = current_score
		long_fns.deep_slot = {}
		for _, slot in ipairs(tree_sockets()) do long_fns.deep_slot[slot.nodeId] = slot end
		tree_saved.names = tree_saved.names or {}
		for _, id in ipairs(tree_saved.hashList) do
			local node = spec.nodes[id]
			local own = tree_saved.hashOverrides[id]
			tree_saved.names[id] = (own and own.dn and StripEscapes(tostring(own.dn))) or (node and node.dn)
		end
		local ts = POE2_PRICER_TREES.new(long_fns.deep_graph())
		local by_key = long_fns.deep_jewels()
		local T = o.kept and L.trees or { round = 0, weighed = 0, worked = 0 }
		-- The pool: where the build stands, the build's own tree (the
		-- greedy's points may all be in the wrong place), and what an
		-- earlier run had, if it still fits.
		local pool, seen = {}, {}
		local function add(e)
			local k = ts:key(e.tree)
			if seen[k] or not ts:valid(e.tree) then return false end
			seen[k] = true
			pool[#pool + 1] = e
			return true
		end
		local here = { tree = POE2_PRICER_TREES.copy(ts.g.now), jewels = {}, attrs = {}, score = current_score }
		for id in pairs(ts.g.now) do
			if ts.g.flex[id] and ts.g.start[id] == nil then
				local own = spec.hashOverrides[id]
				here.attrs[id] = own and spec:GetAttributeIndexForNodeId(id, own.dn) or nil
			end
		end
		add(here)
		for _, w in ipairs(o.kept and type(T.pool) == "table" and T.pool or {}) do
			local e = long_fns.deep_read(w)
			local known = true
			for _, key in pairs(e.jewels) do if not by_key[key] then known = false end end
			if known and add(e) then
				if o.again then e.done = false end
			elseif not known then
				seen[ts:key(e.tree)] = true
			end
		end
		add({ tree = POE2_PRICER_TREES.copy(ts.g.start), jewels = {}, attrs = {}, score = nil })
		-- Trees kept from before the seed, or from the build before it
		-- changed, come without a score: one calculation each says which
		-- are worth searching around, where an unscored one was only found
		-- out by a whole round (minutes with a skill rotation).
		for _, e in ipairs(pool) do
			if time_up() then break end
			if e.score == nil then
				long_fns.load_state(plain)
				if long_fns.deep_put(e, by_key) and long_fns.finite(current_score) and allowed(current) then
					e.score = current_score
				end
			end
		end
		long_fns.load_state(plain)
		local best = here
		for _, e in ipairs(pool) do if e.score and e.score > best.score then best = e end end
		local function keep_pool()
			table.sort(pool, function(x, y) return (x.score or -math.huge) > (y.score or -math.huge) end)
			-- Different trees only: ones that score the same, or a passive
			-- or two apart, have the same neighbours, and searching
			-- around each would be the same minutes spent again. The one
			-- searched around already stands for them all.
			local kept = {}
			for _, e in ipairs(pool) do
				local like
				for _, k in ipairs(kept) do
					if POE2_PRICER_TREES.differ(e.tree, k.tree) <= 4
						or (e.score and k.score and math.abs(e.score - k.score) <= 1e-7 * math.abs(k.score)) then
						like = k
						break
					end
				end
				if like then
					if e.done then like.done = true end
				elseif #kept < D.POOL then
					kept[#kept + 1] = e
				end
			end
			for i = #pool, 1, -1 do pool[i] = nil end
			for i, e in ipairs(kept) do pool[i] = e end
			if not o.kept then return end
			T.pool = setmetatable({}, { __jsontype = "array" })
			for i, e in ipairs(pool) do T.pool[i] = long_fns.deep_write(e) end
		end
		local reported = from_score
		local skip
		for n = 1, o.rounds or D.ROUNDS do
			if time_up() then break end
			-- Next: the best not searched around yet; every other worker
			-- begins with the build's own tree, for another start.
			local pick
			for _, e in ipairs(pool) do
				if not e.done then
					local own = POE2_PRICER_TREES.differ(e.tree, ts.g.start) == 0
					if n == 1 and worker % 2 == 1 and own then pick = e break end
					if not pick or (e.score or -math.huge) > (pick.score or -math.huge) then pick = e end
				end
			end
			if not pick then break end
			long_fns.load_state(plain)
			if not long_fns.deep_put(pick, by_key) or not long_fns.finite(current_score) then
				-- PoB won't have it: out of the pool.
				for i, e in ipairs(pool) do if e == pick then table.remove(pool, i) break end end
			else
				pick.score = pick.score or (allowed(current) and current_score) or nil
				local m = long_fns.deep_measure(ts, pick, by_key, skip)
				if not m then break end
				if not skip then
					skip = m.nothing
					m.ids_nothing = {}
					for id in pairs(m.nothing) do m.ids_nothing[#m.ids_nothing + 1] = id end
					long_fns.deep_pairs(ts, m)
					long_fns.deep_found = m.pairs
					-- One of a pair is measured again around each tree:
					-- it's worth something once the other is had.
					for _, p in ipairs(m.pairs) do skip[p.a], skip[p.b] = nil, nil end
				else
					-- (A pair one half of which is had now: the other
					-- half's own worth holds what they do together.)
					for _, p in ipairs(long_fns.deep_found) do
						if not pick.tree[p.a] and not pick.tree[p.b] then m.pairs[#m.pairs + 1] = p end
					end
				end
				if time_up() then break end
				-- A few at a time, the sums learning from each lot what PoB
				-- made of it (ts:learn), and the next lot guessed from
				-- the best tree so far around here.
				local samples, from = {}, pick.tree
				local lead = pick.score or -math.huge
				-- Lots in a row that found nothing better around here.
				local dry = 0
				for _ = 1, D.LOTS do
					local lead_was = lead
					-- A lot every tree of which a guard refused says nothing
					-- of what's around here, only where the guards are: the
					-- next lot, that knows, is owed its try (Ches's build
					-- gave up after two such lots, 2026-12-24).
					local passed = false
					-- Guessing gets a few seconds a lot, not more: with a
					-- hundred points to spend a guess takes many times
					-- longer than with six to swap.
					local at = os.clock()
					local function how_far()
						return time_up() and 1 or (os.clock() - at) / D.GUESS_SECONDS
					end
					local list, weighed = ts:propose(m, from, D.STEPS, D.LOT, seen, how_far)
					T.weighed = (tonumber(T.weighed) or 0) + weighed
					for _, g in ipairs(list) do
						if time_up() then break end
						local e = long_fns.deep_entry(ts, m, g.tree, pick)
						seen[g.key] = true
						local slack
						e.score, slack = long_fns.deep_score(e, pick, by_key)
						T.worked = (tonumber(T.worked) or 0) + 1
						if e.score then
							passed = true
							pool[#pool + 1] = e
							if e.score > best.score then best = e end
							if e.score > lead then lead, from = e.score, e.tree end
						end
						samples[#samples + 1] = {
							tree = e.tree, slack = slack, given = long_fns.deep_given(ts, m, e, pick),
							gain = e.score and (e.score - current_score) / math.max(math.abs(current_score), 1e-9),
						}
					end
					if time_up() or #list == 0 then break end
					ts:learn(m, samples)
					dry = lead > lead_was + 1e-9 * math.max(1, math.abs(lead_was)) and 0 or passed and dry + 1 or dry
					if dry >= 2 then break end
				end
				if time_up() then break end
				pick.done = true
				T.round = (tonumber(T.round) or 0) + 1
				keep_pool()
				-- A better tree is told at once, not when all is done: a
				-- round takes minutes with a skill rotation.
				if best.score > reported + 1e-9 * math.max(1, math.abs(reported)) then
					long_fns.load_state(plain)
					if long_fns.deep_adopt(ts, best, by_key) then
						if current_score > L.best then L.best, L.best_combo = current_score, copy_combo(o.combo) end
						report(o.combo, o.stage, current_score)
						reported = best.score
					else
						-- PoB, asked for it whole, wouldn't have it.
						for i, e in ipairs(pool) do if e == best then table.remove(pool, i) break end end
						best = here
						for _, e in ipairs(pool) do if e.score and e.score > best.score then best = e end end
					end
				end
			end
		end
		keep_pool()
		-- Gems, runes and the rest searched again around the best tree
		-- (another tree may want another support), and told if that gained.
		local better_tree = false
		long_fns.load_state(plain)
		if not o.quick and best ~= here and not stopped and long_fns.deep_adopt(ts, best, by_key) and current_score > from_score then
			better_tree = true
			local s = current_score
			for name in pairs(o.combo) do locked[name] = true end
			-- (`only`: the passives alone, the focus on them.)
			if not o.only then polish(false) end
			if not stopped and allowed(current) and current_score > s then
				if current_score > L.best then L.best, L.best_combo = current_score, copy_combo(o.combo) end
				report(o.combo, o.stage, current_score)
			end
		end
		L.doing = was_doing
		return better_tree
	end
	-- The stage's place in the checkpoint, for this build and set-up (its
	-- signature): a resume goes on where it was, and a level gained or a
	-- passive taken starts it again, from the trees it had. `when` tells
	-- the search before the seed from the one after: each starts its own
	-- count, the second from the first one's trees.
	function long_fns.trees_place(when, base)
		local ids = {}
		for _, id in ipairs(tree_saved.hashList) do ids[#ids + 1] = id end
		table.sort(ids)
		local sig = 5381
		for _, id in ipairs(ids) do sig = (sig * 33 + id) % 2147483647 end
		sig = string.format("%s%d/%d/%d/%.6g", when, sig, tonumber(req.points) or 0, tonumber(req.respec) or 0,
			base or 0)
		local T = type(L.trees) == "table" and L.trees or {}
		L.trees = T
		if T.sig ~= sig then
			T.sig, T.over = sig, false
			T.round, T.weighed, T.worked = 0, 0, 0
			-- Scores of another build: to be worked out again.
			for _, w in ipairs(type(T.pool) == "table" and T.pool or {}) do w.score, w.done = nil, false end
		end
		return T
	end
	-- Before the seed: whole trees for the build as it stands, a few
	-- rounds, each better one told at once. The build is put back after,
	-- so the seed is still the optimizer's own answer and says what whole
	-- trees gain over it; the trees found wait in the checkpoint's pool
	-- for the stage after it.
	function long_fns.trees_first()
		-- A build whose goal is nothing yet (a skill it can't use until an
		-- item is found) has no worths to measure: the seed first.
		if not long_fns.deep_on() or not long_fns.finite(current_score) or current_score <= 0 then return end
		local T = long_fns.trees_place("first/", current_score)
		local left = long_fns.DEEP.FIRST_ROUNDS - (tonumber(T.round) or 0)
		if T.over or left <= 0 then return end
		long_fns.step("trees_first")
		if L.best == nil then L.best = current_score end
		-- (The window's progress lines are for the seed's own phases.)
		local was_quiet = quiet_progress
		quiet_progress = true
		local before = long_fns.save_state()
		long_fns.deep_trees({ combo = new_combo(), stage = "trees", kept = true, quick = true, rounds = left })
		if not time_up() then T.over = true end
		long_fns.load_state(before)
		quiet_progress = was_quiet
	end
	-- The stage after the seed: trees for the seed's own items, done once.
	function long_fns.trees_stage()
		local T = long_fns.trees_place("", L.seed_score)
		if T.over then return end
		long_fns.deep_trees({ combo = new_combo(), stage = "trees", kept = true })
		if not time_up() then T.over = true end
		long_fns.load_state(seed_state)
	end
	-- The old finds tried again on a build that changed; false: ended
	-- before it was through them.
	function long_fns.rescore()
		L.doing = "rescore"
		local list = type(long_req.rescore) == "table" and long_req.rescore or {}
		if #list > 0 then long_fns.step("rescore") end
		for _, c in ipairs(list) do
			if time_up() then return false end
			local ok_combo = type(c) == "table" and next(c) ~= nil
			for name, uname in pairs(type(c) == "table" and c or {}) do
				if not by_name[uname] or not itemsTab.slots[name] then ok_combo = false end
			end
			if ok_combo then try_combo(copy_combo(c), "rescore") end
			-- Told one by one, once done with: the app keeps the ones not
			-- told of for the next start (this run may end here).
			if time_up() then return false end
			if type(c) == "table" then reply({ ok = true, long_tried_again = true, combo = copy_combo(c) }) end
		end
		return true
	end
	-- Where every long search begins, once it stands at the seed (or at
	-- the find it goes on from). Returns the slots to try uniques in.
	function long_fns.begin_long()
		quiet_progress = true
		W.settle()
		L.seed_score = current_score
		seed_state = long_fns.save_state()
		local slots_list
		slots_list, worn_names = long_fns.long_slots()
		-- Uniques not ticked: no combinations to try (they were tried all
		-- the same until 2026-12-23), the passives alone are searched.
		if not req.items then slots_list = {} end
		return slots_list
	end
	-- The whole search ("Auto"): every step in turn.
	local function long_search()
		if L.best == nil or current_score > L.best then L.best, L.best_combo = current_score, nil end
		if L.plain == nil or current_score > L.plain then L.plain = current_score end
		local slots_list = long_fns.begin_long()
		-- The seed itself, the answer every find is measured against. (A
		-- find gone on from is told already, and isn't the optimizer's own
		-- answer: said to be, it would drop every find below it.)
		if not long_req.from_find or long_req.greedy then report(new_combo(), "seed", current_score) end
		-- After a change to the build, the old finds are tried again on it.
		if not long_fns.rescore() then return end
		if long_fns.deep_on() then
			long_fns.step(#slots_list > 0 and "trees" or "trees_more")
			long_fns.trees_stage()
			if time_up() then return end
			-- Nothing else to search: whole trees for as long as it's left
			-- running, each time around from other random choices.
			while #slots_list == 0 and not time_up() do
				long_fns.deep_trees({ combo = new_combo(), stage = "trees", kept = true, again = true })
			end
		end
		long_fns.stages(slots_list)
	end
	-- The combinations of uniques, stage after stage from where the cursor
	-- stands, then the exploring, for good.
	function long_fns.stages(slots_list)
		-- (Nothing was tried without uniques to try: a stage more each
		-- time it was started again, with nothing in it.)
		if #slots_list == 0 then return end
		local pool = {}
		for _, sl in ipairs(slots_list) do
			for _, u in ipairs(sl.uniques) do
				pool[#pool + 1] = { slot = sl, u = u }
			end
		end
		long_fns.score_singles(pool, slots_list)
		-- The pool's signature (see L.pool_sig): a short hash of every
		-- slot and unique in order, exact in doubles (kept under 2^31).
		local sig = 5381
		for _, e in ipairs(pool) do
			local text = e.slot.name .. "=" .. e.u.name .. ";"
			for i = 1, #text do sig = (sig * 33 + text:byte(i)) % 2147483647 end
		end
		-- "2:": the rules of which combinations are tried (combos.lua), as of
		-- 2026-12-24. A search kept from before skipped half the pairs of
		-- rings, so its stages start again.
		sig = "2:" .. sig
		-- (A cursor from the old jewelry stage starts again too.)
		if (L.pool_sig ~= nil and L.pool_sig ~= sig and (STAGE_ORDER[L.stage] or 0) <= 4) or L.stage == "jewelry" then
			-- Another list since the cursor was kept: the exhaustive stages
			-- start again from the singles (the finds and the annealing
			-- are kept; explore never points into the list). The synergies
			-- were measured against another list or seed: found again.
			L.stage, L.k, L.index, L.counter, L.done, L.total = "singles", nil, nil, 0, 0, nil
			L.synergy = nil
		end
		L.pool_sig = sig
		local at = STAGE_ORDER[L.stage] or 0
		-- Each stage, when done, moves L.stage on at once: a resume after it
		-- must not start it again.
		if at <= 1 then
			-- The best few singles polished (gems, passives, runes around
			-- them), shared out among the workers by rank. Cheap enough to
			-- do again on a resume within it.
			L.stage, L.doing = "singles", "singles"
			long_fns.step("singles")
			for i = 1, math.min(long_fns.POLISH_SINGLES, #pool) do
				if time_up() then return end
				local e = pool[i]
				if (i - 1) % workers == worker and e.gain ~= -math.huge then
					local c = new_combo()
					c[e.slot.name] = e.u.name
					try_combo(c, "singles")
				end
			end
			L.stage, L.k = "pairs", nil
		end
		if at <= 2 then
			-- Every pair (jewelry together too), each worker working out
			-- every raw number for the synergies.
			long_fns.step("pairs")
			if not enumerate("pairs", pool, 2, false, true) then return end
			L.stage, L.k = "triples", nil
		end
		if at <= 3 then
			long_fns.step("triples")
			if not enumerate("triples", long_fns.candidates(pool, long_fns.CANDIDATES.triples), 3, false) then return end
			L.stage, L.k = "quads", nil
		end
		if at <= 4 then
			long_fns.step("quads")
			if not enumerate("quads", long_fns.candidates(pool, long_fns.CANDIDATES.quads), 4, false) then return end
			L.stage, L.k = "explore", nil
		end
		long_fns.step("explore")
		explore(slots_list)
	end
	-- One kind of change alone (Ches, 2026-12-24: the window's Passives,
	-- Gear, Gems and Runes & anoints buttons), from the best build found so
	-- far, until the app says otherwise. What can go on for good does (whole
	-- passive trees; combinations of uniques); the rest is over once a round
	-- of it gains nothing, and the search then ends here: the app starts it
	-- again on everything.
	--
	-- A run of its own rather than a turn in long_search: the app starts
	-- every worker again from the best build any of them found, which one
	-- worker can't know of, and each step's place is kept apart, so going
	-- back to Auto goes on where that was.
	function long_fns.focus_search()
		-- Its own best: a kept one is of the build it last started from.
		L.best, L.best_combo, L.plain, L.anneal = current_score, nil, current_score, nil
		local slots_list = long_fns.begin_long()
		if not long_fns.rescore() then return end
		L.doing = "focus"
		long_fns.step(L.focus)
		if L.focus == "passives" and long_fns.deep_on() then
			long_fns.trees_place("focus/", L.seed_score)
			while not time_up() do
				long_fns.deep_trees({ combo = new_combo(), stage = "trees", kept = true, again = true, only = true })
			end
			return
		end
		local kinds = {
			passives = { passive_phase },
			gear = { item_phase, jewel_phase, flask_phase },
			gems = { gem_phase },
			runes = { anoint_phase, socket_phase },
		}
		long_fns.focus_phases = kinds[L.focus]
		if not long_fns.focus_phases then error("no such focus: " .. tostring(L.focus), 0) end
		-- Greedy first, as the optimizer does it: what gains by itself.
		polish(L.focus == "gear" and req.rares)
		if not allowed(current) then return end
		if current_score > L.best + 1e-9 * math.max(1, math.abs(L.best)) then
			L.best = current_score
			report(new_combo(), L.focus, current_score)
		end
		if time_up() or L.focus ~= "gear" then return end
		-- Then what only pays off together, around that.
		L.plain = current_score
		slots_list = long_fns.begin_long()
		long_fns.stages(slots_list)
	end


	local ok, err = pcall(function()
		local changed_tree = false
		-- The build as it stands, before anything is put in: what the app
		-- tells every find's gain against. Here, and not only before the
		-- trees, so a worker handed the seed tells it too.
		if long_req then L.start_score = start_score end
		-- A long search's worker given the seed another worker found
		-- (long_req.seed: its edits, as "Put in plan" makes them, and its
		-- moves): put in as it was found, instead of the greedy search run
		-- again. The seed is the slowest part on a big set-up (an hour on
		-- Ches's build), and every worker ran it, and again at each start.
		-- With a focus, or going on after one, it's the best find instead
		-- (`from_find`): the same in every way but what it's called.
		local seed = long_req and type(long_req.seed) == "table" and long_req.seed or nil
		L.focus = long_req and W.FOCUS[long_req.focus] and long_req.focus or nil
		-- (One with no changes too: the greedy found nothing better.)
		if seed and type(seed.changes) == "table" then
			local spec = b.spec
			local had = {}
			for id in pairs(spec.allocNodes or {}) do had[id] = true end
			local used_before = spec:CountAllocNodes()
			for _, c in ipairs(seed.changes) do
				local apply = type(c) == "table" and changes[c.kind]
				if not apply then error("the seed has a change PoB can't make: " .. tostring(c and c.kind), 0) end
				apply(b, c)
			end
			b.itemsTab:PopulateSlots()
			-- The points the seed spent, and the passives it refunded,
			-- come off what's left to the polish (as after the greedy).
			local refunded = 0
			for id in pairs(had) do
				if not (spec.allocNodes or {})[id] then refunded = refunded + 1 end
			end
			points = math.max(0, points - math.max(0, spec:CountAllocNodes() - used_before) - refunded)
			respec = math.max(0, respec - refunded)
			-- The seed's moves are the whole list (a move made before the
			-- search, set 2's skill turned on, is among them already).
			for i = #moves, 1, -1 do moves[i] = nil end
			for _, m in ipairs(type(seed.moves) == "table" and seed.moves or {}) do
				moves[#moves + 1] = m
				local c = m.change or {}
				if c.kind == "add_item" and c.slot and tonumber(m.price) then
					spent[c.slot] = (spent[c.slot] or 0) + tonumber(m.price)
				end
				-- Which listing a bought item is, so it isn't bought again
				-- for another slot. (The slot's last item is what it wears.)
				local at_slot = c.kind == "add_item" and c.slot and b.itemsTab.slots[c.slot]
				local worn = at_slot and b.itemsTab.items[at_slot.selItemId or 0]
				if worn then
					local result = type(m.listing) == "table" and m.listing.result
					worn.poe2_listing = type(result) == "table" and result.id or nil
					-- Whether its socket-bound runes came with it or were
					-- copied on isn't kept with a find: taken as its own, as
					-- a rune left in place costs little and one that can't
					-- come out makes the find impossible.
					if type(result) == "table" then worn.poe2_bound = bound_sockets(worn) end
				end
			end
			-- Which of the build's own attribute passives the seed gave
			-- another attribute.
			for id, own in pairs(tree_saved.hashOverrides) do
				local node, now = spec.nodes[id], spec.hashOverrides[id]
				if node and node.isAttribute and node.alloc and now and now.dn ~= own.dn then
					W.switched[id] = spec:GetAttributeIndexForNodeId(id, now.dn)
					respec = math.max(0, respec - 1)
				end
			end
			local out = calc({})
			if not out then error("PoB couldn't work out the seed", 0) end
			current, current_score = out, score(out)
			-- Which uniques it was a combination of, and what PoB calls them.
			L.base_combo, L.base_worn = long_req.base_combo or {}, {}
			for name in pairs(L.base_combo) do
				local slot = b.itemsTab.slots[name]
				local worn = slot and b.itemsTab.items[slot.selItemId or 0]
				L.base_worn[name] = worn and worn.name
			end
		elseif #wanted_list > 0 then
			take_wanted()
		end
		-- Before the first tree or gem is tried. (Also for a seed, which an
		-- older version may have left short.)
		if not halted() then W.meet() end
		-- The greedy search: always for the window's own; for a long search
		-- until its answer (the seed) is known, also from a find a focus
		-- made before then (`greedy`). Never with a focus on.
		if not L.focus and (not seed or long_req.greedy) then
			if long_req then long_fns.trees_first() end
			-- Round after round, every kind of change again (what's worth
			-- most moves as the rest changes), until a round gains nothing.
			-- Each phase asked for is announced as it starts (a progress line
			-- with the best so far, which stands between phases), so the
			-- window can say what's being tried; one not asked for is skipped
			-- without a word (its own check returns at once).
			-- A phase skipped (above) isn't run again, nor announced.
			-- (Nor is one a focus leaves out.)
			local function run_phase(name, asked, f)
				if not W.runs(name) then return false end
				if asked then
					if long_req then long_fns.step(name) end
					phase = name
					committed()
				end
				return f()
			end
			-- At most 12 rounds, counted again from each press of a focus.
			local rounds = 0
			while true do
				W.refocused = false
				if halted() then break end
				if W.refocused then rounds = 0 end
				rounds, round = rounds + 1, round + 1
				-- What the last round met by the way is held too.
				W.settle()
				local g = run_phase("gems", req.gems, gem_phase)
				local i = run_phase("uniques", req.items, item_phase)
				local x = run_phase("rares", req.rares, rare_phase)
				local j = run_phase("jewels", req.jewels, jewel_phase)
				local f = run_phase("flasks", req.flasks, flask_phase)
				local a = run_phase("anoints", req.anoints, anoint_phase)
				local r = run_phase("socketables", req.socketables, socket_phase)
				local p = run_phase("passives", req.passives, passive_phase)
				changed_tree = changed_tree or p
				local gained = g or i or x or j or f or a or r or p
				if W.refocused then
					rounds = 0
				elseif not gained or rounds >= 12 then
					if not W.focus then break end
					-- The focus is over: on with every kind, told before
					-- the next one starts.
					W.focus_over, W.focus, phase, rounds = W.focus, nil, nil, 0
					committed()
				end
			end
		end
		-- The long search goes on from the greedy's answer, for as long as
		-- the app lets it (a stop during the seed ends it there).
		if long_req and not stopped and not out_of_time then
			if L.focus then long_fns.focus_search() else long_search() end
		end
	end)
	-- Where the search ended up, by PoB's numbers, against the build.
	local final = current
	-- Still short, whatever was tried: said, as those numbers count gems
	-- or gear that won't work until it's made up for.
	for set, output in ipairs({ final, W.dual and W.pair_of[final] or nil }) do
		local parts = {}
		for _, a in ipairs({ { "Str", "Strength" }, { "Dex", "Dexterity" }, { "Int", "Intelligence" } }) do
			local by = math.ceil(short(output, a[1]) - 1e-9)
			if by > 0 then parts[#parts + 1] = by .. " " .. a[2] end
		end
		if #parts > 0 then
			table.insert(notes, 1, string.format("%s short of what your gems and gear need%s, and this search found nothing "
				.. "to make up for all of it. A gem or item stays switched off in the game until you do.",
				table.concat(parts, " and "), set == 2 and " in weapon set 2" or ""))
		end
	end
	-- The tree it ended with, for the app to show beside the build's.
	local final_facts = ok and tree_alloc_facts(b) or {}
	local final_tree, final_chosen = final_facts.alloc, final_facts.chosen
	W.final_sets = final_facts.weapon_sets
	restore()
	if not ok then error(err, 0) end
	if stopped then
		notes[#notes + 1] = "Stopped; this is the best found so far."
	elseif out_of_time then
		notes[#notes + 1] = "The time ran out; this is the best found so far."
	end
	facts.goal = goal
	facts.two_sides = W.two_sides
	facts.goal_start = W.goal_start
	-- Not always the last row's score_after: a rune put in an item found
	-- earlier is told on that item's row, and the rows after it stay.
	facts.score_end = score(final)
	facts.before = before
	facts.after = numbers(final)
	facts.moves = moves
	facts.lines = compare_lines(b, calcBase, final)
	facts.tried = tried
	facts.seconds = os.clock() - started
	facts.out_of_time = out_of_time
	facts.stopped = stopped
	-- The phases skipped from the window, in the order they were: a
	-- search that then "finished" didn't try those to the end, and the
	-- window says so.
	facts.skipped = skipped_list
	-- Rounds run: one that gained nothing ends a search that wasn't
	-- stopped (the window says so, so a short search isn't mistaken for
	-- one cut off).
	facts.round = round
	facts.notes = notes
	facts.tree_alloc = final_tree
	facts.tree_chosen = final_chosen
	facts.tree_weapon_sets = W.final_sets
	-- What set 2 was searched for, for the window's numbers.
	if W.dual then
		facts.weapon_set2 = { skill = W.skill2_name, goal = W.goal2, dps_stat = W.base_stat2, weight = W.w1 }
	end
	return facts
end

-- The skill rotation: each step's skill worked out by PoB under that
-- step's settings (its Configuration overrides: Ambushing, enemy
-- Poisoned...), as numbers a rotation is added up from: the time a use
-- takes, its cooldown, the hit damage of one use and the ailments one use
-- leaves (how many, each one's DPS and duration, the limit on them). Each
-- step may ask for several variants (the app picks one by the rotation's
-- state). Nothing is kept: the settings, skill part and main skill go
-- back as they were.
local ROTATION_AILMENTS = { "Poison", "Bleed", "Ignite" }
-- A skill's parts: PoE1-style `parts` where a skill has them, else its
-- stat sets. PoB-PoE2 splits most skills by stat set (Viper's Bite: 1
-- "Strike", 2 "Serpent"; its gem's "Stat Set" picker), which `parts`
-- doesn't list: until 2026-12-19 the rotation looked at `parts` alone, so
-- Viper's Bite had one part and its serpent, asked for as part 2, was
-- answered with nothing (found on Ches's PC: the serpent row all zeros).
local function skill_parts(grantedEffect)
	if not grantedEffect then return nil, nil end
	if grantedEffect.parts and #grantedEffect.parts > 1 then return grantedEffect.parts, "parts" end
	if grantedEffect.statSets and #grantedEffect.statSets > 1 then return grantedEffect.statSets, "statSets" end
	return nil, nil
end
-- Whether a skill has part `part` (none asked, or 1: yes). A part a skill
-- doesn't have (a PoB without the serpent's stat set) would set PoB to a
-- part its calculations don't expect: such a step is answered with nothing.
has_part = function(grantedEffect, part)
	part = tonumber(part)
	if not part or part == 1 then return true end
	local list = skill_parts(grantedEffect)
	return list ~= nil and list[part] ~= nil
end
-- Sets the skill of `activeEffect` to part `part` (none: as it is) for a
-- calculation; returns a function that puts it back. A `parts` skill keeps
-- its pick in the gem's skillPart; a stat set skill in the gem's statSet
-- (and statSetCalcs, the Calcs tab's), maps from the granted skill's id to
-- the set's index (CalcSetup's resolveStatSetIndex reads them so).
use_part = function(activeEffect, part)
	part = tonumber(part)
	local src = activeEffect and activeEffect.srcInstance
	local ge = activeEffect and activeEffect.grantedEffect
	local _, kind = skill_parts(ge)
	if not part or not src or not kind then return function() end end
	if kind == "parts" then
		local was = src.skillPart
		src.skillPart = part
		return function() src.skillPart = was end
	end
	local id = ge.id
	local saved = {}
	for _, field in ipairs({ "statSet", "statSetCalcs" }) do
		-- An old build's gem may keep the legacy { index = N } form; a map
		-- by skill id is what PoB reads now (resolveStatSetIndex).
		if type(src[field]) ~= "table" then src[field] = {} end
		saved[field] = src[field][id]
		src[field][id] = part
	end
	return function()
		for field, old in pairs(saved) do src[field][id] = old end
	end
end
local function num(v)
	v = tonumber(v)
	if not v or v ~= v or v == math.huge or v == -math.huge then return nil end
	return v
end
rotation_numbers_of = function(env, out)
	local skill = env and env.player and env.player.mainSkill
	local facts = { ailments = setmetatable({}, { __jsontype = "array" }) }
	if not skill then return facts end
	-- Uses a second: Speed (a crossbow's reload counted), except that PoB
	-- caps it by the cooldown, which the rotation counts itself: then
	-- CastRate, the speed before it (dual wielding, each hand has its own:
	-- the mean of the two).
	local speed = num(out.HitSpeed) or num(out.Speed)
	local rate = speed
	if num(out.Cooldown) then
		rate = num(out.CastRate)
		if not rate and out.MainHand and out.OffHand then
			local mh, oh = num(out.MainHand.CastRate), num(out.OffHand.CastRate)
			if mh and oh then rate = (mh + oh) / 2 end
		end
		rate = rate or num(out.MainHand and out.MainHand.CastRate) or speed
	end
	local cast = skill.activeEffect and skill.activeEffect.grantedEffect and num(skill.activeEffect.grantedEffect.castTime)
	facts.speed = speed
	facts.use_time = (rate and rate > 0) and 1 / rate or cast
	-- A thrown trap's cooldown is PoB's TrapCooldown (Cooldown stays
	-- empty for it), and its stored uses (Shrapnel Trap 4, Poison Trap 3)
	-- are StoredUses: the rotation counts both (one use comes back at a
	-- time).
	facts.cooldown = num(out.Cooldown) or num(out.TrapCooldown)
	local stored = num(out.StoredUses)
	if stored and stored > 1 then facts.stored_uses = stored end
	-- How many traps can lie at once (7, and what adds to it on the tree and
	-- the trap, for the weapon set it's thrown from): the traps set before a
	-- boss wakes are counted up to it. PoB has it on every skill.
	local types = skill.activeEffect and skill.activeEffect.grantedEffect and skill.activeEffect.grantedEffect.skillTypes
	if types and types[SkillType.ThrowsTrap] then
		-- PoB 0.28 looks the game's own 7 up in the wrong table (it's in
		-- gameConstants, CalcSetup asks characterConstants), so it starts
		-- from 0: only what adds to it was counted. Put back while its
		-- lookup finds nothing.
		local base = data.characterConstants or {}
		local limit = num(out.ActiveTrapLimit) or 0
		if not (base["base_number_of_traps_allowed"] or base["TrapBaseLimit"]) then
			limit = limit + (num((data.gameConstants or {})["TrapBaseLimit"]) or 7)
		end
		if limit > 0 then facts.trap_limit = limit end
		-- How many times more it goes off on average, for its chance to
		-- Rearm (patches/trap_order.lua; past 100% surpassing).
		local cfg = skill.skillCfg
		local rearm = num(skill.skillModList:Sum("BASE", cfg, "TrapRearmChance", "HazardRearmChance"))
		if rearm and rearm > 0 then facts.trap_rearm = rearm / 100 end
	end
	-- The weapon set PoB worked the skill out with (the set its group is
	-- in), and how long a weapon swap takes (PoB's WeaponSwapSpeed, in ms:
	-- 250 ms base, sped up by "increased Weapon Swap Speed"): the rotation
	-- swaps between steps of different sets.
	facts.weapon_set = num(env.weaponSet)
	local swap = num(out.WeaponSwapSpeed)
	if swap and swap > 0 then facts.swap_time = swap / 1000 end
	local avg = num(out.AverageDamage)
	if avg and avg > 0 then
		facts.hit = avg * (num(out.DpsMultiplier) or 1)
	elseif num(out.TotalDPS) and speed and speed > 0 then
		facts.hit = num(out.TotalDPS) / speed
	end
	facts.mana_cost = num(out.ManaCost)
	-- The chance one use crits the main target: PoB's CritChance (a
	-- percentage, both hands combined when dual wielding) times its chance
	-- to hit. The rotation plays out "Have you Crit Recently?" from it
	-- (rotation.rs CRIT_RECENTLY): PoB only has the Configuration tick, off
	-- by default, which credited "if you haven't dealt a Critical Hit
	-- Recently" (Moment of Truth) to builds that crit all the time (Ches's
	-- optimizer, 2026-12-19). One hit a use is counted: a use that hits
	-- several times crits more often than this, so a build near the middle
	-- is, if anything, still given "haven't" a little too often.
	local crit = num(out.CritChance)
	if crit and crit > 0 and facts.hit and facts.hit > 0 then
		facts.crit_chance = math.min(crit, 100) / 100 * math.min(num(out.HitChance) or 100, 100) / 100
	end
	-- The skill's area, in metres: PoB's radius after the build's area
	-- modifiers (AreaOfEffectRadiusMetres, the game's units / 10). On a
	-- pack layout the rotation reaches the enemies within it of the main
	-- target (rotation.rs Play::targets); a skill without an area (a
	-- strike that hits only its target) has none. Under this variant's
	-- settings: Pestilent Volley's is 1 m wider on a Poisoned target.
	local radius = num(out.AreaOfEffectRadiusMetres)
	if radius and radius > 0 then facts.radius = radius end
	-- The skill's effect duration: how long Whispers of the Damned links
	-- the enemies it reaches (rotation.rs mechanics/whispers.rs).
	local duration = num(out.Duration)
	if duration and duration > 0 then facts.duration = duration end
	-- Herald of Plague: "killing a Poisoned enemy spreads its Poison to
	-- other nearby enemies", PoisonProlifRange on you while it is up
	-- (15: 1.5 m). PoB never uses the mod; the rotation plays it out on a
	-- pack whose enemies die. The build's, the same on every step.
	local prolif = env.player.modDB and env.player.modDB:Sum("BASE", nil, "PoisonProlifRange")
	if prolif and prolif > 0 then
		facts.poison_spread_on_kill = prolif / 10
		-- To how many of them, since patch 1.0.1 (patches/herald_of_plague.lua;
		-- 0: PoB's data is older, and the rotation spreads to all).
		-- The Herald's own: Contagion has the same stat for its spreading.
		for _, row in ipairs(env.player.modDB:Tabulate("BASE", nil, "PoisonProlifTargets")) do
			local source = tostring(row.mod and row.mod.source)
			if source:find("HeraldOfPlague", 1, true) and num(row.value) then
				facts.poison_spread_targets = math.max(facts.poison_spread_targets or 0, row.value)
			end
		end
	end
	-- An attack that doesn't break Stealth (Ethereal Knives from Stealth):
	-- the rotation keeps Shroud's Stealth past it.
	if skill.skillTypes and skill.skillTypes[SkillType.DoesNotBreakStealth] then facts.keeps_stealth = true end
	-- A melee skill can be Empowered (Viper Strike's Ambush: Virulent Burst).
	if skill.skillTypes and skill.skillTypes[SkillType.Melee] then facts.melee = true end
	-- Combo: Culmination's (it brings its own maximum) is built and
	-- expended by the rotation; a skill that needs a set Combo to be used
	-- (Tempest Bell, a Combo Finisher) isn't played out, and keeps the
	-- Configuration's (rotation.rs StepNumbers::own_combo).
	if skill.skillTypes and SkillType.ComboStacking and skill.skillTypes[SkillType.ComboStacking]
		and (num(skill.skillModList:Sum("BASE", skill.skillCfg, "Multiplier:ComboStacksMax")) or 0) == 0 then
		facts.own_combo = true
	end
	-- A projectile attack's hits count for "Hit with a Projectile Attack
	-- Recently" (Pursuit) on the steps after it.
	if skill.skillTypes and skill.skillTypes[SkillType.Projectile] and skill.skillTypes[SkillType.Attack] then
		facts.projectile = true
	end
	local cfg = skill.skillCfg
	local mods = skill.skillModList
	-- Necrotic Poison (no stack limit): our patch's condition, or PoB's own
	-- since 0.27 (skillFlags.necroticPoison, output.NecroticPoison: it maps
	-- Viper's Bite's serpent's "poisons you inflict can stack infinitely").
	local necrotic = out.NecroticPoison and true or false
	if skill.skillFlags and skill.skillFlags.necroticPoison then necrotic = true end
	pcall(function() necrotic = necrotic or (mods:Flag(cfg, "Condition:NecroticPoison") and true or false) end)
	for _, kind in ipairs(ROTATION_AILMENTS) do
		local dps, dur = num(out[kind .. "DPS"]), num(out[kind .. "Duration"])
		local raw_max = tonumber(out[kind .. "StacksMax"])
		local max, potential = num(raw_max) or 1, num(out[kind .. "StackPotential"])
		-- No limit (PoB 0.27's Necrotic sets StacksMax to math.huge, and
		-- other "ignore the limit" lines can): PoB's StackPotential is
		-- stacks / max = 0, so the stacks are worked out as CalcOffence
		-- does before that division: hit chance x chance to apply x the
		-- skill's DPS multiplier x duration over the time between uses.
		-- Read as potential x 1, the serpent's poison came to nothing
		-- (Ches's long search on PoB 0.27, 2026-12-20).
		local unlimited = raw_max and raw_max == math.huge
		local stacks
		if unlimited and dps and dps > 0 and dur and dur > 0 then
			local chance = (num(out.HitChance) or 100) / 100 * (num(out[kind .. "ChancePerHit"]) or 0) / 100
				* (num(out.DpsMultiplier) or 1)
			if facts.cooldown and facts.cooldown > 0 then
				stacks = chance * dur / math.max(facts.cooldown, num(out.HitTime) or num(out.Time) or 0)
			elseif speed and speed > 0 then
				stacks = chance * dur * speed
			end
			if kind == "Poison" then necrotic = true end
			-- Limitless: no limit to cap the overlap at.
			max = math.huge
		elseif potential and potential > 0 then
			stacks = potential * max
		end
		if dps and dps > 0 and dur and dur > 0 and stacks and stacks > 0 then
			local per_use
			if facts.cooldown and facts.cooldown > 0 then
				per_use = stacks * math.max(facts.cooldown, num(out.HitTime) or num(out.Time) or 0) / dur
			elseif speed and speed > 0 then
				per_use = stacks / (dur * speed)
			end
			if per_use then
				-- One application's own DPS, at the average roll. PoB's
				-- <kind>DPS is for constant use: past the limit it shifts
				-- each ailment's roll (and crit chance) towards the top,
				-- "as only top applications apply" (CalcOffence's
				-- ailmentRollAverage), so dividing it by the stacks gives
				-- the strongest of `stacks` overlapping ones. That is right
				-- for the ones the limit counts while the skill is used as
				-- often as PoB assumes, but not for poisons that all count
				-- (turned Necrotic, re-inflicted) nor for a rotation that
				-- overlaps fewer of them: the rotation scales between the
				-- two by the overlap it plays out (rotation.rs, the skill
				-- rotation audit, 2026-12-18). PoB keeps the single
				-- application as <kind>UnmitigatedDamage (applicationVal x
				-- effect x rate x duration, before the enemy's
				-- resistance: <kind>EffMult).
				local single
				local unmitigated = num(out[kind .. "UnmitigatedDamage"])
				if unmitigated and unmitigated > 0 then
					single = unmitigated / dur * (num(out[kind .. "EffMult"]) or 1)
				end
				-- What each point of the hit's damage is worth to one
				-- Poison: the Impales the rotation has the hit Extract add
				-- to its pre-mitigation damage, and so to its Poison
				-- (rotation/target.rs inflict). The one application over
				-- the damage PoB worked it out from: the hit's average
				-- Physical and Chaos (crits counted, before mitigation:
				-- PoB's StoredCombinedAvg), and any other type a line lets
				-- Poison.
				local per_damage
				if kind == "Poison" and single then
					local from = 0
					for _, t in ipairs({ "Physical", "Chaos", "Lightning", "Cold", "Fire" }) do
						if t == "Physical" or t == "Chaos" or mods:Flag(cfg, t .. "CanPoison") or mods:Flag(cfg, "CanPoison") then
							from = from + (num(out[t .. "StoredCombinedAvg"]) or 0)
						end
					end
					if from > 0 then per_damage = single / from end
				end
				facts.ailments[#facts.ailments + 1] = {
					kind = kind,
					per_damage = per_damage,
					per_use = per_use,
					each_dps = dps / math.min(stacks, max),
					single_dps = single,
					-- PoB's overlap at constant use, which each_dps is for.
					stacks = stacks,
					duration = dur,
					-- Necrotic Poison has no limit. (Written `cond and nil
					-- or max` until the skill rotation audit, 2026-12-18,
					-- which is always `max`: Lua's `and nil` is falsy; harmless,
					-- as the rotation goes by `necrotic`.)
					limit = not (kind == "Poison" and necrotic) and num(max) or nil,
					necrotic = (kind == "Poison" and necrotic) or nil,
				}
				-- A trap's gas cloud's poison (the gas_traps patch): one on
				-- each enemy in the cloud, every time (not PoB's stacks for
				-- a skill used at its speed), held up while the cloud lasts
				-- (its skill duration, PoB's Duration: 8 s for Poison Trap).
				-- PoB reads such clouds itself since 0.28 (its output's
				-- GasCloudPoison) and the patch steps aside: until 2026-12-26
				-- its flag was all that was looked for, so on PoB 0.28 a
				-- Poison Trap came to a twentieth of its poison. Still only
				-- for what a trap sets off, as the patch says why.
				local gas = false
				pcall(function() gas = mods:Flag(cfg, "GasCloudPoison") and true or false end)
				if out.GasCloudPoison and types and types[SkillType.TriggeredByTrap] then gas = true end
				if gas and kind == "Poison" then
					local a = facts.ailments[#facts.ailments]
					a.per_use = 1
					a.gas = true
					-- "as Necrotic Poison": no limit but the one from clouds.
					a.necrotic = true
					a.limit = nil
					a.cloud = num(out.Duration)
				end
			end
		end
	end
	pcall(function()
		local chance = mods:Sum("BASE", cfg, "NecroticReinflictChance")
		if chance > 0 then
			facts.reinflict = {
				chance = math.min(chance, 100) / 100,
				seconds = mods:Override(cfg, "NecroticReinflictSeconds") or 16,
			}
		end
		if mods:Flag(cfg, "Condition:OneNonNecroticPoison") then facts.one_regular_poison = true end
	end)
	-- Viper Strike's Empowered attacks and Viper's Bite's serpent
	-- (patches/vipers.lua maps the gems' stats to these): how many melee
	-- attacks an Ambush Empowers, by the gem's level, and the Necrotic
	-- Poison damage a Bite must inflict to lure the serpent, the gem's
	-- share of the enemy's Ailment Threshold (PoB's, by the enemy's level).
	pcall(function()
		local empowers = mods:Sum("BASE", cfg, "VirulentBurstEmpoweredAttacks")
		if empowers > 0 then facts.empowers = empowers end
		local share = mods:Sum("BASE", cfg, "SerpentAilmentThresholdPercent")
		local threshold = num(out.EnemyAilmentThreshold)
		if share > 0 and threshold then facts.serpent_threshold = share / 100 * threshold end
	end)
	-- Rage (patches/rage.lua): the build's maximum and loss, and what a
	-- warcry with Raging Cry grants for the Power it counts
	-- (rotation/mechanics/rage.rs).
	pcall(function()
		local you = env.player.output
		if not num(you.MaximumRage) then return end
		local db = env.player.modDB
		local power = 1
		if env.enemyDB:Flag(nil, "Condition:Unique") then
			power = 20
		elseif env.enemyDB:Flag(nil, "Condition:RareOrUnique") then
			power = 5
		end
		facts.rage = {
			max = num(you.MaximumRage),
			loss = num(you.InherentRageLoss) or 0,
			delay = num(you.InherentRageLossDelay) or 0,
			typed = (num(env.configInput.multiplierRage) or 0) > 0,
			per_5_power = mods:Sum("BASE", cfg, "WarcryRagePer5Power"),
			enemy_power = power,
			power_times = mods:More(cfg, "SupportedWarcryPower")
				* (1 + db:Sum("INC", nil, "WarcryPower") / 100),
			power_set = num(db:Override(nil, "WarcryPower")),
		}
	end)
	-- Impale (patches/impale.lua; PoB-PoE2 has none of its own). A skill
	-- that Impales: each hit that lands Impales the "X times" its gem
	-- says, or by its chance to Impale (the tree's), whichever is more;
	-- each stores 30% of the hit's physical damage before mitigation
	-- (PoB's own average, crits counted) times the Impale magnitude
	-- (ImpaleEffect: the gem's "more", the build's "increased"). A
	-- projectile skill that can shotgun (Ethereal Knives' fan) lands that
	-- on one enemy for every projectile that hits it: all of them unless
	-- the Configuration says fewer; its hit damage counts each too. A
	-- stat set that "does not Hit" (the Stealth throw) deals no hit
	-- damage, but Impales as though it hit. Any other attack hit
	-- Extracts Impales (rotation.rs).
	pcall(function()
		local no_hit = mods:Flag(cfg, "NoHitDamage")
		-- "Hits with this Weapon Impale 5 times" (Belmund's Bane) is one
		-- hand's. `hand` is the one that Impales the most, `share` how much
		-- of a use's hits are its own, `other` how much the other hand's,
		-- which can't Impale and so still Extracts. A skill that strikes
		-- with both weapons at once hits once with each; any other takes
		-- them in turns.
		local times = mods:Sum("BASE", cfg, "ImpaleTimesOnHit")
		local hand, share, other = nil, 1, 0
		local flags = skill.activeEffect.statSet.skillFlags or {}
		local first = flags.weapon1Attack and skill.weapon1Cfg and mods:Sum("BASE", skill.weapon1Cfg, "ImpaleTimesOnHit")
		local second = flags.weapon2Attack and skill.weapon2Cfg and mods:Sum("BASE", skill.weapon2Cfg, "ImpaleTimesOnHit")
		if math.max(first or 0, second or 0) > times then
			times = math.max(first or 0, second or 0)
			hand = times == first and out.MainHand or out.OffHand
			if first and second and first ~= second then
				share = skill.skillData and skill.skillData.doubleHitsWhenDualWielding and 1 or 0.5
				other = share
			end
		end
		local chance = math.min(mods:Sum("BASE", cfg, "ImpaleChance"), 100) / 100
		-- "Critical Hits Impale" (the impale patch's line): a hit Impales
		-- at least as often as it crits (PoB's CritChance, a percentage).
		if mods:Flag(cfg, "ImpaleOnCrit") then
			chance = math.max(chance, math.min(num(out.CritChance) or 0, 100) / 100)
		end
		local per_hit = math.max(times, chance)
		if mods:Flag(cfg, "CannotImpale") then per_hit, other = 0, 0 end
		local shotgun = 1
		-- Every projectile counted only for a skill that Impales (Ethereal
		-- Knives' fan, what this was written for) or when the Configuration
		-- says how many hit. Any other shotgun skill keeps PoB's own one
		-- projectile, so the rotation of that skill alone is PoB's number:
		-- counting all ten of Fragmentation Rounds' bolts made the fixture
		-- build's rotation 10x PoB's (test
		-- a_copy_of_pobs_source_answers_on_any_system, found 2026-12-19).
		local said = mods:Override(cfg, "ImpaleProjectilesOnTarget")
		if mods:Flag(cfg, "ProjectilesCanShotgun") and (per_hit > 0 or said) then
			-- PoB-PoE2 0.26 leaves this attack's ProjectileCount out of the
			-- outputs the driver is given (neither the whole's nor either
			-- hand's has it: checked on Ches's PC, 2026-12-19, where the fan
			-- counted one knife), so it is worked out as CalcOffence does it
			-- (ProjectileCount BASE x MORE; the gem's base_number_of_projectiles
			-- maps to BASE, less 1). An output that does have it, in a later
			-- PoB, is taken if it is more.
			local worked = mods:Sum("BASE", cfg, "ProjectileCount") * mods:More(cfg, "ProjectileCount")
			local hands = math.max(num(out.ProjectileCount) or 0,
				num(out.MainHand and out.MainHand.ProjectileCount) or 0,
				num(out.OffHand and out.OffHand.ProjectileCount) or 0,
				num(worked) or 0)
			if hands <= 0 then hands = nil end
			shotgun = said or hands or 1
			shotgun = math.max(shotgun, 1)
			if facts.hit then facts.hit = facts.hit * shotgun end
		end
		if no_hit then facts.hit = 0 end
		local phys = num(hand and hand.PhysicalStoredCombinedAvg) or num(out.PhysicalStoredCombinedAvg)
		if per_hit > 0 and phys and phys > 0 then
			local landed = (num(out.HitChance) or 100) / 100
			-- "You can apply +N Maximum Impales on targets": on top of the
			-- game's 20 (rotation.rs IMPALE_LIMIT). Sent only when raised,
			-- so a build without such lines answers as before.
			local more = mods:Sum("BASE", cfg, "ImpaleMaxStacks")
			-- Necrosectomy's "increased Impale Magnitude per Necrotic
			-- Poison on target", and Torturer's Thrill's per Impale
			-- Extracted lately: what one adds to an Impale's stored damage,
			-- and the most they can. Each an "increased", so it adds to the
			-- others before the skill's own "more" multiplies them all.
			-- How many there are is the rotation's to say.
			local function per_count(name, most)
				local each = mods:Sum("BASE", cfg, name)
				if each <= 0 then return nil end
				local one_percent = 0.3 * phys * mods:More(cfg, "ImpaleEffect") / 100
				return { each = one_percent * each, most = one_percent * mods:Sum("BASE", cfg, most) }
			end
			facts.impales = {
				necrotic = per_count("ImpaleEffectPerNecrotic", "ImpaleEffectNecroticMost"),
				extracted = per_count("ImpaleEffectPerExtracted", "ImpaleEffectExtractedMost"),
				per_use = per_hit * shotgun * landed * share,
				magnitude = 0.3 * phys * calcLib.mod(mods, cfg, "ImpaleEffect"),
				spectral = mods:Flag(cfg, "SpectralImpale") or false,
				limit = more > 0 and 20 + more or nil,
			}
		end
		-- An attack hit that can't Impale Extracts.
		if (not facts.impales or other > 0) and not no_hit and facts.hit and facts.hit > 0 and skill.skillTypes
			and skill.skillTypes[SkillType.Attack] and skill.skillTypes[SkillType.Hit]
			-- Blade Vortex's blades and the like: attack hits whose own
			-- stats say they "cannot Extract Impale". (Viper's Bite's
			-- serpent has no such stat, so its two hits do Extract: read
			-- from the game's data, not yet checked in play.)
			and not mods:Flag(cfg, "CannotExtractImpale") then
			facts.attack_hit = true
			-- "N% Surpassing chance to extract an additional Impale": each
			-- hit Extracts 1 + N/100 on average (Surpassing: the hundreds
			-- certain, the rest a chance; the same average). Sent only when
			-- more than one.
			local extra = mods:Sum("BASE", cfg, "ImpaleExtraExtractChance")
			local by = facts.impales and other or 1
			if extra > 0 or by ~= 1 then facts.extracts = by * (1 + extra / 100) end
		end
	end)
	-- Glory (patches/glory.lua): what the skill needs and builds, and what
	-- one use does that builds Glory, for the rotation to play out.
	local glory = patch_fn("glory", "rotation_facts")
	if glory then
		local ok, g = pcall(glory, env, skill, out)
		if ok and type(g) == "table" then facts.glory = g end
	end
	-- Darkness (patches/darkness.lua): the pool, how it fills, and what
	-- this skill does with it (Conceal, Dark Torture), for the rotation
	-- to keep the pool and tell each ambush what it expends. Absent with
	-- the patch off: PoB's full pool stands.
	local darkness = patch_fn("darkness", "rotation_facts")
	if darkness then
		local ok, d = pcall(darkness, env, skill, out)
		if ok and type(d) == "table" then facts.darkness = d end
	end
	-- A storm left behind that hits by itself (patches/bat_storm.lua):
	-- the numbers above are one of its hits.
	local storm = patch_fn("bat_storm", "rotation_facts")
	if storm then
		local ok, s = pcall(storm, env, skill, out)
		if ok and type(s) == "table" then
			facts.storm = s.storm
			facts.use_time = s.use_time or facts.use_time
		end
	end
	-- Withered (patches/withered.lua): what puts it on the enemy, and each
	-- ailment's share a stack (`facts.ailments[].withered`), for the
	-- rotation to build it up on each enemy. Absent with the patch off, or
	-- while the player's own count stands.
	local withered = patch_fn("withered", "rotation_facts")
	if withered then
		local ok, w = pcall(withered, env, skill, out, facts)
		if ok and type(w) == "table" then facts.withered = w end
	end
	-- Bursting Plague on this skill (patches/plague.lua maps the support's
	-- stats): "Poison from Supported Skills also adds 100% of Damage per
	-- Second to Enemy as Plague, up to a maximum of 20% of Enemy's maximum
	-- Life". The rotation builds each enemy's Plague from the skill's
	-- poisons and bursts it when the enemy dies (rotation.rs).
	pcall(function()
		local share = mods:Sum("BASE", cfg, "BurstingPlagueStore")
		if share > 0 then
			facts.plague = { share = share / 100, cap = mods:Sum("BASE", cfg, "BurstingPlagueCap") / 100 }
		end
	end)
	return facts
end
-- A normal monster's life at the enemy level the build's calculations
-- use (CalcSetup: the Configuration's enemy level, else the character's,
-- at most the game's highest), from PoB's monster life table, times its
-- map level multiplier (1 at every level in PoB-PoE2 0.26). The skill
-- rotation's enemies have this life when they die and no life is given
-- (rotation.rs Rotation::kills), and Plague Burst is worked out at 20%
-- of it.
normal_monster_life = function(b)
	local d = b.data or data
	local level = b.configTab.enemyLevel
		or math.min((d.misc and d.misc.MaxEnemyLevel) or 100, b.characterLevel or 1)
	level = math.max(1, math.min(level, #d.monsterLifeTable))
	return d.monsterLifeTable[level] * ((d.mapLevelLifeMult or {})[level] or 1)
end
-- Bursting Plague's Plague Burst, as PoB-PoE2 names the skill the support
-- grants (Data/Skills/sup_dex.lua).
local PLAGUE_BURST_ID = "PlagueBurstPlayer"

function ops.rotation(req)
	local b = build()
	local before_main = main_asked(req)
	local tab = b.configTab
	local input = tab.configSets[tab.activeConfigSetId].input
	local skills = skill_list(b)
	-- Each skill's parts (Viper's Bite: Strike, Serpent).
	for _, s in ipairs(skills) do
		local group = b.skillsTab.socketGroupList[s.group]
		local active = group and group.displaySkillList and group.displaySkillList[s.active]
		local parts = skill_parts(active and active.activeEffect and active.activeEffect.grantedEffect)
		if parts then
			s.parts = setmetatable({}, { __jsontype = "array" })
			for i, part in ipairs(parts) do s.parts[i] = StripEscapes(part.name or part.label or ("Part " .. i)) end
		end
	end
	local answers = setmetatable({}, { __jsontype = "array" })
	local unknown = {}
	-- Each group's own main skill, put back after (picking a step's skill
	-- sets it: Viper Strike's group would be left on Virulent Burst).
	local actives_were = {}
	for g, group in ipairs(b.skillsTab.socketGroupList or {}) do
		actives_were[g] = group.mainActiveSkill
	end
	-- A support gem tried in a place (the support gem list's rotation
	-- ranking): put there for the whole rotation, then taken back. With no
	-- gem named, the gem in that place is turned off instead.
	local with_list, with_at, with_old, with_off
	if type(req.with) == "table" and (req.with.gem or "") == "" then
		local g = b.skillsTab.socketGroupList[tonumber(req.with.group) or 0]
		with_off = g and g.gemList[tonumber(req.with.target) or 0]
		if not with_off then error("no gem in that place to turn off", 0) end
		with_old = with_off.enabled
		with_off.enabled = false
		b.buildFlag = true
	elseif type(req.with) == "table" then
		local g = b.skillsTab.socketGroupList[tonumber(req.with.group) or 0]
		local gemData
		for _, gd in pairs((b.data or data).gems) do
			if gd.name == req.with.gem and gd.grantedEffect and gd.grantedEffect.support then
				gemData = gd
				break
			end
		end
		if not g then error("the build has no skill group " .. tostring(req.with.group), 0) end
		if not gemData then error("Path of Building has no support gem " .. tostring(req.with.gem), 0) end
		local ok_level, level = pcall(b.skillsTab.ProcessGemLevel, b.skillsTab, gemData)
		with_list, with_at = g.gemList, tonumber(req.with.target) or (#g.gemList + 1)
		with_old = with_list[with_at]
		with_list[with_at] = {
			level = (ok_level and tonumber(level)) or gemData.naturalMaxLevel or 1,
			quality = 0, count = 1, enabled = true,
			enableGlobal1 = true, enableGlobal2 = true,
			gemId = gemData.id, nameSpec = gemData.name,
			skillId = gemData.grantedEffectId, gemData = gemData,
		}
		b.buildFlag = true
	end
	quiet_hooks.extra_ailments = true
	-- The rotation spends and builds each Glory skill's Glory itself
	-- (rotation.rs): PoB's Speed must be the skill's own, not lowered
	-- by the glory patch's single-skill guess.
	quiet_hooks.glory_speed = true
	local ok, err = pcall(function()
		-- Which skills each group has with the gem in (or off): the steps
		-- below look them up, and only a whole frame lists them.
		if with_list or with_off then recalc(b) end
		for i, step in ipairs(req.steps or {}) do
			local group = b.skillsTab.socketGroupList[tonumber(step.group) or 0]
			if not group then error("step " .. i .. ": the build has no skill group " .. tostring(step.group), 0) end
			local active = tonumber(step.active) or 1
			local display = group.displaySkillList and group.displaySkillList[active]
			-- A skill a support grants (Cloud of Vipers) is gone while a gem
			-- tried (`with`) takes that support's place: it deals nothing.
			if not display and (with_list or with_off) then
				local none = setmetatable({}, { __jsontype = "array" })
				for v = 1, math.max(1, #(step.variants or {})) do
					none[v] = { name = "(gone)", use_time = 0, hit = 0,
						ailments = setmetatable({}, { __jsontype = "array" }) }
				end
				answers[i] = { variants = none }
				goto next_step
			end
			if not display then error("step " .. i .. ": that skill group has no skill " .. active, 0) end
			-- A step with nothing to work out (a later round asks only for
			-- settings the rotation was missing).
			if type(step.variants) == "table" and #step.variants == 0 then
				answers[i] = { variants = setmetatable({}, { __jsontype = "array" }) }
				goto next_step
			end
			if not has_part(display.activeEffect.grantedEffect, step.part) then
				local none = setmetatable({}, { __jsontype = "array" })
				for v = 1, math.max(1, #(step.variants or {})) do
					none[v] = { name = "(no such part)", use_time = 0, hit = 0,
						ailments = setmetatable({}, { __jsontype = "array" }) }
				end
				answers[i] = { variants = none }
				goto next_step
			end
			local put_back = use_part(display.activeEffect, step.part)
			pick_main(b, { group = tonumber(step.group), active = active })
			local variants = setmetatable({}, { __jsontype = "array" })
			-- Plague Burst deals "Physical Damage equal to 100% of Plague on
			-- Triggering Enemy": PoB has no Plague, so the plague patch
			-- makes its base damage the Configuration's "Plague on the
			-- enemy". It's worked out at 20% of a normal monster's life
			-- (the cap, where an enemy's Plague nearly always is when it
			-- dies), or at what the step asks, and sent as damage for one
			-- Plague: the rotation multiplies it by each dead enemy's own.
			-- (Not exactly linear: the enemy's armour takes less from a
			-- bigger hit. At the cap it's right for the bursts that matter.)
			local is_burst = display.activeEffect.grantedEffect.id == PLAGUE_BURST_ID
			local done = {}
			heard.listen()
			for v, overrides in ipairs(step.variants or { {} }) do
				local twin = heard.twin(done, overrides)
				if twin then
					variants[v] = twin
					goto next_variant
				end
				heard.asked = {}
				local was = {}
				local stored
				if is_burst then
					stored = tonumber(overrides.plagueStored)
					if not stored or stored <= 0 then
						stored = math.max(1, math.floor(0.2 * normal_monster_life(b) + 0.5))
						was.plagueStored = { value = input.plagueStored }
						input.plagueStored = stored
					end
				end
				for var, value in pairs(overrides) do
					-- A setting a patch adds is missing while it's off.
					if pcall(config_var, var) then
						was[var] = { value = input[var] }
						input[var] = heard.tell(var, value)
					elseif value ~= false then
						-- Only a setting that would turn something on is worth
						-- telling the user about: the rotation sends every
						-- condition it decides itself as false on each step
						-- (rotation::MODELLED), and false for a setting a patch
						-- adds while that patch is off changes nothing.
						unknown[var] = true
					end
				end
				tab:BuildModList()
				-- The step's skill, or another of its gem's (a trap's two
				-- halves, below), under the settings just put in.
				local function numbers_of(which)
					group.mainActiveSkill = which
					local env = heard.work_out(b, { mainSocketGroup = tonumber(step.group) })
					local facts = rotation_numbers_of(env, env.player.output)
					local skill = env.player.mainSkill
					facts.name = skill and skill.activeEffect.grantedEffect.name
					return facts
				end
				local got = numbers_of(active)
				got.enemy_life = normal_monster_life(b)
				if is_burst then
					got.plague_burst = (got.hit or 0) / stored
					got.hit = nil
				end
				-- A thrown trap: the throw is a skill of its own (its time,
				-- cooldown and stored uses) and what the trap does when it
				-- is set off is another of the same gem, TriggeredByTrap
				-- (Poison Trap's gas cloud, Shrapnel Trap's shards). The
				-- step takes the throw's time and the triggered skill's
				-- damage. A trap is thrown without breaking Stealth (the
				-- game's Stealth rules), and set off only once Stealth ends
				-- (trap: the rotation holds its damage until then).
				-- A trap: the throw and what it sets off are two skills of
				-- the one gem (Poison Trap: PoisonTrapThrowPlayer throws,
				-- PoisonTrapPlayer is its gas cloud; Shrapnel Trap the
				-- same), either of which the step may name. The step takes
				-- the throw's time, cooldown and stored uses, and the
				-- damage of what it sets off. A trap is thrown without
				-- breaking Stealth and goes off only once Stealth ends (the
				-- game's "Traps cannot be triggered while you are in
				-- Stealth"): `trap`, which the rotation plays out.
				local throw_at, off_at
				for t, other in ipairs(group.displaySkillList or {}) do
					local types = other.activeEffect and other.activeEffect.grantedEffect.skillTypes or {}
					if types[SkillType.ThrowsTrap] then throw_at = throw_at or t
					elseif types[SkillType.TriggeredByTrap] then off_at = off_at or t end
				end
				if (active == throw_at or active == off_at) and throw_at and off_at then
					local name = got.name
					local throw = numbers_of(throw_at)
					local set_off = numbers_of(off_at)
					group.mainActiveSkill = active
					got = throw
					got.name = name
					got.hit = set_off.hit
					got.ailments = set_off.ailments
					got.impales = set_off.impales
					got.attack_hit = set_off.attack_hit
					got.extracts = set_off.extracts
					got.crit_chance = set_off.crit_chance
					-- A trap that Rearms goes off again: its hit, and the
					-- ailments of it, that many times over. A gas cloud's
					-- poison isn't: only one counts on a target.
					local times = 1 + (throw.trap_rearm or 0)
					if got.hit then got.hit = got.hit * times end
					for _, a in ipairs(got.ailments or {}) do
						if not a.gas and a.per_use then a.per_use = a.per_use * times end
					end
					got.reinflict = set_off.reinflict
					-- The trap's area is what it sets off (Poison Trap's
					-- cloud, Shrapnel Trap's shards), not the throw's.
					got.radius = set_off.radius
					-- Multitrap's extra traps aren't counted: since patch 1.0.1
					-- traps thrown together land well apart
					-- (patches/multitrap.lua), so an enemy gets one.
					got.trap = true
					got.keeps_stealth = true
				end
				variants[v] = got
				for var, old in pairs(was) do input[var] = old.value end
				heard.poisons = nil
				done[#done + 1] = { overrides = overrides, asked = heard.asked, numbers = got }
				::next_variant::
			end
			put_back()
			answers[i] = { variants = variants }
			::next_step::
		end
	end)
	quiet_hooks.extra_ailments = nil
	quiet_hooks.glory_speed = nil
	heard.poisons = nil
	if with_list then with_list[with_at] = with_old end
	if with_off then with_off.enabled = with_old end
	for g, group in ipairs(b.skillsTab.socketGroupList or {}) do
		if actives_were[g] ~= nil then group.mainActiveSkill = actives_were[g] end
	end
	tab:BuildModList()
	b.buildFlag = true
	local main = before_main
	if main then
		b.mainSocketGroup = -1
		pick_main(b, main)
	else
		recalc(b)
	end
	if not ok then error(err, 0) end
	local unknown_list = setmetatable({}, { __jsontype = "array" })
	for var in pairs(unknown) do unknown_list[#unknown_list + 1] = var end
	table.sort(unknown_list)
	return build_facts(b, {
		ok = true, steps = answers, skill_parts = skills, unknown_settings = unknown_list,
		edits = edit_state(),
	})
end

-- What the app counts of every passive and unique (coverage.lua), for the
-- running list in docs/coverage. The tree is the loaded build's, so a new,
-- empty build is loaded first when there is none.
function ops.coverage()
	local b = build()
	return {
		ok = true,
		passives = POE2_PRICER_COVERAGE.passives(b.spec.tree),
		uniques = POE2_PRICER_COVERAGE.uniques(unique_db()),
	}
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
