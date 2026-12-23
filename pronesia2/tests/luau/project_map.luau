-- Tes kode peta proyek (src/assets/project-map.luau) dengan DataModel tiruan. Jalankan dari akar repo:
--   python3 pronesia2/tests/luau/run_project_map.py   (perlu Luau CLI `luau` di PATH atau di LUAU)
local function node(name, className, parent, props)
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

local game = node("Game", "DataModel")
local services = {}
for _, name in ipairs({ "Workspace", "ReplicatedStorage", "ServerScriptService", "StarterPlayer" }) do services[name] = node(name, name, game) end
local remotesFolder = node("Remotes", "Folder", services.ReplicatedStorage)
node("BuyItem", "RemoteEvent", remotesFolder)
node("Unused", "RemoteEvent", remotesFolder)
local modules = node("Modules", "Folder", services.ReplicatedStorage)
node("ShopService", "ModuleScript", modules, { Source = "-- Shop prices and purchases\nlocal Shop = {}\nfunction Shop.buy(player, item) end\nShop.getPrice = function(item) return 10 end\nreturn Shop\n" })
node("Main", "Script", services.ServerScriptService, { Enabled = true, RunContext = { Name = "Legacy" }, Source = "local Shop = require(game.ReplicatedStorage.Modules.ShopService)\nlocal remote = game.ReplicatedStorage.Remotes:WaitForChild(\"BuyItem\")\nremote.OnServerEvent:Connect(function(p, item) Shop.buy(p, item) end)\n-- require(Fake) in a comment\n" })
local sps = node("StarterPlayerScripts", "StarterPlayerScripts", services.StarterPlayer)
node("ShopUI", "LocalScript", sps, { Enabled = true, Source = "local remote = game.ReplicatedStorage.Remotes.BuyItem\nremote:FireServer(\"Sword\")\n" })
node("Helper", "Script", node("ProNesiaCLI", "Folder", services.ServerScriptService), { Enabled = true, Source = "print(1)" })

local encoded
local env = setmetatable({
	game = setmetatable({}, { __index = function(_, key)
		if key == "GetService" then
			return function(_, name)
				if name == "HttpService" then return { JSONEncode = function(_, value) encoded = value return "json" end } end
				if name == "ScriptEditorService" then return { GetEditorSource = function(_, inst) return inst.Source end } end
				return services[name] or error("no service " .. name)
			end
		end
		return game[key]
	end }),
	task = { wait = function() end },
}, { __index = _G })
-- pathOf membandingkan dengan `game`: pakai objek tiruan yang sama.
env.game = game
game.GetService = function(_, name)
	if name == "HttpService" then return { JSONEncode = function(_, value) encoded = value return "json" end } end
	if name == "ScriptEditorService" then return { GetEditorSource = function(_, inst) return inst.Source end } end
	return services[name] or error("no service " .. name)
end

-- SOURCE diisi oleh run_project_map.py (Luau CLI tidak punya io untuk membaca berkas).
local source = SOURCE
local fn = assert(loadstring(source, "=project-map"))
setfenv(fn, env)
assert(fn() == "json")

local function find(name) for _, row in ipairs(encoded.scripts) do if row.path[#row.path] == name then return row end end end
local function check(label, ok) if not ok then error(label, 2) end print("ok  " .. label) end
check("own ProNesia scripts are skipped", find("Helper") == nil and #encoded.scripts == 3)
local main = find("Main")
check("path uses the service class name", table.concat(main.path, "/") == "ServerScriptService/Main")
check("requires are read, comments ignored", #main.requires == 1 and main.requires[1] == "game.ReplicatedStorage.Modules.ShopService")
check("remote API and mentions", table.find(main.remoteApi, "OnServerEvent") ~= nil and main.mentions[1] == "BuyItem" and #main.mentions == 1)
check("run context", main.runContext == "Legacy" and main.disabled == false)
local shop = find("ShopService")
check("exports both styles", table.concat(shop.exports, ",") == "buy,getPrice")
check("top comment", shop.top == "Shop prices and purchases")
local ui = find("ShopUI")
check("dotted remote mention and FireServer", ui.mentions[1] == "BuyItem" and table.find(ui.remoteApi, "FireServer") ~= nil)
check("remotes listed", #encoded.remotes == 2 and encoded.remotes[1].class == "RemoteEvent")
print("all project-map tests passed")
