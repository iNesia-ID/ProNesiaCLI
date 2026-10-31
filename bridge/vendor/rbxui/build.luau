-- Generado por RbxUI (studio/rbxbuild.mjs) a partir de JSON rbxui. No editar: regenerar.
-- return function(opts) -> crea los ScreenGui en StarterGui (los anteriores con el mismo nombre van a ServerStorage.RbxUI_Backup)
local HttpService = game:GetService("HttpService")
local DOC = HttpService:JSONDecode([==[__DOC__]==])
local FORCED = HttpService:JSONDecode([==[__FORCED__]==])
local FONT_BASE = "rbxasset://fonts/families/"

return function(opts)
	opts = opts or {}
	local parentGui = opts.parent or game:GetService("StarterGui")
	local warns, count = {}, 0
	local function warnf(...) table.insert(warns, string.format(...)) end

	local function colorSeq(v)
		if type(v) == "string" then return ColorSequence.new(Color3.fromHex(v)) end
		local kp = {}
		for _, k in v do table.insert(kp, ColorSequenceKeypoint.new(k[1], Color3.fromHex(k[2]))) end
		return ColorSequence.new(kp)
	end
	local function numSeq(v)
		if type(v) == "number" then return NumberSequence.new(v) end
		local kp = {}
		for _, k in v do table.insert(kp, NumberSequenceKeypoint.new(k[1], k[2], k[3] or 0)) end
		return NumberSequence.new(kp)
	end
	local function conv(cur, v)
		local t = typeof(cur)
		if t == "Color3" then return Color3.fromHex(v)
		elseif t == "UDim2" then return UDim2.new(v[1], v[2], v[3], v[4])
		elseif t == "UDim" then return UDim.new(v[1], v[2])
		elseif t == "Vector2" then return Vector2.new(v[1], v[2])
		elseif t == "Vector3" then return Vector3.new(v[1], v[2], v[3])
		elseif t == "Rect" then return Rect.new(v[1], v[2], v[3], v[4])
		elseif t == "NumberRange" then return type(v) == "number" and NumberRange.new(v) or NumberRange.new(v[1], v[2])
		elseif t == "ColorSequence" then return colorSeq(v)
		elseif t == "NumberSequence" then return numSeq(v)
		elseif t == "EnumItem" then
			local ok, e = pcall(function() return cur.EnumType[v] end)
			if ok and e then return e end
			return Enum[tostring(cur.EnumType)][v]
		elseif t == "Font" then
			local fam = tostring(v.family or "SourceSansPro")
			if not fam:find("rbxasset") then fam = FONT_BASE .. fam .. ".json" end
			local WEIGHT_ALIAS = { Black = "Heavy", Normal = "Regular", Book = "Regular", DemiBold = "SemiBold", UltraBold = "ExtraBold", Hairline = "Thin", UltraLight = "ExtraLight" }
			local weight = WEIGHT_ALIAS[v.weight] or v.weight or "Regular"
			local okW, w = pcall(function() return Enum.FontWeight[weight] end)
			local okS, st = pcall(function() return Enum.FontStyle[v.style or "Normal"] end)
			return Font.new(fam, if okW and w then w else Enum.FontWeight.Regular, if okS and st then st else Enum.FontStyle.Normal)
		end
		return v
	end
	local function set(inst, k, v)
		local ok, cur = pcall(function() return inst[k] end)
		if not ok then warnf("%s.%s: unknown property", inst:GetFullName(), k) return end
		local ok2, err = pcall(function() inst[k] = conv(cur, v) end)
		if not ok2 then warnf("%s.%s = %s: %s", inst.Name, k, HttpService:JSONEncode(v), tostring(err)) end
	end
	local function setProps(inst, props)
		if not props then return end
		-- FontFace antes que Font (legado) y el resto después
		if props.FontFace ~= nil then set(inst, "FontFace", props.FontFace) end
		for k, v in props do if k ~= "FontFace" then set(inst, k, v) end end
	end
	local function attr(inst, k, v)
		if type(v) == "table" then v = HttpService:JSONEncode(v) end
		pcall(function() inst:SetAttribute(k, v) end)
	end

	-- ventanas destino de interacciones (necesitan UIScale para animarse)
	local targets = {}
	local function scan(n)
		for _, it in n.interactions or {} do if it.target then targets[it.target] = true end end
		for _, c in n.children or {} do scan(c) end
	end
	for _, s in DOC.screens do scan(s) end

	local function ensureScale(inst)
		if inst:IsA("GuiObject") and not inst:FindFirstChildWhichIsA("UIScale") then
			local s = Instance.new("UIScale") -- modificador para animar (no estructura)
			s.Name = "FxScale"
			s.Parent = inst
		end
	end

	local function build(n, parent, top)
		local ok, inst = pcall(Instance.new, n.ClassName)
		if not ok then warnf("%s (%s): invalid class, skipped", tostring(n.Name), tostring(n.ClassName)) return end
		count += 1
		if inst:IsA("GuiObject") then setProps(inst, FORCED.GuiObject) end
		setProps(inst, FORCED[n.ClassName])
		setProps(inst, n.props)
		inst.Name = n.Name or n.ClassName
		for k, v in n.attributes or {} do attr(inst, k, v) end
		if n.interactions then attr(inst, "RbxUI_Interactions", n.interactions) end
		if n.buttonFx then
			attr(inst, "RbxUI_Hover", n.buttonFx.hover or 1.06)
			attr(inst, "RbxUI_Press", n.buttonFx.press or 0.9)
		end
		for _, c in n.children or {} do build(c, inst, false) end
		if n.buttonFx or targets[inst.Name] or top then ensureScale(inst) end
		inst.Parent = parent
		return inst
	end

	local backup = game:GetService("ServerStorage"):FindFirstChild("RbxUI_Backup")
	if not backup then
		backup = Instance.new("Folder")
		backup.Name = "RbxUI_Backup"
		backup.Parent = game:GetService("ServerStorage")
	end
	local built = {}
	for _, s in DOC.screens do
		local old = parentGui:FindFirstChild(s.Name)
		if old then
			if backup:FindFirstChild(s.Name) then old:Destroy() else old.Parent = backup end
		end
		local gui = Instance.new("ScreenGui")
		count += 1
		setProps(gui, FORCED.ScreenGui)
		setProps(gui, s.props)
		gui.Name = s.Name
		local d = s.design or {}
		attr(gui, "RbxUI_Native", true)
		attr(gui, "RbxUI_AutoScale", d.autoScale ~= false)
		attr(gui, "RbxUI_DesignW", d.width or 1280)
		attr(gui, "RbxUI_DesignH", d.height or 720)
		for k, v in s.attributes or {} do attr(gui, k, v) end
		for _, c in s.children or {} do build(c, gui, d.autoScale ~= false and true or false) end
		gui.Parent = parentGui
		table.insert(built, s.Name)
	end
	return string.format("RbxUI: %d instances in %s%s", count, table.concat(built, ", "),
		#warns > 0 and ("\nWARNINGS (" .. #warns .. "):\n" .. table.concat(warns, "\n")) or "")
end
