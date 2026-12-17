//! Tool yang bisa dipakai AI (tab AI) dan CLI luar lewat MCP (`pronesia2 mcp`).
//! Nama dan argumen mengikuti tools.mjs v1 supaya prompt dan kebiasaan model tetap sama.
use crate::app::App;
use crate::changes::{normalize_path, validate};
use crate::skills;
use crate::util::*;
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
pub const CHANGING: &[&str] = &["propose_change", "run_luau", "anim_build", "save_skill", "save_checkpoint", "remember_work"];
/// Tool yang perlu persetujuan pengguna di tab AI (kecuali sudah diizinkan untuk chat ini).
pub const NEEDS_APPROVAL: &[&str] = &["run_luau", "anim_build"];

pub fn definitions() -> Vec<Value> {
    vec![
        tool("get_context", "Project memory: document.md, pinned docs, checkpoint, work notes and the list of enabled skills. Read it (section \"work\") before project work.", json!({ "section": s("Optional: \"work\", \"docs\" or \"skills\"") }), &[]),
        tool("project_tree", "Live instance tree of the open place in Roblox Studio. Without path: all main services. depth 1-4.", json!({ "path": path_schema("Optional start path, e.g. [\"Workspace\",\"Map\"]"), "depth": { "type": "integer", "minimum": 1, "maximum": 4 } }), &[]),
        tool("search_scripts", "Find scripts whose name or source contains text (case-insensitive). Returns path, line and a snippet.", json!({ "query": s("Text to find") }), &["query"]),
        tool("read_script", "Read a script's source (max 200 lines per call). Read before proposing a change; keep the full original for expectedSource.", json!({ "path": path_schema("Script path, e.g. [\"ServerScriptService\",\"Main\"]"), "startLine": { "type": "integer" }, "lineCount": { "type": "integer" } }), &["path"]),
        tool("get_selection", "Instances currently selected in Studio.", json!({}), &[]),
        tool("list_docs", "List the project documents (document.md and docs/*.md).", json!({}), &[]),
        tool("read_doc", "Read one project document.", json!({ "name": s("Document name, e.g. document.md") }), &["name"]),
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
        tool("change_status", "Status of a proposal you staged (pending, applying, applied, rejected, failed).", json!({ "id": s("Proposal id") }), &["id"]),
        tool("update_tasks", "Show the user a live task checklist for the current job. Send the full list each time a task starts (active) or finishes (done).", json!({ "tasks": { "type": "array", "maxItems": 30, "items": { "type": "object", "properties": { "title": s("Short task title"), "status": { "type": "string", "enum": ["pending", "active", "done"] } }, "required": ["title", "status"] } } }), &["tasks"]),
        tool("run_luau", "Run Luau in the Studio edit DataModel to build or inspect things (one Undo step). print() output is returned. Needs the user's approval.", json!({ "code": s("Luau code") }), &["code"]),
        tool("anim_rig", "Describe a rig's joints (Motor6D) for animation. path = rig model; omitted = the selected rig.", json!({ "path": path_schema("Rig path") }), &[]),
        tool("anim_build", "Build and save a KeyframeSequence animation on a rig from keyframes (poses per joint). Needs the user's approval.", json!({ "path": path_schema("Rig path"), "animation": { "type": "object", "description": "{ name, loop, priority, keyframes: [{ time, poses: { JointName: { rotation: [x,y,z], position: [x,y,z], easing } } }] }" } }), &["animation"]),
        tool("studio_output", "Recent Roblox Studio Output (edit and Play mode), newest last. Use it to check errors after a playtest.", json!({ "limit": { "type": "integer", "minimum": 1, "maximum": 300 }, "errorsOnly": { "type": "boolean" } }), &[]),
        tool("save_checkpoint", "Save a short checkpoint of where the work stands (replaces the previous one).", json!({ "text": s("What is done, what is next") }), &["text"]),
        tool("remember_work", "Save a short handoff note for the next session (kept: last 20 notes).", json!({ "note": s("Short note") }), &["note"]),
    ]
}

fn studio_path(args: &Value, key: &str) -> Option<Vec<String>> {
    let parts = normalize_path(&args[key]);
    if parts.is_empty() {
        None
    } else {
        Some(parts.into_iter().take(30).collect())
    }
}

impl ToolCtx {
    async fn studio(&self, name: &str, args: Value) -> R<Value> {
        self.app.hub.command(&self.project, name, args).await
    }

    pub fn context(&self, section: &str) -> R<Value> {
        let store = &self.app.store;
        let state = store.state(&self.project)?;
        let mut out = json!({ "project": self.project, "studioConnected": self.app.hub.is_connected(&self.project), "mode": self.mode });
        if section.is_empty() || section == "work" || section == "docs" {
            out["globalRules"] = json!(store.global_rules());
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
            "list_docs" => Ok(json!({ "docs": store.list_docs(project)? })),
            "read_doc" => Ok(json!({ "name": args["name"], "content": store.read_doc(project, args["name"].as_str().unwrap_or(""))? })),
            "read_skill" => Ok(json!(skills::read(store, project, args["id"].as_str().unwrap_or(""))?)),
            "read_skill_file" => Ok(json!(skills::read_file(store, project, args["id"].as_str().unwrap_or(""), args["file"].as_str().unwrap_or(""))?)),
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
            "propose_change" => {
                let change = validate(&args)?;
                let change = self.app.add_proposal(project, change, self.chat.as_deref())?;
                let id = change["id"].as_str().unwrap_or("").to_string();
                if self.mode == "direct" {
                    let result = self.app.apply_proposal(project, &id).await?;
                    return Ok(json!({ "id": id, "status": result["status"], "result": result["result"],
                        "message": if result["status"] == "applied" { "Applied. The user can undo it in Studio (Ctrl+Z)." } else { "Not applied: read the result, re-read the source and try again." } }));
                }
                Ok(
                    json!({ "id": id, "status": "pending", "message": "User must apply this change in the Changes tab. Continue other analysis; do not poll repeatedly or claim it is applied." }),
                )
            }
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
                let code = text_arg(&args, "code", 600_000)?;
                self.app.hub.command_with_timeout(project, "execute_luau", json!({ "code": code }), Duration::from_secs(120)).await
            }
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
                    json!({ "result": result, "message": "Saved on the rig. Check it in Studio and fix timing or poses with another anim_build using the same name." }),
                )
            }
            "studio_output" => {
                let limit = args["limit"].as_u64().unwrap_or(80).clamp(1, 300) as usize;
                let errors = args["errorsOnly"].as_bool().unwrap_or(false);
                let mut rows: Vec<Value> = self.app.hub.logs(project, 0, 3000);
                if errors {
                    rows.retain(|r| matches!(r["type"].as_str(), Some("MessageError") | Some("MessageWarning")));
                }
                let start = rows.len().saturating_sub(limit);
                Ok(
                    json!({ "entries": rows[start..].iter().map(|r| json!({ "type": r["type"], "source": r["source"], "message": r["message"] })).collect::<Vec<_>>() }),
                )
            }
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
    let text = match value {
        Value::String(s) => s.clone(),
        other => serde_json::to_string(other).unwrap_or_default(),
    };
    clip(&text, 20_000)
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
