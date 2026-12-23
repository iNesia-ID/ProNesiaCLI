//! Tool yang bisa dipakai AI (tab AI) dan CLI luar lewat MCP (`pronesia2 mcp`).
//! Nama dan argumen mengikuti tools.mjs v1 supaya prompt dan kebiasaan model tetap sama.
use crate::app::App;
use crate::buildkit;
use crate::buildspec;
use crate::changes::{normalize_path, validate};
use crate::flow;
use crate::luaucheck;
use crate::projectmap;
use crate::rbxui;
use crate::scenario::{self, Side, Step};
use crate::scriptedit;
use crate::skills;
use crate::studio_mcp::{self, Image};
use crate::util::*;
use crate::views;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

pub struct ToolCtx {
    pub app: Arc<App>,
    pub project: String,
    /// direct, review atau plan
    pub mode: String,
    pub chat: Option<String>,
}

fn s(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}
fn path_schema(description: &str) -> Value {
    json!({ "type": "array", "items": { "type": "string" }, "description": description })
}
fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({ "name": name, "description": description,
            "inputSchema": { "type": "object", "properties": properties, "required": required } })
}

/// Tool yang mengubah sesuatu; diblokir di mode plan.
pub const CHANGING: &[&str] = &[
    "propose_change",
    "edit_script",
    "run_luau",
    "ui_install",
    "anim_build",
    "anim_nesia",
    "manage_hosted_plugin",
    "save_custom_plugin",
    "run_custom_plugin",
    "save_skill",
    "save_checkpoint",
    "remember_work",
    "playtest",
    "run_scenario",
    "draw_flow",
];
/// Tool yang hanya menaruh usulan di tab Perubahan (mode review) atau langsung menerapkannya (mode direct).
pub const PROPOSALS: &[&str] = &["propose_change", "edit_script"];
/// Nama yang juga dicocokkan oleh pola hook, daftar --allow dan daftar tool sub-agen: edit_script adalah cara lain
/// mengusulkan perubahan script, jadi aturan yang ditulis untuk propose_change juga berlaku untuknya.
pub fn names_for(name: &str) -> Vec<&str> {
    if name.eq_ignore_ascii_case("edit_script") {
        vec![name, "propose_change"]
    } else {
        vec![name]
    }
}
/// Tool yang perlu persetujuan pengguna di tab AI (kecuali sudah diizinkan untuk chat ini).
pub const NEEDS_APPROVAL: &[&str] = &["run_luau", "run_scenario", "ui_install", "anim_build", "anim_nesia", "manage_hosted_plugin", "run_custom_plugin"];

