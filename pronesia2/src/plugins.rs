//! Plugin kustom, sama dengan bridge/plugins.mjs di v1:
//! - perintah Luau kustom per place (`custom-plugins.json` di folder project, file yang sama dengan v1), dan
//! - pustaka plugin hosted `nesia-plugin-v1` yang disimpan dan dijalankan oleh plugin penghubung di Studio
//!   (perintah `hosted_plugin`, modul HostedPlugins dari v1).
use crate::app::App;
use crate::store::Store;
use crate::util::*;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

/// Aturan untuk prompt sistem, sama dengan PLUGIN_RULE v1.
pub const PLUGIN_RULE: &str = "For full custom plugins, read custom_plugin_reference, then use list_hosted_plugins/read_hosted_plugin/manage_hosted_plugin. Build offline multi-module Studio packages with UI and ctx lifecycle/settings APIs; do not substitute legacy command tools. Install compiles only, open executes. Read logs and verify the requested behavior in Studio before claiming tested. Never retry timed-out mutations automatically. Legacy save_custom_plugin is only for one-shot commands.";
const SDK: &str = include_str!("../../bridge/plugin-sdk.luau");
const REFERENCE: &str = include_str!("../../bridge/plugin-reference.md");
const EXAMPLE: &str = include_str!("../../bridge/hosted-plugin-example.json");
/// Di v2 tidak ada panel Nesia di Studio: pustakanya dibuka dari tab Plugin di jendela aplikasi.
const V2_NOTE: &str = "\n\n## ProNesia CLI 2\n\nIn ProNesia CLI 2 the library is shown in the Plugin tab of the app window (install, export, open, stop, enable/disable, restore previous version, remove), and packages run inside the ProNesia Connector Studio plugin. \"Open from Nesia\" above means that tab or manage_hosted_plugin operation open. Opening needs the app connected to Studio; a package that is already open keeps running in Studio on its own.\n";
const OPERATIONS: &[&str] = &["install", "open", "stop", "toggle", "rollback", "remove", "refresh"];
/// Operasi dari jendela: semuanya, ditambah list dan export.
pub const WINDOW_OPERATIONS: &[&str] = &["list", "export", "install", "open", "stop", "toggle", "rollback", "remove", "refresh"];

/// Kode yang dikirim ke Studio: SDK v1 + perintah, persis seperti pluginCode() di v1.
pub fn plugin_code(code: &str) -> String {
    format!(
        "{SDK}\nlocal function command()\n{code}\nend\nlocal result = table.pack(pcall(command))\nfor i = #cleanup, 1, -1 do pcall(cleanup[i]) end\nif not result[1] then error(result[2], 0) end\nreturn table.unpack(result, 2, result.n)"
    )
}

pub fn reference() -> String {
    format!("{REFERENCE}{V2_NOTE}")
}

pub fn hosted_example() -> Value {
    serde_json::from_str(EXAMPLE).unwrap_or(Value::Null)
}

/// Argumen perintah hosted_plugin, divalidasi seperti manage_hosted_plugin di v1.
pub fn hosted_payload(args: &Value, allowed: &[&str]) -> R<Value> {
    let operation = args["operation"].as_str().unwrap_or("");
    check(allowed.contains(&operation), "Invalid hosted plugin operation")?;
    let mut payload = json!({ "operation": operation });
    match operation {
        "install" => {
            let package = match &args["package"] {
                Value::String(text) => {
                    check(text.chars().count() <= 400_000, "Expected text (max 400000 characters)")?;
                    serde_json::from_str(text).map_err(|e| ApiError::bad(format!("package is not valid JSON: {e}")))?
                }
                Value::Object(_) => args["package"].clone(),
                _ => return Err(ApiError::bad("package required (nesia-plugin-v1 JSON)")),
            };
            check(package.is_object(), "package must be a JSON object")?;
            payload["package"] = package;
            if !args["expectedVersion"].is_null() {
                let version = args["expectedVersion"].as_u64().ok_or_else(|| ApiError::bad("Invalid expectedVersion"))?;
                payload["expectedVersion"] = json!(version);
            }
        }
        "refresh" | "list" => {}
        _ => {
            payload["id"] = json!(safe_id(args["id"].as_str().unwrap_or(""))?);
            if operation == "toggle" {
                payload["enabled"] = json!(args["enabled"].as_bool().ok_or_else(|| ApiError::bad("enabled must be boolean"))?);
            }
        }
    }
    Ok(payload)
}

pub fn manage_payload(args: &Value) -> R<Value> {
    hosted_payload(args, OPERATIONS)
}

/// Perintah Luau kustom per place. Bukan sandbox: berjalan dengan izin Studio biasa.
#[derive(Default)]
pub struct Plugins {
    running: Mutex<HashSet<String>>,
    file_lock: Mutex<()>,
}

