local W = require(script.Parent.Widgets)
local Http = game:GetService("HttpService")
local Page = {}
Page.__index = Page
function Page.new(app, parent)
 local self = setmetatable({app = app, runtime = app.studioTools.hostedPlugins}, Page)
 self.frame = W.scrollPage(parent)
 W.heading(self.frame, "Custom Plugins", "Your local Studio plugin library. Open plugins without AI or bridge. Packages run with Studio plugin permissions.")
 W.button(self.frame, "Refresh library", {order = 1, onClick = function() self:act(function() self.runtime:refresh(); self:load(); self.output.Text = "Library reloaded. Export the current package before editing an existing version." end) end})
 local editor = W.card(self.frame, {order = 2, gap = 8})
 W.text(editor, "Import / update / export package", {order = 1})
 W.text(editor, "Share plugins with other ProNesiaCLI users: Export / edit, copy the JSON and send it as a .json file. To import, paste the JSON here and Install package. Review shared code before Open. Increase the version for updates.", {order = 2})
 self.json = W.input(editor, {multiline = true, mono = true, height = 180, order = 3, placeholder = "nesia-plugin-v1 package JSON"})
 W.button(editor, "Install package", {order = 4, onClick = function() self:act(function()
  local package = Http:JSONDecode(self.json.Text)
  local expected = if self.editId == package.id then self.editVersion else nil
  local result = self.runtime:install(package, expected)
  self.editId = package.id; self.editVersion = result.version
  self.output.Text = "Installed v" .. result.version .. ". Open it from the library to run."
  self:load()
 end) end})
 W.button(editor, "Clear / new import", {order = 5, onClick = function() self.editId = nil; self.editVersion = nil; self.json.Text = "" end})
 W.button(editor, "Load Selection Tools example", {order = 6, onClick = function()
  local package = require(script.Parent.HostedPluginExample)
  self.json.Text = Http:JSONEncode(package); self.editId = nil; self.editVersion = nil
  self.output.Text = "Example loaded. Install package, then Open. Export an existing version before updating it."
 end})
 self.list = W.card(self.frame, {order = 3, gap = 8})
 self.output = W.text(self.frame, "", {order = 4})
 self:load()
 return self
end
function Page:act(callback)
 local ok, err = pcall(callback)
 if not ok then self.output.Text = "Error: " .. tostring(err); self.app:notice(tostring(err), "danger") end
end
function Page:load()
 local result = self.runtime:list()
 for _, child in ipairs(self.list:GetChildren()) do if child:IsA("GuiObject") then child:Destroy() end end
 if result.storageError then W.text(self.list, result.storageError) end
 if #result.plugins == 0 then W.text(self.list, "No local plugins. Ask AI to install a hosted plugin, or import a package above.") end
 for index, item in ipairs(result.plugins) do
  local card = W.card(self.list, {order = index, gap = 6})
  W.text(card, item.name .. "  v" .. item.version, {order = 1})
  W.text(card, item.description .. "\n" .. (if item.running then "Running" elseif item.enabled then "Ready (offline)" else "Disabled"), {order = 2})
  local function button(label, order, callback)
   W.button(card, label, {order = order, onClick = function() self:act(function() callback(); self:load() end) end})
  end
  if item.enabled then button("Open", 3, function() self.runtime:open(item.id) end) end
  if item.running then button("Stop", 4, function() self.runtime:stop(item.id) end) end
  button(if item.enabled then "Disable" else "Enable", 5, function() self.runtime:toggle(item.id, not item.enabled) end)
  button("Export / edit", 6, function()
   self.json.Text = Http:JSONEncode(self.runtime:export(item.id)); self.editId = item.id; self.editVersion = item.version
   self.output.Text = "Ready to share: copy the JSON above into a .json file. Another ProNesiaCLI user can paste it into Custom Plugins and Install package. Personal plugin settings are not included."
  end)
  if item.canRollback then button("Restore previous version", 7, function() self.runtime:rollback(item.id) end) end
  button(if self.removeId == item.id then "Confirm removal" else "Remove", 8, function()
   if self.removeId == item.id then self.runtime:remove(item.id); self.removeId = nil else self.removeId = item.id end
  end)
  if #item.logs > 0 then W.text(card, table.concat(item.logs, "\n"), {order = 9}) end
 end
end
function Page:onShow() self:act(function() self:load() end) end
function Page:onConnected() self:onShow() end
function Page:onRevision() if self.app.currentTab == "Custom Plugins" then self:onShow() end end
return Page
