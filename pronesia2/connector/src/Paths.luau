-- Path instance untuk tool ProNesia CLI 2: daftar nama dari service, misalnya {"Workspace", "Map", "Pohon"}.
-- Instance yang punya saudara bernama sama diberi nomor urut: "Pohon[2]" = Pohon kedua di antara anak bernama
-- "Pohon" (urutan GetChildren), supaya instance kembar tetap bisa dibaca dan diubah. Nama tanpa nomor tetap
-- berlaku kalau hanya ada satu yang cocok, jadi path lama tidak berubah. Nomor bisa bergeser kalau salah satu
-- kembaran dihapus, diganti nama atau dipindah, jadi path dibaca ulang setelah struktur berubah.
local Paths = {}

local MAX_SEGMENTS = 30
local SUGGEST = 12

-- Indeks nama anak per parent, dibuat sekali per putaran kerja: project_tree dan explorer_children menghitung path
-- untuk ratusan instance, dan GetChildren() pada folder besar mahal kalau dipanggil berulang. Indeks dikosongkan
-- begitu thread yang memakainya berhenti sejenak (task.defer), jadi perubahan di place selalu terbaca.
local index = {}
local clearing = false
-- Diganti di tes (Luau CLI tidak punya task).
function Paths.defer(fn) task.defer(fn) end
local function byName(parent)
	local found = index[parent]
	if found then return found end
	found = {}
	for _, child in ipairs(parent:GetChildren()) do
		local list = found[child.Name]
		if list then table.insert(list, child) else found[child.Name] = { child } end
	end
	index[parent] = found
	if not clearing then
		clearing = true
		Paths.defer(function()
			index = {}
			clearing = false
		end)
	end
	return found
end

-- Anak `parent` bernama `name`, dalam urutan GetChildren.
local function named(parent, name)
	return byName(parent)[name] or {}
end

-- Segmen untuk satu instance: namanya, ditambah [n] kalau ada saudara bernama sama.
function Paths.segment(instance)
	local parent = instance.Parent
	if not parent then return instance.Name end
	local same = named(parent, instance.Name)
	local position = table.find(same, instance)
	if not position then
		-- Instance ditambah sesudah indeks dibuat (perintah lain di putaran yang sama): baca ulang parent ini.
		index[parent] = nil
		same = named(parent, instance.Name)
		position = table.find(same, instance) or 1
	end
	if #same <= 1 then return instance.Name end
	return instance.Name .. "[" .. tostring(position) .. "]"
end

-- Path instance. `rootName(instance)` memberi nama service untuk anak langsung `game` (nil = pakai Name).
function Paths.of(instance, top, rootName)
	local segments = {}
	local cursor = instance
	while cursor and cursor ~= top do
		local root = if cursor.Parent == top then rootName(cursor) else nil
		table.insert(segments, 1, root or Paths.segment(cursor))
		cursor = cursor.Parent
	end
	return segments
end

-- Beberapa nama anak sebagai petunjuk di pesan galat.
local function childNames(parent)
	local names, seen = {}, {}
	for _, child in ipairs(parent:GetChildren()) do
		if not seen[child.Name] then
			seen[child.Name] = true
			table.insert(names, child.Name)
			if #names >= SUGGEST then break end
		end
	end
	table.sort(names, function(a, b) return string.lower(a) < string.lower(b) end)
	return names
end

-- Satu langkah: anak `cursor` untuk segmen `segment`.
local function step(cursor, segment, shown)
	local exact = named(cursor, segment)
	if #exact == 1 then return exact[1] end
	if #exact > 1 then
		error(string.format("Ambiguous path: %d children of %s are named %q. Use %s[1] … %s[%d] (numbered in child order; project_tree shows them).",
			#exact, shown, segment, segment, segment, #exact), 0)
	end
	local base, number = string.match(segment, "^(.-)%[(%d+)%]$")
	if base and base ~= "" then
		local same = named(cursor, base)
		local index = tonumber(number)
		if index and same[index] then return same[index] end
		if #same > 0 then
			error(string.format("Instance not found: %s has %d children named %q, so %s does not exist.", shown, #same, base, segment), 0)
		end
	end
	local names = childNames(cursor)
	local hint = if #names > 0 then " Children of " .. shown .. ": " .. table.concat(names, ", ") .. (if #cursor:GetChildren() > #names then ", …" else "") .. "." else " " .. shown .. " has no children."
	error("Instance not found: " .. segment .. " in " .. shown .. "." .. hint, 0)
end

-- Instance dari path. `service(name)` memberi service untuk segmen pertama (sudah divalidasi pemanggil).
function Paths.resolve(segments, service)
	assert(type(segments) == "table" and #segments > 0 and #segments <= MAX_SEGMENTS, "Invalid instance path")
	local cursor = service(segments[1])
	local shown = segments[1]
	for index = 2, #segments do
		local segment = tostring(segments[index])
		cursor = step(cursor, segment, shown)
		shown ..= "/" .. segment
	end
	return cursor
end

return Paths