fn file(store: &Store, project: &str) -> R<PathBuf> {
    Ok(store.project_dir(project)?.join("custom-plugins.json"))
}

pub fn list(store: &Store, project: &str) -> R<Vec<Value>> {
    Ok(read_json(&file(store, project)?, json!([])).as_array().cloned().unwrap_or_default())
}

fn write(store: &Store, project: &str, entries: &[Value]) -> R<()> {
    Ok(write_json(&file(store, project)?, &Value::Array(entries.to_vec()))?)
}

fn optional_text(args: &Value, key: &str, max: usize) -> R<String> {
    match &args[key] {
        Value::Null => Ok(String::new()),
        Value::String(text) if text.chars().count() <= max => Ok(text.clone()),
        _ => Err(ApiError::bad(format!("Expected text (max {max} characters)"))),
    }
}

impl Plugins {
    pub fn save(&self, store: &Store, project: &str, args: &Value) -> R<Value> {
        let _guard = self.file_lock.lock().unwrap();
        let entries = list(store, project)?;
        let wanted = args["id"].as_str().filter(|id| !id.is_empty());
        let previous = match wanted {
            Some(id) => {
                let id = safe_id(id)?;
                Some(entries.iter().find(|p| p["id"] == id.as_str()).cloned().ok_or_else(|| ApiError::bad("Custom plugin not found"))?)
            }
            None => None,
        };
        if let Some(previous) = &previous {
            check(args["expectedVersion"].as_i64().is_some() && args["expectedVersion"] == previous["version"], "Plugin changed; read it again before saving")?;
        }
        let name = optional_text(args, "name", 100)?.trim().to_string();
        let code = optional_text(args, "code", 100_000)?.trim().to_string();
        check(!name.is_empty() && !code.is_empty(), "Name and Luau code are required")?;
        let description = optional_text(args, "description", 1000)?;
        let plugin = json!({
            "id": previous.as_ref().map(|p| p["id"].clone()).unwrap_or_else(|| json!(new_id())),
            "name": name, "description": description, "code": code,
            "enabled": previous.as_ref().and_then(|p| p["enabled"].as_bool()).unwrap_or(true),
            "version": previous.as_ref().and_then(|p| p["version"].as_i64()).unwrap_or(0) + 1,
            "updatedAt": now_ms(),
        });
        let mut next: Vec<Value> = entries.into_iter().filter(|p| p["id"] != plugin["id"]).collect();
        next.push(plugin.clone());
        write(store, project, &next)?;
        Ok(plugin)
    }

    pub fn toggle(&self, store: &Store, project: &str, id: &str, enabled: Option<bool>) -> R<Value> {
        let enabled = enabled.ok_or_else(|| ApiError::bad("enabled must be boolean"))?;
        let _guard = self.file_lock.lock().unwrap();
        let mut entries = list(store, project)?;
        let id = safe_id(id)?;
        let plugin = entries.iter_mut().find(|p| p["id"] == id.as_str()).ok_or_else(|| ApiError::bad("Custom plugin not found"))?;
        plugin["enabled"] = json!(enabled);
        let result = plugin.clone();
        write(store, project, &entries)?;
        Ok(result)
    }

    /// Tambahan v2: hapus perintah kustom dari jendela.
    pub fn remove(&self, store: &Store, project: &str, id: &str) -> R<Value> {
        let _guard = self.file_lock.lock().unwrap();
        let entries = list(store, project)?;
        let id = safe_id(id)?;
        check(entries.iter().any(|p| p["id"] == id.as_str()), "Custom plugin not found")?;
        let next: Vec<Value> = entries.into_iter().filter(|p| p["id"] != id.as_str()).collect();
        write(store, project, &next)?;
        Ok(json!({ "removed": true }))
    }

    /// Simpan hasil cek/jalan hanya kalau versinya masih sama: hasil lama tidak boleh mengesahkan suntingan baru.
    fn record(&self, store: &Store, project: &str, plugin: &Value, field: &str, mut result: Value) {
        let _guard = self.file_lock.lock().unwrap();
        let Ok(mut entries) = list(store, project) else { return };
        if let Some(current) = entries.iter_mut().find(|p| p["id"] == plugin["id"]) {
            if current["version"] == plugin["version"] {
                result["version"] = plugin["version"].clone();
                result["at"] = json!(now_ms());
                current[field] = result;
                let _ = write(store, project, &entries);
            }
        }
    }

    fn find(store: &Store, project: &str, id: &str) -> R<Option<Value>> {
        let id = safe_id(id)?;
        Ok(list(store, project)?.into_iter().find(|p| p["id"] == id.as_str()))
    }

