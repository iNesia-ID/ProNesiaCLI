-- Perintah tambahan khusus ProNesia CLI 2: tab Explorer di aplikasi (anak instance, pilih, buka script).
local RunService = game:GetService("RunService")

local Extras = {}
local roots = { "Workspace", "ReplicatedStorage", "ServerScriptService", "ServerStorage", "StarterGui", "StarterPack", "StarterPlayer", "Lighting", "SoundService", "Teams" }
local allowedRoots = {}
for _, name in ipairs(roots) do allowedRoots[name] = true end

local Paths = require(script.Parent.Paths)

local function resolve(segments)
	assert(type(segments) == "table" and #segments > 0 and #segments <= 30, "Invalid instance path")
	assert(allowedRoots[segments[1]], "Path must start with a service: " .. table.concat(roots, ", "))
	return Paths.resolve(segments, function(name) return game:GetService(name) end)
end

local function row(instance, path)
	return {
		name = instance.Name,
		className = instance.ClassName,
		childCount = #instance:GetChildren(),
		isScript = instance:IsA("LuaSourceContainer"),
		path = path,
	}
end

function Extras.explorer_children(args)
	local rows = {}
	if type(args.path) ~= "table" or #args.path == 0 then
		for _, name in ipairs(roots) do
			table.insert(rows, row(game:GetService(name), { name }))
		end
		return { children = rows }
	end
	local parent = resolve(args.path)
	local children = parent:GetChildren()
	-- Urut nama; kembaran tetap dalam urutan aslinya supaya Pohon[1] tampil sebelum Pohon[2].
	local order = {}
	for position, child in ipairs(children) do order[child] = position end
	table.sort(children, function(a, b)
		local left, right = string.lower(a.Name), string.lower(b.Name)
		if left ~= right then return left < right end
		return order[a] < order[b]
	end)
	local truncated = false
	for index, child in ipairs(children) do
		if index > 500 then truncated = true; break end
		local path = table.clone(args.path)
		table.insert(path, Paths.segment(child))
		table.insert(rows, row(child, path))
	end
	return { children = rows, truncated = truncated }
end

function Extras.select_path(args, tools)
	tools.selectPath(args.path)
	return { selected = true }
end

function Extras.open_script(args, tools)
	local instance = resolve(args.path)
	tools.openScriptAt(instance, tonumber(args.line))
	return { opened = true }
end

function Extras.studio_info()
	return { name = game.Name, placeId = game.PlaceId, running = RunService:IsRunning(), version = require(script.Parent.Version) }
end

-- Snapshot script dan "Batalkan jawaban ini": modul Snapshot dan AnswerUndo dari plugin v1, jadi catatannya sama
-- persis dan bisa dipakai bergantian dengan v1. Dimuat saat pertama dipakai.
local Snapshot, AnswerUndo = nil, nil
local function modules()
	Snapshot = Snapshot or require(script.Parent.Snapshot)
	AnswerUndo = AnswerUndo or require(script.Parent.AnswerUndo)
	return Snapshot, AnswerUndo
end
local trackers, trackerOrder = {}, {} -- run id -> pelacak jawaban yang sedang berjalan
local lives = {} -- id jawaban -> instance hidup (supaya pembatalan di sesi ini tepat sasaran)
local lastFingerprint = nil

function Extras.snapshot_save(args, tools)
	local Snap = modules()
	local rows = Snap.collect()
	assert(#rows > 0, "Belum ada script di place ini")
	local saved = Snap.save(tools.bridge, args.label, false, rows)
	lastFingerprint = Snap.fingerprint(rows)
	return { snapshot = saved }
end

-- Pulihkan snapshot sebagai satu langkah Undo Studio. Script yang dibuat sesudah snapshot dibiarkan.
function Extras.snapshot_restore(args, tools)
	local Snap = modules()
	local saved = Snap.download(tools.bridge, args.id)
	local changes, newer = Snap.plan(saved)
	local update, create, names = 0, 0, {}
	for _, change in ipairs(changes) do
		if change.kind == "update" then update += 1 else create += 1 end
		if #names < 40 then table.insert(names, { kind = change.kind, path = table.concat(change.item.path, "/") }) end
	end
	local newerNames = {}
	for index, instance in ipairs(newer) do
		if index > 20 then break end
		table.insert(newerNames, instance:GetFullName())
	end
	local result = { update = update, create = create, items = names, newer = newerNames, newerCount = #newer, label = saved.label }
	if args.preview or #changes == 0 then return result end
	Snap.apply(changes, saved.label or "snapshot")
	result.applied = true
	return result
end

-- Sebelum agen bekerja: catat isi semua script dan pantau instance baru. Mode langsung juga menyimpan snapshot
-- otomatis (dilewati kalau tidak ada yang berubah sejak snapshot terakhir).
function Extras.answer_start(args, tools)
	local Snap, Undo = modules()
	local tracker = Undo.start()
	local run = tostring(args.run)
	if trackers[run] then trackers[run]:stop() end
	trackers[run] = tracker
	table.insert(trackerOrder, run)
	while #trackerOrder > 4 do
		local old = table.remove(trackerOrder, 1)
		if trackers[old] then trackers[old]:stop(); trackers[old] = nil end
	end
	local result = { tracking = true }
	if args.autoSnapshot and #tracker.rows > 0 then
		local fingerprint = Snap.fingerprint(tracker.rows)
		if fingerprint ~= lastFingerprint then
			local ok, saved = pcall(Snap.save, tools.bridge, args.label, true, tracker.rows)
			if ok then
				lastFingerprint = fingerprint
				result.snapshot = saved
			else
				result.snapshotError = tostring(saved)
			end
		end
	end
	return result
end

function Extras.answer_finish(args, tools)
	local _, Undo = modules()
	local run = tostring(args.run)
	local tracker = trackers[run]
	if not tracker then return { none = true } end
	trackers[run] = nil
	local index = table.find(trackerOrder, run)
	if index then table.remove(trackerOrder, index) end
	local record, live = tracker:finish()
	if not record then return { none = true } end
	local answer = Undo.upload(tools.bridge, record, args.chat, run, args.label)
	lives[answer.id] = live
	return { id = answer.id, summary = Undo.describe(record) }
end

function Extras.answer_undo(args, tools)
	local _, Undo = modules()
	local record = Undo.download(tools.bridge, args.id)
	if record.undone then return { already = true } end
	local steps, conflicts, skipped = Undo.plan(record, lives[args.id])
	local result = { steps = #steps, conflicts = conflicts, skipped = skipped }
	if args.preview or #steps == 0 then return result end
	result.counts = Undo.apply(steps, record.label)
	result.applied = true
	lives[args.id] = nil
	return result
end

return Extras