pub fn definitions() -> Vec<Value> {
    vec![
        tool("get_context", "Project memory: document.md, pinned docs, checkpoint, work notes and the list of enabled skills. Read it (section \"work\") before project work.", json!({ "section": s("Optional: \"work\", \"docs\", \"skills\" or \"flow\"") }), &[]),
        tool("project_tree", "Live instance tree of the open place in Roblox Studio. Without path: all main services. depth 1-4. Instances that share a name with a sibling get a number in their path (\"Pohon[2]\" = the second child named Pohon): use those paths as given, and read the tree again after adding, removing or renaming such instances, because the numbers can shift.", json!({ "path": path_schema("Optional start path, e.g. [\"Workspace\",\"Map\"]"), "depth": { "type": "integer", "minimum": 1, "maximum": 4 } }), &[]),
        tool("search_scripts", "Find scripts whose name or source contains text (case-insensitive). Returns path, line and a snippet.", json!({ "query": s("Text to find") }), &["query"]),
        tool("read_script", "Read a script's source (max 200 lines per call). Read before proposing a change; keep the full original for expectedSource.", json!({ "path": path_schema("Script path, e.g. [\"ServerScriptService\",\"Main\"]"), "startLine": { "type": "integer" }, "lineCount": { "type": "integer" } }), &["path"]),
        tool("get_selection", "Instances currently selected in Studio.", json!({}), &[]),
        tool("audit_place", "Security, data and performance audit of every script in the place: RemoteEvent handlers that never validate arguments, clients that send prices or change leaderstats, backdoors from free models (require(id), loadstring, hidden byte strings), DataStore calls without pcall or BindToClose, work every frame, wait() loops and Touched without debounce. Read-only; returns each finding with script and line. Findings are patterns to check, not proof: read the script before fixing.", json!({}), &[]),
        tool("project_map", "Map of every script in the place: server, client and module scripts with their line count, first comment, exported functions, which modules they require and who requires them, the RemoteEvents/Bindables each one uses, and possible problems (a remote fired but never handled, two modules with the same name). Call it once at the start of project work, before writing a new script or system, so you reuse what exists. Read-only; a map younger than 2 minutes is reused unless refresh is true.",
            json!({ "refresh": { "type": "boolean", "description": "Read Studio again even if a recent map exists (after you added or removed scripts)" } }), &[]),
        tool("list_docs", "List the project documents (document.md and docs/*.md).", json!({}), &[]),
        tool("read_doc", "Read one project document.", json!({ "name": s("Document name, e.g. document.md") }), &["name"]),
        tool("search_roblox_docs", "Search the official Roblox documentation (create.roblox.com/docs: guides and the engine API reference) and the Roblox DevForum. Returns titles with what to pass to read_roblox_doc. For a known API name call read_roblox_doc directly.", json!({ "query": s("What to look for, e.g. \"tween a model\" or \"DataStore limits\""), "source": { "type": "string", "enum": ["all", "docs", "devforum"], "description": "Default all" } }), &["query"]),
        tool("read_roblox_doc", "Read official Roblox documentation: an engine API name (TweenService, TweenService:Create, Players.PlayerAdded, BasePart.Anchored, Enum.Material, CFrame.new, task.wait), a create.roblox.com/docs page URL or path (e.g. \"scripting/events\"), or a devforum.roblox.com topic URL. Only these Roblox sites can be read.", json!({ "target": s("API name, docs URL/path or DevForum topic URL") }), &["target"]),
        tool("read_attachment", "Read lines of a text/code file the user attached (id from the <attached_file> tag or the attachment list). Use it for the parts that were cut off from the message.", json!({ "id": s("Attachment id"), "startLine": { "type": "integer", "minimum": 1 }, "lineCount": { "type": "integer", "minimum": 1, "maximum": 600 } }), &["id"]),
        tool("read_skill", "Load a skill's instructions (SKILL.md) before work that matches its description.", json!({ "id": s("Skill id from get_context skills") }), &["id"]),
        tool("read_skill_file", "Read a reference file of a skill, e.g. references/example.md.", json!({ "id": s("Skill id"), "file": s("Relative file path") }), &["id", "file"]),
        tool("save_skill", "Save a reusable custom skill (playbook) for this place. description = one sentence saying WHEN to use it; instructions = Markdown body. Pass id only to update a custom skill.", json!({ "name": s("Short title"), "description": s("When the AI should load this skill"), "instructions": s("Full Markdown body"), "id": s("Optional id of an existing custom skill") }), &["name", "description", "instructions"]),
        tool("propose_change", "Stage a script update, new instance, or document update. In review mode the user applies it in the Changes tab; in direct mode it is applied at once. Read original content first and give the complete expectedSource for conflict detection.", json!({
            "kind": { "type": "string", "enum": ["update_script", "create_instance", "update_document"] },
            "path": path_schema("update_script: script path"), "parent": path_schema("create_instance: parent path"),
            "docName": s("update_document only: target document (default document.md). expectedSource \"\" creates a new one."),
            "name": s("New instance name"), "className": s("Folder, Model, Part, RemoteEvent, RemoteFunction, BindableEvent, BindableFunction, Script, LocalScript, ModuleScript, ScreenGui, Frame, TextLabel or TextButton"),
            "source": s("Full proposed source"), "expectedSource": s("Full original source"), "reason": s("Explain the change"),
        }), &["kind", "reason"]),
        tool("edit_script", "Change part of an existing script by exact text replacement: the preferred way to edit a script, because you send only the lines that change. Each edit replaces oldText with newText; oldText is copied exactly from read_script (same indentation, without line numbers) and must match one place in the script (add a neighbouring line to make it unique, or set replaceAll). Edits apply in order; if one does not match, nothing is applied. The current source is read from Studio and the result goes through the same review/direct flow as propose_change, with expectedSource filled in for you. Use propose_change update_script only to rewrite most of a script.", json!({
            "path": path_schema("Script path, e.g. [\"ServerScriptService\",\"Main\"]"),
            "edits": { "type": "array", "minItems": 1, "maxItems": 50, "items": { "type": "object", "properties": {
                "oldText": s("Exact current text to replace (one or more whole lines is safest)"), "newText": s("Replacement text (\"\" deletes)"),
                "replaceAll": { "type": "boolean", "description": "Replace every match instead of requiring exactly one" } }, "required": ["oldText", "newText"] } },
            "reason": s("Explain the change"),
        }), &["path", "edits", "reason"]),
        tool("check_luau", "Compile Luau with Studio's own Luau compiler and list common Roblox mistakes (deprecated wait/spawn/delay, LocalPlayer on the server, LocalScript where it does not run, ModuleScript without return, busy loops). Read-only. Give code, or path of a script in Studio. propose_change and edit_script already run this check on scripts and refuse code that does not compile.", json!({
            "code": s("Luau source to check"), "path": path_schema("Or: a script in Studio to check"),
            "className": { "type": "string", "enum": ["Script", "LocalScript", "ModuleScript"], "description": "Optional: what kind of script the code is for" },
        }), &[]),
        tool("change_status", "Status of a proposal you staged (pending, applying, applied, rejected, failed).", json!({ "id": s("Proposal id") }), &["id"]),
        tool("update_tasks", "Show the user a live task checklist for the current job. Send the full list each time a task starts (active) or finishes (done).", json!({ "tasks": { "type": "array", "maxItems": 30, "items": { "type": "object", "properties": { "title": s("Short task title"), "status": { "type": "string", "enum": ["pending", "active", "done"] } }, "required": ["title", "status"] } } }), &["tasks"]),
        draw_flow_definition(),
        tool("read_flow", "List flow boards, or read one board (nodes and links) before editing it with draw_flow mode \"merge\".", json!({ "board": s("Board name or id; omit to list boards") }), &[]),
        tool("run_luau", "Run Luau in the Studio edit DataModel to build or inspect things (one Undo step). print() output and the returned value come back. The Build kit for 3D models is preloaded when the code uses Build. (API: read_skill(\"roblox-3d-modeling\")). Needs the user's approval.", json!({ "code": s("Luau code") }), &["code"]),
        tool("inspect_build", "Quality report of a 3D model in Studio: size in studs, part count, groups, materials, and issues to fix (floating parts, duplicates/z-fighting, walls not 0.5 thick, unanchored, tiny parts). Read-only. path = the model; omitted = the model selected in Studio.",
            json!({ "path": path_schema("Model path, e.g. [\"Workspace\",\"Rumah\"]"),
                "expect": { "type": "object", "description": "Optional plan to check the model against, written BEFORE building: { size: [width, height, depth] in studs (a player is 5 tall, a door 4x7, a storey 10-12), parts: [min, max], bottom: y of the ground (usually the top of the baseplate), tolerance: 0.15 }. The result lists what differs and how to fix it.",
                    "properties": { "size": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 }, "parts": { "type": "array", "items": { "type": "integer" }, "minItems": 2, "maxItems": 2 }, "bottom": { "type": "number" }, "tolerance": { "type": "number" } } } }), &[]),
        // GUI (pipeline RbxUI Studio): layar ditulis sebagai dokumen rbxui, pohon JSON Instance Roblox asli. Sama dengan v1.
        tool("ui_install", "Build a GUI in Studio from an rbxui document (format in read_skill(\"roblox-ui-studio\")): checks it against the Roblox API, uploads attached images, creates the ScreenGuis in StarterGui (old ones of the same name go to ServerStorage.RbxUI_Backup) and installs the RbxUINative LocalScript (auto-scale, open/close interactions, button effects). One Undo step. Image values: rbxassetid://… or attachment:<id> of an image the user attached (uploaded to Roblox automatically). After it, take a screenshot and compare with the request and the checklist. Needs the user's approval.",
            json!({ "rbxui": s("The rbxui document as valid JSON text (double quotes, commas between items): {\"format\":\"rbxui\",\"version\":1,\"name\":…,\"screens\":[ScreenGui…]} (a bare ScreenGui also works)") }), &["rbxui"]),
        tool("ui_check", "Check an rbxui document without installing it: official Roblox API (classes, properties, enum values, value types), duplicate names, and checklist rules (AnchorPoint, Scale vs Offset at the top level, text size, touch targets).",
            json!({ "rbxui": s("The rbxui document as JSON text") }), &["rbxui"]),
        tool("ui_pull", "Read existing ScreenGuis from StarterGui as one rbxui document — do this before redesigning or editing a GUI, change the JSON, then ui_install it. names omitted = the ScreenGui selected in Studio.",
            json!({ "names": { "type": "array", "items": s("ScreenGui name in StarterGui") } }), &[]),
        tool("ui_list", "List the ScreenGuis in StarterGui (instance count, whether they were made with rbxui).", json!({}), &[]),
        tool("ui_examples", "Complete, validated example GUIs in rbxui format (shop, inventory, HUDs, daily reward, settings, loading screen, rebirth popup, codes, summon banner, crafting bench, collection index…). Omit id to list them; pass id to get one as a template to adapt (their design notes are in the roblox-ui-studio skill references).",
            json!({ "id": s("Example id from the list, e.g. \"shop\"") }), &[]),
        tool("anim_rig", "Describe a rig's joints (Motor6D) for animation. path = rig model; omitted = the selected rig.", json!({ "path": path_schema("Rig path") }), &[]),
        tool("anim_build", "Build and save a KeyframeSequence animation on a rig from keyframes (poses per joint). Needs the user's approval.", json!({ "path": path_schema("Rig path"), "animation": { "type": "object", "description": "{ name, loop, priority, keyframes: [{ time, poses: { JointName: { rotation: [x,y,z], position: [x,y,z], easing } } }] }" } }), &["animation"]),
        tool("anim_nesia", "Use the full native Nesia workspace (the ProNesia Animator plugin). operation open opens the editor directly without activation. status returns native action names and enabled state. action delegates to the original action with the active Nesia selection/project; inspect status first. Does not bypass disabled actions, focus or save prompts.",
            json!({ "operation": { "type": "string", "enum": ["open", "status", "action"] }, "action": s("Native action name returned by status"), "data": s("Optional action arguments as JSON text") }), &["operation"]),
        tool("hosted_plugin_example", "Read a complete offline plugin package with two modules, a dock panel, persistent settings, selection handling and Undo. Reference example, not proof of live execution.", json!({}), &[]),
        tool("list_hosted_plugins", "List installed offline Studio plugins, versions, enabled/running state and recent lifecycle/event logs. These live in Studio settings, not the project folder.", json!({}), &[]),
        tool("read_hosted_plugin", "Export an installed hosted plugin package including all Luau modules before updating it.", json!({ "id": s("Package id") }), &["id"]),
        tool("manage_hosted_plugin", "Install or manage a complete offline Studio plugin hosted by Nesia. Read custom_plugin_reference first. Install validates and compiles all modules without executing. For NEW packages omit expectedVersion or pass 0. For updates read the installed package, pass its current expectedVersion and increase package.version. operation refresh reloads the Studio library without a restart; it does not resolve conflicting edits automatically. Open starts the plugin and may modify Studio. Removing deletes package/settings; export first if a backup is needed.", json!({
            "operation": { "type": "string", "enum": ["install", "open", "stop", "toggle", "rollback", "remove", "refresh"] },
            "id": s("Package id (not for install/refresh)"),
            "package": s("Install only: JSON text {format:\"nesia-plugin-v1\",id,name,description,version,entry,files:{main:\"return function(ctx) ... end\"}}"),
            "expectedVersion": { "type": "integer", "description": "Install updates only: currently installed version" },
            "enabled": { "type": "boolean", "description": "Toggle only" } }), &["operation"]),
        tool("custom_plugin_reference", "Read the custom command SDK, constraints, examples and verification workflow. Read before creating plugins.", json!({}), &[]),
        tool("check_custom_plugin", "Compile a saved command with its SDK in connected Studio without executing it. Does not verify API availability or behavior.", json!({ "id": s("Saved plugin id") }), &["id"]),
        tool("list_custom_plugins", "List project custom Luau commands, including code, enabled state and version.", json!({}), &[]),
        tool("save_custom_plugin", "Create or update a reusable Luau command in Custom Plugins. Saving does not execute code. Commands run in Studio edit mode with ordinary Studio permissions, not a sandbox. Use finite commands, not persistent event listeners. For updates read the existing version first.", json!({ "id": s("Existing plugin id"), "name": s("Title"), "description": s("Purpose"), "code": s("Complete Luau command"), "expectedVersion": { "type": "integer" } }), &["name", "code"]),
        tool("run_custom_plugin", "Execute an enabled custom command in Studio. May modify the place; recorded through the existing Undo mechanism.", json!({ "id": s("Plugin id") }), &["id"]),
        tool("studio_output", "Read the Roblox Studio Output / console (edit and Play mode), newest last: prints, warnings and errors. Use it after a playtest or a change to check for errors.", json!({ "limit": { "type": "integer", "minimum": 1, "maximum": 300 }, "errorsOnly": { "type": "boolean" } }), &[]),
        tool("playtest", "Start or stop a playtest in Roblox Studio (like pressing Play / Stop). action \"test\" starts Play, waits `seconds` (default 6), returns the Output and stops again: use it to verify scripts after a change. Its summary lists each distinct error and warning once, with the edit-mode script path and line to read (copies running under Players are mapped back to StarterPlayerScripts, StarterGui or StarterPack). Uses Studio's built-in MCP server.", json!({
            "action": { "type": "string", "enum": ["start", "stop", "test"] }, "seconds": { "type": "integer", "minimum": 1, "maximum": 60, "description": "test only: how long to play before reading the Output" },
        }), &["action"]),
        tool("run_scenario", "Scenario test with a bot player: starts a playtest, waits for the player's character, runs the steps in order and stops the playtest again (the place goes back to how it was; DataStore writes and HTTP calls made by your code are real, so do not write player data). Steps: {do:\"walk_to\", target: instance path like \"Workspace.Shop.Door\" or [x,y,z]} walks the character there; {do:\"server\"|\"client\", code} runs Luau on that side (set up state, fire a remote as the player, click a button with code); {do:\"expect\", on:\"server\"|\"client\", code:\"return <condition>\"} passes when the code returns a truthy value; {do:\"wait_until\", on, code, timeout} waits for a condition; {do:\"wait\", seconds}; {do:\"studio\", tool:\"user_keyboard_input\"|\"user_mouse_input\"|\"character_navigation\"|\"get_studio_state\"|\"screen_capture\", args} sends real input through Studio (args as that Roblox Studio tool defines them); {do:\"screenshot\"}. Code is a function body: use return for a value; on the client, game.Players.LocalPlayer is the bot. Returns pass/fail for each step plus the errors in the Output. With name, the scenario is saved for this place; run_scenario with only name runs a saved one again (do that after changing the scripts it covers). Needs Studio's built-in MCP server.", json!({
            "name": s("Optional name to save the scenario under, or the saved scenario to run"),
            "description": s("What the scenario checks, in one line (saved with it)"),
            "steps": { "type": "array", "maxItems": scenario::MAX_STEPS, "items": { "type": "object", "properties": {
                "do": { "type": "string", "enum": ["walk_to", "server", "client", "expect", "wait_until", "wait", "studio", "screenshot"] },
                "on": { "type": "string", "enum": ["server", "client"], "description": "expect and wait_until: where to run (default server)" },
                "code": s("Luau function body"), "target": { "description": "walk_to: instance path or [x, y, z]" },
                "seconds": { "type": "number" }, "timeout": { "type": "number", "description": "wait_until and walk_to: seconds (default 10 and 15)" },
                "tool": s("studio: Roblox Studio tool name"), "args": { "type": "object", "description": "studio: that tool's arguments" },
                "label": s("Short description shown in the result") }, "required": ["do"] } },
            "save": { "type": "boolean", "description": "Save under name (default true when name and steps are given)" },
        }), &[]),
        tool("list_scenarios", "Saved scenario tests of this place: name, description, number of steps and the last result. Run one again with run_scenario name.", json!({}), &[]),
        tool("studio_screenshot", "Take a screenshot of the Roblox Studio viewport (edit or Play mode) and look at it. Use it when the user asks you to look, check how something looks, or after building something visual. With views (edit mode), the camera frames one model from each angle and you get one sheet with all angles, then the camera goes back: use it after a 3D build to compare the model with the request or the reference image, part by part.", json!({
            "target": { "type": "string", "enum": ["viewport", "window"], "description": "viewport (default) or the whole Studio window" },
            "views": { "type": "array", "items": { "type": "string", "enum": ["front", "back", "left", "right", "top", "iso", "all"] }, "maxItems": 6,
                "description": "Optional angles: front = the model's -Z side (a part's front face), right = +X, top = from above with the front at the bottom, iso = front-right from above; all = front, right, top, iso" },
            "model": path_schema("With views: the model or part to frame, e.g. [\"Workspace\",\"Rumah\"]; omitted = the one selected in Studio"),
        }), &[]),
        tool("save_checkpoint", "Save a short checkpoint of where the work stands (replaces the previous one).", json!({ "text": s("What is done, what is next") }), &["text"]),
        tool("remember_work", "Save a short handoff note for the next session (kept: last 20 notes).", json!({ "note": s("Short note") }), &["note"]),
    ]
}

