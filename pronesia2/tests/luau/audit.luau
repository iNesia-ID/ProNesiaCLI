-- Tes kode audit (src/assets/audit.luau) dengan DataModel tiruan. Jalankan dari akar repo:
--   python3 pronesia2/tests/luau/run.py audit   (perlu Luau CLI `luau` di PATH atau di LUAU)
local Mock = require("./mock")
local node = Mock.node
local game, services, result = Mock.game({ "Workspace", "ReplicatedStorage", "ServerScriptService", "ServerStorage", "StarterPlayer" })
local sps = node("StarterPlayerScripts", "StarterPlayerScripts", services.StarterPlayer)

node("Shop", "Script", services.ServerScriptService, { RunContext = "Legacy", Source = table.concat({
	"local remote = game.ReplicatedStorage.Buy",
	"remote.OnServerEvent:Connect(function(player, item, price)",
	"\tplayer.leaderstats.Coins.Value -= price",
	"end)",
}, "\n") })
node("Data", "Script", services.ServerScriptService, { RunContext = "Legacy", Source = table.concat({
	"local store = game:GetService(\"DataStoreService\"):GetDataStore(\"Main\")",
	"local data = store:GetAsync(\"k\")",
	"local ok = pcall(function()",
	"\tstore:SetAsync(\"k\", data)",
	"end)",
}, "\n") })
node("Backdoor", "Script", services.ServerStorage, { RunContext = "Legacy", Source = "require(123456789)\nlocal s = \"\\104\\101\\108\\108\\111\"\n-- require(1) in a comment is fine\n" })
node("ShopUI", "LocalScript", sps, { RunContext = "Legacy", Source = table.concat({
	"local remote = game.ReplicatedStorage.Buy",
	"remote:FireServer(\"Sword\", price)",
	"game.Players.LocalPlayer.leaderstats.Coins.Value = 999",
	"game:GetService(\"RunService\").RenderStepped:Connect(function()",
	"\tfor _, d in ipairs(workspace:GetDescendants()) do end",
	"end)",
}, "\n") })
node("Lava", "Script", services.Workspace, { RunContext = "Legacy", Source = "script.Parent.Touched:Connect(function(hit) end)\nwhile wait() do end\n" })
node("Safe", "Script", services.ServerScriptService, { RunContext = "Legacy", Source = table.concat({
	"local remote = game.ReplicatedStorage.Buy",
	"remote.OnServerEvent:Connect(function(player, item)",
	"\tif typeof(item) ~= \"string\" then return end",
	"end)",
}, "\n") })

local out = Mock.run(SOURCE, game, result)
local function rules(name)
	local list = {}
	for _, f in ipairs(out.findings) do if f.path[#f.path] == name then table.insert(list, f.rule .. "@" .. f.line) end end
	table.sort(list)
	return table.concat(list, " ")
end
local function check(label, ok, detail) if not ok then error(label .. ": " .. tostring(detail), 2) end print("ok  " .. label) end
check("remote without validation", rules("Shop") == "remote-validation@1", rules("Shop"))
check("datastore without pcall and without BindToClose", rules("Data") == "datastore-bindtoclose@1 datastore-pcall@2", rules("Data"))
check("backdoor require and obfuscated string, not in comments", rules("Backdoor") == "obfuscated@2 remote-require@1", rules("Backdoor"))
check("client sends a price, sets currency, works every frame", rules("ShopUI") == "client-currency@3 client-sends-value@2 per-frame-work@5", rules("ShopUI"))
check("touched without debounce and wait loop", rules("Lava") == "busy-loop@2 touched-debounce@1", rules("Lava"))
check("validated handler is clean", rules("Safe") == "", rules("Safe"))
check("scanned count", out.scanned == 6)
print("all audit tests passed")
