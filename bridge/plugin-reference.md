# Nesia hosted plugin SDK v1

Full custom plugins are installed in the Studio-local Nesia library and opened
from Custom Plugins. They need Nesia installed, but need no bridge, AI, terminal
or network after installation unless their own features use network services.
Library/settings are local to this Studio user and shared across places. They
are not inserted into the game or automatically published. Export JSON backups.
Do not use legacy save_custom_plugin for requests for a full plugin.

## Package

JSON: {"format":"nesia-plugin-v1","id":"my-tool","name":"My Tool",
"description":"Purpose","version":1,"entry":"main","files":{"main":"return function(ctx) ... end"}}

IDs/module names: ASCII letters, digits, underscore, hyphen, 1–80 characters.
Maximum 32 modules, 300 KB total source; library maximum 3 MB including rollback
copies/settings. Every module must return a value. `require("module-name")`
loads a module from this package (cached; circular imports rejected). External
asset-ID require is not part of this package loader. Assets may still be used
through ordinary Roblox APIs, which can require network access.

Entry returns function(ctx), called once on Open. It may return a cleanup
function. Build persistent UI inside entry, not at module top level. Installed
packages do not start automatically; users open them from Nesia. Opening an
already running package reveals its existing panels. Stop/disable/update/remove
and Nesia unload clean resources registered with ctx. Closing a panel hides it;
Stop is the explicit lifecycle action. Enabling does not start it.

## Host API

- ctx.id, ctx.version: installed package identity.
- ctx.plugin (also the global `plugin`): limited view of the host Plugin. It
  offers CreateToolbar, CreateDockWidgetPluginGui(Async), CreatePluginAction,
  CreatePluginMenu, GetMouse, Activate/Deactivate, IsActivated(WithExclusiveMouse),
  Select/GetSelectedRibbonTool, OpenScript, OpenWikiPage, PromptForExistingAssetId,
  StartDrag, Unloading, Deactivation, CollisionEnabled, GridSize, and
  GetSetting/SetSetting scoped to this package. The instance tree and Nesia's own
  settings are not available. Prefer wrappers below so cleanup is tracked.
- Package code has no access to `script`, `getfenv`/`setfenv`, `debug` (except
  traceback/profilebegin/profileend) or Nesia's `_G`; `_G` is private per package.
- ctx.panel(key, title, width?, height?): creates a tracked DockWidgetPluginGui.
  Give each panel a unique stable key. Parent Frames/buttons/etc into this panel.
- ctx.connect(signal, callback): tracked connection; callback errors go to logs.
- ctx.track(instanceOrConnection): destroy/disconnect when stopping. Track only
  plugin resources, never persistent game content the plugin creates.
- ctx.defer(callback): cleanup in reverse registration order.
- ctx.getSetting(key, fallback), ctx.setSetting(key, value): namespaced persistent
  JSON-compatible settings. Setting keys follow ID rules. Do not store Instances,
  functions, credentials, or unbounded data. Settings survive stop and updates.
- ctx.log(message): bounded session log, inspect using list_hosted_plugins.
- ctx.undo(label, callback): edit-mode mutation recorded as an Undo transaction.
  If recording cannot begin, callback does not run. Partial edits on callback
  failure are committed to Undo so they can be undone, then error is rethrown.

Use ctx.connect rather than untracked :Connect. Avoid task.spawn and raw
background coroutines unless you implement shutdown via ctx.defer. There is no
hard cancellation of stuck code. Raw ctx.plugin/Roblox calls can escape lifecycle
tracking: the author is responsible for registering created resources. No
sandbox is promised. Disabling cannot forcibly terminate arbitrary Luau loops.

## AI workflow

1. Read this reference and inspect relevant selection/scripts. Identify inputs,
   UI, persisted options, actions and observable expected results.
2. Use exact documented API names. Check current Creator Hub for unknown APIs.
   Bundled rbxui metadata is a GUI-property subset, not a full engine API database.
