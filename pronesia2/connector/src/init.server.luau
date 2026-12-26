-- ProNesia Connector: plugin penghubung tanpa panel untuk ProNesia CLI 2 (aplikasi di luar Roblox Studio).
-- Plugin ini hanya menjalankan perintah Studio dari aplikasi (baca/ubah script, bangun, animasi) dan mengirim Output.
-- Jangan pernah memasukkan Script ini ke experience yang dipublikasikan.
--
-- Dibuat seringan mungkin karena versi pertama dilaporkan membuat Studio tertutup sendiri saat aktif bersama
-- plugin ProNesiaCLI v1: tanpa tombol toolbar, menunggu Studio selesai memuat, modul berat dimuat saat dipakai,
-- Output baru dipantau setelah tersambung, dan tidak menulis ke place saat Studio dibuka.
assert(plugin, "Install ProNesia Connector as a local Studio plugin")
local RunService = game:GetService("RunService")
-- Saat Play, Studio menjalankan salinan plugin di DataModel server dan client: salinan itu hanya meneruskan Output.
if not RunService:IsEdit() then
	require(script.LogForwarder).start(plugin)
	return
end

local alive = true
local logConnection = nil
local nameConnections = {}
local bridge = nil
local hosted = nil
-- Diganti di bawah: apakah salinan plugin ini masih pemilik sesi di jendela Studio ini.
local stillOwner = function() return true end
plugin.Unloading:Connect(function()
	alive = false
	-- Plugin hosted yang sedang terbuka dibersihkan (panel, koneksi) seperti di v1.
	if hosted then pcall(function() hosted:destroy() end) end
	if logConnection then logConnection:Disconnect() end
	for _, connection in nameConnections do connection:Disconnect() end
	-- Jangan menahan Studio saat plugin dimuat ulang atau Studio ditutup.
	-- Salinan yang sudah digantikan salinan baru tidak melepas sesi yang kini dipakai salinan baru.
	if bridge and bridge.connected and stillOwner() then task.spawn(function() pcall(function() bridge:disconnect() end) end) end
end)

-- Biarkan Studio selesai memuat jendela dan plugin lain dulu.
task.wait(5)
if not alive then return end

local LogService = game:GetService("LogService")
local Bridge = require(script.Bridge)
bridge = Bridge.new(plugin)
-- Sidik plugin ini (ditanam pronesia2 install di modul Config), dikirim ke aplikasi saat menyambung supaya
-- aplikasi tahu apakah Studio sudah memakai plugin terbaru.
local build = ""
pcall(function()
	local config = script:FindFirstChild("Config")
	local values = if config then require(config) else nil
	if type(values) == "table" and type(values.build) == "string" then build = values.build end
end)
-- Nama place seperti di tab Studio (game.Name: nama place yang dipublikasikan, nama berkas lokal, atau nama
-- templat). Saat Studio baru memuat, nama itu bisa masih kosong atau "Game", jadi dikirim ulang begitu berubah.
local function placeLabel()
	local ok, name = pcall(function() return game.Name end)
	name = if ok and type(name) == "string" then string.gsub(name, "%.rbxlx?$", "") else ""
	if name == "" or name == "Game" then
		return if game.PlaceId ~= 0 then "Place " .. tostring(game.PlaceId) else "Place belum disimpan"
	end
	return name
end
local baseRequest = bridge.request
function bridge:request(endpoint, body)
	body = body or {}
	if endpoint == "/connect" then
		body.connector = build
		body.label = placeLabel()
		body.placeId = game.PlaceId
		body.gameId = game.GameId
	end
	return baseRequest(self, endpoint, body)
end

