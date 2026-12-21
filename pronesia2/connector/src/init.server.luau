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
local bridge = nil
local hosted = nil
plugin.Unloading:Connect(function()
	alive = false
	-- Plugin hosted yang sedang terbuka dibersihkan (panel, koneksi) seperti di v1.
	if hosted then pcall(function() hosted:destroy() end) end
	if logConnection then logConnection:Disconnect() end
	-- Jangan menahan Studio saat plugin dimuat ulang atau Studio ditutup.
	if bridge and bridge.connected then task.spawn(function() pcall(function() bridge:disconnect() end) end) end
end)

-- Biarkan Studio selesai memuat jendela dan plugin lain dulu.
task.wait(5)
if not alive then return end

local LogService = game:GetService("LogService")
local Bridge = require(script.Bridge)
bridge = Bridge.new(plugin)
-- Satu sesi per jendela Studio: kalau plugin dimuat ulang (misalnya setelah dipasang ulang) di jendela yang sama,
-- pakai lagi sesi yang sama supaya aplikasi langsung menerimanya, tanpa menunggu sesi lama dilepas.
pcall(function()
	local core = game:GetService("CoreGui")
	local holder = core:FindFirstChild("ProNesiaConnectorSession")
	if holder and holder:IsA("StringValue") and string.match(holder.Value, "^[%w%-]+$") then
		bridge.session = holder.Value
	else
		holder = Instance.new("StringValue")
		holder.Name = "ProNesiaConnectorSession"
		holder.Archivable = false
		holder.Value = bridge.session
		holder.Parent = core
	end
end)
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

-- Sambung, lalu long-poll /sync. Gagal = coba lagi dengan jeda, tanpa mengganggu Studio.
-- Alasan gagal ditulis di Output (sekali tiap alasan berubah) supaya terlihat kenapa belum tersambung.
local function connectFailure(err, failures)
	local message = tostring(err)
	if bridge.unauthorized then
		setStatus("Token tidak cocok. Pasang ulang plugin dari ProNesia CLI 2 (Pengaturan).")
		return 10
	end
	if string.find(message, "another Studio window", 1, true) then
		-- Jendela Studio lama untuk place ini baru saja ditutup: aplikasi melepasnya dalam beberapa detik.
		setStatus("Place ini masih tercatat di jendela Studio lain. Mencoba lagi sebentar lagi…")
		return 3
	end
	if string.find(message, "is not running", 1, true) then
		setStatus("Menunggu ProNesia CLI 2 dibuka.")
	elseif Bridge.isBlockedAddress(message) then
		setStatus("Studio menolak alamat localhost:38475. " .. string.sub(message, 1, 200))
	else
		setStatus("Belum tersambung: " .. string.sub(message, 1, 200))
	end
	return math.min(10, 2 + failures)
end

task.spawn(function()
	local failures = 0
	while alive do
		if bridge.token == "" then
			setStatus("Token belum ada. Pasang ulang plugin dari ProNesia CLI 2 (Pengaturan).")
			task.wait(30)
			continue
		end
		if not bridge.connected then
			local ok, err = pcall(function() bridge:connect(bridge.token, bridge.project) end)
			if ok then
				failures = 0
				setStatus("Tersambung ke ProNesia CLI 2 (place " .. bridge.project .. ").")
				watchOutput()
			else
				failures += 1
				task.wait(connectFailure(err, failures))
				continue
			end
		end
		local ok, result = pcall(function() return bridge:sync({ wait = 8000 }) end)
		if ok then
			bridge:handleCommands(result.commands, dispatch)
		else
			if not string.find(tostring(result), "slowing down", 1, true) then
				bridge.connected = false
				setStatus("Sambungan ke ProNesia CLI 2 terputus. Menyambung lagi…")
				task.wait(1)
			else
				task.wait(2)
			end
		end
	end
end)
