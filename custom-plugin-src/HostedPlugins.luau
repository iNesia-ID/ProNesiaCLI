-- Offline hosted plugin runtime. Packages are trusted Studio code: no security sandbox, but no access to Nesia's own token.
local Http = game:GetService("HttpService")
local Runtime = {}
Runtime.__index = Runtime
local KEY = "ProNesiaHostedPlugins_v1"
local function validId(value)
 return type(value) == "string" and #value > 0 and #value <= 80 and value:match("^[%w_-]+$")
end
-- Packages keep Studio plugin permissions but must not reach Nesia's own script tree, settings or globals:
-- they hold the bridge connection token, which grants shell access on this PC.
local BLOCKED = {script = true, getfenv = true, setfenv = true, debug = true, _G = true}
local SAFE_DEBUG = table.freeze({traceback = debug.traceback, profilebegin = debug.profilebegin, profileend = debug.profileend})
local function guestEnv(overrides)
 local globals = getfenv(1)
 local env = overrides
 env._G = env._G or {}
 env.debug = SAFE_DEBUG
 env.loadstring = function(source, chunkName)
  local fn, err = loadstring(source, chunkName)
  if fn then setfenv(fn, env) end
  return fn, err
 end
 return setmetatable(env, {__index = function(_, key) if BLOCKED[key] or key == "plugin" then return nil end return globals[key] end, __metatable = "locked"})
end
local PLUGIN_METHODS = {"Activate", "CreateDockWidgetPluginGui", "CreateDockWidgetPluginGuiAsync", "CreatePluginAction", "CreatePluginMenu",
 "CreateToolbar", "Deactivate", "GetMouse", "GetSelectedRibbonTool", "IsActivated", "IsActivatedWithExclusiveMouse", "OpenScript",
 "OpenWikiPage", "PromptForExistingAssetId", "SelectRibbonTool", "StartDrag"}
