-- Audit keamanan dan performa ProNesia CLI 2: dijalankan lewat execute_luau (tanpa langkah Undo), hanya membaca.
-- Memeriksa setiap script dengan pola yang sering menjadi lubang keamanan, kehilangan data atau lag, lalu
-- mengembalikan temuan per script dan baris. Isi script tidak dikirim. Semua temuan adalah hal yang perlu dicek,
-- bukan vonis: pola teks tidak tahu maksud kode.
local HttpService = game:GetService("HttpService")
local ScriptEditorService = game:GetService("ScriptEditorService")
local ROOTS = { "Workspace", "ReplicatedFirst", "ReplicatedStorage", "ServerScriptService", "ServerStorage", "StarterGui", "StarterPack", "StarterPlayer", "Lighting", "SoundService", "Teams" }
local MAX_SCRIPTS = 1500
local MAX_FINDINGS = 300

local function pathOf(instance)
	local parts = {}
	local cursor = instance
	while cursor and cursor ~= game do
		table.insert(parts, 1, if cursor.Parent == game then cursor.ClassName else cursor.Name)
		cursor = cursor.Parent
	end
	return parts
end

local function sourceOf(instance)
	local ok, text = pcall(function() return ScriptEditorService:GetEditorSource(instance) end)
	if ok and type(text) == "string" then return text end
	local okSource, raw = pcall(function() return instance.Source end)
	return if okSource and type(raw) == "string" then raw else ""
end

local function isClient(instance)
	if instance:IsA("LocalScript") then return true end
	local ok, context = pcall(function() return instance.RunContext end)
	return ok and context == Enum.RunContext.Client
end

local findings, truncated, scanned = {}, false, 0
local function add(instance, line, severity, rule, message)
	if #findings >= MAX_FINDINGS then truncated = true return end
	table.insert(findings, { path = pathOf(instance), class = instance.ClassName, line = line, severity = severity, rule = rule, message = message })
end

