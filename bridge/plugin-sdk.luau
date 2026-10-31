-- SDK v1: finite command helpers; ordinary Studio permissions, not a sandbox.
local cleanup = {}
local sdk = {}
function sdk.selection()
 return game:GetService("Selection"):Get()
end
function sdk.requireSelection(className)
 local items = sdk.selection()
 assert(#items > 0, "Select at least one object in Studio")
 if className then
  for _, item in ipairs(items) do assert(item:IsA(className), "Every selected object must be a " .. className) end
 end
 return items
end
function sdk.defer(callback)
 assert(type(callback) == "function", "Cleanup must be a function")
 table.insert(cleanup, callback)
end
function sdk.track(resource)
 assert(typeof(resource) == "Instance" or typeof(resource) == "RBXScriptConnection", "Expected Instance or connection")
 sdk.defer(function()
  if typeof(resource) == "RBXScriptConnection" then resource:Disconnect() else resource:Destroy() end
 end)
 return resource
end
