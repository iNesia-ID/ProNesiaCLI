//! Usulan perubahan (tab Changes). Disimpan di proposals.json per place seperti v1; perubahan script dan
//! instance diterapkan lewat plugin penghubung (perintah apply_change, satu langkah Undo di Studio),
//! perubahan dokumen disimpan langsung.
use crate::app::App;
use crate::store::{doc_name, DOC_MAX, MAIN_DOC};
use crate::util::*;
use serde_json::{json, Value};
use std::sync::Arc;

pub const ALLOWED_CLASSES: &[&str] = &[
    "Folder",
    "Model",
    "Part",
    "RemoteEvent",
    "RemoteFunction",
    "BindableEvent",
    "BindableFunction",
    "Script",
    "LocalScript",
    "ModuleScript",
    "ScreenGui",
    "Frame",
    "TextLabel",
    "TextButton",
];
pub const ROOTS: &[&str] = &[
    "Workspace",
    "ReplicatedStorage",
    "ServerScriptService",
    "ServerStorage",
    "StarterGui",
    "StarterPack",
    "StarterPlayer",
    "Lighting",
    "SoundService",
    "Teams",
];

/// Terima path sebagai daftar, "A/B", "game.Workspace.X", atau string JSON, sama seperti normalizePath v1.
pub fn normalize_path(value: &Value) -> Vec<String> {
    match value {
        Value::String(raw) => {
            let raw = raw.trim();
            if raw.starts_with('[') {
                if let Ok(parsed) = serde_json::from_str::<Value>(raw) {
                    return normalize_path(&parsed);
                }
            }
            if raw.is_empty() || raw == "/" || raw == "." || raw.eq_ignore_ascii_case("game") {
                return vec![];
            }
            let parts: Vec<Value> = if raw.contains('/') || raw.contains('\\') {
                raw.split(['/', '\\']).map(|s| json!(s)).collect()
            } else {
                raw.split('.').map(|s| json!(s)).collect()
            };
            normalize_path(&Value::Array(parts))
        }
        Value::Array(list) => {
            let mut parts: Vec<String> = list
                .iter()
                .filter_map(|v| match v {
                    Value::String(s) => Some(s.trim().to_string()),
                    Value::Number(n) => Some(n.to_string()),
                    _ => None,
                })
                .filter(|s| !s.is_empty())
                .collect();
            if parts.first().map(|p| p.eq_ignore_ascii_case("game")).unwrap_or(false) {
                parts.remove(0);
            }
            if parts.first().map(|p| p == "workspace").unwrap_or(false) {
                parts[0] = "Workspace".into();
            }
            if parts.first().map(|p| p == "StarterPlayerScripts" || p == "StarterCharacterScripts").unwrap_or(false) {
                parts.insert(0, "StarterPlayer".into());
            }
            parts
        }
        _ => vec![],
    }
}

pub fn validate_path(value: &Value) -> R<Vec<String>> {
    let parts = normalize_path(value);
    check(!parts.is_empty() && parts.len() <= 30, "Path required, e.g. [\"ServerScriptService\",\"Main\"]")?;
    check(ROOTS.contains(&parts[0].as_str()), &format!("Path must start with a service: {}", ROOTS.join(", ")))?;
    check(parts.iter().all(|p| p.chars().count() <= 200), "Path segment too long")?;
    Ok(parts)
}

pub fn validate(args: &Value) -> R<Value> {
    let kind = args["kind"].as_str().unwrap_or("");
    check(["update_script", "create_instance", "update_document"].contains(&kind), "Unsupported change kind")?;
    let mut change = json!({ "id": new_id(), "kind": kind, "reason": text_arg(args, "reason", 2000)?, "status": "pending", "at": now_iso() });
    match kind {
        "update_script" | "update_document" => {
            let max = if kind == "update_document" { DOC_MAX } else { 100_000 };
            if kind == "update_document" {
                let name = doc_name(args["docName"].as_str().unwrap_or(MAIN_DOC))?;
                change["path"] = json!(["docs", name]);
                change["docName"] = json!(name);
            } else {
                change["path"] = json!(validate_path(&args["path"])?);
            }
            change["source"] = json!(text_arg(args, "source", max)?);
            change["expectedSource"] = json!(text_arg(args, "expectedSource", max)?);
        }
        _ => {
            change["parent"] = json!(validate_path(&args["parent"])?);
            let name = text_arg(args, "name", 200)?;
            check(!name.trim().is_empty(), "Name required")?;
            change["name"] = json!(name);
            let class = args["className"].as_str().unwrap_or("");
            check(ALLOWED_CLASSES.contains(&class), &format!("Class is not supported. Allowed: {}", ALLOWED_CLASSES.join(", ")))?;
            change["className"] = json!(class);
            change["source"] = json!(args["source"].as_str().map(|s| clip(s, 100_000)).unwrap_or_default());
        }
    }
    Ok(change)
}

