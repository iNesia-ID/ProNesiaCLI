//! Tool Play/Stop, Output dan screenshot lewat server MCP Studio tiruan (tests/fake_studio_mcp.py).
//! Berkas tes sendiri karena variabel lingkungan PRONESIA_ROBLOX_MCP_COMMAND berlaku untuk seluruh proses.
use pronesia2::{app::App, store::Store, tools};
use serde_json::{json, Value};

fn python() -> Option<String> {
    ["python3", "python"]
        .iter()
        .find(|p| std::process::Command::new(p).arg("--version").output().map(|o| o.status.success()).unwrap_or(false))
        .map(|p| p.to_string())
}

#[tokio::test]
async fn studio_mcp_tools() {
    let Some(python) = python() else {
        eprintln!("python tidak ada, tes dilewati");
        return;
    };
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fake_studio_mcp.py");
    std::env::set_var("PRONESIA_ROBLOX_MCP_COMMAND", &python);
    std::env::set_var("PRONESIA_ROBLOX_MCP_ARGS", serde_json::to_string(&vec![script.to_string_lossy()]).unwrap());
    let root = std::env::temp_dir().join(format!("pn2-smcp-{}", pronesia2::util::new_id()));
    let app = App::new(Store::open(root.join("data")).unwrap());
    let ctx = tools::ToolCtx { app: app.clone(), project: "place_42".into(), mode: "review".into(), chat: None };

    // Daftar tool: milik ProNesia + roblox_* tanpa studio_id, tanpa duplikat tool yang sudah dibungkus.
    let defs = tools::all_definitions(&app).await;
    let names: Vec<&str> = defs.iter().map(|d| d["name"].as_str().unwrap()).collect();
    for name in ["playtest", "studio_output", "studio_screenshot", "roblox_execute_luau", "roblox_script_read"] {
        assert!(names.contains(&name), "{name} ada");
    }
    assert!(!names.contains(&"roblox_start_stop_play") && !names.contains(&"roblox_screen_capture") && !names.contains(&"roblox_list_roblox_studios"));
    assert!(tools::needs_approval("roblox_execute_luau", &defs));
    assert!(!tools::needs_approval("roblox_script_read", &defs));
    assert!(!tools::needs_approval("playtest", &defs));
    let public = tools::public(&defs);
    assert!(public.iter().all(|t| t.get("readOnly").is_none() && t.get("original").is_none()));

    // Play/Stop dengan studio_id yang dicari otomatis dari nama place.
    let started = ctx.execute("playtest", &json!({ "action": "start" })).await.unwrap();
    assert_eq!(started["result"], "Playtest started");
    let output = ctx.execute("studio_output", &json!({})).await.unwrap();
    assert!(output["studioConsole"].as_str().unwrap().contains("hello from playtest"), "{output}");
    let stopped = ctx.execute("playtest", &json!({ "action": "stop" })).await.unwrap();
    assert_eq!(stopped["result"], "Playtest stopped");

    // test: main beberapa detik, baca Output, berhenti lagi.
    let test = ctx.execute("playtest", &json!({ "action": "test", "seconds": 1 })).await.unwrap();
    assert!(test["studioConsole"].as_str().unwrap().contains("hello from playtest"));
    // Ringkasan: galat dari konsol dengan script dan baris di mode edit.
    assert_eq!(test["summary"]["errors"], 1, "{test}");
    assert_eq!(test["summary"]["problems"][0]["script"], json!(["ServerScriptService", "Main"]));
    assert_eq!(test["summary"]["problems"][0]["line"], 3);
    assert_eq!(test["stopped"], "Playtest stopped");

    // Tes skenario: Play, tunggu karakter (client), langkah-langkah, Stop; hasil per langkah dan disimpan dengan nama.
    assert!(tools::needs_approval("run_scenario", &defs));
    let steps = json!([
        { "do": "walk_to", "target": "Workspace.Shop.Door", "label": "ke toko" },
        { "do": "studio", "tool": "user_keyboard_input", "args": { "actions": [{ "type": "press", "key": "E" }] } },
        { "do": "server", "code": "workspace:SetAttribute('Opened', true)" },
        { "do": "expect", "on": "server", "code": "return workspace:GetAttribute('Opened')" },
        { "do": "expect", "on": "client", "code": "return FAIL_ME" },
        { "do": "wait", "seconds": 0.1 }
    ]);
    let run = ctx.execute("run_scenario", &json!({ "name": "Beli pedang", "description": "Pintu toko terbuka", "steps": steps })).await.unwrap();
    assert_eq!(run["result"], "Scenario \"Beli pedang\": FAILED (5 passed, 1 failed)", "{run}");
    let rows = run["steps"].as_array().unwrap();
    assert_eq!(rows[0]["label"], "ke toko");
    assert_eq!(rows[0]["detail"], "arrived (2.5 studs away)");
    assert_eq!(rows[1]["detail"], "sent 1 key actions");
    assert_eq!((rows[4]["status"].as_str(), rows[4]["detail"].as_str()), (Some("fail"), Some("returned false")));
    assert_eq!(run["output"]["errors"], 1, "galat playtest tetap dilaporkan: {run}");
    let console = ctx.execute("studio_output", &json!({})).await.unwrap();
    let text = console["studioConsole"].as_str().unwrap();
    assert!(text.contains("datamodel Client") && text.contains("datamodel Server") && text.contains("Play stopped"), "{text}");
    assert!(text.ends_with("Play stopped"), "playtest dihentikan di akhir: {text}");
    assert!(!text.contains("PNX_SCENARIO"), "baris hasil skenario tidak tampil di Output: {text}");
    // Disimpan dan bisa dijalankan ulang dengan nama saja; galat di langkah server menghentikan langkah berikutnya.
    let list = ctx.execute("list_scenarios", &json!({})).await.unwrap();
    assert_eq!(list["scenarios"][0]["name"], "Beli pedang");
    assert_eq!(list["scenarios"][0]["lastRun"]["failed"], 1);
    let again = ctx.execute("run_scenario", &json!({ "name": "Beli pedang" })).await.unwrap();
    assert_eq!(again["steps"].as_array().unwrap().len(), 6);
    let broken =
        ctx.execute("run_scenario", &json!({ "steps": [{ "do": "server", "code": "BOOM()" }, { "do": "expect", "code": "return true" }] })).await.unwrap();
    assert_eq!(broken["steps"][0]["status"], "error");
    assert!(broken["steps"][0]["detail"].as_str().unwrap().contains("BOOM"));
    assert_eq!(broken["steps"][1]["status"], "skipped");
    assert!(ctx.execute("run_scenario", &json!({ "name": "Tidak ada" })).await.unwrap_err().message.contains("Beli pedang"));
    assert!(ctx.execute("run_scenario", &json!({ "steps": [{ "do": "studio", "tool": "insert_asset" }] })).await.is_err());

    // Screenshot: gambar dipisah dari teks.
    let mut shot = ctx.execute("studio_screenshot", &json!({})).await.unwrap();
    let images = tools::take_images(&mut shot);
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].mime, "image/png");
    assert!(shot["result"].as_str().unwrap().starts_with("viewport"));
    let id = pronesia2::screens::save(&app.store, "place_42", &images[0]).unwrap();
    assert!(!pronesia2::screens::read(&app.store, "place_42", &id).unwrap().is_empty());

    // Tool Studio lain diteruskan; mode plan menolak yang mengubah place.
    assert_eq!(ctx.execute("roblox_execute_luau", &json!({ "code": "print(1)" })).await.unwrap(), json!("ran: print(1)"));
    // Build kit juga dimuat untuk execute_luau milik Studio.
    let built = ctx.execute("roblox_execute_luau", &json!({ "code": "return Build.finish(m)" })).await.unwrap();
    assert_eq!(built, json!(format!("ran: {} return Build.finish(m)", pronesia2::buildkit::kit())));

    // Screenshot beberapa sudut: kamera disimpan, diarahkan per sudut lewat plugin penghubung, lalu dikembalikan.
    let luau = fake_plugin(&app, "place_42").await;
    let mut sheet = ctx.execute("studio_screenshot", &json!({ "views": ["front", "top"], "model": ["Workspace", "Rumah"] })).await.unwrap();
    let images = tools::take_images(&mut sheet);
    assert_eq!((images.len(), images[0].mime.as_str()), (1, "image/jpeg"), "satu lembar kisi");
    let text = sheet["result"].as_str().unwrap();
    assert!(text.starts_with("2 view(s) of Rumah: 10.00 x 8.00 x 12.00 studs") && text.contains("front, top") && text.contains("back where it was"), "{text}");
    let codes = luau.lock().unwrap().clone();
    assert_eq!(codes.len(), 4, "simpan, depan, atas, kembalikan");
    assert!(codes[0].contains("GetComponents") && codes[1].contains("Vector3.new(0, 0, -1)") && codes[2].contains("Vector3.new(0, 1, 0)"));
    assert!(codes[3].starts_with("local cam = workspace.CurrentCamera cam.CFrame = CFrame.new(1, 0,"));
    assert!(ctx.execute("studio_screenshot", &json!({ "views": ["side"] })).await.is_err());
    let plan = tools::ToolCtx { app: app.clone(), project: "place_42".into(), mode: "plan".into(), chat: None };
    assert!(plan.execute("roblox_execute_luau", &json!({ "code": "x" })).await.is_err());
    assert_eq!(plan.execute("roblox_script_read", &json!({ "path": "a" })).await.unwrap(), json!("print('hi')"));
    assert!(plan.execute("playtest", &json!({ "action": "start" })).await.is_err());
    assert!(plan.execute("run_scenario", &json!({ "name": "Beli pedang" })).await.is_err());
    assert!(plan.execute("list_scenarios", &json!({})).await.is_ok());
    let _ = std::fs::remove_dir_all(root);
}

