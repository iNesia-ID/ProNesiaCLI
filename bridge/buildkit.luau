-- buildkit.luau
-- Library pembentukan model 3D yang disisipkan ke kode tool AI.
-- Koordinat lokal mengikuti Build.model; jaga batasan packing pada komentar di bawah.

-- ProNesiaCLI Build kit. Prepended (as one line) to AI build code that uses `Build.`.
-- Positions are LOCAL to the model created by Build.model: x/z on the ground, y = height above the ground.
-- No "--" inside strings in this file: comments are stripped when it is packed into one line.
local Build = (function()
	local Workspace = game:GetService("Workspace")
	local SelectionService = game:GetService("Selection")
	local B = {}

	local COLORS = {
		wood = Color3.fromRGB(163, 117, 73), oak = Color3.fromRGB(163, 117, 73), lightwood = Color3.fromRGB(205, 168, 118),
		darkwood = Color3.fromRGB(94, 63, 41), plank = Color3.fromRGB(182, 138, 92), bark = Color3.fromRGB(105, 76, 52),
		stone = Color3.fromRGB(138, 138, 132), darkstone = Color3.fromRGB(88, 88, 92), cobble = Color3.fromRGB(120, 118, 112),
		brick = Color3.fromRGB(152, 78, 60), concrete = Color3.fromRGB(176, 175, 170), asphalt = Color3.fromRGB(52, 52, 56),
		marble = Color3.fromRGB(232, 230, 224), slate = Color3.fromRGB(70, 76, 86), roof = Color3.fromRGB(128, 52, 44), roofblue = Color3.fromRGB(58, 76, 104),
		grass = Color3.fromRGB(96, 148, 70), leaf = Color3.fromRGB(72, 128, 58), darkleaf = Color3.fromRGB(45, 96, 50), autumn = Color3.fromRGB(206, 120, 48),
		dirt = Color3.fromRGB(122, 90, 60), sand = Color3.fromRGB(222, 202, 152), snow = Color3.fromRGB(240, 245, 250), ice = Color3.fromRGB(176, 214, 236),
		water = Color3.fromRGB(64, 138, 196), glass = Color3.fromRGB(176, 214, 232), metal = Color3.fromRGB(162, 166, 172), steel = Color3.fromRGB(122, 128, 136),
		darkmetal = Color3.fromRGB(58, 60, 66), iron = Color3.fromRGB(78, 78, 82), gold = Color3.fromRGB(232, 182, 62), copper = Color3.fromRGB(184, 115, 51),
		rubber = Color3.fromRGB(34, 34, 38), plastic = Color3.fromRGB(230, 230, 230), fabric = Color3.fromRGB(150, 60, 60), leather = Color3.fromRGB(110, 70, 45),
		skin = Color3.fromRGB(234, 184, 146), cream = Color3.fromRGB(240, 230, 205), white = Color3.fromRGB(242, 242, 242), black = Color3.fromRGB(27, 27, 30),
		gray = Color3.fromRGB(128, 128, 128), grey = Color3.fromRGB(128, 128, 128), lightgray = Color3.fromRGB(190, 190, 192), darkgray = Color3.fromRGB(70, 70, 74),
		red = Color3.fromRGB(198, 52, 48), darkred = Color3.fromRGB(120, 30, 32), orange = Color3.fromRGB(232, 128, 44), yellow = Color3.fromRGB(240, 204, 66),
		green = Color3.fromRGB(64, 160, 80), darkgreen = Color3.fromRGB(36, 90, 48), teal = Color3.fromRGB(40, 150, 150), cyan = Color3.fromRGB(80, 200, 220),
		blue = Color3.fromRGB(52, 108, 200), navy = Color3.fromRGB(30, 46, 90), purple = Color3.fromRGB(122, 74, 180), pink = Color3.fromRGB(232, 128, 170),
		brown = Color3.fromRGB(110, 74, 46), neon = Color3.fromRGB(80, 255, 200), lamp = Color3.fromRGB(255, 214, 140),
	}
	local MATERIALS = {
		wood = "Wood", oak = "Wood", lightwood = "Wood", darkwood = "Wood", plank = "WoodPlanks", bark = "Wood",
		stone = "Slate", darkstone = "Slate", cobble = "Cobblestone", brick = "Brick", concrete = "Concrete", asphalt = "Asphalt",
		marble = "Marble", slate = "Slate", roof = "Slate", roofblue = "Slate", grass = "Grass", leaf = "Grass", darkleaf = "Grass", autumn = "Grass",
		dirt = "Ground", sand = "Sand", snow = "Snow", ice = "Ice", water = "Glass", glass = "Glass", metal = "Metal", steel = "DiamondPlate",
		darkmetal = "Metal", iron = "CorrodedMetal", gold = "Foil", copper = "Metal", rubber = "SmoothPlastic", fabric = "Fabric", leather = "Fabric", neon = "Neon", lamp = "Neon",
	}
	B.colors = COLORS

	local function v3(value, default)
		if value == nil then return default end
		local kind = typeof(value)
		if kind == "Vector3" then return value end
		if kind == "number" then return Vector3.new(value, value, value) end
		if kind == "table" then return Vector3.new(value[1] or value.x or value.X or 0, value[2] or value.y or value.Y or 0, value[3] or value.z or value.Z or 0) end
		error("Build: expected Vector3 or {x, y, z}, got " .. kind, 0)
	end
	B.v3 = v3
	-- A point: {x, y, z}, Vector3, or a single number meaning the height y above the model origin.
	local function point(value, default)
		if type(value) == "number" then return Vector3.new(0, value, 0) end
		return v3(value, default)
	end
	-- A height (y): a number, or the y of {x, y, z} / Vector3 (so base = {0, 6, 0} and base = 6 both work).
	local function level(value, default, label)
		if value == nil then return default end
		local kind = typeof(value)
		if kind == "number" then return value end
		if kind == "Vector3" then return value.Y end
		if kind == "table" then
			local y = value[2] or value.y or value.Y
			if type(y) == "number" then return y end
			if type(value.top) == "number" then return value.top end
		end
		error(label .. " must be a number (height in studs), got " .. kind, 0)
	end
	-- A plain number option (width, depth, height...), with a clear error instead of an arithmetic one.
	local function num(value, default, label)
		if value == nil then
			if default == nil then error(label .. " is required (a number in studs)", 0) end
			return default
		end
		if type(value) == "number" then return value end
		if typeof(value) == "Vector3" or type(value) == "table" then
			error(label .. " must be one number in studs, not a table/Vector3", 0)
		end
		local converted = tonumber(value)
		if converted then return converted end
		error(label .. " must be a number, got " .. typeof(value), 0)
	end
	local function toColor(value)
		if value == nil then return nil end
		local kind = typeof(value)
		if kind == "Color3" then return value end
		if kind == "BrickColor" then return value.Color end
		if kind == "table" then return Color3.fromRGB(value[1] or 0, value[2] or 0, value[3] or 0) end
		if kind == "string" then
			if string.sub(value, 1, 1) == "#" then return Color3.fromHex(value) end
			local found = COLORS[string.lower(value)]
			if found then return found end
		end
		error("Build: unknown color " .. tostring(value) .. ". Use Color3, \"#rrggbb\", {r,g,b} or a name from Build.colors", 0)
	end
	local function toMaterial(value, colorName)
		if value == nil then
			local name = type(colorName) == "string" and MATERIALS[string.lower(colorName)]
			return if name then Enum.Material[name] else Enum.Material.SmoothPlastic
		end
		if typeof(value) == "EnumItem" then return value end
		local ok, item = pcall(function() return Enum.Material[value] end)
		if ok and item then return item end
		error("Build: unknown material " .. tostring(value), 0)
	end
	local function toRotation(value)
		if value == nil then return CFrame.identity end
		if typeof(value) == "CFrame" then return value.Rotation end
		local r = v3(value)
		return CFrame.fromOrientation(math.rad(r.X), math.rad(r.Y), math.rad(r.Z))
	end

	-- Origin (ground point + yaw) of the Build.model that contains `instance`, kept as an attribute so a later
	-- call can add or fix parts with the same local coordinates (see Build.get).
	local function originOf(instance)
		local cursor = instance
		while cursor and cursor ~= game do
			local origin = cursor:GetAttribute("BuildOrigin")
			if typeof(origin) == "CFrame" then return origin end
			cursor = cursor.Parent
		end
		return CFrame.identity
	end
	B.originOf = originOf

	local function groundAt(position, ignore)
		local params = RaycastParams.new()
		params.FilterType = Enum.RaycastFilterType.Exclude
		params.FilterDescendantsInstances = ignore or {}
		local hit = Workspace:Raycast(position + Vector3.new(0, 400, 0), Vector3.new(0, -1000, 0), params)
		return if hit then hit.Position.Y else 0
	end

	-- Build.model(name, { at = Vector3 | "camera" | "origin", yaw = degrees, replace = true, parent = Instance, ground = false })
	function B.model(name, options)
		options = options or {}
		assert(type(name) == "string" and name ~= "", "Build.model: name required")
		local parent = options.parent or Workspace
		local old = parent:FindFirstChild(name)
		local position
		if old and options.replace then
			position = if old:IsA("PVInstance") then old:GetPivot().Position else nil
			old:Destroy()
		end
		local at = options.at
		if typeof(at) == "Vector3" or type(at) == "table" then position = v3(at)
		elseif at == "origin" then position = Vector3.zero
		elseif position == nil then
			local camera = Workspace.CurrentCamera
			if camera then
				local look = camera.CFrame.LookVector
				local flat = Vector3.new(look.X, 0, look.Z)
				flat = if flat.Magnitude > 0.01 then flat.Unit else Vector3.new(0, 0, -1)
				position = camera.CFrame.Position + flat * (options.distance or 40)
			else position = Vector3.zero end
		end
		if options.ground ~= false then position = Vector3.new(position.X, groundAt(position, {}), position.Z) end
		local model = Instance.new("Model")
		model.Name = name
		model.Parent = parent
		model:SetAttribute("BuildOrigin", CFrame.new(position) * CFrame.Angles(0, math.rad(options.yaw or 0), 0))
		return model
	end

	-- Existing model (built earlier with Build.model) to add or fix parts in its local coordinates.
	function B.get(name, parent)
		local model = (parent or Workspace):FindFirstChild(name)
		assert(model, "Build.get: no model named " .. tostring(name))
		if typeof(model:GetAttribute("BuildOrigin")) ~= "CFrame" then
			model:SetAttribute("BuildOrigin", CFrame.new(model:GetPivot().Position))
		end
		return model
	end

	-- Sub-group (Model) that shares the parent's local coordinates. Calling it again with the same name returns
	-- the same group, so parts can be sorted into "Roof", "Walls", "Wheels"... from anywhere in the script.
	function B.group(parent, name)
		assert(typeof(parent) == "Instance", "Build.group: parent must be the model or a group")
		name = name or "Group"
		local existing = parent:FindFirstChild(name)
		if existing and existing:IsA("Model") then return existing end
		local group = Instance.new("Model")
		group.Name = name
		group.Parent = parent
		return group
	end

	-- Local placement: cf | base (bottom-centre point) | pos (centre point), plus rot = {x, y, z} degrees.
	local function placement(parent, p, halfUp, extra)
		local localCf
		if p.cf then localCf = p.cf
		elseif p.base then localCf = CFrame.new(point(p.base)) * toRotation(p.rot) * CFrame.new(0, halfUp, 0)
		else localCf = CFrame.new(point(p.pos, Vector3.zero)) * toRotation(p.rot) end
		if extra then localCf = localCf * extra end
		return if p.world then localCf else originOf(parent) * localCf
	end

	local SHAPES = { block = "Part", cylinder = "Part", ball = "Part", sphere = "Part", wedge = "WedgePart", cornerwedge = "CornerWedgePart" }
	local function make(parent, p, shape, size, cf)
		if p.group then parent = B.group(parent, p.group) end
		local className = SHAPES[shape]
		assert(className, "Build: unknown shape " .. tostring(shape))
		assert(size.X > 0 and size.Y > 0 and size.Z > 0, "Build: size must be positive")
		local part = Instance.new(className)
		if shape == "cylinder" then part.Shape = Enum.PartType.Cylinder
		elseif shape == "ball" or shape == "sphere" then part.Shape = Enum.PartType.Ball end
		part.Size = size
		part.Anchored = p.anchored ~= false
		part.CanCollide = p.collide ~= false
		part.CastShadow = p.shadow ~= false
		part.TopSurface = Enum.SurfaceType.Smooth
		part.BottomSurface = Enum.SurfaceType.Smooth
		part.Color = toColor(p.color) or COLORS.gray
		part.Material = toMaterial(p.material, p.color)
		if p.transparency then part.Transparency = p.transparency end
		if p.reflectance then part.Reflectance = p.reflectance end
		if p.color == "glass" and p.transparency == nil then part.Transparency = 0.45 end
		if p.color == "water" and p.transparency == nil then part.Transparency = 0.35 end
		part.Name = p.name or (if shape == "block" then "Part" else string.upper(string.sub(shape, 1, 1)) .. string.sub(shape, 2))
		part.CFrame = cf
		-- union = "Key": parts with the same key (in the same group) become one union in Build.finish.
		if p.union then part:SetAttribute("BuildUnion", if p.union == true then parent.Name else tostring(p.union)) end
		if p.collision then part:SetAttribute("BuildCollision", p.collision) end
		part.Parent = parent
		return part
	end

	-- Box part. size = {x, y, z}; place with base (bottom centre) or pos (centre). shape = "wedge" | "cornerwedge" too.
	-- WedgePart: the slope faces the model front (-Z); the tall vertical side is at +Z.
	function B.part(parent, p)
		p = p or {}
		local size = v3(p.size, Vector3.new(2, 1, 2))
		local shape = string.lower(p.shape or "block")
		if shape == "cylinder" or shape == "ball" or shape == "sphere" then
			error("Build.part: use Build.cylinder or Build.ball for round shapes", 2)
		end
		return make(parent, p, shape, size, placement(parent, p, size.Y / 2))
	end
	function B.wedge(parent, p)
		p = table.clone(p or {})
		p.shape = "wedge"
		return B.part(parent, p)
	end

	-- Axis-aligned box spanning two local corner points.
	function B.box(parent, p)
		local a, b = v3(p.from), v3(p.to)
		local q = table.clone(p)
		q.from = nil; q.to = nil; q.base = nil
		q.size = Vector3.new(math.max(math.abs(b.X - a.X), 0.05), math.max(math.abs(b.Y - a.Y), 0.05), math.max(math.abs(b.Z - a.Z), 0.05))
		q.pos = (a + b) / 2
		return B.part(parent, q)
	end

	-- Cylinder with a clear axis. radius, height (length), axis = "Y" (default, upright) | "X" | "Z".
	function B.cylinder(parent, p)
		p = p or {}
		local radius, height = p.radius or 1, p.height or p.length or 2
		local axis = string.upper(p.axis or "Y")
		local size = Vector3.new(height, radius * 2, radius * 2)
		local turn = if axis == "Y" then CFrame.Angles(0, 0, math.rad(90)) elseif axis == "Z" then CFrame.Angles(0, math.rad(90), 0) else CFrame.identity
		local halfUp = if axis == "Y" then height / 2 else radius
		return make(parent, p, "cylinder", size, placement(parent, p, halfUp, turn))
	end

	function B.ball(parent, p)
		p = p or {}
		local radius = p.radius or 1
		local size = if p.size then v3(p.size) else Vector3.new(radius * 2, radius * 2, radius * 2)
		return make(parent, p, "ball", size, placement(parent, p, size.Y / 2))
	end

	-- Stick between two local points (legs, posts, rails, branches, cables). thickness, round = true for a cylinder.
	function B.beam(parent, a, b, p)
		p = table.clone(p or {})
		a, b = v3(a), v3(b)
		local direction = b - a
		local length = direction.Magnitude
		assert(length > 0, "Build.beam: points must differ")
		-- Explicit basis (CFrame.lookAt is unreliable for vertical directions): -Z points from a to b.
		local look = direction.Unit
		local helper = if math.abs(look.Y) > 0.99 then Vector3.xAxis else Vector3.yAxis
		local right = look:Cross(helper).Unit
		local cf = CFrame.fromMatrix((a + b) / 2, right, right:Cross(look).Unit, -look)
		local thickness = p.thickness or 0.5
		p.base = nil; p.pos = nil; p.rot = nil
		if p.round then
			p.cf = cf * CFrame.Angles(0, math.rad(90), 0)
			return make(parent, p, "cylinder", Vector3.new(length, thickness, thickness), placement(parent, p, 0))
		end
		p.cf = cf
		return make(parent, p, "block", Vector3.new(thickness, p.depth or thickness, length), placement(parent, p, 0))
	end

	-- count copies around a vertical axis. make(i, angleDegrees, localPosition) may build anything; default = one part each.
	function B.ring(parent, p, makeEach)
		local center = point(p.center, Vector3.zero)
		local radius = num(p.radius, nil, "Build.ring radius")
		local results = {}
		for i = 1, p.count or 8 do
			local angle = (p.start or 0) + (i - 1) * 360 / (p.count or 8)
			local radians = math.rad(angle)
			local point = center + Vector3.new(math.sin(radians) * radius, 0, math.cos(radians) * radius)
			if makeEach then
				table.insert(results, makeEach(i, angle, point))
			else
				local q = table.clone(p)
				q.center = nil; q.radius = nil; q.count = nil; q.start = nil
				q.base = point
				q.rot = { 0, angle + (p.turn or 0), 0 }
				table.insert(results, B.part(parent, q))
			end
		end
		return results
	end

	-- Gable roof, ridge along X. width (x), depth (z), height (y), base = bottom centre, overhang.
	function B.roof(parent, p)
		local width, depth = num(p.width, nil, "Build.roof width"), num(p.depth, nil, "Build.roof depth")
		local height = num(p.height, nil, "Build.roof height")
		local overhang = num(p.overhang, 1, "Build.roof overhang")
		local base = point(p.base, Vector3.zero)
		local half = (depth + overhang * 2) / 2
		local q = table.clone(p)
		q.width = nil; q.depth = nil; q.height = nil; q.overhang = nil
		q.group = p.group or "Roof"
		if q.union == nil then q.union = p.name or "Roof" end
		q.size = Vector3.new(width + overhang * 2, height, half)
		q.base = base + Vector3.new(0, 0, -half / 2)
		q.rot = { 0, 0, 0 }
		q.name = p.name or "RoofFront"
		local front = B.wedge(parent, q)
		q.base = base + Vector3.new(0, 0, half / 2)
		q.rot = { 0, 180, 0 }
		q.name = (p.name or "Roof") .. "Back"
		local back = B.wedge(parent, q)
		return front, back
	end

	-- BUILDINGS. Order: foundation -> walls (openings cut here) -> floors -> roof -> fillOpenings (doors/windows) -> accessories.
	-- Walls are 0.5 thick by default; every wall is built as solid pieces around its openings, so the openings
	-- and the doors/windows made by fillOpenings always have exactly the same size.
	local WALL = 0.5
	B.WALL = WALL
	local OPENING_DEFAULTS = { door = { width = 4, height = 8, sill = 0 }, window = { width = 4, height = 4, sill = 3 } }

	function B.foundation(parent, p)
		local c = v3(p.center, Vector3.zero)
		local width, depth = num(p.width, nil, "Build.foundation width"), num(p.depth, nil, "Build.foundation depth")
		local margin, height = num(p.margin, 0.5, "Build.foundation margin"), num(p.height, 1, "Build.foundation height")
		B.box(parent, { name = p.name or "Foundation", group = p.group or "Foundation", from = { c.X - width / 2 - margin, 0, c.Z - depth / 2 - margin },
			to = { c.X + width / 2 + margin, height, c.Z + depth / 2 + margin }, color = p.color or "concrete", material = p.material })
		return height
	end

	-- Ground point from {x, z}, {x, y, z} or a Vector3 (y ignored).
	local function flat(value)
		if typeof(value) == "Vector3" then return Vector3.new(value.X, 0, value.Z) end
		assert(type(value) == "table", "Build.wall: from/to must be {x, z}")
		if value[3] ~= nil or value.z ~= nil then return Vector3.new(value[1] or value.x or 0, 0, value[3] or value.z or 0) end
		return Vector3.new(value[1] or value.x or 0, 0, value[2] or value.y or 0)
	end

	-- Box in a wall's own coordinates: u along the wall from its start, v up from its base, w across (0 = wall centre).
	local function wallBox(parent, wall, name, u0, u1, v0, v1, w0, w1, color, material, extra)
		local q = extra and table.clone(extra) or {}
		q.name = name; q.color = color; q.material = material
		local size = Vector3.new(u1 - u0, v1 - v0, w1 - w0)
		assert(size.X > 0.001 and size.Y > 0.001 and size.Z > 0.001, "Build.wall: piece " .. name .. " has no size")
		return make(parent, q, "block", size, placement(parent, { cf = wall.cf * CFrame.new((u0 + u1) / 2, (v0 + v1) / 2, (w0 + w1) / 2) }, 0))
	end

	-- One straight wall from {x, z} to {x, z} on base y, with openings = { {type = "door"|"window", at = offset from the
	-- wall middle, width, height, sill} }. Returns a record used by fillOpenings.
	function B.wall(parent, p)
		local a, b = flat(p.from), flat(p.to)
		local length = (b - a).Magnitude
		assert(length > 0.1, "Build.wall: from and to must differ")
		local base = level(p.base, 0, "Build.wall base")
		local height, thickness = num(p.height, 12, "Build.wall height"), num(p.thickness, WALL, "Build.wall thickness")
		local direction = (b - a).Unit
		-- Pieces go into a "Walls" group and are merged into one union per wall by Build.finish (precise collision keeps
		-- the door holes walkable).
		local wall = { cf = CFrame.fromMatrix(Vector3.new(a.X, base, a.Z), direction, Vector3.yAxis, direction:Cross(Vector3.yAxis)),
			length = length, height = height, thickness = thickness, name = p.name or "Wall", openings = {},
			color = p.color or "cream", material = p.material or (if p.color == nil then "Plaster" else nil) }
		for i, o in ipairs(p.openings or {}) do
			local kind = o.type or o.kind or "window"
			local defaults = OPENING_DEFAULTS[kind] or error("Build.wall: opening type must be door or window", 0)
			local width = num(o.width, defaults.width, "Build.wall opening width")
			local h = num(o.height, defaults.height, "Build.wall opening height")
			local sill = num(o.sill, defaults.sill, "Build.wall opening sill")
			local u0 = length / 2 + num(o.at, 0, "Build.wall opening at (offset from the wall middle)") - width / 2
			local item = { type = kind, u0 = u0, u1 = u0 + width, v0 = sill, v1 = sill + h, index = i, color = o.color }
			if item.u0 < 0.5 - 1e-6 or item.u1 > length - 0.5 + 1e-6 then
				error(string.format("Build.wall %s: %s %d (width %s at %s) must stay 0.5 inside the wall (length %s)", wall.name, kind, i, width, o.at or 0, length), 0)
			end
			if item.v1 > height - 0.5 + 1e-6 then
				error(string.format("Build.wall %s: %s %d top %s must stay 0.5 below the wall top %s", wall.name, kind, i, item.v1, height), 0)
			end
			table.insert(wall.openings, item)
		end
		table.sort(wall.openings, function(x, y) return x.u0 < y.u0 end)
		for i = 2, #wall.openings do
			if wall.openings[i].u0 < wall.openings[i - 1].u1 + 0.5 - 1e-6 then
				error("Build.wall " .. wall.name .. ": openings overlap or are closer than 0.5 studs", 0)
			end
		end
		local into = if p._grouped then parent else B.group(parent, p.group or "Walls")
		local t2, cursor, n = thickness / 2, 0, 0
		local function piece(label, u0, u1, v0, v1)
			if u1 - u0 > 1e-4 and v1 - v0 > 1e-4 then
				n += 1
				wallBox(into, wall, wall.name .. label .. n, u0, u1, v0, v1, -t2, t2, wall.color, wall.material,
					if p.union == false then nil else { union = wall.name, collision = "PreciseConvexDecomposition" })
			end
		end
		for _, o in ipairs(wall.openings) do
			piece("", cursor, o.u0, 0, height)
			piece("Below", o.u0, o.u1, 0, o.v0)
			piece("Above", o.u0, o.u1, o.v1, height)
			cursor = o.u1
		end
		piece("", cursor, length, 0, height)
		wall.parent = parent
		return wall
	end

	-- Four walls of a rectangular storey (outer size width x depth). Corners are solid: front/back span the full width,
	-- left/right fit between them. name = storey prefix ("Ground", "Upper"). openings = { front = {...}, back = {...}, left = {...}, right = {...} } ("at" measured
	-- from each wall middle towards +x on front/back and +z on left/right).
	function B.walls(parent, p)
		local c = v3(p.center, Vector3.zero)
		local w, d = num(p.width, nil, "Build.walls width"), num(p.depth, nil, "Build.walls depth")
		local t = num(p.thickness, WALL, "Build.walls thickness")
		local base, height = level(p.base, 0, "Build.walls base"), num(p.height, 12, "Build.walls height")
		local openings = p.openings or {}
		local into = B.group(parent, p.group or ((p.name or "") .. "Walls"))
		local function make1(side, from, to)
			return B.wall(into, { _grouped = true, union = p.union, name = (p.name or "") .. "Wall" .. side, from = from, to = to, base = base, height = height, thickness = t,
				color = p.color, material = p.material, openings = openings[string.lower(side)] })
		end
		local x0, x1, z0, z1 = c.X - w / 2, c.X + w / 2, c.Z - d / 2, c.Z + d / 2
		local result = {
			front = make1("Front", { x0, z0 + t / 2 }, { x1, z0 + t / 2 }),
			back = make1("Back", { x0, z1 - t / 2 }, { x1, z1 - t / 2 }),
			left = make1("Left", { x0 + t / 2, z0 + t }, { x0 + t / 2, z1 - t }),
			right = make1("Right", { x1 - t / 2, z0 + t }, { x1 - t / 2, z1 - t }),
		}
		result.list = { result.front, result.back, result.left, result.right }
		result.top = base + height
		return result
	end

	-- Floor / ceiling slab over a storey (0.5 thick). Returns its top y for the next storey.
	function B.floor(parent, p)
		local c = v3(p.center, Vector3.zero)
		local t = num(p.thickness, WALL, "Build.floor thickness")
		local base = level(p.base, 0, "Build.floor base")
		local width, depth = num(p.width, nil, "Build.floor width"), num(p.depth, nil, "Build.floor depth")
		local overhang = num(p.overhang, 0, "Build.floor overhang")
		B.box(parent, { name = p.name or "Floor", group = p.group or "Floors", from = { c.X - width / 2 - overhang, base, c.Z - depth / 2 - overhang },
			to = { c.X + width / 2 + overhang, base + t, c.Z + depth / 2 + overhang }, color = p.color or "plank", material = p.material })
		return base + t
	end

	-- Doors and windows exactly the size of the openings cut by Build.wall / Build.walls, with frames on both faces.
	-- Call it after the roof. style = { door = "darkwood", frame = "white", glass = "glass", handle = "gold" }.
	function B.fillOpenings(parent, walls, style)
		style = style or {}
		local list = if walls.list then walls.list elseif walls.openings then { walls } else walls
		local made = {}
		local root = parent
		for _, wall in ipairs(list) do
			local t2 = wall.thickness / 2
			local frame, trim = style.frame or "white", 0.3
			for _, o in ipairs(wall.openings) do
				local label = wall.name .. (if o.type == "door" then "Door" else "Window") .. o.index
				-- Each door/window is its own model inside "Doors"/"Windows"; its frame pieces become one union.
				local parent = B.group(B.group(root, if o.type == "door" then "Doors" else "Windows"), label)
				local frameKey = { union = label .. "Frame" }
				if o.type == "door" then
					table.insert(made, wallBox(parent, wall, label .. "Panel", o.u0, o.u1, o.v0, o.v1, -0.1, 0.1, o.color or style.door or "darkwood"))
					for side = -1, 1, 2 do
						local w = side * 0.1
						local handle = make(parent, { name = label .. (if side > 0 then "HandleIn" else "HandleOut"), color = style.handle or "gold" }, "ball", Vector3.new(0.3, 0.3, 0.3),
							placement(parent, { cf = wall.cf * CFrame.new(o.u1 - 0.5, o.v0 + math.min(3.6, (o.v1 - o.v0) * 0.45), w + side * 0.1) }, 0))
						table.insert(made, handle)
					end
				else
					table.insert(made, wallBox(parent, wall, label .. "Glass", o.u0, o.u1, o.v0, o.v1, -0.05, 0.05, style.glass or "glass"))
					if o.u1 - o.u0 >= 3 then
						local mid = (o.u0 + o.u1) / 2
						table.insert(made, wallBox(parent, wall, label .. "Mullion", mid - 0.08, mid + 0.08, o.v0, o.v1, -0.1, 0.1, frame, nil, frameKey))
						local midV = (o.v0 + o.v1) / 2
						table.insert(made, wallBox(parent, wall, label .. "Transom", o.u0, o.u1, midV - 0.08, midV + 0.08, -0.1, 0.1, frame, nil, frameKey))
					end
				end
				for side = -1, 1, 2 do
					local w0, w1 = if side > 0 then t2 else -t2 - 0.1, if side > 0 then t2 + 0.1 else -t2
					local face = if side > 0 then "In" else "Out"
					table.insert(made, wallBox(parent, wall, label .. "Frame" .. face .. "L", o.u0 - trim, o.u0, o.v0, o.v1 + trim, w0, w1, frame, nil, frameKey))
					table.insert(made, wallBox(parent, wall, label .. "Frame" .. face .. "R", o.u1, o.u1 + trim, o.v0, o.v1 + trim, w0, w1, frame, nil, frameKey))
					table.insert(made, wallBox(parent, wall, label .. "Frame" .. face .. "Top", o.u0, o.u1, o.v1, o.v1 + trim, w0, w1, frame, nil, frameKey))
					if o.type == "window" then
						local s0, s1 = if side > 0 then t2 else -t2 - 0.35, if side > 0 then t2 + 0.35 else -t2
						table.insert(made, wallBox(parent, wall, label .. "Sill" .. face, o.u0 - trim, o.u1 + trim, o.v0 - 0.2, o.v0, s0, s1, frame, nil, frameKey))
					end
				end
			end
		end
		return made
	end

	-- Mirror copies of parts across a local plane (default: x = 0). Names Left/Right (X) or Front/Back (Z) are swapped.
	function B.mirror(items, axis, plane)
		axis = string.upper(axis or "X")
		plane = plane or 0
		local list = if typeof(items) == "Instance" then (if items:IsA("BasePart") then { items } else items:GetDescendants()) else items
		local copies = {}
		for _, part in ipairs(list) do
			if typeof(part) == "Instance" and part:IsA("BasePart") then
				local origin = originOf(part)
				local x, y, z, r00, r01, r02, r10, r11, r12, r20, r21, r22 = (origin:Inverse() * part.CFrame):GetComponents()
				local mirrored
				if axis == "X" then mirrored = CFrame.new(2 * plane - x, y, z, r00, -r01, -r02, -r10, r11, r12, -r20, r21, r22)
				else mirrored = CFrame.new(x, y, 2 * plane - z, r00, r01, -r02, r10, r11, -r12, -r20, -r21, r22) end
				local copy = part:Clone()
				copy.CFrame = origin * mirrored
				local name = copy.Name
				local a, b = if axis == "X" then "Left" else "Front", if axis == "X" then "Right" else "Back"
				if string.find(name, a) then copy.Name = (string.gsub(name, a, b))
				elseif string.find(name, b) then copy.Name = (string.gsub(name, b, a)) end
				copy.Parent = part.Parent
				table.insert(copies, copy)
			end
		end
		return copies
	end

	function B.light(part, p)
		p = p or {}
		local kind = p.kind or "Point"
		local light = Instance.new(kind .. "Light")
		light.Color = toColor(p.color) or COLORS.lamp
		light.Brightness = p.brightness or 2
		light.Range = p.range or 16
		light.Shadows = p.shadows ~= false
		if kind ~= "Point" and p.face then light.Face = Enum.NormalId[p.face] end
		light.Parent = part
		return light
	end

	-- Local point -> world point for a model built with Build.model.
	function B.at(model, point) return originOf(model) * v3(point) end

	function B.focus(target)
		local camera = Workspace.CurrentCamera
		if not camera then return end
		local cf, size = target:GetBoundingBox()
		local distance = math.max(size.X, size.Y, size.Z) * 1.6 + 6
		local eye = cf.Position + Vector3.new(0.7, 0.55, 0.9).Unit * distance
		camera.CFrame = CFrame.lookAt(eye, cf.Position)
		camera.Focus = CFrame.new(cf.Position)
	end

	local function round(n) return math.floor(n * 10 + 0.5) / 10 end
	local function fmt(v) return string.format("(%s, %s, %s)", round(v.X), round(v.Y), round(v.Z)) end

	-- Quality report: size in studs, part count, materials, and problems to fix (floating, duplicates, unanchored, tiny).
	function B.report(target)
		assert(typeof(target) == "Instance", "Build.report: pass a Model or Part")
		local parts = {}
		if target:IsA("BasePart") then table.insert(parts, target) end
		for _, item in ipairs(target:GetDescendants()) do if item:IsA("BasePart") then table.insert(parts, item) end end
		if #parts == 0 then return "Model '" .. target.Name .. "' has no parts. Issues: EMPTY" end
		local cf, size
		if target:IsA("Model") then cf, size = target:GetBoundingBox() else cf, size = target.CFrame, target.Size end
		local bottom = cf.Position.Y - size.Y / 2
		local issues, materials, colors, seen = {}, {}, {}, {}
		local unanchored, tiny, duplicates, thinWalls = 0, {}, {}, {}
		for _, part in ipairs(parts) do
			materials[part.Material.Name] = (materials[part.Material.Name] or 0) + 1
			colors[part.Color:ToHex()] = true
			if not part.Anchored then unanchored += 1 end
			if math.min(part.Size.X, part.Size.Y, part.Size.Z) < 0.05 then table.insert(tiny, part.Name) end
			if string.find(part.Name, "^%a*Wall") and not string.find(part.Name, "Door") and not string.find(part.Name, "Window") and part.ClassName == "Part" and part.Shape == Enum.PartType.Block
				and math.abs(math.min(part.Size.X, part.Size.Z) - WALL) > 0.01 then table.insert(thinWalls, part.Name) end
			local key = fmt(part.Position) .. fmt(part.Size) .. part.ClassName
			if seen[key] then table.insert(duplicates, part.Name .. " = " .. seen[key]) else seen[key] = part.Name end
		end
		-- Floating: parts not connected (by touching boxes) to anything that rests on the model bottom.
		if #parts <= 800 then
			local params = OverlapParams.new()
			params.FilterType = Enum.RaycastFilterType.Include
			params.FilterDescendantsInstances = { target }
			local index, neighbours = {}, {}
			for i, part in ipairs(parts) do index[part] = i end
			local queue, reached = {}, {}
			for i, part in ipairs(parts) do
				neighbours[i] = Workspace:GetPartBoundsInBox(part.CFrame, part.Size + Vector3.new(0.15, 0.15, 0.15), params)
				local half = part.Size / 2
				local lowest = part.Position.Y - math.abs(part.CFrame.RightVector.Y * half.X) - math.abs(part.CFrame.UpVector.Y * half.Y) - math.abs(part.CFrame.LookVector.Y * half.Z)
				if lowest <= bottom + 0.2 then reached[i] = true; table.insert(queue, i) end
			end
			local head = 1
			while head <= #queue do
				local i = queue[head]; head += 1
				for _, other in ipairs(neighbours[i]) do
					local j = index[other]
					if j and not reached[j] then reached[j] = true; table.insert(queue, j) end
				end
			end
			local floating = {}
			for i, part in ipairs(parts) do
				if not reached[i] and part.Transparency < 1 then table.insert(floating, part.Name .. " at " .. fmt(originOf(part):Inverse() * part.Position)) end
			end
			if #floating > 0 then table.insert(issues, #floating .. " floating part(s) not touching the rest: " .. table.concat(floating, "; ", 1, math.min(#floating, 10))) end
		end
		if #duplicates > 0 then table.insert(issues, #duplicates .. " duplicate part(s) in the same place (z-fighting): " .. table.concat(duplicates, "; ", 1, math.min(#duplicates, 6))) end
		if #thinWalls > 0 then table.insert(issues, #thinWalls .. " wall part(s) not " .. WALL .. " thick (use Build.walls/Build.wall): " .. table.concat(thinWalls, ", ", 1, math.min(#thinWalls, 6))) end
		if unanchored > 0 then table.insert(issues, unanchored .. " unanchored part(s) will fall in Play") end
		if #tiny > 0 then table.insert(issues, #tiny .. " part(s) thinner than 0.05 studs: " .. table.concat(tiny, ", ", 1, math.min(#tiny, 6))) end
		local groupList, loose = {}, 0
		if target:IsA("Model") then
			for _, child in ipairs(target:GetChildren()) do
				if child:IsA("BasePart") then loose += 1
				elseif child:IsA("Model") or child:IsA("Folder") then
					local count = 0
					for _, item in ipairs(child:GetDescendants()) do if item:IsA("BasePart") then count += 1 end end
					table.insert(groupList, child.Name .. " " .. count)
				end
			end
			if loose > 12 then table.insert(issues, loose .. " parts are loose in the model root: put each part of the object in a group (group = \"Roof\" option or Build.group)") end
		end
		if #parts > 1500 then table.insert(issues, #parts .. " parts is heavy: merge details or use fewer, larger parts") end
		local materialList = {}
		for name, count in pairs(materials) do table.insert(materialList, name .. " " .. count) end
		local colorCount = 0
		for _ in pairs(colors) do colorCount += 1 end
		local groupText = if #groupList > 0 then table.concat(groupList, ", ", 1, math.min(#groupList, 20)) .. (if #groupList > 20 then ", ..." else "") else "none"
		return string.format("Model '%s': %d parts, size %s x %s x %s studs (W x H x D; a player is 5 tall), bottom at y=%s. Groups: %s; loose parts: %d. Materials: %s. Colors: %d. Issues: %s",
			target.Name, #parts, round(size.X), round(size.Y), round(size.Z), round(bottom), groupText, loose, table.concat(materialList, ", "), colorCount,
			if #issues > 0 then table.concat(issues, " | ") else "none")
	end

	-- Union: merges parts into one UnionOperation (fewer parts, same look: each part keeps its colour).
	-- target = a group/model (its direct child parts) or a list of parts. Parts that must stay separate are skipped:
	-- transparent ones (glass, water), parts with children (lights, scripts, welds) and MeshParts.
	-- opts = { name, collision = "Default" | "Hull" | "Box" | "PreciseConvexDecomposition" }. Returns the union (or nil).
	local function unionable(part)
		return part:IsA("BasePart") and not part:IsA("MeshPart") and part.Transparency == 0 and #part:GetChildren() == 0
			and part.Anchored
	end
	function B.union(target, opts)
		opts = opts or {}
		local candidates = {}
		if typeof(target) == "Instance" then
			candidates = if target:IsA("BasePart") then { target } else target:GetChildren()
		elseif type(target) == "table" then
			candidates = target
		end
		local list = {}
		for _, part in ipairs(candidates) do
			if typeof(part) == "Instance" and unionable(part) then table.insert(list, part) end
		end
		if #list < 2 then return nil, "skip" end
		for _, part in ipairs(list) do
			if not part:IsDescendantOf(game) then
				return nil, "CSG operands must be inside the DataModel. Parent temporary parts under Workspace before Build.union; inputs were not modified."
			end
		end
		local first = list[1]
		local parent = first.Parent
		local others = table.move(list, 2, #list, 1, {})
		local fidelity = Enum.CollisionFidelity[opts.collision or "Default"]
		local ok, union = pcall(function() return first:UnionAsync(others, fidelity, Enum.RenderFidelity.Automatic) end)
		if not ok or typeof(union) ~= "Instance" then return nil, tostring(union) end
		union.Name = opts.name or first.Name
		union.UsePartColor = false
		union.Anchored = true
		union.CanCollide = first.CanCollide
		union.CastShadow = first.CastShadow
		union.Parent = parent
		for _, part in ipairs(list) do part:Destroy() end
		return union
	end

	-- Loose parts in the model root are sorted into groups by the first word of their name
	-- (LegFrontLeft, LegFrontRight -> "Legs"), so the Explorer shows the model part by part.
	local function firstWord(name)
		return string.match(name, "^%u%l+") or string.match(name, "^%a+")
	end
	local function plural(word)
		local last, two = string.sub(word, -1), string.sub(word, -2)
		if last == "s" or last == "x" or two == "ch" or two == "sh" then return word .. "es" end
		if last == "y" and not string.find(string.sub(word, -2, -2), "[aeiou]") then return string.sub(word, 1, -2) .. "ies" end
		return word .. "s"
	end
	local function organize(model)
		for _, item in ipairs(model:GetDescendants()) do
			if item:IsA("Model") and #item:GetChildren() == 0 then item:Destroy() end
		end
		local loose = {}
		for _, child in ipairs(model:GetChildren()) do
			if child:IsA("BasePart") then table.insert(loose, child) end
		end
		if #loose <= 6 then return end
		local buckets = {}
		for _, part in ipairs(loose) do
			local word = firstWord(part.Name)
			if word then
				buckets[word] = buckets[word] or {}
				table.insert(buckets[word], part)
			end
		end
		for word, parts in pairs(buckets) do
			if #parts >= 2 then
				local groupName = plural(word)
				local group = B.group(model, groupName)
				for _, part in ipairs(parts) do part.Parent = group end
			end
		end
	end

	-- Unions every set of parts tagged with the same union key (union = "Key" option, walls, window/door frames, roof).
	-- Runs the unions in parallel with a time limit; anything not finished stays as separate parts.
	local function mergeTagged(model, seconds)
		local sets, order = {}, {}
		for _, item in ipairs(model:GetDescendants()) do
			local key = item:IsA("BasePart") and item:GetAttribute("BuildUnion")
			if key then
				local id = item.Parent:GetFullName() .. "|" .. key
				if not sets[id] then sets[id] = { key = key, parts = {} }; table.insert(order, id) end
				table.insert(sets[id].parts, item)
			end
		end
		local pending, made, failed = #order, 0, 0
		if pending == 0 then return 0, 0 end
		for _, id in ipairs(order) do
			local set = sets[id]
			task.spawn(function()
				local collision = set.parts[1]:GetAttribute("BuildCollision")
				local union, why = B.union(set.parts, { name = set.key, collision = collision })
				if why == "skip" then
					for _, part in ipairs(set.parts) do part:SetAttribute("BuildUnion", nil); part:SetAttribute("BuildCollision", nil) end
				elseif union then
					made += 1
					union:SetAttribute("BuildUnion", nil)
					union:SetAttribute("BuildCollision", nil)
				else
					failed += 1
					for _, part in ipairs(set.parts) do
						if part.Parent then part:SetAttribute("BuildUnion", nil); part:SetAttribute("BuildCollision", nil) end
					end
				end
				pending -= 1
			end)
		end
		local deadline = os.clock() + (seconds or 8)
		while pending > 0 and os.clock() < deadline do task.wait(0.05) end
		return made, failed + pending
	end

	-- Finish a build: sort loose parts into groups, merge tagged parts into unions, pivot at the bottom centre,
	-- select it, return the quality report. options = { union = false, organize = false, focus = true }.
	function B.finish(model, options)
		options = options or {}
		local unionNote = ""
		if model:IsA("Model") then
			if options.organize ~= false then organize(model) end
			if options.union ~= false then
				local made, failed = mergeTagged(model, options.unionSeconds)
				if made + failed > 0 then
					unionNote = string.format(" Unions: %d made%s.", made, if failed > 0 then ", " .. failed .. " left as separate parts (union failed or took longer than 8 s)" else "")
				end
			end
			local cf, size = model:GetBoundingBox()
			local origin = originOf(model)
			model.WorldPivot = CFrame.new(cf.Position.X, cf.Position.Y - size.Y / 2, cf.Position.Z) * origin.Rotation
			if not model.PrimaryPart then
				local biggest, volume = nil, 0
				for _, part in ipairs(model:GetDescendants()) do
					if part:IsA("BasePart") and part.Size.X * part.Size.Y * part.Size.Z > volume then biggest, volume = part, part.Size.X * part.Size.Y * part.Size.Z end
				end
				model.PrimaryPart = biggest
			end
		end
		pcall(function() SelectionService:Set({ model }) end)
		if options.focus then B.focus(model) end
		return B.report(model) .. unionNote
	end

	-- Errors inside the kit would point at line 1 (the kit is packed into it): name the Build function instead
	-- and report the caller's line in the AI's code.
	local depth = 0
	for name, fn in pairs(B) do
		if type(fn) == "function" then
			B[name] = function(...)
				if depth > 0 then return fn(...) end
				depth += 1
				local result = table.pack(pcall(fn, ...))
				depth -= 1
				if not result[1] then
					local message = string.gsub(tostring(result[2]), "^[^\n]-:1: ", "")
					if not string.find(message, "^Build") then
						message = "Build." .. name .. ": " .. message .. ". Check the options passed to Build." .. name .. " (sizes/heights are numbers in studs, points are {x, y, z})"
					end
					error(message, 2)
				end
				return table.unpack(result, 2, result.n)
			end
		end
	end

	return B
end)();