impl App {
    fn load_proposals(&self, project: &str) -> R<()> {
        let mut loaded = self.proposals_loaded.lock().unwrap();
        if loaded.contains(project) {
            return Ok(());
        }
        loaded.insert(project.to_string());
        let saved = read_json(&self.store.proposals_file(project)?, json!({ "proposals": [] }));
        let mut map = self.proposals.lock().unwrap();
        for mut p in saved["proposals"].as_array().cloned().unwrap_or_default() {
            let Some(id) = p["id"].as_str().map(String::from) else { continue };
            // Yang sedang diterapkan saat aplikasi ditutup: hasilnya tidak diketahui.
            if p["status"] == "applying" {
                p["status"] = json!("unknown");
                p["result"] = json!("ProNesia CLI 2 was closed while this change was being applied. Check Studio.");
            }
            p["project"] = json!(project);
            map.entry(id).or_insert(p);
        }
        Ok(())
    }

    pub fn save_proposals(&self, project: &str) -> R<()> {
        let mut map = self.proposals.lock().unwrap();
        let mut rows: Vec<Value> = map.values().filter(|p| p["project"] == project).cloned().collect();
        rows.sort_by(|a, b| a["at"].as_str().cmp(&b["at"].as_str()));
        let pending: Vec<Value> = rows.iter().filter(|p| p["status"] == "pending").cloned().collect();
        let decided: Vec<Value> = rows.iter().filter(|p| p["status"] != "pending").cloned().collect();
        let keep_from = decided.len().saturating_sub(100);
        let decided = decided[keep_from..].to_vec();
        let keep: std::collections::HashSet<String> = pending.iter().chain(decided.iter()).filter_map(|p| p["id"].as_str().map(String::from)).collect();
        map.retain(|id, p| p["project"] != project || keep.contains(id));
        drop(map);
        let all: Vec<Value> = decided.into_iter().chain(pending).collect();
        write_json(&self.store.proposals_file(project)?, &json!({ "proposals": all }))?;
        Ok(())
    }

    pub fn list_proposals(&self, project: &str) -> R<Vec<Value>> {
        self.load_proposals(project)?;
        let map = self.proposals.lock().unwrap();
        let mut rows: Vec<Value> = map.values().filter(|p| p["project"] == project).cloned().collect();
        rows.sort_by(|a, b| b["at"].as_str().cmp(&a["at"].as_str()));
        Ok(rows)
    }

    pub fn proposal(&self, project: &str, id: &str) -> R<Value> {
        self.load_proposals(project)?;
        self.proposals.lock().unwrap().get(id).filter(|p| p["project"] == project).cloned().ok_or_else(|| ApiError::bad("Proposal not found"))
    }

    fn set_proposal(&self, id: &str, f: impl FnOnce(&mut Value)) {
        if let Some(p) = self.proposals.lock().unwrap().get_mut(id) {
            f(p);
        }
    }

    pub fn add_proposal(&self, project: &str, mut change: Value, chat: Option<&str>) -> R<Value> {
        self.load_proposals(project)?;
        let pending = self.proposals.lock().unwrap().values().filter(|p| p["project"] == project && p["status"] == "pending").count();
        check(pending < 100, "Too many pending changes")?;
        change["project"] = json!(project);
        if let Some(chat) = chat {
            change["chat"] = json!(chat);
        }
        let id = change["id"].as_str().unwrap_or("").to_string();
        self.proposals.lock().unwrap().insert(id.clone(), change.clone());
        self.save_proposals(project)?;
        self.store.journal(project, json!({ "kind": "proposal", "proposalId": id, "summary": change["reason"], "status": "pending" }))?;
        self.hub.wake();
        Ok(change)
    }