/// Plugin penghubung tiruan yang hanya menjawab execute_luau (kamera untuk screenshot beberapa sudut). Kode yang
/// diterima dicatat.
async fn fake_plugin(app: &std::sync::Arc<App>, project: &str) -> std::sync::Arc<std::sync::Mutex<Vec<String>>> {
    let (port, _) = pronesia2::serve(app.clone(), 0).await.unwrap();
    let base = format!("http://127.0.0.1:{port}");
    let token = app.store.token.clone();
    let codes = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = codes.clone();
    let project = project.to_string();
    let http = reqwest::Client::new();
    let post = move |path: &str, body: Value| http.post(format!("{base}{path}")).bearer_auth(&token).json(&body).send();
    post("/connect", json!({ "project": project, "session": "s1", "label": "Rumah" })).await.unwrap();
    tokio::spawn(async move {
        loop {
            let Ok(r) = post("/sync", json!({ "project": project, "session": "s1", "wait": 2000 })).await else { break };
            let Ok(body) = r.json::<Value>().await else { break };
            for command in body["commands"].as_array().cloned().unwrap_or_default() {
                let code = command["args"]["code"].as_str().unwrap_or("").to_string();
                seen.lock().unwrap().push(code.clone());
                let returned = if code.contains("GetComponents") {
                    json!("1,0,0,1,0,0,0,1,0,0,0,1,0,0,0,1,0,0,0,1,0,0,0,1")
                } else if code.contains("GetBoundingBox") {
                    json!("Rumah: 10.00 x 8.00 x 12.00 studs")
                } else {
                    json!(true)
                };
                post("/results", json!({ "project": project, "session": "s1", "id": command["id"], "ok": true, "data": { "returned": returned } }))
                    .await
                    .unwrap();
            }
        }
    });
    for _ in 0..50 {
        if app.hub.is_connected("place_42") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    codes
}

#[test]
fn no_studio_mcp_means_own_tools_only() {
    // Tanpa server Studio (bukan Windows, tanpa perintah) tool ProNesia tetap lengkap.
    let names: Vec<Value> = tools::definitions().iter().map(|d| d["name"].clone()).collect();
    assert!(names.contains(&json!("playtest")) && names.contains(&json!("studio_screenshot")));
}