/// draw_flow sama dengan v1: menggambar langsung di tab Flow.
fn draw_flow_definition() -> Value {
    let description = [
        "Draw a professional flowchart / game-design diagram directly on the Flow tab (applied immediately; the user can edit it there).",
        "Use it whenever the user asks for a flow, flowchart, alur, diagram, game loop, player journey, UI/screen flow, state machine, client-server sequence or system architecture. Do not draw diagrams as text instead.",
        "Design like a senior game designer: one clear start, end/exit points, decisions phrased as questions with labelled outgoing links (Yes/No), loops drawn back explicitly, lanes for actors (Player / Client / Server), data tables for stats and economy.",
        "Node kinds: start, end, process (action/step), decision, screen (UI screen), system (server system/module/service), event (RemoteEvent/signal/trigger), data (table or DataStore; rows like \"Sword | 25 dmg | 100 coins\"), note (annotation), lane (swimlane; put nodes in it with node.lane = lane id).",
        "Labels: short (max ~40 chars); explanations go in detail. Never give coordinates; layout is automatic. Use one board per topic (board name, created if missing).",
        "mode \"replace\" (default) draws the whole board; \"merge\" adds/updates nodes and links by id and deletes ids listed in remove. A Mermaid flowchart may be given in mermaid instead of nodes/edges.",
    ]
    .join(" ");
    tool(
        "draw_flow",
        &description,
        json!({
            "board": s("Board name, e.g. \"Core loop\" or \"Shop purchase\". Created if it does not exist. Default: the first board."),
            "mode": { "type": "string", "enum": ["replace", "merge"] },
            "direction": { "type": "string", "enum": ["TB", "LR"], "description": "TB = top to bottom (default), LR = left to right (good for swimlanes/timelines)" },
            "nodes": { "type": "array", "items": { "type": "object", "properties": {
                "id": s("Short unique id: letters, digits, _ or -"), "label": s("Short text shown in the shape"), "kind": { "type": "string", "enum": flow::KINDS },
                "lane": s("Id of the lane node this node belongs to"), "detail": s("Longer explanation shown in the inspector"),
                "rows": { "type": "array", "items": s("Table row; separate columns with |") }, "color": { "type": "string", "enum": flow::COLORS },
                "path": s("Optional linked Studio script path as a JSON array string"),
            }, "required": ["id", "label"] } },
            "edges": { "type": "array", "items": { "type": "object", "properties": {
                "from": s("Node id"), "to": s("Node id"), "label": s("Condition or data, e.g. Yes / No / \"on touch\""),
                "style": { "type": "string", "enum": ["solid", "dashed", "dotted"], "description": "dashed = async/optional/background" },
                "arrow": { "type": "string", "enum": ["end", "both", "none"] },
            }, "required": ["from", "to"] } },
            "remove": { "type": "array", "items": s("Node id, link id, or \"from->to\"") },
            "mermaid": s("Optional Mermaid flowchart source (shapes, subgraph lanes, |labels|, -.-> dashed)"),
            "layout": { "type": "string", "enum": ["auto", "keep"], "description": "auto = re-arrange everything; keep = keep current positions (default for merge)" },
        }),
        &[],
    )
}

/// Peringatan tanpa nomor baris, untuk membandingkan peringatan script lama dan baru.
fn strip_lines(warning: &str) -> &str {
    if warning.starts_with("line ") {
        warning.split_once(": ").map(|(_, rest)| rest).unwrap_or(warning)
    } else {
        warning
    }
}

fn studio_path(args: &Value, key: &str) -> Option<Vec<String>> {
    let parts = normalize_path(&args[key]);
    if parts.is_empty() {
        None
    } else {
        Some(parts.into_iter().take(30).collect())
    }
}

/// Semua tool untuk model: milik ProNesia plus tool Roblox Studio MCP (`roblox_*`) kalau server Studio aktif.
/// Kolom tambahan `original` dan `readOnly` dipakai di sini saja; lihat `public`.
pub async fn all_definitions(app: &App) -> Vec<Value> {
    let mut out = definitions();
    if app.studio_mcp.available() && !app.studio_mcp.cooling_down() {
        if let Ok(list) = app.studio_mcp.list_tools().await {
            let taken: Vec<String> = out.iter().map(|t| t["name"].as_str().unwrap_or("").to_string()).collect();
            out.extend(list.iter().filter_map(studio_mcp::as_pronesia_tool).filter(|t| !taken.iter().any(|n| t["name"] == n.as_str())));
        }
    }
    out
}

/// Definisi tool dalam bentuk MCP standar (name, description, inputSchema).
pub fn public(defs: &[Value]) -> Vec<Value> {
    defs.iter().map(|t| json!({ "name": t["name"], "description": t["description"], "inputSchema": t["inputSchema"] })).collect()
}

/// Perlu kartu persetujuan di tab AI: run_luau, anim_build, dan tool Studio yang mengubah place.
pub fn needs_approval(name: &str, defs: &[Value]) -> bool {
    NEEDS_APPROVAL.contains(&name) || (name.starts_with("roblox_") && !defs.iter().any(|t| t["name"] == name && t["readOnly"] == true))
}

/// Ambil gambar dari hasil tool (kunci `_images`), sisanya tetap teks untuk model.
pub fn take_images(value: &mut Value) -> Vec<Image> {
    let images = value.as_object_mut().and_then(|m| m.remove("_images")).and_then(|v| v.as_array().cloned()).unwrap_or_default();
    images
        .iter()
        .filter_map(|i| Some(Image { mime: i["mimeType"].as_str().unwrap_or("image/png").to_string(), data: i["data"].as_str()?.to_string() }))
        .collect()
}

fn with_images(text: String, images: Vec<Image>) -> Value {
    let list: Vec<Value> = images.into_iter().take(2).map(|i| json!({ "mimeType": i.mime, "data": i.data })).collect();
    json!({ "result": text, "_images": list })
}

