import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { check, atomic, readJSON } from './store.mjs';

const require = createRequire(import.meta.url);
const HERE = path.dirname(fileURLToPath(import.meta.url));
const VENDOR = path.join(HERE, 'vendor', 'rbxui');
const Check = require('./vendor/rbxui/rbxcheck.cjs');
const API = JSON.parse(fs.readFileSync(path.join(VENDOR, 'roblox-api.json'), 'utf8'));
const TEMPLATE = fs.readFileSync(path.join(VENDOR, 'build.luau'), 'utf8');
const RUNTIME = fs.readFileSync(path.join(VENDOR, 'RbxUINative.client.luau'), 'utf8');
export const EXAMPLES_DIR = path.join(HERE, '..', 'skills', 'roblox-ui-studio', 'examples');

// Same defaults the RbxUI builder forces (rbxjson.js FORCED).
const FORCED = {
  GuiObject: { BorderSizePixel: 0 },
  TextButton: { AutoButtonColor: false }, ImageButton: { AutoButtonColor: false },
  ScreenGui: { ResetOnSpawn: false, ZIndexBehavior: 'Sibling', ScreenInsets: 'DeviceSafeInsets' },
  // Instance.new text defaults to LegacyArial, which looks unfinished; a game-UI font unless the document sets FontFace.
  TextLabel: { FontFace: { family: 'BuilderSans', weight: 'Bold', style: 'Normal' } },
  TextButton: { AutoButtonColor: false, FontFace: { family: 'BuilderSans', weight: 'Bold', style: 'Normal' } },
  TextBox: { FontFace: { family: 'BuilderSans', weight: 'Medium', style: 'Normal' } },
};