-- Satu sesi per jendela Studio: kalau plugin dimuat ulang (misalnya setelah dipasang ulang) di jendela yang sama,
-- pakai lagi sesi yang sama supaya aplikasi langsung menerimanya, tanpa menunggu sesi lama dilepas.
-- Salinan terbaru menjadi pemilik; salinan lama yang masih berjalan berhenti sendiri.
local HttpService = game:GetService("HttpService")
local instanceId = HttpService:GenerateGUID(false)
local holder = nil
pcall(function()
	local core = game:GetService("CoreGui")
	holder = core:FindFirstChild("ProNesiaConnectorSession")
	if holder and holder:IsA("StringValue") and string.match(holder.Value, "^[%w%-]+$") then
		bridge.session = holder.Value
	else
		holder = Instance.new("StringValue")
		holder.Name = "ProNesiaConnectorSession"
		holder.Archivable = false
		holder.Value = bridge.session
		holder.Parent = core
	end
	holder:SetAttribute("Owner", instanceId)
end)
stillOwner = function()
	if not holder then return true end
	local ok, owner = pcall(function() return holder:GetAttribute("Owner") end)
	return not ok or owner == nil or owner == instanceId
end
local status = ""
local tools = nil

local function setStatus(text)
	if status == text then return end
	status = text
	print("[ProNesia CLI 2] " .. text)
end

local function dispatch(name, args)
	if not tools then
		local StudioTools = require(script.StudioTools)
		StudioTools.bridge = bridge
		-- Editor animasi ada di plugin terpisah (ProNesia Animator), dipanggil lewat BindableFunction di CoreGui.
		local function animatorHost()
			local host = game:GetService("CoreGui"):FindFirstChild("ProNesiaAnimatorHost")
			if host and host:IsA("BindableFunction") then return host end
			return nil
		end
		StudioTools.onAnimation = function(rig, sequence)
			local host = animatorHost()
			if not host then return end
			local ok, err = pcall(function() return host:Invoke("import", rig, sequence) end)
			if not ok then warn("[ProNesia CLI 2] Animasi tersimpan, tetapi gagal dibuka di editor animasi: " .. tostring(err)) end
		end
		StudioTools.onNesiaCommand = function(args)
			local host = animatorHost()
			assert(host, "ProNesia Animator is not installed or not loaded. Install it from ProNesia CLI 2 (Settings > Animator), then reopen the place.")
			return host:Invoke(args.operation, args.action, args.data)
		end
		-- Pustaka plugin hosted (nesia-plugin-v1) dari v1: disimpan di pengaturan plugin Studio, dibuka dari aplikasi.
		hosted = require(script.HostedPlugins).new(plugin)
		StudioTools.hostedPlugins = hosted
		tools = { studio = StudioTools, extras = require(script.Extras) }
	end
	local extra = tools.extras[name]
	if extra then return extra(args or {}, tools.studio) end
	return tools.studio.dispatch(name, args)
end

-- Output mode edit dikirim ke tab Output aplikasi, mulai setelah tersambung pertama kali.
local buffer = {}
local function watchOutput()
	if logConnection then return end
	logConnection = LogService.MessageOut:Connect(function(message, messageType)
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
			task.wait(1)
		end
	end)
end

local conflictSince = nil