/// Pembungkus start_stop_play: argumennya dibaca dari skema tool Studio (biasanya is_start).
fn play_args(schema: Option<Value>, start: bool) -> Value {
    let props = schema.as_ref().and_then(|s| s["properties"].as_object().cloned()).unwrap_or_default();
    let key = if props.contains_key("is_start") {
        "is_start".to_string()
    } else {
        props.iter().find(|(_, v)| v["type"] == "boolean").map(|(k, _)| k.clone()).unwrap_or_else(|| "is_start".into())
    };
    let mut args = json!({});
    args[key] = json!(start);
    for (name, prop) in &props {
        if let Some(options) = prop["enum"].as_array() {
            if let Some(play) = options.iter().find(|o| o.as_str().map(|s| s.eq_ignore_ascii_case("play")).unwrap_or(false)) {
                args[name.as_str()] = play.clone();
            }
        }
    }
    args
}

impl ToolCtx {
    fn hints(&self) -> Vec<String> {
        let label = self.app.hub.places().into_iter().find(|p| p["project"] == self.project.as_str()).and_then(|p| p["name"].as_str().map(String::from));
        let mut hints = vec![self.project.trim_start_matches("place_").to_string()];
        hints.extend(label);
        hints
    }

    async fn studio_tool(&self, name: &str, args: Value, seconds: u64) -> R<studio_mcp::RichResult> {
        self.app.studio_mcp.call_for(&self.hints(), name, args, Duration::from_secs(seconds)).await
    }

    /// Output Studio tanpa baris hasil tes skenario (itu catatan alat, bukan milik game).
    async fn console_text(&self) -> Option<String> {
        self.console_raw().await.map(|c| c.lines().filter(|l| !scenario::is_marker(l)).collect::<Vec<_>>().join("\n"))
    }

    async fn console_raw(&self) -> Option<String> {
        if !self.app.studio_mcp.available() || self.app.studio_mcp.cooling_down() {
            return None;
        }
        self.studio_tool("get_console_output", json!({}), 20).await.ok().map(|r| r.text)
    }

    async fn play(&self, start: bool) -> R<String> {
        let schema = self.app.studio_mcp.schema("start_stop_play").await;
        Ok(self.studio_tool("start_stop_play", play_args(schema, start), 60).await?.text)
    }

    async fn screenshot(&self, target: &str) -> R<Value> {
        let mut first_error = None;
        if target != "window" {
            match self.studio_tool("screen_capture", json!({}), 60).await {
                Ok(r) if !r.images.is_empty() => return Ok(with_images(r.text, r.images)),
                Ok(r) => first_error = Some(if r.text.is_empty() { "Studio returned no image".to_string() } else { r.text }),
                Err(e) => first_error = Some(e.message),
            }
        }
        let title = self.hints().get(1).cloned().unwrap_or_default();
        match crate::screens::capture_window(&self.app.store.root, &title).await {
            Ok(image) => {
                let note = match &first_error {
                    Some(e) => format!("Viewport capture was not available ({}), so this is the whole Studio window.", clip(e, 300)),
                    None => "Whole Studio window.".to_string(),
                };
                Ok(with_images(note, vec![image]))
            }
            Err(e) => Err(ApiError::bad(match first_error {
                Some(first) => format!("{first} Window capture also failed: {}", e.message),
                None => e.message,
            })),
        }
    }

    /// Satu gambar (viewport, atau jendela Studio kalau viewport tidak bisa) dan catatannya.
    async fn capture_one(&self, target: &str) -> R<(String, Image)> {
        let mut value = self.screenshot(target).await?;
        let image = take_images(&mut value).into_iter().next().ok_or_else(|| ApiError::bad("Studio returned no image"))?;
        Ok((value["result"].as_str().unwrap_or("").to_string(), image))
    }

    /// Model dari beberapa sudut dalam satu lembar kisi; kamera dikembalikan ke posisi semula, juga kalau gagal.
    async fn screenshot_views(&self, model: &[String], list: &[String], target: &str) -> R<Value> {
        let saved = self.luau_returned(views::save_code()).await?;
        let saved = saved.as_str().map(String::from).unwrap_or_else(|| saved.to_string());
        let mut images = Vec::new();
        let mut info = String::new();
        let mut note = String::new();
        let outcome: R<()> = async {
            for view in list {
                let framed = self.luau_returned(&views::view_code(model, view)).await?;
                if info.is_empty() {
                    info = framed.as_str().map(String::from).unwrap_or_else(|| framed.to_string());
                }
                // Beri Studio waktu menggambar ulang viewport dari posisi kamera yang baru.
                tokio::time::sleep(Duration::from_millis(350)).await;
                let (text, image) = self.capture_one(target).await?;
                if note.is_empty() && text.starts_with("Viewport capture was not available") {
                    note = format!(" {text}");
                }
                images.push(image);
            }
            Ok(())
        }
        .await;
        let restored = match views::restore_code(&saved) {
            Some(code) => self.luau_returned(&code).await.is_ok(),
            None => false,
        };
        outcome?;
        let sheet = views::stitch(&images)?;
        let camera = if restored { "The camera is back where it was." } else { "The camera could not be put back; tell the user." };
        Ok(with_images(
            format!(
                "{} view(s) of {info}, in one sheet left to right, top to bottom: {}. Compare it part by part with the request or the reference (silhouette, proportions, counts, colours, gaps, floating parts). {camera}{note}",
                images.len(),
                list.join(", ")
            ),
            vec![sheet],
        ))
    }

    async fn studio(&self, name: &str, args: Value) -> R<Value> {
        self.app.hub.command(&self.project, name, args).await
    }

    /// execute_luau tanpa langkah Undo; hasil = nilai yang dikembalikan kode (sama dengan v1: `returned`).
    async fn luau_returned(&self, code: &str) -> R<Value> {
        let result =
            self.app.hub.command_with_timeout(&self.project, "execute_luau", json!({ "code": code, "noUndo": true }), Duration::from_secs(120)).await?;
        Ok(match &result["returned"] {
            Value::Null => json!(""),
            returned => returned.clone(),
        })
    }

    /// Satu potong Luau di datamodel Server/Client selama playtest, hasilnya dibaca dari baris bertanda.
    async fn scenario_luau(&self, side: &Side, code: &str, schema: Option<&Value>) -> R<scenario::Outcome> {
        let nonce = random_hex(6);
        let args = scenario::luau_args(schema, &scenario::wrap(code, &nonce), side);
        let result = self.studio_tool("execute_luau", args, 40).await?;
        if let Some(outcome) = scenario::read(&result.text, &nonce) {
            return Ok(outcome);
        }
        if let Some(outcome) = self.console_raw().await.and_then(|c| scenario::read(&c, &nonce)) {
            return Ok(outcome);
        }
        Err(ApiError::bad(format!("Studio ran the code but sent back no result: {}", clip(&result.text, 300))))
    }

