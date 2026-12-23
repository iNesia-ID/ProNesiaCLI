-- Tes modul Paths plugin penghubung dengan instance tiruan. Jalankan dengan Luau CLI (github.com/luau-lang/luau):
--   luau pronesia2/tests/luau/paths.luau
-- (dari akar repo; require memakai path relatif terhadap berkas ini)
local Paths = require("../../connector/src/Paths")
-- task.defer tiruan: di Studio indeks dikosongkan setelah thread berhenti; di sini dikosongkan manual.
local deferred = {}
Paths.defer = function(fn) table.insert(deferred, fn) end
local function flush() for _, fn in ipairs(deferred) do fn() end table.clear(deferred) end

local function node(name, className, parent)
	local self = { Name = name, ClassName = className or "Folder", Parent = parent, kids = {} }
	function self:GetChildren() return table.clone(self.kids) end
	if parent then table.insert(parent.kids, self) end
	return self
end

local game = node("Game", "DataModel")
local workspace = node("Workspace", "Workspace", game)
local map = node("Map", "Model", workspace)
local treeA = node("Pohon", "Model", map)
local treeB = node("Pohon", "Model", map)
local treeC = node("Pohon", "Model", map)
local scriptB = node("Script", "Script", treeB)
local single = node("Rumah", "Model", map)
local weird = node("Pohon[2]", "Model", workspace) -- nama asli yang mirip nomor
local service = function(name)
	assert(name == "Workspace", "only Workspace in this test")
	return workspace
end
local rootName = function(instance) return instance.ClassName end

local function check(label, ok, detail) if not ok then error(label .. ": " .. tostring(detail), 2) end print("ok  " .. label) end
local function fails(fn)
	local ok, err = pcall(fn)
	return not ok, tostring(err)
end

check("segment of a unique child stays the name", Paths.segment(single) == "Rumah")
check("duplicates are numbered in GetChildren order", Paths.segment(treeA) == "Pohon[1]" and Paths.segment(treeC) == "Pohon[3]")
local path = Paths.of(scriptB, game, rootName)
check("path of a script in a duplicate", table.concat(path, "/") == "Workspace/Map/Pohon[2]/Script", table.concat(path, "/"))
check("path resolves back to the same instance", Paths.resolve(path, service) == scriptB)
check("plain unique path still works", Paths.resolve({ "Workspace", "Map", "Rumah" }, service) == single)
local ambiguous, message = fails(function() Paths.resolve({ "Workspace", "Map", "Pohon" }, service) end)
check("plain name of duplicates is refused with the numbering", ambiguous and string.find(message, "Pohon[1] … Pohon[3]", 1, true) ~= nil, message)
local missing, notFound = fails(function() Paths.resolve({ "Workspace", "Mapp" }, service) end)
check("not found lists the children that exist", missing and string.find(notFound, "Children of Workspace: Map, Pohon[2]", 1, true) ~= nil, notFound)
local outOfRange, range = fails(function() Paths.resolve({ "Workspace", "Map", "Pohon[4]" }, service) end)
check("number past the duplicates is refused", outOfRange and string.find(range, "3 children named \"Pohon\"", 1, true) ~= nil, range)
check("a real name that looks numbered wins", Paths.resolve({ "Workspace", "Pohon[2]" }, service) == weird)
local empty, emptyMessage = fails(function() Paths.resolve({ "Workspace", "Map", "Rumah", "Pintu" }, service) end)
check("empty parent says so", empty and string.find(emptyMessage, "has no children", 1, true) ~= nil, emptyMessage)
local extra = node("Pohon", "Model", map)
check("a child added after the index was built is still numbered right", Paths.segment(extra) == "Pohon[4]")
flush()
check("after a yield the index is rebuilt", Paths.segment(extra) == "Pohon[4]" and Paths.segment(treeA) == "Pohon[1]")
check("too long path refused", (fails(function() Paths.resolve(table.create(31, "Workspace"), service) end)))
print("all Paths tests passed")
