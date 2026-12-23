-- Tes kode peta proyek (src/assets/project-map.luau) dengan DataModel tiruan. Jalankan dari akar repo:
--   python3 pronesia2/tests/luau/run.py project_map   (perlu Luau CLI `luau` di PATH atau di LUAU)
local Mock = require("./mock")
local node = Mock.node
local game, services, result = Mock.game({ "Workspace", "ReplicatedStorage", "ServerScriptService", "StarterPlayer" })
local remotesFolder = node("Remotes", "Folder", services.ReplicatedStorage)
node("BuyItem", "RemoteEvent", remotesFolder)
node("Unused", "RemoteEvent", remotesFolder)
local modules = node("Modules", "Folder", services.ReplicatedStorage)
node("ShopService", "ModuleScript", modules, { Source = "-- Shop prices and purchases\nlocal Shop = {}\nfunction Shop.buy(player, item) end\nShop.getPrice = function(item) return 10 end\nreturn Shop\n" })
node("Main", "Script", services.ServerScriptService, { Enabled = true, RunContext = { Name = "Legacy" }, Source = "local Shop = require(game.ReplicatedStorage.Modules.ShopService)\nlocal remote = game.ReplicatedStorage.Remotes:WaitForChild(\"BuyItem\")\nremote.OnServerEvent:Connect(function(p, item) Shop.buy(p, item) end)\n-- require(Fake) in a comment\n" })
local sps = node("StarterPlayerScripts", "StarterPlayerScripts", services.StarterPlayer)
node("ShopUI", "LocalScript", sps, { Enabled = true, Source = "local remote = game.ReplicatedStorage.Remotes.BuyItem\nremote:FireServer(\"Sword\")\n" })
node("Helper", "Script", node("ProNesiaCLI", "Folder", services.ServerScriptService), { Enabled = true, Source = "print(1)" })

local encoded = Mock.run(SOURCE, game, result)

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