local function check(instance)
	local text = sourceOf(instance)
	local lines = string.split(text, "\n")
	-- Baris tanpa komentar (kasar: buang "--" sampai akhir baris dan blok --[[ ]]).
	local code, inBlock = {}, false
	for index, raw in ipairs(lines) do
		local line = raw
		if inBlock then
			local close = string.find(line, "%]=*%]")
			if close then line = string.sub(line, close + 1); inBlock = false else line = "" end
		end
		local blockStart = string.find(line, "%-%-%[=*%[")
		if blockStart then
			local rest = string.sub(line, blockStart)
			if not string.find(rest, "%]=*%]", 4) then inBlock = true end
			line = string.sub(line, 1, blockStart - 1)
		end
		local comment = string.find(line, "%-%-")
		if comment then line = string.sub(line, 1, comment - 1) end
		code[index] = line
	end
	local all = table.concat(code, "\n")
	local client = isClient(instance)
	local module = instance:IsA("ModuleScript")
	local handlesRemote = string.find(all, "OnServerEvent") or string.find(all, "OnServerInvoke")
	local validates = string.find(all, "typeof%(") or string.find(all, "type%(") or string.find(all, "tonumber%(") or string.find(all, "math%.clamp")
		or string.find(all, "assert%(") or string.find(all, ":IsA%(") or string.find(all, "table%.find%(")
	local usesDataStore = string.find(all, "GetDataStore") or string.find(all, "GetOrderedDataStore")
	local savesData = string.find(all, ":SetAsync%(") or string.find(all, ":UpdateAsync%(")
	local hasDebounce = false
	for _, word in ipairs({ "debounce", "Debounce", "cooldown", "Cooldown", "os.clock", "tick()", "lastTouch", "touched%[", "busy" }) do
		if string.find(all, word) then hasDebounce = true break end
	end
	local heartbeatUntil = 0
	for index, line in ipairs(code) do
		-- Keamanan
		if string.find(line, "require%s*%(%s*%d+%s*%)") then
			add(instance, index, "high", "remote-require", "require(<asset id>) loads code from the Roblox library at run time: a common backdoor in free models. Remove it unless you know the module.")
		end
		if string.find(line, "loadstring%s*%(") and not client then
			add(instance, index, "high", "loadstring", "loadstring runs code built at run time: dangerous on the server (and usually a backdoor in free models).")
		end
		if string.find(line, "getfenv%s*%(") or string.find(line, "setfenv%s*%(") then
			add(instance, index, "medium", "fenv", "getfenv/setfenv is deprecated, disables optimizations and is common in obfuscated backdoors.")
		end
		if string.find(line, "InsertService") and string.find(line, "LoadAsset") then
			add(instance, index, "medium", "load-asset", "InsertService:LoadAsset loads models at run time: check where the id comes from.")
		end
		if string.find(line, "\\%d%d%d\\%d%d%d\\%d%d%d") or string.find(line, "\\x%x%x\\x%x%x\\x%x%x") then
			add(instance, index, "high", "obfuscated", "Escaped byte strings like this are typical of hidden (obfuscated) code: inspect it.")
		end
		if client and string.find(line, "leaderstats") and (string.find(line, "%.Value%s*=") or string.find(line, "%.Value%s*[%+%-]=")) then
			add(instance, index, "high", "client-currency", "A client script changes leaderstats: other players and the server never see it, and exploiters can set any value. Change it on the server.")
		end
		if client and string.find(line, ":FireServer%s*%(") then
			local lower = string.lower(line)
			for _, word in ipairs({ "price", "cost", "amount", "damage", "reward", "coins", "cash", "money", "gems" }) do
				if string.find(lower, word) then
					add(instance, index, "high", "client-sends-value", "The client sends a " .. word .. " to the server: the server must decide that value itself (from its own tables), never trust it.")
					break
				end
			end
		end
		-- Data
		if usesDataStore and not client then
			local api = string.match(line, ":(GetAsync)%s*%(") or string.match(line, ":(SetAsync)%s*%(") or string.match(line, ":(UpdateAsync)%s*%(") or string.match(line, ":(RemoveAsync)%s*%(")
			if api then
				local guarded = string.find(line, "pcall")
				for back = 1, 3 do
					if code[index - back] and string.find(code[index - back], "pcall") then guarded = true end
				end
				if not guarded then
					add(instance, index, "medium", "datastore-pcall", api .. " is not inside pcall: a DataStore error stops the script and the data is lost. Wrap it in pcall and retry.")
				end
			end
		end
		-- Performa
		if string.find(line, "Heartbeat:Connect") or string.find(line, "RenderStepped:Connect") or string.find(line, "Stepped:Connect") or string.find(line, "BindToRenderStep") then
			heartbeatUntil = index + 15
		elseif index <= heartbeatUntil then
			if string.find(line, ":GetDescendants%(") or string.find(line, ":GetChildren%(") or string.find(line, "Instance%.new%(") then
				add(instance, index, "medium", "per-frame-work", "Searching or creating instances every frame (inside a Heartbeat/RenderStepped handler) causes lag: do it once and cache the result.")
				heartbeatUntil = 0
			end
		end
		if string.find(line, "^%s*while%s+wait%s*%(") or string.find(line, "^%s*while%s+true%s+do%s*$") and code[index + 1] and string.find(code[index + 1], "^%s*wait%s*%(%s*%)") then
			add(instance, index, "low", "busy-loop", "A loop that waits with wait() runs about every frame forever: use events, or task.wait(seconds) with a real interval.")
		end
		if string.find(line, "%.Touched:Connect") and not hasDebounce then
			add(instance, index, "low", "touched-debounce", "Touched fires many times per touch: add a debounce (per player) so the handler does not run again and again.")
		end
	end
	if handlesRemote and not validates and not client and not module then
		add(instance, 1, "high", "remote-validation", "This script handles RemoteEvents/RemoteFunctions but never checks the arguments (typeof, tonumber, math.clamp, IsA…): exploiters can send anything. Validate every argument on the server.")
	end
	if savesData and not string.find(all, "BindToClose") and not client then
		add(instance, 1, "medium", "datastore-bindtoclose", "Saves to a DataStore but has no game:BindToClose: data of the last players can be lost when the server shuts down.")
	end
end

for _, rootName in ipairs(ROOTS) do
	local ok, root = pcall(function() return game:GetService(rootName) end)
	if ok and root then
		for _, instance in ipairs(root:GetDescendants()) do
			if instance:IsA("LuaSourceContainer") and not instance:FindFirstAncestor("ProNesiaCLI") then
				scanned += 1
				if scanned > MAX_SCRIPTS then truncated = true break end
				if scanned % 100 == 0 then task.wait() end
				local okCheck = pcall(check, instance)
				if not okCheck then add(instance, 1, "low", "unreadable", "This script could not be read.") end
			end
		end
	end
	if truncated and scanned > MAX_SCRIPTS then break end
end

return HttpService:JSONEncode({ findings = findings, scanned = math.min(scanned, MAX_SCRIPTS), truncated = truncated })