-- Sambung, lalu long-poll /sync. Gagal = coba lagi dengan jeda, tanpa mengganggu Studio.
-- Alasan gagal ditulis di Output (sekali tiap alasan berubah) supaya terlihat kenapa belum tersambung.
local function connectFailure(err, failures)
	local message = tostring(err)
	if bridge.unauthorized then
		setStatus("Token tidak cocok. Pasang ulang plugin dari ProNesia CLI 2 (Pengaturan).")
		return 10
	end
	if string.find(message, "another Studio window", 1, true) then
		-- Biasanya jendela Studio lama untuk place ini baru saja ditutup: aplikasi melepasnya dalam beberapa detik.
		-- Kalau tetap ditolak lebih dari semenit, Studio lain memang sedang membuka place dengan kunci yang sama.
		-- Untuk map yang belum dipublikasikan itu berarti berkas ini salinan (Save As) dari map yang sedang
		-- terbuka: beri salinan ini place sendiri, supaya chat, nama dan terminal kedua map tidak tercampur.
		conflictSince = conflictSince or os.clock()
		if game.PlaceId == 0 and os.clock() - conflictSince > 60 then
			local id = "local_" .. string.sub(string.gsub(HttpService:GenerateGUID(false), "-", ""), 1, 20)
			pcall(function() workspace:SetAttribute("ProNesiaProject", id) end)
			local keys = plugin:GetSetting("ProNesiaProjectKeys") or {}
			keys[id] = id
			pcall(function() plugin:SetSetting("ProNesiaProjectKeys", keys) end)
			bridge.placeKey = id
			bridge.project = id
			conflictSince = nil
			setStatus("Map ini salinan map lain yang sedang terbuka, jadi ProNesia memberinya place sendiri.")
			return 1
		end
		setStatus("Place ini masih tercatat di jendela Studio lain. Mencoba lagi sebentar lagi…")
		return 3
	end
	conflictSince = nil
	if string.find(message, "is not running", 1, true) then
		setStatus("Menunggu ProNesia CLI 2 dibuka.")
	elseif Bridge.isBlockedAddress(message) then
		setStatus("Studio menolak alamat localhost:38475. " .. string.sub(message, 1, 200))
	else
		setStatus("Belum tersambung: " .. string.sub(message, 1, 200))
	end
	return math.min(10, 2 + failures)
end

-- Satu putaran: sambung kalau perlu, lalu satu long-poll. Mengembalikan jeda sebelum putaran berikutnya.
local failures = 0
local function step()
	if bridge.token == "" then
		setStatus("Token belum ada. Pasang ulang plugin dari ProNesia CLI 2 (Pengaturan).")
		return 30
	end
	if not bridge.connected then
		local ok, err = pcall(function() bridge:connect(bridge.token, bridge.project) end)
		if not ok then
			failures += 1
			return connectFailure(err, failures)
		end
		failures = 0
		conflictSince = nil
		setStatus("Tersambung ke ProNesia CLI 2 (place " .. placeLabel() .. ").")
		watchOutput()
	end
	local ok, result = pcall(function() return bridge:sync({ wait = 8000 }) end)
	if ok then
		-- Salinan lama yang sudah digantikan tidak menjalankan perintah: aplikasi mengirim ulang ke salinan baru.
		if stillOwner() and type(result) == "table" then bridge:handleCommands(result.commands, dispatch) end
		return 0
	end
	if string.find(tostring(result), "slowing down", 1, true) then return 2 end
	bridge.connected = false
	setStatus("Sambungan ke ProNesia CLI 2 terputus. Menyambung lagi…")
	return 1
end

-- Nama place berubah (place disimpan dengan nama baru, dipublikasikan, atau Studio selesai memuat): kirim nama
-- baru ke aplikasi supaya tab dan daftar place selalu sama dengan tab Studio.
local labelQueued = false
local function queueLabel()
	if labelQueued then return end
	labelQueued = true
	task.delay(1, function()
		labelQueued = false
		if alive and bridge.connected and stillOwner() then pcall(function() bridge:reconnect() end) end
	end)
end
pcall(function()
	table.insert(nameConnections, game:GetPropertyChangedSignal("Name"):Connect(queueLabel))
	table.insert(nameConnections, game:GetPropertyChangedSignal("PlaceId"):Connect(queueLabel))
end)

-- Plugin terus mencari aplikasi selama Studio terbuka: aplikasi dibuka belakangan, ditutup lalu dibuka lagi,
-- atau sambungan putus, semuanya tersambung lagi sendiri tanpa membuka ulang Studio. Galat tak terduga di satu
-- putaran tidak menghentikan pencarian.
task.spawn(function()
	while alive do
		if not stillOwner() then
			-- Plugin dimuat ulang di jendela ini: salinan baru yang menyambung.
			alive = false
			break
		end
		local ok, delay = pcall(step)
		if not ok then
			setStatus("Galat di plugin penghubung, mencoba lagi: " .. string.sub(tostring(delay), 1, 200))
			bridge.connected = false
			delay = 5
		end
		if delay and delay > 0 then task.wait(delay) end
	end
end)
