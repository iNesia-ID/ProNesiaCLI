-- ProNesia Connector: plugin penghubung tanpa panel untuk ProNesia CLI 2 (aplikasi di luar Roblox Studio).
-- Plugin ini hanya menjalankan perintah Studio dari aplikasi (baca/ubah script, bangun, animasi) dan mengirim Output.
-- Jangan pernah memasukkan Script ini ke experience yang dipublikasikan.
assert(plugin, "Install ProNesia Connector as a local Studio plugin")
-- Saat Play, Studio menjalankan salinan plugin di DataModel server dan client: salinan itu hanya meneruskan Output.
if not game:GetService("RunService"):IsEdit() then
	require(script.LogForwarder).start(plugin)
	return
end

local LogService = game:GetService("LogService")
local Bridge = require(script.Bridge)
local StudioTools = require(script.StudioTools)
local Extras = require(script.Extras)

local bridge = Bridge.new(plugin)
StudioTools.bridge = bridge
local alive = true
local status = ""

local toolbar = plugin:CreateToolbar("ProNesia CLI 2")
local button = toolbar:CreateButton("ProNesiaConnector", "Sambungan ke ProNesia CLI 2. Klik untuk menyambung ulang.", "", "ProNesia 2")
button.ClickableWhenViewportHidden = true

local function setStatus(text)
	if status == text then return end
	status = text
	print("[ProNesia CLI 2] " .. text)
end

local function dispatch(name, args)
	local extra = Extras[name]
	if extra then return extra(args or {}, StudioTools) end
	return StudioTools.dispatch(name, args)
end

button.Click:Connect(function()
	bridge.connected = false
	status = ""
end)

-- Output mode edit dikirim ke tab Logs aplikasi.
local buffer = {}
local logConnection = LogService.MessageOut:Connect(function(message, messageType)
	table.insert(buffer, { at = os.time(), type = messageType.Name, source = "edit", message = string.sub(message, 1, 8000) })
	if #buffer > 2000 then table.remove(buffer, 1) end
end)
task.spawn(function()
	while alive do
		if bridge.connected and #buffer > 0 then
			local batch = {}
			for index = 1, math.min(#buffer, 400) do batch[index] = buffer[index] end
			local ok = pcall(function() bridge:request("/logs/push", { entries = batch }) end)
			if ok then
				for _ = 1, #batch do table.remove(buffer, 1) end
			end
		end
		task.wait(0.5)
	end
end)

-- Sambung, lalu long-poll /sync. Gagal = coba lagi dengan jeda, tanpa mengganggu Studio.
task.spawn(function()
	local failures = 0
	while alive do
		if bridge.token == "" then
			setStatus("Token belum ada. Pasang ulang plugin dari ProNesia CLI 2 (Settings > Pasang plugin).")
			task.wait(10)
			continue
		end
		if not bridge.connected then
			local ok, err = pcall(function() bridge:connect(bridge.token, bridge.project) end)
			if ok then
				failures = 0
				button:SetActive(true)
				setStatus("Tersambung ke ProNesia CLI 2 (place " .. bridge.project .. ").")
			else
				failures += 1
				button:SetActive(false)
				if bridge.unauthorized then
					setStatus("Token tidak cocok. Pasang ulang plugin dari ProNesia CLI 2.")
				else
					setStatus("Menunggu ProNesia CLI 2 dibuka… (" .. tostring(err) .. ")")
				end
				task.wait(math.min(15, 2 + failures))
				continue
			end
		end
		local ok, result = pcall(function() return bridge:sync({ wait = 8000 }) end)
		if ok then
			bridge:handleCommands(result.commands, dispatch)
		else
			if not string.find(tostring(result), "slowing down", 1, true) then
				bridge.connected = false
				button:SetActive(false)
			end
			task.wait(2)
		end
	end
end)

plugin.Unloading:Connect(function()
	alive = false
	logConnection:Disconnect()
	bridge:disconnect()
end)
