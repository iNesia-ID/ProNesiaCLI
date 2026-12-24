-- Peta proyek ProNesia CLI 2: dijalankan lewat execute_luau (tanpa langkah Undo), hanya membaca.
-- Mengumpulkan fakta ringkas setiap script (path, jenis, jumlah baris, require, fungsi yang diekspor, API remote yang
-- dipakai, remote yang disebut, komentar pertama) dan semua RemoteEvent/RemoteFunction/Bindable. Isi script tidak
-- dikirim, jadi hasilnya kecil walau place-nya besar.
local HttpService = game:GetService("HttpService")
local ScriptEditorService = game:GetService("ScriptEditorService")
local ROOTS = { "Workspace", "ReplicatedFirst", "ReplicatedStorage", "ServerScriptService", "ServerStorage", "StarterGui", "StarterPack", "StarterPlayer", "Lighting", "SoundService", "Teams" }
local REMOTE_CLASSES = { RemoteEvent = true, UnreliableRemoteEvent = true, RemoteFunction = true, BindableEvent = true, BindableFunction = true }
local REMOTE_API = { "FireServer", "OnServerEvent", "FireClient", "FireAllClients", "OnClientEvent", "InvokeServer", "OnServerInvoke", "InvokeClient", "OnClientInvoke", "Fire", "Event", "Invoke", "OnInvoke" }
local MAX_SCRIPTS = 1500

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

-- Buang komentar dan isi string (kecuali argumen string yang dipakai untuk nama), cukup untuk mencari pola.
local function codeOf(text)
	local code = string.gsub(text, "%-%-%[(=*)%[.-%]%1%]", "")
	code = string.gsub(code, "%-%-[^\n]*", "")
	return code
end

local scripts, remotes, truncated = {}, {}, false
for _, rootName in ipairs(ROOTS) do
	local ok, root = pcall(function() return game:GetService(rootName) end)
	if ok and root then
		for _, instance in ipairs(root:GetDescendants()) do
			if instance:IsA("LuaSourceContainer") then
				if not instance:FindFirstAncestor("ProNesiaCLI") then
					if #scripts >= MAX_SCRIPTS then truncated = true break end
					table.insert(scripts, instance)
				end
			elseif REMOTE_CLASSES[instance.ClassName] then
				table.insert(remotes, instance)
			end
		end
	end
	if truncated then break end
end

local remoteNames = {}
for _, remote in ipairs(remotes) do remoteNames[remote.Name] = true end

local rows = {}
for index, instance in ipairs(scripts) do
	if index % 100 == 0 then task.wait() end
	local text = sourceOf(instance)
	local code = codeOf(text)
	local row = { path = pathOf(instance), class = instance.ClassName, lines = select(2, string.gsub(text, "\n", "")) + 1, requires = {}, exports = {}, remoteApi = {}, mentions = {} }
	if instance:IsA("BaseScript") then
		row.disabled = not instance.Enabled
		local okContext, context = pcall(function() return instance.RunContext.Name end)
		if okContext then row.runContext = context end
	end
	for expr in string.gmatch(code, "require%s*(%b())") do
		if #row.requires >= 40 then break end
		table.insert(row.requires, string.sub(expr, 2, -2))
	end
	local seen = {}
	local function export(name)
		if not seen[name] and #row.exports < 40 then seen[name] = true; table.insert(row.exports, name) end
	end
	local padded = "\n" .. code
	for name in string.gmatch(padded, "\nfunction%s+[%w_]+[%.:]([%w_]+)%s*%(") do export(name) end
	for name in string.gmatch(padded, "\n[%w_]+%.([%w_]+)%s*=%s*function") do export(name) end
	for _, api in ipairs(REMOTE_API) do
		if string.find(code, "[%.:]" .. api .. "[^%w_]") then table.insert(row.remoteApi, api) end
	end
	for name in pairs(remoteNames) do
		if #row.mentions >= 40 then break end
		local quoted = string.find(text, "\"" .. name .. "\"", 1, true) or string.find(text, "'" .. name .. "'", 1, true)
		local dotted = string.find(code, "%." .. string.gsub(name, "%W", "%%%0") .. "[^%w_]")
		if quoted or dotted then table.insert(row.mentions, name) end
	end
	table.sort(row.mentions)
	local first = string.match(text, "^%s*%-%-%s*([^\n]+)")
	if first then row.top = string.sub(first, 1, 160) end
	table.insert(rows, row)
end

local remoteRows = {}
for _, remote in ipairs(remotes) do
	table.insert(remoteRows, { path = pathOf(remote), class = remote.ClassName, name = remote.Name })
end

return HttpService:JSONEncode({ scripts = rows, remotes = remoteRows, truncated = truncated })
