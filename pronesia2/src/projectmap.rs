//! Peta proyek: semua script di place dengan jenisnya, sisi (server/client/bersama), modul yang di-require, fungsi
//! yang diekspor modul, RemoteEvent yang dipakai dan siapa memakai siapa. Fakta dikumpulkan di Studio oleh
//! `assets/project-map.luau` (hanya membaca), lalu disusun di sini menjadi teks ringkas untuk AI. AI membacanya
//! sebelum menulis kode, supaya memakai ulang modul dan remote yang sudah ada, bukan membuat versi kedua.
use crate::util::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub const COLLECT_CODE: &str = include_str!("assets/project-map.luau");
const FILE: &str = "project-map.json";
/// Peta yang lebih muda dari ini dipakai lagi tanpa membaca Studio ulang.
pub const FRESH_MS: i64 = 120_000;

#[derive(Clone)]
struct Script {
    path: Vec<String>,
    class: String,
    lines: u64,
    requires: Vec<String>,
    exports: Vec<String>,
    remote_api: Vec<String>,
    mentions: Vec<String>,
    top: String,
    disabled: bool,
    run_context: String,
}

fn strings(value: &Value) -> Vec<String> {
    value.as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default()
}

fn parse(data: &Value) -> (Vec<Script>, Vec<Value>) {
    let scripts = data["scripts"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .map(|r| Script {
                    path: strings(&r["path"]),
                    class: r["class"].as_str().unwrap_or("").to_string(),
                    lines: r["lines"].as_u64().unwrap_or(0),
                    requires: strings(&r["requires"]),
                    exports: strings(&r["exports"]),
                    remote_api: strings(&r["remoteApi"]),
                    mentions: strings(&r["mentions"]),
                    top: r["top"].as_str().unwrap_or("").to_string(),
                    disabled: r["disabled"].as_bool().unwrap_or(false),
                    run_context: r["runContext"].as_str().unwrap_or("").to_string(),
                })
                .collect()
        })
        .unwrap_or_default();
    (scripts, data["remotes"].as_array().cloned().unwrap_or_default())
}

/// Sisi tempat script berjalan, menurut jenis, RunContext dan letaknya.
fn side(script: &Script) -> &'static str {
    let root = script.path.first().map(String::as_str).unwrap_or("");
    match script.class.as_str() {
        "ModuleScript" => "module",
        "LocalScript" => "client",
        _ if script.run_context == "Client" => "client",
        _ if script.run_context == "Server" => "server",
        _ if matches!(root, "ServerScriptService" | "ServerStorage" | "Workspace") => "server",
        _ if matches!(root, "StarterGui" | "StarterPack" | "StarterPlayer" | "ReplicatedFirst") => "server (legacy Script in a client folder)",
        _ => "server",
    }
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

const SERVICES: &[&str] = &[
    "Workspace",
    "ReplicatedFirst",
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

/// Path dari rantai `game.A.B`, `game:GetService("A"):WaitForChild("B")`, `script.Parent.X`, `ReplicatedStorage.X`
/// (variabel bernama service). None kalau rantainya memakai hal lain (variabel, indeks, panggilan lain).
fn chain_path(expr: &str, from: &Script) -> Option<Vec<String>> {
    let mut rest = expr.trim();
    let mut path: Vec<String> = Vec::new();
    let start: String = rest.chars().take_while(|c| is_ident(*c)).collect();
    rest = &rest[start.len()..];
    match start.as_str() {
        "game" => {}
        "script" => path = from.path.clone(),
        "workspace" => path.push("Workspace".into()),
        name if SERVICES.contains(&name) => path.push(name.to_string()),
        _ => return None,
    }
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('.') {
            let name: String = after.chars().take_while(|c| is_ident(*c)).collect();
            if name.is_empty() {
                return None;
            }
            rest = &after[name.len()..];
            if name == "Parent" {
                path.pop()?;
            } else {
                path.push(name);
            }
        } else if let Some(after) = rest.strip_prefix(':') {
            let method: String = after.chars().take_while(|c| is_ident(*c)).collect();
            let after = after[method.len()..].trim_start().strip_prefix('(')?.trim_start();
            let quote = after.chars().next().filter(|c| *c == '"' || *c == '\'')?;
            let close = after[1..].find(quote)? + 1;
            let name = after[1..close].to_string();
            let tail = &after[close + 1..];
            let end = tail.find(')')?;
            rest = &tail[end + 1..];
            match method.as_str() {
                "GetService" if path.is_empty() => path.push(name),
                "WaitForChild" | "FindFirstChild" => path.push(name),
                _ => return None,
            }
        } else {
            return None;
        }
    }
    (!path.is_empty()).then_some(path)
}