// Tolerant JSON reader for documents written by language models: accepts comments, trailing commas, single-quoted
// strings, unquoted keys, True/False/None and a missing comma between items. Strict JSON parses unchanged.
export function looseJSON(text) {
  let i = 0; const n = text.length;
  const fail = message => {
    const line = text.slice(0, i).split('\n').length; const column = i - text.lastIndexOf('\n', i - 1);
    throw new Error(`${message} at line ${line}, column ${column}: …${text.slice(Math.max(0, i - 40), i)}⟨here⟩${text.slice(i, i + 40)}…`);
  };
  const space = () => {
    for (;;) {
      while (i < n && /\s/.test(text[i])) i++;
      if (text[i] === '/' && text[i + 1] === '/') { while (i < n && text[i] !== '\n') i++; continue; }
      if (text[i] === '/' && text[i + 1] === '*') { const end = text.indexOf('*/', i + 2); i = end < 0 ? n : end + 2; continue; }
      return;
    }
  };
  const string = () => {
    const quote = text[i++]; let out = '';
    while (i < n && text[i] !== quote) {
      if (text[i] === '\\') {
        const c = text[i + 1]; i += 2;
        if (c === 'u') { out += String.fromCharCode(parseInt(text.slice(i, i + 4), 16)); i += 4; }
        else out += { n: '\n', t: '\t', r: '\r', b: '\b', f: '\f' }[c] ?? c;
      } else out += text[i++];
    }
    if (i >= n) fail('Unclosed string');
    i++; return out;
  };
  const value = () => {
    space();
    const c = text[i];
    if (c === '{') {
      i++; const obj = {};
      for (;;) {
        space(); if (text[i] === '}') { i++; return obj; } if (i >= n) return obj;
        let key;
        if (text[i] === '"' || text[i] === "'") key = string();
        else { const m = /^[A-Za-z_$][\w$-]*/.exec(text.slice(i, i + 200)); if (!m) fail('Expected a property name'); key = m[0]; i += key.length; }
        space(); if (text[i] !== ':') fail(`Expected ":" after "${key}"`); i++;
        obj[key] = value(); space();
        if (text[i] === ',') { i++; continue; }
        if (text[i] === '}') { i++; return obj; }
        if (text[i] === '"' || text[i] === "'" || /[A-Za-z_$]/.test(text[i] || '')) continue; // missing comma
        if (text[i] === ']' || i >= n) return obj;
        fail('Expected "," or "}"');
      }
    }
    if (c === '[') {
      i++; const list = [];
      for (;;) {
        space(); if (text[i] === ']') { i++; return list; } if (i >= n) return list;
        list.push(value()); space();
        if (text[i] === ',') { i++; continue; }
        if (text[i] === ']') { i++; return list; }
        if (/["'{\[\-0-9tfn]/.test(text[i] || '')) continue; // missing comma
        if (text[i] === '}' || i >= n) return list;
        fail('Expected "," or "]"');
      }
    }
    if (c === '"' || c === "'") return string();
    const m = /^-?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?/.exec(text.slice(i, i + 50));
    if (m) { i += m[0].length; return Number(m[0]); }
    for (const [word, result] of [['true', true], ['false', false], ['null', null], ['True', true], ['False', false], ['None', null]]) {
      if (text.startsWith(word, i)) { i += word.length; return result; }
    }
    fail('Unexpected character');
  };
  const result = value(); space();
  // Ignore trailing text — models may append explanations or extra brackets after the JSON value.
  return result;
}
const GUI = new Set(['Frame', 'TextLabel', 'TextButton', 'TextBox', 'ImageLabel', 'ImageButton', 'ScrollingFrame', 'CanvasGroup', 'ViewportFrame', 'VideoFrame']);
const BUTTONS = new Set(['TextButton', 'ImageButton']);
const isModifier = cls => /^UI/.test(cls) && !GUI.has(cls);
const IMAGE_KEYS = ['Image', 'HoverImage', 'PressedImage'];

// Accepts a document, a bare ScreenGui or a list of ScreenGuis (object or JSON text). Returns { doc, warnings }.
export function parseDoc(input) {
  let doc = input;
  if (typeof doc === 'string') {
    const raw = doc.trim().replace(/^```(?:json)?\s*/i, '').replace(/\s*```$/, '');
    try { doc = JSON.parse(raw); }
    catch { try { doc = looseJSON(raw); } catch (error) { throw new Error(`rbxui is not valid JSON — ${error.message}. Send valid JSON (double quotes, commas between items).`); } }
  }
  check(doc && typeof doc === 'object', 'rbxui document required');
  doc = JSON.parse(JSON.stringify(doc));
  if (doc.ClassName === 'ScreenGui') doc = { format: 'rbxui', version: 1, name: doc.Name, screens: [doc] };
  if (Array.isArray(doc)) doc = { format: 'rbxui', version: 1, screens: doc };
  check(Array.isArray(doc.screens) && doc.screens.length > 0, 'rbxui: "screens" must be a list of ScreenGui nodes');
  check(doc.screens.length <= 20, 'rbxui: up to 20 ScreenGuis per install');
  const warnings = []; let count = 0;
  const walk = (node, where, depth) => {
    check(depth < 60, `${where}: the tree is too deep`);
    if (++count > 6000) throw new Error('rbxui: more than 6000 instances');
    if (!node.ClassName) warnings.push(`${where}: missing ClassName`);
    const names = new Set();
    for (const child of node.children || []) {
      const name = child.Name || child.ClassName;
      if (names.has(name) && !isModifier(child.ClassName)) warnings.push(`${where}.${name}: duplicate name among siblings (scripts and interactions find objects by name)`);
      names.add(name);
      walk(child, `${where}.${name}`, depth + 1);
    }
  };
  for (const screen of doc.screens) {
    if (screen.ClassName !== 'ScreenGui') warnings.push(`${screen.Name || '?'}: the root must be a ScreenGui`);
    check(typeof screen.Name === 'string' && /^[\w -]{1,60}$/.test(screen.Name), 'Every ScreenGui needs a Name (letters, digits, _ or -)');
    walk(screen, screen.Name, 0);
  }
  doc.name = doc.name || doc.screens[0].Name;
  return { doc, warnings };
}

// Image values that point at something other than a Roblox asset (attachments, local files).
export function imageRefs(doc) {
  const refs = new Set();
  const walk = node => {
    for (const key of IMAGE_KEYS) {
      const value = node.props?.[key];
      if (typeof value === 'string' && value && !/^(rbxasset|rbxthumb|https?:)/i.test(value)) refs.add(value);
    }
    (node.children || []).forEach(walk);
  };
  doc.screens.forEach(walk);
  return [...refs];
}
export function attachmentIdOf(ref) {
  // attachment:<id>, a bare id, or the saved file path the Terminal's Attach typed (…\screens\<id>.png).
  const match = String(ref).match(/^(?:attachment|att|image):([\w-]{8,64})$/i)
    || String(ref).match(/^([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})$/i)
    || String(ref).match(/[\\/]screens[\\/]([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})\.\w+$/i);
  return match ? match[1] : null;
}
// Replaces image refs with uploaded asset ids (map: ref -> rbxassetid://n); unknown local files become "".
export function resolveImages(doc, map) {
  const missing = new Set();
  const walk = node => {
    for (const key of IMAGE_KEYS) {
      const value = node.props?.[key];
      if (typeof value !== 'string' || !value || /^(rbxasset|rbxthumb|https?:)/i.test(value)) continue;
      if (map[value]) node.props[key] = map[value];
      else { missing.add(value); node.props[key] = ''; }
    }
    (node.children || []).forEach(walk);
  };
  doc.screens.forEach(walk);
  return [...missing];
}

// Official-API check (RbxUI's rbxcheck) plus design rules from the RbxUI checklist that a machine can see.
export function checkDoc(doc) {
  const result = Check.checkDoc(doc, API, {});
  const errors = result.errs.map(e => `${e.path}: ${e.msg}`);
  const warnings = result.warns.map(e => `${e.path}: ${e.msg}`);
  const anchorOk = v => [0, 0.5, 1].includes(v);
  const walk = (node, where, top, autoScale) => {
    const p = node.props || {};
    if (GUI.has(node.ClassName)) {
      if (Array.isArray(p.AnchorPoint) && !(anchorOk(p.AnchorPoint[0]) && anchorOk(p.AnchorPoint[1]))) warnings.push(`${where}: AnchorPoint should be 0, 0.5 or 1 on each axis`);
      if (top && autoScale && Array.isArray(p.Position) && p.Position[0] === 0 && p.Position[2] === 0 && (p.Position[1] > 300 || p.Position[3] > 200))
        warnings.push(`${where}: top-level position uses Offset only; with autoScale use Scale + AnchorPoint (e.g. Position [1,-16,0,16], AnchorPoint [1,0])`);
      if (typeof p.TextSize === 'number' && p.TextSize < 9 && !p.TextScaled) warnings.push(`${where}: TextSize ${p.TextSize} is too small to read (min 9)`);
      if (BUTTONS.has(node.ClassName) && Array.isArray(p.Size) && p.Size[0] === 0 && p.Size[2] === 0 && (p.Size[1] < 36 || p.Size[3] < 36))
        warnings.push(`${where}: button ${p.Size[1]}x${p.Size[3]} px is a small touch target (aim for 44+ on the 1280x720 canvas)`);
      if (p.TextScaled && !(node.children || []).some(c => c.ClassName === 'UITextSizeConstraint')) warnings.push(`${where}: TextScaled without UITextSizeConstraint (text can grow huge or tiny)`);
    }
    // A big panel with nothing in it reads as unfinished (a shop window without items, a HUD bar without values).
    if (top && ['Frame', 'ScrollingFrame', 'CanvasGroup', 'ImageLabel'].includes(node.ClassName) && Array.isArray(p.Size) && ((p.Size[1] >= 400 && p.Size[3] >= 260) || (p.Size[0] >= 0.4 && p.Size[2] >= 0.4 && p.Size[0] < 1))) {
      const content = (node.children || []).filter(c => GUI.has(c.ClassName));
      const descendants = JSON.stringify(node).split('"ClassName"').length - 1;
      if (content.length === 0 || descendants < 12) warnings.push(`${where}: large panel with almost no content (${descendants - 1} items) — fill it like a finished game screen (header, tabs, cards/grid, prices, icons)`);
    }
    for (const child of node.children || []) walk(child, `${where}.${child.Name || child.ClassName}`, false, autoScale);
  };
  for (const screen of doc.screens) {
    const autoScale = screen.design?.autoScale !== false;
    for (const child of screen.children || []) walk(child, `${screen.Name}.${child.Name || child.ClassName}`, true, autoScale);
  }
  return { errors, warnings: warnings.slice(0, 80) };
}

function longString(text) {
  for (let level = 2; level < 10; level++) {
    const eq = '='.repeat(level);
    if (!text.includes(`]${eq}]`)) return `[${eq}[${text}]${eq}]`;
  }
  throw new Error('Text cannot be embedded');
}

// Luau (run through the plugin's execute_luau, one Undo step) that builds the screens in StarterGui and installs or
// updates the RbxUINative LocalScript in StarterPlayerScripts. Old ScreenGuis of the same name go to ServerStorage.RbxUI_Backup.
export function installCode(doc) {
  const json = JSON.stringify(doc);
  check(!json.includes(']==]'), 'rbxui text cannot contain "]==]"');
  const builder = TEMPLATE.replace('__DOC__', () => json).replace('__FORCED__', () => JSON.stringify(FORCED));
  return [
    'local build = (function()', builder, 'end)()',
    'local message = build({})',
    'local StarterPlayer = game:GetService("StarterPlayer")',
    'local scripts = StarterPlayer:FindFirstChildOfClass("StarterPlayerScripts")',
    'local runtime = scripts:FindFirstChild("RbxUINative")',
    'if not runtime then runtime = Instance.new("LocalScript"); runtime.Name = "RbxUINative"; runtime.Parent = scripts end',
    `local source = ${longString(RUNTIME)}`,
    'local ok = pcall(function() game:GetService("ScriptEditorService"):UpdateSourceAsync(runtime, function() return source end) end)',
    'if not ok then runtime.Source = source end',
    'local picked = {}',
    `for _, name in ipairs(${luaList(doc.screens.map(s => s.Name))}) do local gui = game:GetService("StarterGui"):FindFirstChild(name); if gui then table.insert(picked, gui) end end`,
    'pcall(function() game:GetService("Selection"):Set(picked) end)',
    'return message',
  ].join('\n');
}
const luaList = list => `{ ${list.map(v => JSON.stringify(String(v))).join(', ')} }`;

// Luau that turns existing ScreenGuis back into an rbxui document (RbxUI Connect's exporter). names = [] -> Studio selection.
export function pullCode(names) {
  return `local HttpService = game:GetService("HttpService")
local StarterGui = game:GetService("StarterGui")
local GUI = { Frame = true, TextLabel = true, TextButton = true, TextBox = true, ImageLabel = true, ImageButton = true, ScrollingFrame = true, CanvasGroup = true, ViewportFrame = true, VideoFrame = true }
local function concat(...) local out = {} for _, t in { ... } do for _, v in t do table.insert(out, v) end end return out end
local COMMON = { "AnchorPoint", "AutomaticSize", "BackgroundColor3", "BackgroundTransparency", "BorderColor3", "BorderSizePixel", "ClipsDescendants", "LayoutOrder", "Position", "Rotation", "Size", "SizeConstraint", "Visible", "ZIndex", "Active", "Selectable" }
local TEXT = { "Text", "TextColor3", "TextSize", "FontFace", "TextScaled", "TextWrapped", "TextXAlignment", "TextYAlignment", "TextTransparency", "TextStrokeColor3", "TextStrokeTransparency", "RichText", "LineHeight", "TextTruncate", "MaxVisibleGraphemes" }
local IMAGE = { "Image", "ImageColor3", "ImageTransparency", "ScaleType", "SliceCenter", "SliceScale", "TileSize", "ImageRectOffset", "ImageRectSize", "ResampleMode" }
local PROPS = {
	Frame = COMMON, ViewportFrame = COMMON, VideoFrame = COMMON,
	CanvasGroup = concat(COMMON, { "GroupTransparency", "GroupColor3" }),
	ScrollingFrame = concat(COMMON, { "CanvasSize", "AutomaticCanvasSize", "ScrollingDirection", "ScrollBarThickness", "ScrollBarImageColor3", "ScrollBarImageTransparency", "ElasticBehavior", "ScrollingEnabled", "VerticalScrollBarInset", "HorizontalScrollBarInset" }),
	TextLabel = concat(COMMON, TEXT),
	TextButton = concat(COMMON, TEXT, { "AutoButtonColor", "Modal" }),
	TextBox = concat(COMMON, TEXT, { "PlaceholderText", "PlaceholderColor3", "ClearTextOnFocus", "MultiLine", "TextEditable" }),
	ImageLabel = concat(COMMON, IMAGE),
	ImageButton = concat(COMMON, IMAGE, { "AutoButtonColor", "HoverImage", "PressedImage", "Modal" }),
	UICorner = { "CornerRadius" },
	UIStroke = { "Color", "Thickness", "Transparency", "ApplyStrokeMode", "LineJoinMode", "Enabled", "BorderStrokePosition" },
	UIGradient = { "Color", "Transparency", "Rotation", "Offset", "Enabled" },
	UIPadding = { "PaddingTop", "PaddingBottom", "PaddingLeft", "PaddingRight" },
	UIListLayout = { "FillDirection", "Padding", "HorizontalAlignment", "VerticalAlignment", "SortOrder", "Wraps", "HorizontalFlex", "VerticalFlex", "ItemLineAlignment" },
	UIGridLayout = { "CellSize", "CellPadding", "FillDirection", "FillDirectionMaxCells", "SortOrder", "StartCorner", "HorizontalAlignment", "VerticalAlignment" },
	UIScale = { "Scale" },
	UIAspectRatioConstraint = { "AspectRatio", "AspectType", "DominantAxis" },
	UISizeConstraint = { "MinSize", "MaxSize" },
	UITextSizeConstraint = { "MinTextSize", "MaxTextSize" },
	UIFlexItem = { "FlexMode", "GrowRatio", "ShrinkRatio", "ItemLineAlignment" },
	ScreenGui = { "DisplayOrder", "Enabled", "IgnoreGuiInset", "ResetOnSpawn", "ZIndexBehavior", "ScreenInsets" },
}
local ALWAYS = { BorderSizePixel = true, AutoButtonColor = true, ResetOnSpawn = true, ZIndexBehavior = true, ScreenInsets = true }
local function r4(x) return math.round(x * 10000) / 10000 end
local function encode(v)
	local t = typeof(v)
	if t == "Color3" then return "#" .. string.upper(v:ToHex())
	elseif t == "UDim2" then return { r4(v.X.Scale), v.X.Offset, r4(v.Y.Scale), v.Y.Offset }
	elseif t == "UDim" then return { r4(v.Scale), v.Offset }
	elseif t == "Vector2" then return { r4(v.X), r4(v.Y) }
	elseif t == "Rect" then return { v.Min.X, v.Min.Y, v.Max.X, v.Max.Y }
	elseif t == "NumberRange" then return { v.Min, v.Max }
	elseif t == "EnumItem" then return v.Name
	elseif t == "ColorSequence" then
		local out = {}
		for _, k in v.Keypoints do table.insert(out, { r4(k.Time), "#" .. string.upper(k.Value:ToHex()) }) end
		return out
	elseif t == "NumberSequence" then
		local kp = v.Keypoints
		if #kp == 2 and kp[1].Value == kp[2].Value and kp[1].Envelope == 0 then return r4(kp[1].Value) end
		local out = {}
		for _, k in kp do table.insert(out, if k.Envelope ~= 0 then { r4(k.Time), r4(k.Value), r4(k.Envelope) } else { r4(k.Time), r4(k.Value) }) end
		return out
	elseif t == "Font" then
		local short = string.match(v.Family, "^rbxasset://fonts/families/(.+)%.json$")
		return { family = short or v.Family, weight = v.Weight.Name, style = v.Style.Name }
	elseif t == "number" then return r4(v)
	elseif t == "boolean" or t == "string" then return v
	end
	return nil
end
local defaults = {}
local function defaultOf(cls)
	if defaults[cls] == nil then local ok, inst = pcall(Instance.new, cls); defaults[cls] = if ok then inst else false end
	return defaults[cls] or nil
end
local count = 0
local function serialize(inst)
	local cls = inst.ClassName
	local list = PROPS[cls]
	if not list then return nil end
	if cls == "UIScale" and inst.Name == "FxScale" then return nil end
	count += 1
	assert(count <= 6000, "ScreenGui too large to pull (over 6000 instances)")
	local def = defaultOf(cls)
	local props = {}
	for _, k in list do
		local ok, v = pcall(function() return inst[k] end)
		if ok and v ~= nil then
			local e = encode(v)
			if e ~= nil then
				local same = false
				if def and not ALWAYS[k] then
					local ok2, dv = pcall(function() return def[k] end)
					if ok2 then same = HttpService:JSONEncode(encode(dv)) == HttpService:JSONEncode(e) end
				end
				if not same then props[k] = e end
			end
		end
	end
	local node = { ClassName = cls, Name = inst.Name, props = props }
	local attrs = {}
	for k, v in inst:GetAttributes() do
		if k == "RbxUI_Interactions" and type(v) == "string" then pcall(function() node.interactions = HttpService:JSONDecode(v) end)
		elseif k == "RbxUI_Hover" then node.buttonFx = node.buttonFx or {}; node.buttonFx.hover = v
		elseif k == "RbxUI_Press" then node.buttonFx = node.buttonFx or {}; node.buttonFx.press = v
		elseif not string.match(k, "^RbxUI_") and (type(v) == "string" or type(v) == "number" or type(v) == "boolean") then attrs[k] = v end
	end
	if next(attrs) then node.attributes = attrs end
	local kids = {}
	for _, c in inst:GetChildren() do local s = serialize(c); if s then table.insert(kids, s) end end
	if #kids > 0 then node.children = kids end
	return node
end
local guis, seen = {}, {}
local function add(g) if g and g:IsA("ScreenGui") and not seen[g] then seen[g] = true; table.insert(guis, g) end end
local names = ${luaList(names)}
if #names == 0 then
	for _, item in game:GetService("Selection"):Get() do add(if item:IsA("ScreenGui") then item else item:FindFirstAncestorWhichIsA("ScreenGui")) end
	assert(#guis > 0, "Select a ScreenGui (or something inside one) in the Explorer, or pass names")
else
	for _, name in names do
		local g = StarterGui:FindFirstChild(name)
		assert(g, "No ScreenGui named " .. name .. " in StarterGui")
		add(g)
	end
end
local screens = {}
for _, g in guis do
	local s = serialize(g)
	if s then
		s.props.Enabled = nil
		local a = g:GetAttributes()
		s.design = { width = a.RbxUI_DesignW or 1280, height = a.RbxUI_DesignH or 720, autoScale = a.RbxUI_AutoScale == true }
		table.insert(screens, s)
	end
end
return HttpService:JSONEncode({ format = "rbxui", version = 1, name = guis[1].Name, screens = screens })`;
}

export const LIST_CODE = `local out = {}
for _, g in game:GetService("StarterGui"):GetChildren() do
	if g:IsA("ScreenGui") then table.insert(out, string.format("%s (%d instances%s%s)", g.Name, #g:GetDescendants(), if g:GetAttribute("RbxUI_Native") then ", rbxui" else "", if g.Enabled then "" else ", disabled")) end
end
return if #out > 0 then table.concat(out, "\\n") else "StarterGui has no ScreenGuis"`;

// Example UIs shipped with the roblox-ui-studio skill.
export function listExamples() {
  if (!fs.existsSync(EXAMPLES_DIR)) return [];
  return fs.readdirSync(EXAMPLES_DIR).filter(f => f.endsWith('.rbxui.json')).sort().map(f => f.replace(/\.rbxui\.json$/, ''));
}
export function readExample(id) {
  const name = String(id || '').toLowerCase().replace(/\.rbxui\.json$/, '');
  check(listExamples().includes(name), `Unknown example. Available: ${listExamples().join(', ')}`);
  const doc = JSON.parse(fs.readFileSync(path.join(EXAMPLES_DIR, `${name}.rbxui.json`), 'utf8'));
  return JSON.stringify(doc);
}

// Uploaded images per project: attachment id -> rbxassetid (so the same picture is uploaded once).
export function assetMap(store, project) { return readJSON(path.join(store.project(project), 'rbxui-assets.json'), {}); }
export function saveAssetMap(store, project, map) { atomic(path.join(store.project(project), 'rbxui-assets.json'), JSON.stringify(map)); }
