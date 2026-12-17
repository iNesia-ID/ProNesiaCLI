-- ProNesia Animator: editor animasi Nesia dari ProNesiaCLI v1 sebagai plugin terpisah untuk ProNesia CLI 2.
-- Mesin editor (AnimatorEngine) dimuat hanya saat editor dibuka, supaya plugin penghubung tetap ringan.
-- Plugin penghubung (ProNesiaConnector) memanggilnya lewat BindableFunction "ProNesiaAnimatorHost" di CoreGui:
-- anim_build membuka animasi buatan AI di editor, dan anim_nesia memakai editor (status, open, action).
-- Jangan pernah memasukkan Script ini ke experience yang dipublikasikan.
assert(plugin, "Install ProNesia Animator as a local Studio plugin")
if not game:GetService("RunService"):IsEdit() then return end

local CoreGui = game:GetService("CoreGui")
local Native = require(script.AnimatorNative)
local native = Native.new(plugin, script:FindFirstChild("AnimatorEngine"))
local alive = true
local host = nil

local function openWindow(name)
	native:open(name or "NesiaAnimator")
	return native:status()
end

-- Impor menunggu editor terbuka dan modal tertutup, sama seperti tab Animate di v1.
local function importSequence(rig, sequence)
	openWindow("NesiaAnimator")
	local deadline = os.clock() + 60
	while alive and os.clock() < deadline do
		local window = native.loaded and native.engine.Windows.NesiaAnimator
		if window and window.Visible and not window.ChildModal then
			local result = native:importSequence(rig, sequence)
			print("[ProNesia Animator] " .. sequence.Name .. " dibuka di editor.")
			return result
		end
		task.wait(0.25)
	end
	error("Editor animasi belum siap: tutup dialog yang terbuka di editor, lalu coba lagi", 0)
end

local function invoke(operation, action, data)
	if operation == "status" then
		local status = native:status()
		status.host = "ProNesia Animator"
		return status
	elseif operation == "open" then
		return openWindow(if type(data) == "table" then data.window else nil)
	elseif operation == "action" then
		return native:action(action, data)
	elseif operation == "import" then
		return importSequence(action, data)
	end
	error("Unknown native Nesia operation", 0)
end

local function publish()
	local old = CoreGui:FindFirstChild("ProNesiaAnimatorHost")
	if old then old:Destroy() end
	host = Instance.new("BindableFunction")
	host.Name = "ProNesiaAnimatorHost"
	host.Archivable = false
	host.OnInvoke = invoke
	host.Parent = CoreGui
end

plugin.Unloading:Connect(function()
	alive = false
	if host then host:Destroy() end
	native:destroy()
end)

-- Tombol toolbar seperti tab Animate di v1: editor, Masukkan Karakter, Weld Cepat.
local toolbar = plugin:CreateToolbar("ProNesia Animator")
local buttons = {
	{ "NesiaAnimator", "Animasi", "Buka editor animasi Nesia" },
	{ "CharacterInserter", "Masukkan Karakter", "Masukkan rig karakter ke Workspace" },
	{ "Welder", "Weld Cepat", "Weld part dengan cepat" },
}
for _, info in ipairs(buttons) do
	local button = toolbar:CreateButton("ProNesiaAnimator_" .. info[1], info[3], "", info[2])
	button.ClickableWhenViewportHidden = true
	button.Click:Connect(function()
		button:SetActive(false)
		local ok, err = pcall(openWindow, info[1])
		if not ok then warn("[ProNesia Animator] " .. tostring(err)) end
	end)
end

publish()