/// Modul yang dimaksud ekspresi require(...): rantai path lengkap kalau bisa dibaca, selain itu nama terakhir di
/// ekspresi (atau string terakhir) yang cocok dengan tepat satu ModuleScript.
fn resolve(expr: &str, from: &Script, modules: &[&Script]) -> Option<Vec<String>> {
    let expr = expr.trim();
    if let Some(path) = chain_path(expr, from) {
        if modules.iter().any(|m| m.path == path) {
            return Some(path);
        }
    }
    // Nama terakhir: string terakhir kalau ada, atau kata terakhir.
    let quoted = expr.rsplit(['"', '\'']).nth(1).filter(|s| !s.is_empty() && s.chars().all(|c| is_ident(c) || c == ' '));
    let last = quoted.map(String::from).or_else(|| {
        let word: String = expr.chars().rev().skip_while(|c| !is_ident(*c)).take_while(|c| is_ident(*c)).collect::<String>().chars().rev().collect();
        (!word.is_empty()).then_some(word)
    })?;
    let found: Vec<&&Script> = modules.iter().filter(|m| m.path.last() == Some(&last)).collect();
    match found.as_slice() {
        [one] => Some(one.path.clone()),
        _ => None,
    }
}

fn short(path: &[String]) -> String {
    path.join("/")
}

/// Susun peta dari hasil pengumpulan di Studio: {text, scripts, modules, remotes, warnings}.
pub fn build(data: &Value) -> Value {
    let (scripts, remotes) = parse(data);
    let modules: Vec<&Script> = scripts.iter().filter(|s| s.class == "ModuleScript").collect();
    let mut required_by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut edges: Vec<(String, Vec<String>, Vec<String>)> = Vec::new();
    for script in &scripts {
        let mut resolved = Vec::new();
        let mut unknown = Vec::new();
        for expr in &script.requires {
            match resolve(expr, script, &modules) {
                Some(path) => {
                    required_by.entry(short(&path)).or_default().push(short(&script.path));
                    resolved.push(path.last().cloned().unwrap_or_default());
                }
                None => unknown.push(clip(expr, 60)),
            }
        }
        edges.push((short(&script.path), resolved, unknown));
    }
    let mut lines = vec![format!(
        "Project map: {} scripts ({} modules), {} remotes/bindables{}. Reuse these before writing new code; paths are edit-mode paths.",
        scripts.len(),
        modules.len(),
        remotes.len(),
        if data["truncated"] == true { ", list cut at 1500 scripts" } else { "" }
    )];
    let mut warnings = Vec::new();
    for (title, wanted) in [("Server scripts", "server"), ("Client scripts", "client"), ("Modules", "module")] {
        let group: Vec<&Script> = scripts.iter().filter(|s| side(s).starts_with(wanted)).collect();
        if group.is_empty() {
            continue;
        }
        lines.push(format!("\n{title}:"));
        for script in group {
            let key = short(&script.path);
            let (_, resolved, unknown) = edges.iter().find(|(k, _, _)| *k == key).cloned().unwrap_or_default();
            let mut parts = vec![format!("{} lines", script.lines)];
            if script.disabled {
                parts.push("DISABLED".into());
            }
            if side(script).contains("legacy") {
                parts.push("legacy Script in a client folder".into());
            }
            let mut text = format!("- {key} ({}{}", script.class, parts.iter().map(|p| format!(", {p}")).collect::<String>());
            text.push(')');
            if !script.top.is_empty() {
                text.push_str(&format!(" \"{}\"", clip(&script.top, 80)));
            }
            if !script.exports.is_empty() {
                text.push_str(&format!("; exports {}", script.exports.join(", ")));
            }
            if !resolved.is_empty() {
                text.push_str(&format!("; requires {}", resolved.join(", ")));
            }
            if !unknown.is_empty() {
                text.push_str(&format!("; requires (unresolved) {}", unknown.join(", ")));
            }
            if let Some(users) = required_by.get(&key) {
                let names: Vec<&str> = users.iter().map(|u| u.rsplit('/').next().unwrap_or(u)).collect();
                text.push_str(&format!("; required by {}", names.join(", ")));
            }
            if !script.mentions.is_empty() {
                text.push_str(&format!("; remotes {}", script.mentions.join(", ")));
            }
            lines.push(text);
        }
    }
    if !remotes.is_empty() {
        lines.push("\nRemotes and bindables:".into());
        for remote in &remotes {
            let name = remote["name"].as_str().unwrap_or("");
            let users: Vec<&Script> = scripts.iter().filter(|s| s.mentions.iter().any(|m| m == name)).collect();
            let class = remote["class"].as_str().unwrap_or("");
            let path = short(&strings(&remote["path"]));
            let user_names = |list: &[&Script]| list.iter().map(|s| s.path.last().cloned().unwrap_or_default()).collect::<Vec<_>>().join(", ");
            if users.is_empty() {
                lines.push(format!("- {path} ({class}): no script mentions it"));
                continue;
            }
            lines.push(format!("- {path} ({class}): used by {}", user_names(&users)));
            // Remote yang dikirim dari client tapi tidak punya penanganan di server (atau sebaliknya).
            let fires = users.iter().any(|s| s.remote_api.iter().any(|a| a == "FireServer" || a == "InvokeServer"));
            let handles = users.iter().any(|s| s.remote_api.iter().any(|a| a == "OnServerEvent" || a == "OnServerInvoke"));
            if class.starts_with("Remote") && fires && !handles {
                warnings.push(format!("{path}: the client fires it but no script handles OnServerEvent/OnServerInvoke."));
            }
            let sends = users.iter().any(|s| s.remote_api.iter().any(|a| a == "FireClient" || a == "FireAllClients"));
            let listens = users.iter().any(|s| s.remote_api.iter().any(|a| a == "OnClientEvent"));
            if class.starts_with("Remote") && sends && !listens {
                warnings.push(format!("{path}: the server fires it to clients but no script listens to OnClientEvent."));
            }
        }
    }
    // Nama modul yang sama di dua tempat biasanya tanda sistem ganda.
    let mut by_name: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for module in &modules {
        if let Some(name) = module.path.last() {
            by_name.entry(name.as_str()).or_default().push(short(&module.path));
        }
    }
    for (name, paths) in by_name.iter().filter(|(_, p)| p.len() > 1) {
        warnings.push(format!("{} modules are named {name} ({}): check whether they do the same job.", paths.len(), paths.join(", ")));
    }
    if !warnings.is_empty() {
        lines.push("\nPossible problems:".into());
        lines.extend(warnings.iter().map(|w| format!("- {w}")));
    }
    json!({
        "text": lines.join("\n"),
        "scripts": scripts.len(),
        "modules": modules.len(),
        "remotes": remotes.len(),
        "requiredBy": required_by,
        "warnings": warnings,
    })
}

