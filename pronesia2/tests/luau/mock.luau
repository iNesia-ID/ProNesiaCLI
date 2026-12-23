-- DataModel tiruan untuk menguji kode Luau yang dijalankan ProNesia lewat execute_luau, dengan Luau CLI.
local Mock = {}

function Mock.node(name, className, parent, props)
	local self = props or {}
	self.Name, self.ClassName, self.Parent, self.kids = name, className, parent, {}
	function self:GetChildren() return table.clone(self.kids) end
	function self:GetDescendants()
		local out = {}
		local function walk(n) for _, c in ipairs(n.kids) do table.insert(out, c); walk(c) end end
		walk(self)
		return out
	end
	function self:IsA(class)
		if class == "LuaSourceContainer" then return className == "Script" or className == "LocalScript" or className == "ModuleScript" end
		if class == "BaseScript" then return className == "Script" or className == "LocalScript" end
		return className == class
	end
	function self:FindFirstAncestor(n) local c = self.Parent while c do if c.Name == n then return c end c = c.Parent end return nil end
	if parent then table.insert(parent.kids, self) end
	return self
end

-- game dengan service yang diberikan; JSONEncode menyimpan nilainya ke result.value.
function Mock.game(serviceNames)
	local game = Mock.node("Game", "DataModel")
	local services = {}
	for _, name in ipairs(serviceNames) do services[name] = Mock.node(name, name, game) end
	local result = {}
	game.GetService = function(_, name)
		if name == "HttpService" then return { JSONEncode = function(_, value) result.value = value return "json" end } end
		if name == "ScriptEditorService" then return { GetEditorSource = function(_, inst) return inst.Source end } end
		return services[name] or error("no service " .. name)
	end
	return game, services, result
end

-- Jalankan source dengan game tiruan; mengembalikan nilai yang di-JSONEncode.
function Mock.run(source, game, result)
	local env = setmetatable({ game = game, task = { wait = function() end }, Enum = { RunContext = { Client = "Client", Server = "Server", Legacy = "Legacy" } } }, { __index = _G })
	local fn = assert(loadstring(source, "=asset"))
	setfenv(fn, env)
	assert(fn() == "json")
	return result.value
end

return Mock