3. list_hosted_plugins/read_hosted_plugin before updates. Build a complete package;
   validate every selection before mutating and use ctx.undo for edit actions.
4. manage_hosted_plugin install with JSON package. Updates require expectedVersion
   equal to installed version, and a greater new package version. Studio compiles
   all modules before storing; this does not validate runtime behavior or API use.
5. Open if requested execution is appropriate. Inspect logs and actual Studio UI
   and object state. Fix failures with a versioned update. Test stop/reopen and
   persistence as well as the main action; confirm offline behavior by operating
   the installed plugin with bridge disconnected. Never claim unperformed tests.
6. A timeout has unknown execution status. Inspect list/logs/Studio before retrying.
   Rollback restores one previous package; it stops execution and preserves settings.
   Export before remove: remove deletes local package, rollback and settings.

Official references:
https://create.roblox.com/docs/reference/engine/classes/Plugin
https://create.roblox.com/docs/reference/engine/classes/DockWidgetPluginGui
https://create.roblox.com/docs/reference/engine/classes/ScriptEditorService
https://create.roblox.com/docs/reference/engine/classes/ChangeHistoryService

For open-script editing use ScriptEditorService:GetEditorSource and
UpdateSourceAsync, preserving concurrent edits; update callbacks must not yield.
A hosted plugin uses Nesia's Plugin identity, not a separately installed Roblox
plugin identity. Offline distribution is a package JSON imported into Nesia.

## Complete example

See the shipped `custom-plugin-src/examples/selection-tools.json` package.
Its main module creates an offline dock panel with persistent options, handles
selection changes, anchors selection inside Undo, and cleans tracked resources.
AI can request the example through hosted_plugin_example.


## Installation conflict recovery

For a NEW id, omit expectedVersion or pass 0. package.version is the version to
install (normally 1), not expectedVersion. For an UPDATE, read_hosted_plugin
first; expectedVersion must equal the installed version and package.version
must be greater. Never guess the installed version.

LIBRARY_STALE: run manage_hosted_plugin with operation refresh (no id), then
list/read again. Refresh reads Studio settings and stops active plugins only
when their package changed, was removed, or became disabled. It preserves the
editor text; export/read the current package before applying an update.
PACKAGE_VERSION_CONFLICT / PACKAGE_VERSION_NOT_INCREASED / PACKAGE_NOT_INSTALLED:
correct the arguments using the actual installed state; restarting Studio does
not repair incorrect version arguments. Do not blindly retry. No project
mutation can be inferred from an error alone if other operations already ran.


## Diagnosing the reported Studio errors

- `pairs: table expected, got string`: inspect the exact variable, not just its
  apparent contents. JSON text must be JSONDecode'd, then checked with
  `assert(type(value) == "table")`. JSON may decode to a string/number too.
  Library settings are serialized internal storage; use hosted plugin tools
  and ctx.getSetting rather than reading host internals with pairs.
- CSG/DataModel error: temporary operands must be descendants of game before
  calling CSG (use a tracked Workspace staging Folder). Preserve existing source
  parts until results are valid and parented. Cleanup temporary inputs on failure.
  GeometryService operations return collections; do not assume the same result
  shape as BasePart:UnionAsync. Check the exact method's current reference.
- `CreateEditableMeshFromPartAsync` unavailable: do not invent a replacement
  signature. For a MeshPart the documented input is its MeshContent:

```lua
assert(meshPart:IsA("MeshPart"), "Select a MeshPart")
local ok, mesh = pcall(function()
 return game:GetService("AssetService"):CreateEditableMeshAsync(meshPart.MeshContent)
end)
assert(ok and mesh, "Could not load editable mesh: " .. tostring(mesh))
ctx.defer(function() mesh:Destroy() end)
```

This does not convert a regular Part or UnionOperation into editable mesh.
Permissions, content availability and memory limits can still prevent loading.
Reference: https://create.roblox.com/docs/reference/engine/classes/AssetService
After any failure inspect state before retrying; an error does not imply rollback.