    /// Terapkan satu usulan dan tunggu hasilnya. Mengembalikan {id, status, result}.
    pub async fn apply_proposal(self: &Arc<Self>, project: &str, id: &str) -> R<Value> {
        let p = self.proposal(project, id)?;
        check(p["status"] == "pending", "Proposal is not pending")?;
        let mut record = p.clone();
        if let Some(map) = record.as_object_mut() {
            map.remove("project");
        }
        self.store.backup(project, id, &record)?;
        if p["kind"] == "update_document" {
            let name = p["docName"].as_str().unwrap_or(MAIN_DOC);
            let current = self.store.read_doc(project, name).unwrap_or_default();
            let (status, result) = if current != p["expectedSource"].as_str().unwrap_or("") {
                ("failed", "Content changed since proposal. Ask AI to read the latest version.".to_string())
            } else {
                match self.store.save_doc(project, name, p["source"].as_str().unwrap_or("")) {
                    Ok(_) => ("applied", "Saved locally. Backup is in the project backups folder.".to_string()),
                    Err(e) => ("failed", e.message),
                }
            };
            self.set_proposal(id, |x| {
                x["status"] = json!(status);
                x["result"] = json!(result);
            });
            self.save_proposals(project)?;
            self.store.journal(project, json!({ "kind": "change", "proposalId": id, "summary": p["reason"], "status": status, "path": p["path"] }))?;
            self.hub.wake();
            return Ok(json!({ "id": id, "status": status, "result": result }));
        }
        self.set_proposal(id, |x| x["status"] = json!("applying"));
        self.save_proposals(project)?;
        self.hub.wake();
        let mut payload = record.clone();
        payload["id"] = json!(id);
        let outcome = self.hub.command(project, "apply_change", payload).await;
        let (status, result) = match outcome {
            Ok(data) => ("applied", data),
            Err(e) => (if e.message.contains("timed out") { "unknown" } else { "failed" }, json!(e.message)),
        };
        self.set_proposal(id, |x| {
            x["status"] = json!(status);
            x["result"] = result.clone();
        });
        self.save_proposals(project)?;
        let path = if p["path"].is_array() {
            p["path"].clone()
        } else {
            let mut parent = p["parent"].as_array().cloned().unwrap_or_default();
            parent.push(p["name"].clone());
            Value::Array(parent)
        };
        let mut entry = json!({ "kind": "change", "proposalId": id, "summary": p["reason"], "status": status, "path": path });
        if status != "applied" {
            entry["error"] = result.clone();
        }
        self.store.journal(project, entry)?;
        self.hub.wake();
        Ok(json!({ "id": id, "status": status, "result": result }))
    }

    pub fn reject_proposal(&self, project: &str, id: &str) -> R<Value> {
        let p = self.proposal(project, id)?;
        check(p["status"] == "pending", "Proposal is not pending")?;
        self.set_proposal(id, |x| x["status"] = json!("rejected"));
        self.save_proposals(project)?;
        self.store.journal(project, json!({ "kind": "change", "proposalId": id, "summary": p["reason"], "status": "rejected" }))?;
        self.hub.wake();
        Ok(json!({ "id": id, "status": "rejected" }))
    }

    pub fn pending_count(&self, project: &str) -> usize {
        let _ = self.load_proposals(project);
        self.proposals.lock().unwrap().values().filter(|p| p["project"] == project && p["status"] == "pending").count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_normalize_like_v1() {
        assert_eq!(normalize_path(&json!("game.Workspace.Map")), vec!["Workspace", "Map"]);
        assert_eq!(normalize_path(&json!("ServerScriptService/Main")), vec!["ServerScriptService", "Main"]);
        assert_eq!(normalize_path(&json!("[\"workspace\",\"A\"]")), vec!["Workspace", "A"]);
        assert_eq!(normalize_path(&json!(["StarterPlayerScripts", "UI"])), vec!["StarterPlayer", "StarterPlayerScripts", "UI"]);
        assert!(validate_path(&json!("CoreGui/X")).is_err());
    }

    #[test]
    fn validates_changes() {
        let ok =
            validate(&json!({ "kind": "create_instance", "parent": "ServerScriptService", "name": "Shop", "className": "Script", "reason": "Tambah toko" }))
                .unwrap();
        assert_eq!(ok["className"], "Script");
        assert!(validate(&json!({ "kind": "create_instance", "parent": "Workspace", "name": "X", "className": "Sound", "reason": "r" })).is_err());
        assert!(validate(&json!({ "kind": "update_script", "path": "Workspace/A", "source": "x", "reason": "r" })).is_err(), "expectedSource wajib");
        let doc = validate(&json!({ "kind": "update_document", "docName": "Plan", "source": "baru", "expectedSource": "", "reason": "r" })).unwrap();
        assert_eq!(doc["docName"], "Plan.md");
    }
}
