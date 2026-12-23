//! edit_script lewat ToolCtx dengan plugin tiruan yang meniru read_script dan apply_change StudioTools v1
//! (string.split per baris, potongan 200 baris, expectedSource harus sama persis).
use pronesia2::{app::App, store::Store, tools::ToolCtx};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

type Scripts = Arc<Mutex<HashMap<String, String>>>;

fn read_script(scripts: &Scripts, args: &Value) -> Result<Value, String> {
    let key = args["path"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect::<Vec<_>>().join("/");
    let source = scripts.lock().unwrap().get(&key).cloned().ok_or("Instance not found")?;
    let lines: Vec<&str> = source.split('\n').collect();
    let first = args["startLine"].as_u64().unwrap_or(1).max(1) as usize;
    let count = args["lineCount"].as_u64().unwrap_or(200).clamp(1, 200) as usize;
    let last = (first + count - 1).min(lines.len());
    let picked = if first <= last { lines[first - 1..last].join("\n") } else { String::new() };
    Ok(json!({ "path": args["path"], "source": picked, "startLine": first, "endLine": last, "totalLines": lines.len() }))
}

fn apply_change(scripts: &Scripts, change: &Value) -> Result<Value, String> {
    assert_eq!(change["kind"], "update_script");
    let key = change["path"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect::<Vec<_>>().join("/");
    let mut map = scripts.lock().unwrap();
    let current = map.get(&key).ok_or("Instance not found")?;
    if current != change["expectedSource"].as_str().unwrap() {
        return Err("Script changed since AI read it. Reject and ask AI to re-read the latest source.".into());
    }
    map.insert(key, change["source"].as_str().unwrap().to_string());
    Ok(json!({ "path": change["path"], "message": "Applied. Use Studio Undo to revert." }))
}

async fn setup(project: &str) -> (Arc<App>, Scripts, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!("pn2-edit-{}", pronesia2::util::new_id()));
    let app = App::new(Store::open(root.join("data")).unwrap());
    let scripts: Scripts = Arc::new(Mutex::new(HashMap::new()));
    app.hub.connect(project, "s1", "Map").unwrap();
    let (hub, map, project) = (app.hub.clone(), scripts.clone(), project.to_string());
    tokio::spawn(async move {
        loop {
            let Ok(sync) = hub.sync(&project, "s1", 2000).await else { break };
            for command in sync["commands"].as_array().cloned().unwrap_or_default() {
                let outcome = match command["name"].as_str().unwrap() {
                    "read_script" => read_script(&map, &command["args"]),
                    "apply_change" => apply_change(&map, &command["args"]),
                    // Peta proyek: hasil pengumpulan di Studio (assets/project-map.luau) sebagai teks JSON.
                    "execute_luau" if command["args"]["code"] == pronesia2::projectmap::COLLECT_CODE => Ok(json!({ "output": "", "returned": json!({
                        "scripts": [
                            { "path": ["ServerScriptService", "Combat"], "class": "Script", "lines": 455, "requires": ["game.ReplicatedStorage.Damage"], "exports": [], "remoteApi": [], "mentions": [] },
                            { "path": ["ReplicatedStorage", "Damage"], "class": "ModuleScript", "lines": 3, "requires": [], "exports": ["hit"], "remoteApi": [], "mentions": [] }
                        ], "remotes": [], "truncated": false }).to_string() })),
                    "execute_luau" if command["args"]["code"] == pronesia2::audit::CODE => {
                        Ok(json!({ "output": "", "returned": json!({ "scanned": 1, "truncated": false,
                        "findings": [{ "path": ["ServerScriptService", "Combat"], "line": 3, "severity": "high", "rule": "remote-validation", "message": "never checks the arguments" }] }).to_string() }))
                    }
                    "validate_custom_plugin" => Ok(json!({ "valid": true, "executed": false })),
                    other => Err(format!("unexpected {other}")),
                };
                let body = match outcome {
                    Ok(data) => json!({ "id": command["id"], "ok": true, "data": data }),
                    Err(error) => json!({ "id": command["id"], "ok": false, "error": error }),
                };
                hub.result(&project, "s1", &body).unwrap();
            }
        }
    });
    (app, scripts, root)
}

#[tokio::test]
async fn edit_script_changes_only_the_given_lines() {
    let project = "place_edit";
    let (app, scripts, root) = setup(project).await;
    let long: String = (1..=450).map(|i| format!("local v{i} = {i}\n")).collect();
    let original = format!("{long}local function hit(player)\n\tplayer.Health -= 10\nend\nreturn hit\n");
    scripts.lock().unwrap().insert("ServerScriptService/Combat".into(), original.clone());

    // Mode direct: diterapkan langsung, sisa script tetap sama persis (script lebih dari 200 baris dibaca utuh).
    let direct = ToolCtx { app: app.clone(), project: project.into(), mode: "direct".into(), chat: None };
    let out = direct
        .execute(
            "edit_script",
            &json!({ "path": ["ServerScriptService", "Combat"], "reason": "Kurangi damage",
                "edits": [{ "oldText": "\tplayer.Health -= 10", "newText": "\tplayer.Health -= 5" }] }),
        )
        .await
        .unwrap();
    assert_eq!(out["status"], "applied", "{out}");
    assert_eq!(out["edits"][0], "edit 1: line 452, 1 line(s) replaced by 1");
    assert_eq!(scripts.lock().unwrap()["ServerScriptService/Combat"], original.replace("-= 10", "-= 5"));

    // Mode review: hanya usulan; expectedSource diisi otomatis dengan isi script saat itu.
    let review = ToolCtx { app: app.clone(), project: project.into(), mode: "review".into(), chat: None };
    let staged = review
        .execute(
            "edit_script",
            &json!({ "path": "ServerScriptService/Combat", "reason": "r", "edits": [{ "oldText": "return hit", "newText": "return { hit = hit }" }] }),
        )
        .await
        .unwrap();
    assert_eq!(staged["status"], "pending");
    let proposal = app.proposal(project, staged["id"].as_str().unwrap()).unwrap();
    assert_eq!(proposal["kind"], "update_script");
    assert_eq!(proposal["expectedSource"], json!(original.replace("-= 10", "-= 5")));
    assert!(proposal["source"].as_str().unwrap().ends_with("return { hit = hit }\n"));

    // Teks yang tidak ada: tidak ada usulan baru dan script tidak berubah.
    let before = app.list_proposals(project).unwrap().len();
    let error = review
        .execute(
            "edit_script",
            &json!({ "path": ["ServerScriptService", "Combat"], "reason": "r", "edits": [{ "oldText": "player.Health -= 99", "newText": "x" }] }),
        )
        .await
        .unwrap_err();
    assert!(error.message.contains("not found"), "{}", error.message);
    assert_eq!(app.list_proposals(project).unwrap().len(), before);

    // Mode plan menolak, dan edit_script dihitung sebagai tool yang mengubah place.
    let plan = ToolCtx { app: app.clone(), project: project.into(), mode: "plan".into(), chat: None };
    assert!(plan.execute("edit_script", &json!({ "path": ["ServerScriptService", "Combat"], "reason": "r", "edits": [] })).await.is_err());
    assert!(pronesia2::ai::changes_place("edit_script", &pronesia2::tools::definitions()));
    let def = pronesia2::tools::definitions().into_iter().find(|d| d["name"] == "edit_script").unwrap();
    assert!(!pronesia2::agents::read_only(&def), "sub-agen read-only tidak mendapat edit_script");
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn project_map_and_module_dependents() {
    let project = "place_map";
    let (app, scripts, root) = setup(project).await;
    scripts.lock().unwrap().insert("ReplicatedStorage/Damage".into(), "local M = {}\nfunction M.hit() end\nreturn M\n".into());
    let ctx = ToolCtx { app: app.clone(), project: project.into(), mode: "review".into(), chat: None };
    let map = ctx.execute("project_map", &json!({})).await.unwrap();
    let text = map.as_str().unwrap();
    assert!(text.contains("- ServerScriptService/Combat (Script, 455 lines); requires Damage"), "{text}");
    assert!(text.contains("- ReplicatedStorage/Damage (ModuleScript, 3 lines); exports hit; required by Combat"), "{text}");
    // Mengubah modul: script yang me-require-nya disebut.
    let staged = ctx
        .execute("edit_script", &json!({ "path": ["ReplicatedStorage", "Damage"], "reason": "r", "edits": [{ "oldText": "function M.hit() end", "newText": "function M.hit(amount) end" }] }))
        .await
        .unwrap();
    assert_eq!(staged["requiredBy"], json!(["ServerScriptService/Combat"]), "{staged}");
    assert!(pronesia2::agents::read_only(&pronesia2::tools::definitions().into_iter().find(|d| d["name"] == "project_map").unwrap()));
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn audit_place_reports_findings_by_line() {
    let project = "place_audit";
    let (app, _scripts, root) = setup(project).await;
    let ctx = ToolCtx { app: app.clone(), project: project.into(), mode: "plan".into(), chat: None };
    let text = ctx.execute("audit_place", &json!({})).await.unwrap();
    let text = text.as_str().unwrap();
    assert!(text.starts_with("Audit of 1 scripts: 1 high, 0 medium, 0 low."), "{text}");
    assert!(text.contains("- ServerScriptService/Combat line 3 [remote-validation]"), "{text}");
    let _ = std::fs::remove_dir_all(&root);
}