local PLUGIN_MEMBERS = {Deactivation = true, Unloading = true, CollisionEnabled = true, GridSize = true}
-- Limited view of the host Plugin: no instance tree (it contains Nesia's scripts) and settings scoped to the package.
local function pluginProxy(owner, id)
 local proxy = {}
 for _, name in ipairs(PLUGIN_METHODS) do proxy[name] = function(_, ...) return owner[name](owner, ...) end end
 function proxy.GetSetting(_, key)
  assert(validId(key), "Invalid setting key")
  return owner:GetSetting("NesiaPkg_" .. id .. "_" .. key)
 end
 function proxy.SetSetting(_, key, value)
  assert(validId(key), "Invalid setting key")
  owner:SetSetting("NesiaPkg_" .. id .. "_" .. key, value)
 end
 return setmetatable(proxy, {__index = function(_, key)
  if PLUGIN_MEMBERS[key] then return owner[key] end
  error("plugin." .. tostring(key) .. " is not available to hosted packages", 2)
 end, __metatable = "locked"})
end
local function copy(value) return Http:JSONDecode(Http:JSONEncode(value)) end
local function validate(package)
 assert(type(package) == "table" and package.format == "nesia-plugin-v1", "Expected nesia-plugin-v1 package")
 assert(validId(package.id), "Invalid package id")
 assert(type(package.name) == "string" and #package.name > 0 and #package.name <= 120, "Name required (max 120)")
 assert(type(package.version) == "number" and package.version >= 1 and package.version % 1 == 0, "Integer version required")
 assert(type(package.description or "") == "string" and #(package.description or "") <= 2000, "Description too long")
 assert(type(package.files) == "table", "files must map module names to Luau source")
 local count, bytes = 0, 0
 for name, code in pairs(package.files) do
  assert(validId(name) and type(code) == "string", "Invalid module name/source")
  count += 1; bytes += #code
  assert(count <= 32 and bytes <= 300000, "Package limit: 32 modules / 300 KB source")
  local fn, err = loadstring(code, "=" .. package.id .. "/" .. name)
  assert(fn, "Compile error: " .. tostring(err))
 end
 assert(type(package.entry) == "string" and package.files[package.entry], "Entry module missing")
 return {format = package.format, id = package.id, name = package.name, version = package.version,
  description = package.description or "", entry = package.entry, files = copy(package.files)}
end
function Runtime.new(owner)
 local self = setmetatable({owner = owner, active = {}, logs = {}, state = {packages = {}, settings = {}, previous = {}}}, Runtime)
 local ok, stored = pcall(function() return owner:GetSetting(KEY) end)
 self.savedValue = if ok then stored else nil
 if not ok then self.storageError = tostring(stored)
 elseif stored ~= nil then
  local parsed, value = pcall(function()
   local decoded = Http:JSONDecode(stored)
   assert(type(decoded) == "table" and type(decoded.packages) == "table" and type(decoded.settings) == "table" and type(decoded.previous) == "table", "Invalid library")
   for id, record in pairs(decoded.packages) do
    assert(type(record) == "table" and type(record.enabled) == "boolean", "Invalid library record")
    local package = validate(record.package); assert(id == package.id, "Package identity mismatch")
   end
   return decoded
  end)
  if parsed and type(value) == "table" and type(value.packages) == "table" and type(value.settings) == "table" and type(value.previous) == "table" then self.state = value
  else self.storageError = "Saved plugin library is unreadable. Export/recover Studio settings before replacing it." end
 end
 return self
end
function Runtime:commit(nextState)
 assert(not self.storageError, self.storageError)
 local encoded = Http:JSONEncode(nextState)
 assert(#encoded <= 3000000, "Local library limit: 3 MB; export/remove unused packages")
 local latest = self.owner:GetSetting(KEY)
 assert(latest == self.savedValue, "LIBRARY_STALE: stored library changed. Use Refresh library (AI: manage_hosted_plugin operation refresh), then read the installed package before retrying. No write was performed")
 self.owner:SetSetting(KEY, encoded)
 self.savedValue = encoded
 self.state = nextState
end
function Runtime:log(id, message)
 local list = self.logs[id] or {}; self.logs[id] = list
 table.insert(list, string.sub(tostring(message), 1, 3000))
 if #list > 40 then table.remove(list, 1) end
end
function Runtime:list()
 local result = {}
 for id, record in pairs(self.state.packages) do
  table.insert(result, {id = id, name = record.package.name, description = record.package.description, version = record.package.version,
   enabled = record.enabled, running = self.active[id] ~= nil, canRollback = self.state.previous[id] ~= nil, logs = copy(self.logs[id] or {})})
 end
 table.sort(result, function(a,b) return a.name < b.name end)
 return {plugins = result, storageError = self.storageError, offline = true}
end
local function equal(a, b)
 if type(a) ~= type(b) then return false end
 if type(a) ~= "table" then return a == b end
 for key, value in pairs(a) do if not equal(value, b[key]) then return false end end
 for key in pairs(b) do if a[key] == nil then return false end end
 return true
end
function Runtime:refresh()
 local fresh = Runtime.new(self.owner)
 assert(not fresh.storageError, "REFRESH_FAILED: " .. tostring(fresh.storageError))
 local stopIds = {}
 for id in pairs(self.active) do
  local before, after = self.state.packages[id], fresh.state.packages[id]
  if not after or not after.enabled or not before or not equal(before.package, after.package) then table.insert(stopIds, id) end
 end
 for _, id in ipairs(stopIds) do self:stop(id) end
 self.state = fresh.state; self.savedValue = fresh.savedValue; self.storageError = nil
 return self:list()
end
function Runtime:install(package, expectedVersion)
 local checked = validate(package)
 local old = self.state.packages[checked.id]
 if old then
  assert(expectedVersion == old.package.version, "PACKAGE_VERSION_CONFLICT: " .. checked.id .. " is installed at version " .. old.package.version .. "; expectedVersion received " .. tostring(expectedVersion) .. ". Read/export it, then pass its current version and increase package.version. No write was performed")
  assert(checked.version > old.package.version, "PACKAGE_VERSION_NOT_INCREASED: new version " .. checked.version .. " must exceed installed version " .. old.package.version .. ". No write was performed")
 else
  assert(expectedVersion == nil or expectedVersion == 0, "PACKAGE_NOT_INSTALLED: " .. checked.id .. ". For a new package omit expectedVersion or pass 0; package.version may start at 1. No write was performed")
 end
 local nextState = copy(self.state)
 if old then nextState.previous[checked.id] = copy(old.package) end
 nextState.packages[checked.id] = {package = checked, enabled = if old then old.enabled else true}
 self:commit(nextState)
 self:stop(checked.id)
 self:log(checked.id, "Installed v" .. checked.version .. "; compiled, not started")
 return {installed = true, id = checked.id, version = checked.version, executed = false, offline = true}
end
function Runtime:export(id)
 assert(self.state.packages[id], "Plugin not found")
 return copy(self.state.packages[id].package)
end
function Runtime:stop(id)
 local live = self.active[id]
 if not live then return end
 self.active[id] = nil; live.stopped = true
 for index = #live.cleanup, 1, -1 do
  local ok, err = pcall(live.cleanup[index]); if not ok then self:log(id, "Cleanup error: " .. tostring(err)) end
 end
 self:log(id, "Stopped")
end
function Runtime:toggle(id, enabled)
 assert(type(enabled) == "boolean" and self.state.packages[id], "Plugin/enabled required")
 local nextState = copy(self.state); nextState.packages[id].enabled = enabled; self:commit(nextState)
 if not enabled then self:stop(id) end
 return {enabled = enabled}
end
function Runtime:remove(id)
 assert(self.state.packages[id], "Plugin not found")
 local nextState = copy(self.state)
 nextState.packages[id] = nil; nextState.previous[id] = nil; nextState.settings[id] = nil
 self:commit(nextState); self:stop(id); self.logs[id] = nil
 return {removed = true}
end
function Runtime:rollback(id)
 local previous = self.state.previous[id]; assert(previous, "No previous version")
 local nextState = copy(self.state)
 nextState.previous[id] = copy(nextState.packages[id].package)
 nextState.packages[id].package = validate(previous)
 self:commit(nextState); self:stop(id)
 return {version = previous.version, executed = false}
end
function Runtime:open(id)
 local record = self.state.packages[id]; assert(record and record.enabled, "Plugin missing or disabled")
 if self.active[id] then
  for _, panel in ipairs(self.active[id].panels) do panel.Enabled = true end
  return {running = true, existing = true}
 end
 local package = validate(record.package)
 local live = {cleanup = {}, panels = {}, stopped = false}; self.active[id] = live
 local host = self
 local safePlugin = pluginProxy(self.owner, id)
 local ctx = {id = id, version = package.version, plugin = safePlugin}
 local packageGlobals = {}
 function ctx.defer(callback)
  assert(not live.stopped and type(callback) == "function", "Plugin stopped or cleanup invalid")
  table.insert(live.cleanup, callback)
 end
 function ctx.track(resource)
  assert(typeof(resource) == "Instance" or typeof(resource) == "RBXScriptConnection", "Track an Instance or connection")
  ctx.defer(function() if typeof(resource) == "RBXScriptConnection" then resource:Disconnect() else resource:Destroy() end end)
  return resource
 end
 function ctx.log(message) host:log(id, message) end
 function ctx.connect(signal, callback)
  return ctx.track(signal:Connect(function(...)
   if live.stopped then return end
   local ok, err = pcall(callback, ...)
   if not ok then host:log(id, "Event error: " .. tostring(err)) end
  end))
 end
 function ctx.getSetting(key, fallback)
  assert(validId(key), "Invalid setting key")
  local value = (host.state.settings[id] or {})[key]
  if value == nil then return fallback end
  return copy(value)
 end
 function ctx.setSetting(key, value)
  assert(not live.stopped and validId(key), "Plugin stopped or invalid setting key")
  local nextState = copy(host.state); nextState.settings[id] = nextState.settings[id] or {}
  nextState.settings[id][key] = value; host:commit(nextState)
 end
 function ctx.panel(key, title, width, height)
  assert(validId(key), "Panel key required")
  local widget = host.owner:CreateDockWidgetPluginGuiAsync("NesiaCustom_" .. id .. "_" .. key,
   DockWidgetPluginGuiInfo.new(Enum.InitialDockState.Float, true, false, math.clamp(width or 420, 180, 1600), math.clamp(height or 320, 120, 1200), 180, 120))
  if live.stopped then widget:Destroy(); error("Plugin stopped while panel was opening") end
  ctx.track(widget); widget.Enabled = true; widget.Title = title or package.name; table.insert(live.panels, widget)
  return widget
 end
 function ctx.undo(label, callback)
  assert(not game:GetService("RunService"):IsRunning(), "Stop Play mode before editing")
  local history = game:GetService("ChangeHistoryService")
  local recording = history:TryBeginRecording("NesiaCustom_" .. id, label)
  assert(recording, "Could not begin Undo recording; no changes made")
  local result = table.pack(pcall(callback))
  history:FinishRecording(recording, Enum.FinishRecordingOperation.Commit)
  if not result[1] then error(result[2], 0) end
  return table.unpack(result, 2, result.n)
 end
 local loaded, loading = {}, {}
 local function requireLocal(name)
  assert(package.files[name], "Unknown package module: " .. tostring(name))
  if loaded[name] ~= nil then return loaded[name] end
  assert(not loading[name], "Circular module dependency: " .. name); loading[name] = true
  local fn = assert(loadstring(package.files[name], "=" .. id .. "/" .. name))
  local function capture(...)
   local parts = {}; for index = 1, select("#", ...) do table.insert(parts, tostring((select(index, ...)))) end
   host:log(id, table.concat(parts, " "))
  end
  setfenv(fn, guestEnv({require = requireLocal, plugin = safePlugin, print = capture, warn = capture, _G = packageGlobals}))
  local value = fn(); assert(value ~= nil, "Module must return a value: " .. name)
  loaded[name] = value; loading[name] = nil; return value
 end
 local ok, err = pcall(function()
  local entry = requireLocal(package.entry)
  assert(type(entry) == "function", "Entry must return function(ctx)")
  local shutdown = entry(ctx)
  if live.stopped then
   if type(shutdown) == "function" then pcall(shutdown) end
   error("Plugin stopped during startup")
  end
  if shutdown ~= nil then ctx.defer(shutdown) end
 end)
 if not ok then self:log(id, "Start error: " .. tostring(err)); if self.active[id] == live then self:stop(id) end; error(err, 0) end
 self:log(id, "Opened v" .. package.version)
 return {running = true, offline = true, version = package.version}
end
function Runtime:destroy()
 local ids = {}; for id in pairs(self.active) do table.insert(ids, id) end
 for _, id in ipairs(ids) do self:stop(id) end
end
return Runtime
