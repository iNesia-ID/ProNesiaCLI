-- Perintah tambahan khusus ProNesia CLI 2: tab Explorer di aplikasi (anak instance, pilih, buka script).
local RunService = game:GetService("RunService")

local Extras = {}
local roots = { "Workspace", "ReplicatedStorage", "ServerScriptService", "ServerStorage", "StarterGui", "StarterPack", "StarterPlayer", "Lighting", "SoundService", "Teams" }
local allowedRoots = {}
for _, name in ipairs(roots) do allowedRoots[name] = true end

local function resolve(segments)
	assert(type(segments) == "table" and #segments > 0 and #segments <= 30, "Invalid instance path")
	assert(allowedRoots[segments[1]], "Path must start with a service: " .. table.concat(roots, ", "))
	local cursor = game:GetService(segments[1])
	for index = 2, #segments do
		local found = nil
		for _, child in ipairs(cursor:GetChildren()) do
			if child.Name == segments[index] then
				assert(not found, "Ambiguous path: multiple instances have the same name")
				found = child
			end
		end
		assert(found, "Instance not found: " .. table.concat(segments, "/"))
		cursor = found
	end
	return cursor
end

local function row(instance, path)
	return {
		name = instance.Name,
		className = instance.ClassName,
		childCount = #instance:GetChildren(),
		isScript = instance:IsA("LuaSourceContainer"),
		path = path,
	}
end

function Extras.explorer_children(args)
	local rows = {}
	if type(args.path) ~= "table" or #args.path == 0 then
		for _, name in ipairs(roots) do
			table.insert(rows, row(game:GetService(name), { name }))
		end
		return { children = rows }
	end
	local parent = resolve(args.path)
	local children = parent:GetChildren()
	table.sort(children, function(a, b) return string.lower(a.Name) < string.lower(b.Name) end)
	local truncated = false
	for index, child in ipairs(children) do
		if index > 500 then truncated = true; break end
		local path = table.clone(args.path)
		table.insert(path, child.Name)
		table.insert(rows, row(child, path))
	end
	return { children = rows, truncated = truncated }
end

function Extras.select_path(args, tools)
	tools.selectPath(args.path)
	return { selected = true }
end

function Extras.open_script(args, tools)
	local instance = resolve(args.path)
	tools.openScriptAt(instance, tonumber(args.line))
	return { opened = true }
end

function Extras.studio_info()
	return { name = game.Name, placeId = game.PlaceId, running = RunService:IsRunning(), version = require(script.Parent.Version) }
end

return Extras