    pub async fn validate(&self, app: &App, project: &str, id: &str) -> R<Value> {
        let plugin = Self::find(&app.store, project, id)?.ok_or_else(|| ApiError::bad("Custom plugin not found"))?;
        let code = plugin_code(plugin["code"].as_str().unwrap_or(""));
        let result = app.hub.command(project, "validate_custom_plugin", json!({ "code": code })).await?;
        check(result["valid"].is_boolean(), "Invalid compilation response; update the Studio plugin")?;
        self.record(&app.store, project, &plugin, "validation", result.clone());
        let mut out = result;
        out["version"] = plugin["version"].clone();
        out["executed"] = json!(false);
        Ok(out)
    }

    pub async fn run(&self, app: &App, project: &str, id: &str) -> R<Value> {
        let plugin = Self::find(&app.store, project, id)?.filter(|p| p["enabled"] == true).ok_or_else(|| ApiError::bad("Custom plugin missing or disabled"))?;
        let lock = format!("{project}:{}", plugin["id"].as_str().unwrap_or(""));
        check(self.running.lock().unwrap().insert(lock.clone()), "Plugin is already running")?;
        let result = self.run_locked(app, project, &plugin).await;
        self.running.lock().unwrap().remove(&lock);
        result
    }

    async fn run_locked(&self, app: &App, project: &str, plugin: &Value) -> R<Value> {
        let code = plugin_code(plugin["code"].as_str().unwrap_or(""));
        let outcome = async {
            let compiled = app.hub.command(project, "validate_custom_plugin", json!({ "code": code })).await?;
            if compiled["valid"].is_boolean() {
                self.record(&app.store, project, plugin, "validation", compiled.clone());
            }
            check(compiled["valid"] == true, compiled["error"].as_str().unwrap_or("Compilation not confirmed; update the Studio plugin"))?;
            let current = Self::find(&app.store, project, plugin["id"].as_str().unwrap_or(""))?;
            check(
                current.is_some_and(|c| c["enabled"] == true && c["version"] == plugin["version"]),
                "Plugin changed or disabled during compilation; run again",
            )?;
            app.hub.command_with_timeout(project, "execute_luau", json!({ "code": code }), Duration::from_secs(120)).await
        }
        .await;
        match &outcome {
            Ok(result) => {
                let output = clip(&loose(&result["output"]), 20_000);
                let returned = clip(&loose(&result["returned"]), 4_000);
                self.record(&app.store, project, plugin, "lastRun", json!({ "status": "completed", "output": output, "returned": returned }));
            }
            Err(error) => {
                let status = if error.message.to_lowercase().contains("timed out") { "unknown" } else { "failed" };
                self.record(&app.store, project, plugin, "lastRun", json!({ "status": status, "error": clip(&error.message, 4_000) }));
            }
        }
        outcome
    }
}

/// String(x) ala JavaScript untuk hasil Studio.
fn loose(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_code_wraps_like_v1() {
        let code = plugin_code("return 1");
        assert!(code.starts_with("-- SDK v1"));
        assert!(code.contains("\nlocal function command()\nreturn 1\nend\nlocal result = table.pack(pcall(command))"));
        assert!(code.ends_with("return table.unpack(result, 2, result.n)"));
        assert_eq!(hosted_example()["format"], "nesia-plugin-v1");
        assert!(reference().contains("Nesia hosted plugin SDK v1") && reference().contains("Plugin tab"));
    }

    #[test]
    fn hosted_payload_checks_like_v1() {
        let install = manage_payload(&json!({ "operation": "install", "package": "{\"id\":\"a\"}", "expectedVersion": 2 })).unwrap();
        assert_eq!(install, json!({ "operation": "install", "package": { "id": "a" }, "expectedVersion": 2 }));
        assert!(manage_payload(&json!({ "operation": "install", "package": "{", })).is_err());
        assert!(manage_payload(&json!({ "operation": "install", "package": "{}", "expectedVersion": -1 })).is_err());
        assert!(manage_payload(&json!({ "operation": "install", "package": "{}", "expectedVersion": 1.5 })).is_err());
        assert_eq!(manage_payload(&json!({ "operation": "toggle", "id": "a-b", "enabled": false })).unwrap()["enabled"], false);
        assert!(manage_payload(&json!({ "operation": "toggle", "id": "a" })).is_err());
        assert!(manage_payload(&json!({ "operation": "open", "id": "../x" })).is_err());
        assert!(manage_payload(&json!({ "operation": "list" })).is_err(), "list lewat list_hosted_plugins");
        assert_eq!(manage_payload(&json!({ "operation": "refresh", "id": "ignored" })).unwrap(), json!({ "operation": "refresh" }));
        assert_eq!(hosted_payload(&json!({ "operation": "export", "id": "a" }), WINDOW_OPERATIONS).unwrap(), json!({ "operation": "export", "id": "a" }));
    }
}