/// Peta yang tersimpan untuk place ini (dengan waktu pembuatannya), kalau ada.
pub fn cached(store: &crate::store::Store, project: &str) -> Option<Value> {
    let file = store.project_dir(project).ok()?.join(FILE);
    let value = read_json(&file, Value::Null);
    value.is_object().then_some(value)
}

pub fn save(store: &crate::store::Store, project: &str, map: &Value) -> R<Value> {
    let mut stored = map.clone();
    stored["builtAt"] = json!(now_ms());
    write_json(&store.project_dir(project)?.join(FILE), &stored)?;
    Ok(stored)
}

/// Script yang me-require modul di `path`, menurut peta tersimpan (kosong kalau belum ada peta).
pub fn dependents(store: &crate::store::Store, project: &str, path: &[String]) -> Vec<String> {
    cached(store, project).map(|m| strings(&m["requiredBy"][short(path)])).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Value {
        json!({
            "scripts": [
                { "path": ["ServerScriptService", "Main"], "class": "Script", "lines": 40, "runContext": "Legacy", "disabled": false,
                  "requires": ["game.ReplicatedStorage.Modules.ShopService", "script.Parent.Lib.Util", "game:GetService(\"ReplicatedStorage\"):WaitForChild(\"Data\")"],
                  "exports": [], "remoteApi": ["OnServerEvent"], "mentions": ["BuyItem"] },
                { "path": ["ServerScriptService", "Lib", "Util"], "class": "ModuleScript", "lines": 10, "requires": [], "exports": ["clamp"], "remoteApi": [], "mentions": [] },
                { "path": ["ReplicatedStorage", "Modules", "ShopService"], "class": "ModuleScript", "lines": 80, "top": "Shop prices", "requires": [], "exports": ["buy", "getPrice"], "remoteApi": [], "mentions": [] },
                { "path": ["StarterPlayer", "StarterPlayerScripts", "ShopUI"], "class": "LocalScript", "lines": 30, "requires": ["game.ReplicatedStorage.Modules.ShopService"], "exports": [], "remoteApi": ["FireServer"], "mentions": ["BuyItem", "Notify"] },
                { "path": ["ReplicatedStorage", "Old", "ShopService"], "class": "ModuleScript", "lines": 12, "requires": [], "exports": [], "remoteApi": [], "mentions": [] }
            ],
            "remotes": [
                { "path": ["ReplicatedStorage", "Remotes", "BuyItem"], "class": "RemoteEvent", "name": "BuyItem" },
                { "path": ["ReplicatedStorage", "Remotes", "Notify"], "class": "RemoteEvent", "name": "Notify" },
                { "path": ["ReplicatedStorage", "Remotes", "Unused"], "class": "RemoteEvent", "name": "Unused" }
            ],
            "truncated": false
        })
    }

    #[test]
    fn requires_resolve_relative_and_by_name() {
        let map = build(&sample());
        let text = map["text"].as_str().unwrap();
        assert!(
            text.contains("- ServerScriptService/Main (Script, 40 lines); requires ShopService, Util; requires (unresolved) game:GetService"),
            "full paths resolve even with two ShopService modules:\n{text}"
        );
        assert!(text.contains("game:GetService(\"ReplicatedStorage\"):WaitForChild(\"Data\")"), "unknown module is listed as unresolved:\n{text}");
        assert_eq!(map["requiredBy"]["ServerScriptService/Lib/Util"], json!(["ServerScriptService/Main"]));
    }

    #[test]
    fn remotes_and_problems_are_listed() {
        let map = build(&sample());
        let text = map["text"].as_str().unwrap();
        assert!(text.contains("- ReplicatedStorage/Remotes/BuyItem (RemoteEvent): used by Main, ShopUI"), "{text}");
        assert!(text.contains("- ReplicatedStorage/Remotes/Unused (RemoteEvent): no script mentions it"), "{text}");
        let warnings = map["warnings"].to_string();
        assert!(warnings.contains("Notify: the client fires it but no script handles"), "{warnings}");
        assert!(!warnings.contains("BuyItem:"), "BuyItem has a handler: {warnings}");
        assert!(warnings.contains("2 modules are named ShopService"), "{warnings}");
    }

    #[test]
    fn groups_and_module_details() {
        let text = build(&sample())["text"].as_str().unwrap().to_string();
        let server = text.find("Server scripts:").unwrap();
        let client = text.find("Client scripts:").unwrap();
        let modules = text.find("Modules:").unwrap();
        assert!(server < client && client < modules);
        assert!(text.contains("- ReplicatedStorage/Modules/ShopService (ModuleScript, 80 lines) \"Shop prices\"; exports buy, getPrice"), "{text}");
        assert!(text.starts_with("Project map: 5 scripts (3 modules), 3 remotes/bindables."));
    }

    #[test]
    fn chains_are_read() {
        let from = Script {
            path: vec!["ServerScriptService".into(), "Systems".into(), "Main".into()],
            class: "Script".into(),
            lines: 1,
            requires: vec![],
            exports: vec![],
            remote_api: vec![],
            mentions: vec![],
            top: String::new(),
            disabled: false,
            run_context: String::new(),
        };
        let p = |e: &str| chain_path(e, &from).map(|v| v.join("/"));
        assert_eq!(p("game:GetService(\"ReplicatedStorage\"):WaitForChild(\"Modules\").Shop").as_deref(), Some("ReplicatedStorage/Modules/Shop"));
        assert_eq!(p("script.Parent.Util").as_deref(), Some("ServerScriptService/Systems/Util"));
        assert_eq!(p("script.Parent.Parent.Shared:WaitForChild('Net', 5)").as_deref(), Some("ServerScriptService/Shared/Net"));
        assert_eq!(p("ReplicatedStorage.Packages.Knit").as_deref(), Some("ReplicatedStorage/Packages/Knit"));
        assert_eq!(p("modules.Shop"), None);
        assert_eq!(p("game.ReplicatedStorage[name]"), None);
    }

    #[test]
    fn unique_names_resolve_without_a_path() {
        let mut data = sample();
        data["scripts"].as_array_mut().unwrap().pop();
        let map = build(&data);
        assert_eq!(
            map["requiredBy"]["ReplicatedStorage/Modules/ShopService"],
            json!(["ServerScriptService/Main", "StarterPlayer/StarterPlayerScripts/ShopUI"])
        );
    }
}