    /// Ulangi kode sampai mengembalikan nilai truthy atau waktu habis; hasil terakhir dikembalikan.
    async fn scenario_poll(&self, side: &Side, code: &str, timeout: f64, schema: Option<&Value>) -> R<(bool, scenario::Outcome)> {
        let until = std::time::Instant::now() + Duration::from_secs_f64(timeout);
        loop {
            let outcome = self.scenario_luau(side, code, schema).await?;
            if outcome.truthy {
                return Ok((true, outcome));
            }
            if std::time::Instant::now() >= until {
                return Ok((false, outcome));
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    /// Jalankan satu langkah; (status, keterangan). "error" menghentikan langkah berikutnya, "fail" tidak.
    async fn scenario_step(&self, step: &Step, schema: Option<&Value>, images: &mut Vec<Image>) -> R<(&'static str, String)> {
        Ok(match step {
            Step::Wait(seconds) => {
                tokio::time::sleep(Duration::from_secs_f64(*seconds)).await;
                ("pass", format!("waited {seconds}s"))
            }
            Step::Run { side, code } => {
                let o = self.scenario_luau(side, code, schema).await?;
                if o.ok {
                    ("pass", format!("returned {}", clip(&o.value, 200)))
                } else {
                    ("error", format!("error on the {}: {}", side.name().to_lowercase(), clip(&o.value, 300)))
                }
            }
            Step::Expect { side, code } => {
                let o = self.scenario_luau(side, code, schema).await?;
                match (o.ok, o.truthy) {
                    (true, true) => ("pass", format!("returned {}", clip(&o.value, 200))),
                    (true, false) => ("fail", format!("returned {}", clip(&o.value, 200))),
                    (false, _) => ("fail", format!("error: {}", clip(&o.value, 300))),
                }
            }
            Step::WaitUntil { side, code, timeout } => match self.scenario_poll(side, code, *timeout, schema).await? {
                (true, o) => ("pass", format!("returned {}", clip(&o.value, 200))),
                (false, o) if o.ok => ("fail", format!("still {} after {timeout}s", clip(&o.value, 200))),
                (false, o) => ("fail", format!("still failing after {timeout}s: {}", clip(&o.value, 300))),
            },
            Step::WalkTo { target, timeout } => {
                let code = scenario::walk_code(target);
                let until = std::time::Instant::now() + Duration::from_secs_f64(*timeout);
                loop {
                    let o = self.scenario_luau(&Side::Client, &code, schema).await?;
                    if !o.ok {
                        break ("error", format!("could not walk: {}", clip(&o.value, 300)));
                    }
                    let distance: f64 = o.value.parse().unwrap_or(f64::MAX);
                    if distance <= 4.0 {
                        break ("pass", format!("arrived ({distance} studs away)"));
                    }
                    if std::time::Instant::now() >= until {
                        break ("fail", format!("still {distance} studs away after {timeout}s (blocked, too far, or the path needs a jump)"));
                    }
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
            }
            Step::Studio { tool, args } => {
                let result = self.studio_tool(tool, args.clone(), 60).await?;
                images.extend(result.images);
                ("pass", clip(&result.text, 300))
            }
            Step::Screenshot => {
                let mut value = self.screenshot("viewport").await?;
                images.extend(take_images(&mut value));
                ("pass", "screenshot attached".into())
            }
        })
    }

    /// Tes skenario: Play, tunggu karakter, jalankan langkah, Stop, lalu laporan per langkah dan galat Output.
    pub async fn run_scenario(&self, name: &str, raw_steps: &Value) -> R<Value> {
        let steps = scenario::parse(raw_steps)?;
        check(
            self.app.studio_mcp.available(),
            "Scenario tests need Studio's built-in MCP server: in Studio open the Assistant, Manage MCP Servers, and turn on \"Enable Studio as MCP server\".",
        )?;
        let schema = self.app.studio_mcp.schema("execute_luau").await;
        let schema = schema.as_ref();
        let project = self.project.as_str();
        let before = self.app.hub.logs(project, 0, 3000).last().and_then(|r| r["seq"].as_u64()).unwrap_or(0);
        let begun = std::time::Instant::now();
        self.play(true).await?;
        let mut results: Vec<Value> = Vec::new();
        let mut images = Vec::new();
        let ready = self.scenario_poll(&Side::Client, scenario::CHARACTER_READY, 25.0, schema).await;
        let mut stop_reason = match ready {
            Ok((true, _)) => None,
            Ok((false, _)) => Some("the player's character did not spawn within 25 seconds".to_string()),
            Err(e) => Some(format!("could not run code in the playtest: {}", e.message)),
        };
        for (i, step) in steps.iter().enumerate() {
            let kind = raw_steps[i]["do"].as_str().unwrap_or("");
            let mut row = json!({ "step": i + 1, "do": kind });
            if let Some(label) = raw_steps[i]["label"].as_str().filter(|l| !l.trim().is_empty()) {
                row["label"] = json!(clip(label, 120));
            }
            if stop_reason.is_none() && begun.elapsed() > Duration::from_secs(scenario::MAX_SECONDS) {
                stop_reason = Some(format!("the scenario ran longer than {} seconds", scenario::MAX_SECONDS));
            }
            if let Some(reason) = &stop_reason {
                row["status"] = json!("skipped");
                row["detail"] = json!(format!("not run: {reason}"));
            } else {
                let (status, detail) = match self.scenario_step(step, schema, &mut images).await {
                    Ok(done) => done,
                    Err(e) => ("error", e.message),
                };
                if status == "error" {
                    stop_reason = Some(format!("step {} failed", i + 1));
                }
                row["status"] = json!(status);
                row["detail"] = json!(detail);
            }
            results.push(row);
        }
        let console = self.console_text().await;
        let stopped = self.play(false).await;
        let rows: Vec<Value> =
            self.app.hub.logs(project, before, 3000).iter().map(|r| json!({ "type": r["type"], "source": r["source"], "message": r["message"] })).collect();
        let problems = crate::playtest::problems(&rows, console.as_deref());
        let passed = results.iter().filter(|r| r["status"] == "pass").count();
        let failed = results.iter().filter(|r| r["status"] == "fail" || r["status"] == "error").count();
        let mut out = json!({ "result": scenario::summary_line(name, &results), "steps": results, "output": problems });
        if let Some(reason) = &stop_reason {
            if passed + failed == 0 {
                out["result"] = json!(format!("Scenario could not run: {reason}"));
            }
        }
        if let Err(e) = stopped {
            out["stopped"] = json!(format!("Could not stop the playtest: {}. Stop it with playtest action=stop.", e.message));
        }
        if !name.is_empty() {
            scenario::record(&self.app.store, project, name, passed, failed, now_ms())?;
        }
        if !images.is_empty() {
            let list: Vec<Value> = images.into_iter().take(2).map(|i| json!({ "mimeType": i.mime, "data": i.data })).collect();
            out["_images"] = json!(list);
        }
        Ok(out)
    }

    /// ui_install: cek dokumen, unggah gambar lampiran sekali per place, lalu bangun GUI lewat execute_luau.
    async fn ui_install(&self, args: &Value) -> R<Value> {
        let store = &self.app.store;
        let project = self.project.as_str();
        let (mut doc, mut warnings) = rbxui::parse_doc(&args["rbxui"])?;
        let checked = rbxui::check_doc(&doc);
        if !checked.errors.is_empty() {
            return Ok(json!({ "installed": false, "errors": checked.errors, "warnings": checked.warnings,
                "message": "Not installed: fix these errors and call ui_install again." }));
        }
        let mut map = rbxui::asset_map(store, project)?;
        let (mut uploaded, mut failed) = (Vec::new(), Vec::new());
        for reference in rbxui::image_refs(&doc) {
            if map[&reference].as_str().map(|a| !a.is_empty()).unwrap_or(false) {
                continue;
            }
            let Some(id) = rbxui::attachment_id_of(&reference) else { continue };
            match self.upload_image(&id).await {
                Ok((name, asset)) => {
                    uploaded.push(format!("{name} → {asset}"));
                    map[&reference] = json!(asset);
                }
                Err(e) => failed.push(format!("{reference}: {}", e.message)),
            }
        }
        if !uploaded.is_empty() {
            rbxui::save_asset_map(store, project, &map)?;
        }
        let missing = rbxui::resolve_images(&mut doc, &map);
        let code = rbxui::install_code(&doc)?;
        let result = self.app.hub.command_with_timeout(project, "execute_luau", json!({ "code": code }), Duration::from_secs(120)).await?;
        let screens: Vec<Value> = doc["screens"].as_array().map(|s| s.iter().map(|g| g["Name"].clone()).collect()).unwrap_or_default();
        let names: Vec<&str> = screens.iter().filter_map(Value::as_str).collect();
        store.journal(project, json!({ "kind": "ui", "summary": format!("Installed GUI {}", names.join(", ")) }))?;
        self.app.hub.wake();
        warnings.extend(checked.warnings);
        warnings.truncate(60);
        let mut out = json!({ "installed": true, "result": if result["returned"].is_null() { json!("") } else { result["returned"].clone() },
            "screens": screens, "warnings": warnings,
            "message": "Installed in StarterGui (Ctrl+Z undoes it). StarterGui shows in the edit viewport: take a screenshot, compare with the request/reference and the checklist, fix and install again." });
        if !uploaded.is_empty() {
            out["uploaded"] = json!(uploaded);
        }
        if !failed.is_empty() {
            out["uploadFailed"] = json!(failed);
        }
        if !missing.is_empty() {
            out["imagesLeftEmpty"] = json!(missing.into_iter().take(20).collect::<Vec<_>>());
            out["imageNote"] = json!("These images are not on Roblox: use rbxassetid://… or attachment:<id> of an image the user attached.");
        }
        Ok(out)
    }

    /// Unggah satu gambar (lampiran atau gambar yang disimpan tool) ke Roblox lewat connector. Hasil: (nama, rbxassetid).
    async fn upload_image(&self, id: &str) -> R<(String, String)> {
        let store = &self.app.store;
        let meta = match crate::attachments::meta(store, &self.project, id) {
            Ok(meta) => meta,
            Err(_) => {
                crate::screens::file_name(store, &self.project, id)?;
                json!({ "id": id, "kind": "image", "name": "UI image" })
            }
        };
        let name = meta["name"].as_str().unwrap_or("UI image").to_string();
        check(meta["kind"] == "image", &format!("{name} is not an image"))?;
        let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(&name);
        let label: String = stem.chars().take(50).collect();
        let label = if label.is_empty() { "UI image".to_string() } else { label };
        let result =
            self.app.hub.command_with_timeout(&self.project, "upload_image", json!({ "id": meta["id"], "name": label }), Duration::from_secs(120)).await?;
        let asset = match &result["assetId"] {
            Value::String(s) if !s.is_empty() => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => return Err(ApiError::bad("Upload returned no asset id")),
        };
        Ok((name, format!("rbxassetid://{asset}")))
    }

    /// Taruh usulan di tab Perubahan; di mode direct langsung diterapkan (dipakai propose_change dan edit_script).
    /// Script dikompilasi dulu di Studio: yang tidak bisa dikompilasi tidak diusulkan (kecuali script lamanya juga
    /// sudah rusak), dan kesalahan Roblox yang sering terjadi dikembalikan sebagai peringatan.
    async fn stage_change(&self, args: &Value) -> R<Value> {
        let project = self.project.as_str();
        let change = validate(args)?;
        let warnings = self.check_change(&change).await?;
        let change = self.app.add_proposal(project, change, self.chat.as_deref())?;
        let id = change["id"].as_str().unwrap_or("").to_string();
        let mut out = if self.mode == "direct" {
            let result = self.app.apply_proposal(project, &id).await?;
            json!({ "id": id, "status": result["status"], "result": result["result"],
                "message": if result["status"] == "applied" { "Applied. The user can undo it in Studio (Ctrl+Z)." } else { "Not applied: read the result, re-read the source and try again." } })
        } else {
            json!({ "id": id, "status": "pending", "message": "User must apply this change in the Changes tab. Continue other analysis; do not poll repeatedly or claim it is applied." })
        };
        if !warnings.is_empty() {
            out["warnings"] = json!(warnings);
            out["warningsNote"] = json!("Check these warnings; if one is a real mistake, fix it with another edit.");
        }
        Ok(out)
    }

    /// Cek kompilasi dan peringatan untuk usulan script. Err = tidak boleh diusulkan.
    async fn check_change(&self, change: &Value) -> R<Vec<String>> {
        let (source, previous, class, root) = match change["kind"].as_str().unwrap_or("") {
            "update_script" => (change["source"].as_str().unwrap_or(""), change["expectedSource"].as_str(), None, change["path"][0].as_str()),
            "create_instance" if matches!(change["className"].as_str(), Some("Script" | "LocalScript" | "ModuleScript")) => {
                (change["source"].as_str().unwrap_or(""), None, change["className"].as_str(), change["parent"][0].as_str())
            }
            _ => return Ok(vec![]),
        };
        let at = luaucheck::Where { class, root };
        let mut warnings = luaucheck::lint(source, &at);
        if let Some(previous) = previous {
            // Peringatan yang sudah ada di script lama bukan dari perubahan ini.
            let before = luaucheck::lint(previous, &at);
            warnings.retain(|w| !before.iter().any(|b| strip_lines(b) == strip_lines(w)));
        }
        warnings.extend(self.type_check(source).await);
        match self.compile(source).await {
            Ok(None) => {}
            Ok(Some(error)) => {
                let broken_before = match previous {
                    Some(previous) if !previous.trim().is_empty() => matches!(self.compile(previous).await, Ok(Some(_))),
                    _ => false,
                };
                if !broken_before {
                    return Err(ApiError::bad(format!(
                        "Not staged: the new source does not compile in Studio: {error}. Fix the code and call again; nothing was changed."
                    )));
                }
                warnings.insert(0, format!("The script still does not compile ({error}); it did not compile before this change either."));
            }
            Err(note) => warnings.push(note),
        }
        Ok(warnings)
    }

    /// Kompilasi source dengan kompiler Luau Studio (loadstring di plugin, tanpa menjalankan kode). Ok(None) = bisa dikompilasi, Ok(Some) = galatnya,
    /// Err = tidak bisa dicek (Studio tidak tersambung, sedang Play, …), berisi catatan untuk model.
    async fn compile(&self, source: &str) -> Result<Option<String>, String> {
        if !self.app.hub.is_connected(&self.project) {
            return Err("Not compile-checked: Roblox Studio is not connected.".into());
        }
        if source.trim().is_empty() {
            return Ok(None);
        }
        if source.len() > luaucheck::COMPILE_MAX_BYTES {
            return Err("Not compile-checked: the code is larger than 700 KB.".into());
        }
        match self.studio(luaucheck::COMPILE_COMMAND, json!({ "code": source })).await {
            Ok(result) => Ok(luaucheck::compile_error(&result)),
            Err(e) => Err(format!("Not compile-checked: {}", clip(&e.message, 200))),
        }
    }

    /// Cek tipe dengan luau-lsp kalau pengguna sudah memasangnya (Pengaturan); kosong kalau belum.
    async fn type_check(&self, source: &str) -> Vec<String> {
        match crate::luaulsp::check_source(&self.app.store, source).await {
            Ok(found) => found,
            Err(e) => vec![format!("Type check skipped: {}", e.message)],
        }
    }

    /// check_luau: kompilasi dan peringatan tanpa mengubah apa pun.
    async fn check_luau(&self, args: &Value) -> R<Value> {
        let path = studio_path(args, "path");
        let source = match (&path, args["code"].as_str()) {
            (_, Some(code)) if !code.is_empty() => code.to_string(),
            (Some(path), _) => self.full_source(path).await?,
            _ => return Err(ApiError::bad("check_luau needs code, or path of a script in Studio")),
        };
        check(source.len() <= luaucheck::COMPILE_MAX_BYTES, "Code too long (max 700 KB)")?;
        let class = args["className"].as_str().filter(|c| matches!(*c, "Script" | "LocalScript" | "ModuleScript"));
        let at = luaucheck::Where { class, root: path.as_ref().and_then(|p| p.first().map(String::as_str)) };
        let mut warnings = luaucheck::lint(&source, &at);
        warnings.extend(self.type_check(&source).await);
        let mut out = match self.compile(&source).await {
            Ok(None) => json!({ "compiles": true }),
            Ok(Some(error)) => json!({ "compiles": false, "error": error }),
            Err(note) => json!({ "compiles": Value::Null, "note": note }),
        };
        out["warnings"] = json!(warnings);
        out["deprecatedList"] = json!(crate::deprecated::version());
        out["typeCheck"] = json!(if crate::luaulsp::ready(&self.app.store) {
            "luau-lsp with Roblox type definitions"
        } else {
            "off (install luau-lsp in Settings to check property and method names)"
        });
        out["checked"] = json!("Syntax with Studio's Luau compiler plus common Roblox mistakes and the official list of deprecated APIs. Types and engine APIs are not checked: verify APIs with read_roblox_doc and behaviour with playtest.");
        Ok(out)
    }

    /// Audit semua script di Studio (audit.rs): laporan lengkap {text, findings, counts}.
    pub async fn audit(&self) -> R<Value> {
        let returned = self.luau_returned(crate::audit::CODE).await?;
        let data: Value = match &returned {
            Value::String(text) => serde_json::from_str(text).map_err(|_| ApiError::bad("Studio returned an unreadable audit"))?,
            other => other.clone(),
        };
        Ok(crate::audit::report(&data))
    }

    /// Peta proyek (projectmap.rs): dipakai lagi kalau masih baru, selain itu dikumpulkan dari Studio.
    async fn project_map(&self, refresh: bool) -> R<Value> {
        let store = &self.app.store;
        if !refresh {
            if let Some(map) = projectmap::cached(store, &self.project) {
                if now_ms() - map["builtAt"].as_i64().unwrap_or(0) < projectmap::FRESH_MS {
                    return Ok(json!(map["text"]));
                }
            }
        }
        let returned = self.luau_returned(projectmap::COLLECT_CODE).await?;
        let data: Value = match &returned {
            Value::String(text) => serde_json::from_str(text).map_err(|_| ApiError::bad("Studio returned an unreadable project map"))?,
            other => other.clone(),
        };
        let map = projectmap::save(store, &self.project, &projectmap::build(&data))?;
        Ok(json!(map["text"]))
    }

    /// Isi script utuh dari Studio, dibaca per 200 baris dengan read_script (perintah plugin yang sudah ada).
    async fn full_source(&self, path: &[String]) -> R<String> {
        scriptedit::read_full(|start| self.studio("read_script", json!({ "path": path, "startLine": start, "lineCount": 200 }))).await
    }

    /// edit_script: baca script, terapkan suntingan teks persis, lalu usulkan sebagai update_script biasa.
    async fn edit_script(&self, args: &Value) -> R<Value> {
        let path = crate::changes::validate_path(&args["path"])?;
        let reason = text_arg(args, "reason", 2000)?;
        let current = self.full_source(&path).await?;
        let edited = scriptedit::apply_edits(&current, &args["edits"])?;
        let staged =
            self.stage_change(&json!({ "kind": "update_script", "path": path, "source": edited.source, "expectedSource": current, "reason": reason })).await?;
        let mut out = staged;
        out["edits"] = json!(edited.summary);
        // Modul yang diubah: script yang me-require-nya perlu dicek juga (dari peta proyek terakhir).
        let users = projectmap::dependents(&self.app.store, &self.project, &path);
        if !users.is_empty() {
            out["requiredBy"] = json!(users);
            out["requiredByNote"] = json!("These scripts require this module: check that they still match its changed functions.");
        }
        Ok(out)
    }

    pub fn context(&self, section: &str) -> R<Value> {
        let store = &self.app.store;
        let state = store.state(&self.project)?;
        let mut out = json!({ "project": self.project, "studioConnected": self.app.hub.is_connected(&self.project), "mode": self.mode });
        if section.is_empty() || section == "work" || section == "docs" {
            out["globalRules"] = json!(store.global_rules());
            if let Some(repo) = crate::memory::repo_rules(store, &self.project)?.filter(|r| r["content"] != "") {
                out["rojoProject"] = json!({ "folder": repo["folder"], "file": repo["file"], "content": repo["content"] });
            }
            out["document"] = json!(clip(&store.document(&self.project)?, 30_000));
            let mut pinned = serde_json::Map::new();
            for name in store.pinned_docs(&self.project)? {
                if name != crate::store::MAIN_DOC {
                    if let Ok(text) = store.read_doc(&self.project, &name) {
                        pinned.insert(name, json!(clip(&text, 15_000)));
                    }
                }
            }
            out["pinnedDocs"] = Value::Object(pinned);
            out["docs"] = json!(store.list_docs(&self.project)?.iter().map(|d| d["name"].clone()).collect::<Vec<_>>());
        }
        if section.is_empty() || section == "work" {
            out["checkpoint"] = state["checkpoint"].clone();
            out["workNotes"] = state["workNotes"].clone();
            out["pendingChanges"] = json!(self.app.pending_count(&self.project));
        }
        if section == "flow" {
            out["boards"] = json!(flow::list_boards(store, &self.project)?);
        }
        if section.is_empty() || section == "skills" || section == "work" {
            out["skills"] = json!(skills::index(store, &self.project)?);
        }
        Ok(out)
    }

    /// Jalankan satu tool. Persetujuan diurus pemanggil (tab AI).
    pub async fn execute(&self, name: &str, args: &Value) -> R<Value> {
        let args = if let Some(raw) = args.as_str() { serde_json::from_str(raw).unwrap_or(json!({})) } else { args.clone() };
        let args = if args.is_object() { args } else { json!({}) };
        if self.mode == "plan" && CHANGING.contains(&name) {
            return Err(ApiError::bad("Plan mode is read-only: describe the plan instead of changing things. The user can switch to Review or Direct mode."));
        }
        let store = &self.app.store;
        let project = self.project.as_str();
        if let Some(original) = name.strip_prefix("roblox_") {
            let tools = self.app.studio_mcp.list_tools().await?;
            let tool = tools
                .iter()
                .find(|t| studio_mcp::as_pronesia_tool(t).map(|p| p["name"] == name).unwrap_or(false))
                .ok_or_else(|| ApiError::bad("Unknown Roblox Studio tool"))?;
            let read_only = studio_mcp::as_pronesia_tool(tool).map(|p| p["readOnly"] == true).unwrap_or(false);
            if self.mode == "plan" && !read_only {
                return Err(ApiError::bad(
                    "Plan mode is read-only: describe the plan instead of changing things. The user can switch to Review or Direct mode.",
                ));
            }
            let original = tool["name"].as_str().unwrap_or(original).to_string();
            let mut args = args;
            // Build kit juga untuk execute_luau milik Studio, supaya model bisa dibangun dengan Build.* (sama dengan v1).
            if original == "execute_luau" {
                if let Some(code) = args["code"].as_str() {
                    args["code"] = json!(buildkit::with_build_kit(code));
                }
            }
            let result = self.studio_tool(&original, args, 180).await?;
            return Ok(if result.images.is_empty() { json!(result.text) } else { with_images(result.text, result.images) });
        }
        match name {
            "get_context" => self.context(args["section"].as_str().unwrap_or("")),
            "project_tree" => {
                let mut payload = json!({ "depth": args["depth"].as_i64().unwrap_or(2).clamp(1, 4) });
                if let Some(path) = studio_path(&args, "path") {
                    payload["path"] = json!(path);
                }
                self.studio("project_tree", payload).await
            }
            "search_scripts" => {
                let query = args["query"].as_str().or(args["pattern"].as_str()).or(args["text"].as_str()).unwrap_or("");
                check(!query.trim().is_empty(), "search_scripts needs {\"query\": \"text to find\"}")?;
                self.studio("search_scripts", json!({ "query": clip(query, 200) })).await
            }
            "read_script" => {
                let path = studio_path(&args, "path").ok_or_else(|| ApiError::bad("read_script needs path"))?;
                let mut payload = json!({ "path": path });
                if let Some(n) = args["startLine"].as_i64() {
                    payload["startLine"] = json!(n.max(1));
                }
                if let Some(n) = args["lineCount"].as_i64() {
                    payload["lineCount"] = json!(n.clamp(1, 200));
                }
                self.studio("read_script", payload).await
            }
            "get_selection" => self.studio("get_selection", json!({})).await,
            "project_map" => self.project_map(args["refresh"].as_bool().unwrap_or(false)).await,
            "run_scenario" => {
                let name = args["name"].as_str().unwrap_or("").trim().to_string();
                let steps = if args["steps"].is_null() {
                    check(!name.is_empty(), "run_scenario needs steps, or the name of a saved scenario")?;
                    scenario::get(store, project, &name)?["steps"].clone()
                } else {
                    if !name.is_empty() && args["save"] != false {
                        scenario::save(store, project, &name, args["description"].as_str().unwrap_or(""), &args["steps"])?;
                    }
                    args["steps"].clone()
                };
                let saved = !name.is_empty() && scenario::get(store, project, &name).is_ok();
                self.run_scenario(if saved { &name } else { "" }, &steps).await
            }
            "list_scenarios" => {
                let list = scenario::listing(store, project)?;
                Ok(if list.is_empty() {
                    json!({ "scenarios": [], "note": "No saved scenarios yet. Save one with run_scenario name + steps." })
                } else {
                    json!({ "scenarios": list })
                })
            }
            "audit_place" => Ok(self.audit().await?["text"].clone()),
            "list_docs" => Ok(json!({ "docs": store.list_docs(project)? })),
            "read_doc" => Ok(json!({ "name": args["name"], "content": store.read_doc(project, args["name"].as_str().unwrap_or(""))? })),
            "search_roblox_docs" => {
                let query = loose_text(&args["query"]);
                let source = loose_text(&args["source"]);
                let source = if source.is_empty() { "all".to_string() } else { source };
                Ok(Value::String(self.app.docs.search(store, &query, &source).await?))
            }
            "read_roblox_doc" => Ok(Value::String(self.app.docs.read(&loose_text(&args["target"])).await?)),
            "read_attachment" => Ok(json!(crate::attachments::read(
                store,
                project,
                args["id"].as_str().unwrap_or(""),
                args["startLine"].as_f64().map(|n| n.max(1.0) as u64),
                args["lineCount"].as_f64().map(|n| n.max(1.0) as u64)
            )?)),
            "read_skill" => Ok(json!(skills::read(store, project, args["id"].as_str().unwrap_or(""))?)),
            "read_skill_file" => {
                let (id, file) = (args["id"].as_str().unwrap_or(""), args["file"].as_str().unwrap_or(""));
                Ok(json!(self.app.skill_github.read_file(store, project, id, file).await?))
            }
            "save_skill" => {
                let mut input = args.clone();
                input["enabled"] = Value::Null;
                if let Some(map) = input.as_object_mut() {
                    map.remove("enabled");
                }
                let entry = skills::save_local(store, project, &input, "ai")?;
                self.app.hub.wake();
                Ok(json!({ "saved": entry["id"], "message": "Saved in the Skills tab." }))
            }
            "propose_change" => self.stage_change(&args).await,
            "edit_script" => self.edit_script(&args).await,
            "check_luau" => self.check_luau(&args).await,
            "change_status" => {
                let p = self.app.proposal(project, args["id"].as_str().unwrap_or(""))?;
                Ok(json!({ "id": p["id"], "status": p["status"], "result": p["result"] }))
            }
            "update_tasks" => {
                let tasks = args["tasks"].as_array().cloned().unwrap_or_default();
                check(tasks.len() <= 30, "Max 30 tasks")?;
                Ok(json!({ "ok": true, "tasks": tasks.len() }))
            }
            "run_luau" => {
                // Build kit dimuat di depan kode yang memakai Build. (sama dengan withBuildKit v1).
                let written = text_arg(&args, "code", 600_000)?;
                let code = buildkit::with_build_kit(&written);
                let mut result = self.app.hub.command_with_timeout(project, "execute_luau", json!({ "code": code }), Duration::from_secs(120)).await?;
                // API usang di kode yang ditulis AI (bukan Build kit): disebut supaya tidak terbawa ke script.
                let old_api = crate::deprecated::scan(&written, &luaucheck::code_only(&written));
                if !old_api.is_empty() && result.is_object() {
                    result["deprecated"] = json!(old_api);
                }
                Ok(result)
            }
            "inspect_build" => {
                let path = studio_path(&args, "path").unwrap_or_default();
                let report = self.luau_returned(&buildkit::inspect_code(&path)).await?;
                if args["expect"].is_null() {
                    return Ok(report);
                }
                let text = report.as_str().map(String::from).unwrap_or_else(|| report.to_string());
                let spec = buildspec::compare(&text, &args["expect"])?;
                let next = if spec["matches"] == true {
                    "Size and counts match the plan. Still check the Issues list and a studio_screenshot views [\"all\"]."
                } else {
                    "Fix every item in fix, then run inspect_build with the same expect again."
                };
                Ok(json!({ "report": text, "spec": spec, "next": next }))
            }
            "ui_examples" => match args["id"].as_str().filter(|id| !id.trim().is_empty()) {
                Some(id) => Ok(json!(rbxui::read_example(id)?)),
                None => Ok(json!({ "examples": rbxui::list_examples(),
                    "message": "Call ui_examples with an id to get one. Design notes: read_skill_file(\"roblox-ui-studio\", \"references/example-<id>.md\")." })),
            },
            "ui_check" => {
                let (doc, mut warnings) = rbxui::parse_doc(&args["rbxui"])?;
                let checked = rbxui::check_doc(&doc);
                warnings.extend(checked.warnings);
                let message =
                    if checked.errors.is_empty() { "No errors. Fix the warnings that matter, then ui_install." } else { "Fix the errors before ui_install." };
                Ok(json!({ "errors": checked.errors, "warnings": warnings, "imageRefs": rbxui::image_refs(&doc), "message": message }))
            }
            "ui_list" => self.luau_returned(rbxui::LIST_CODE).await,
            "ui_pull" => {
                let names: Vec<String> = args["names"]
                    .as_array()
                    .map(|n| n.iter().take(20).map(|v| clip(v.as_str().map(String::from).unwrap_or_else(|| v.to_string()).as_str(), 80)).collect())
                    .unwrap_or_default();
                self.luau_returned(&rbxui::pull_code(&names)).await
            }
            "ui_install" => self.ui_install(&args).await,
            "anim_rig" => {
                let path = studio_path(&args, "path");
                self.studio("anim_rig", json!({ "path": path })).await
            }
            "anim_build" => {
                let mut animation = args["animation"].clone();
                if let Some(raw) = animation.as_str() {
                    animation = serde_json::from_str(raw).map_err(|_| ApiError::bad("animation must be a JSON object"))?;
                }
                let count = animation["keyframes"].as_array().map(|k| k.len()).unwrap_or(0);
                check((1..=400).contains(&count), "animation.keyframes: 1-400 keyframes")?;
                let result = self.studio("anim_build", json!({ "path": studio_path(&args, "path"), "animation": animation })).await?;
                Ok(
                    json!({ "result": result, "message": "Saved on the rig (and opened in the ProNesia Animator editor when that plugin is installed). Check it in Studio and fix timing or poses with another anim_build using the same name." }),
                )
            }
            "hosted_plugin_example" => Ok(crate::plugins::hosted_example()),
            "list_hosted_plugins" => self.studio("hosted_plugin", json!({ "operation": "list" })).await,
            "read_hosted_plugin" => self.studio("hosted_plugin", json!({ "operation": "export", "id": safe_id(args["id"].as_str().unwrap_or(""))? })).await,
            "manage_hosted_plugin" => self.studio("hosted_plugin", crate::plugins::manage_payload(&args)?).await,
            "custom_plugin_reference" => Ok(json!(crate::plugins::reference())),
            "check_custom_plugin" => self.app.plugins.validate(&self.app, project, args["id"].as_str().unwrap_or("")).await,
            "list_custom_plugins" => Ok(json!(crate::plugins::list(&self.app.store, project)?)),
            "save_custom_plugin" => self.app.plugins.save(&self.app.store, project, &args),
            "run_custom_plugin" => self.app.plugins.run(&self.app, project, args["id"].as_str().unwrap_or("")).await,
            "anim_nesia" => {
                let operation = args["operation"].as_str().unwrap_or("");
                check(["open", "status", "action"].contains(&operation), "Unknown native Nesia operation")?;
                let mut data = args["data"].clone();
                if let Some(raw) = data.as_str() {
                    data = if raw.trim().is_empty() { Value::Null } else { serde_json::from_str(raw).map_err(|_| ApiError::bad("data must be JSON text"))? };
                }
                let action = args["action"].as_str().unwrap_or("");
                if operation == "action" {
                    check(!action.is_empty(), "Native action required")?;
                }
                self.studio("anim_nesia", json!({ "operation": operation, "action": action, "data": data })).await
            }
            "studio_output" => {
                let limit = args["limit"].as_u64().unwrap_or(80).clamp(1, 300) as usize;
                let errors = args["errorsOnly"].as_bool().unwrap_or(false);
                let mut rows: Vec<Value> = self.app.hub.logs(project, 0, 3000);
                if errors {
                    rows.retain(|r| matches!(r["type"].as_str(), Some("MessageError") | Some("MessageWarning")));
                }
                let start = rows.len().saturating_sub(limit);
                let mut out = json!({ "entries": rows[start..].iter().map(|r| json!({ "type": r["type"], "source": r["source"], "message": r["message"] })).collect::<Vec<_>>() });
                let console = self.console_text().await.filter(|t| !t.trim().is_empty());
                let summary = crate::playtest::problems(&rows[start..], console.as_deref());
                if summary["errors"].as_u64().unwrap_or(0) + summary["warnings"].as_u64().unwrap_or(0) > 0 {
                    out["summary"] = summary;
                }
                if let Some(console) = console {
                    let lines: Vec<&str> = console.lines().collect();
                    let tail = lines[lines.len().saturating_sub(limit)..].join("\n");
                    out["studioConsole"] = json!(clip(&tail, 12_000));
                } else if rows.is_empty() {
                    out["note"] = json!("No Output received yet. The ProNesia connector sends Output while Studio is connected; for Play mode Output, Studio's built-in MCP server also helps (Assistant > Manage MCP Servers > Enable Studio as MCP server).");
                }
                Ok(out)
            }
            "playtest" => match args["action"].as_str().unwrap_or("") {
                "start" => Ok(
                    json!({ "result": self.play(true).await?, "next": "Playtest running. Read studio_output or take studio_screenshot, then playtest action=stop." }),
                ),
                "stop" => Ok(json!({ "result": self.play(false).await? })),
                "test" => {
                    let seconds = args["seconds"].as_u64().unwrap_or(6).clamp(1, 60);
                    let before = self.app.hub.logs(project, 0, 3000).last().and_then(|r| r["seq"].as_u64()).unwrap_or(0);
                    let started = self.play(true).await?;
                    tokio::time::sleep(Duration::from_secs(seconds)).await;
                    let console = self.console_text().await;
                    let stopped = self.play(false).await;
                    let new_rows: Vec<Value> = self
                        .app
                        .hub
                        .logs(project, before, 3000)
                        .iter()
                        .map(|r| json!({ "type": r["type"], "source": r["source"], "message": r["message"] }))
                        .collect();
                    let start_at = new_rows.len().saturating_sub(150);
                    let summary = crate::playtest::problems(&new_rows, console.as_deref());
                    let mut out = json!({ "summary": summary, "started": started, "played_seconds": seconds, "entries": new_rows[start_at..] });
                    if let Some(console) = console {
                        let lines: Vec<&str> = console.lines().collect();
                        out["studioConsole"] = json!(clip(&lines[lines.len().saturating_sub(150)..].join("\n"), 12_000));
                    }
                    out["stopped"] = match stopped {
                        Ok(text) => json!(text),
                        Err(e) => json!(format!("Could not stop the playtest: {}. Stop it with playtest action=stop.", e.message)),
                    };
                    Ok(out)
                }
                _ => Err(ApiError::bad("playtest needs action: start, stop or test")),
            },
            "studio_screenshot" => {
                let target = args["target"].as_str().unwrap_or("viewport");
                let views = views::parse_views(&args["views"])?;
                if views.is_empty() {
                    self.screenshot(target).await
                } else {
                    self.screenshot_views(&studio_path(&args, "model").unwrap_or_default(), &views, target).await
                }
            }
            "draw_flow" => {
                let board = flow::draw_on_board(store, project, &args)?;
                let (nodes, links) = (board["flow"]["nodes"].as_array().map_or(0, |n| n.len()), board["flow"]["edges"].as_array().map_or(0, |n| n.len()));
                store.journal(
                    project,
                    json!({ "kind": "flow", "summary": format!("AI drew flow \"{}\" ({nodes} nodes)", board["name"].as_str().unwrap_or("")) }),
                )?;
                self.app.hub.wake();
                Ok(
                    json!({ "board": board["name"], "nodes": nodes, "links": links, "message": "Drawn on the Flow tab. Report it in one short line; do not repeat the diagram as text." }),
                )
            }
            "read_flow" => match args["board"].as_str().filter(|b| !b.trim().is_empty()) {
                Some(board) => Ok(flow::compact_board(&flow::get_board(store, project, board)?)),
                None => Ok(json!({ "boards": flow::list_boards(store, project)? })),
            },
            "save_checkpoint" => {
                let text = text_arg(&args, "text", 4000)?;
                store.update(project, |s| {
                    s["checkpoint"] = json!(text);
                    s["checkpointAt"] = json!(now_iso());
                })?;
                Ok(json!({ "saved": true }))
            }
            "remember_work" => {
                let note = text_arg(&args, "note", 1000)?;
                store.update(project, |s| {
                    let mut notes = s["workNotes"].as_array().cloned().unwrap_or_default();
                    notes.push(json!({ "at": now_iso(), "note": note }));
                    let start = notes.len().saturating_sub(20);
                    s["workNotes"] = Value::Array(notes[start..].to_vec());
                })?;
                Ok(json!({ "saved": true }))
            }
            _ => Err(ApiError::bad("Unknown tool")),
        }
    }
}

/// Hasil tool sebagai teks untuk model (maks 20.000 karakter, sama dengan v1).
pub fn result_text(value: &Value) -> String {
    result_text_limit(value, 20_000)
}

/// ui_pull dan ui_examples mengembalikan dokumen GUI utuh: batasnya 160.000 karakter, sama dengan v1. read_hosted_plugin
/// juga (tambahan v2), supaya paket besar bisa dibaca utuh sebelum diperbarui.
pub fn result_limit(name: &str) -> usize {
    if matches!(name, "ui_pull" | "ui_examples" | "read_hosted_plugin") {
        160_000
    } else {
        20_000
    }
}

/// String(args.x ?? '') seperti v1: angka ikut jadi teks, kosong kalau tidak ada.
fn loose_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

pub fn result_text_limit(value: &Value, max: usize) -> String {
    let text = match value {
        Value::String(s) => s.clone(),
        other => serde_json::to_string(other).unwrap_or_default(),
    };
    clip(&text, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn definitions_are_valid() {
        let defs = definitions();
        let mut names: Vec<&str> = defs.iter().map(|d| d["name"].as_str().unwrap()).collect();
        let total = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), total, "nama tool unik");
        for d in &defs {
            assert_eq!(d["inputSchema"]["type"], "object");
        }
        for name in CHANGING.iter().chain(NEEDS_APPROVAL) {
            assert!(names.contains(name));
        }
    }
}
