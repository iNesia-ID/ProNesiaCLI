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
    assert_eq!(test["stopped"], "Playtest stopped");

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
    let plan = tools::ToolCtx { app: app.clone(), project: "place_42".into(), mode: "plan".into(), chat: None };
    assert!(plan.execute("roblox_execute_luau", &json!({ "code": "x" })).await.is_err());
    assert_eq!(plan.execute("roblox_script_read", &json!({ "path": "a" })).await.unwrap(), json!("print('hi')"));
    assert!(plan.execute("playtest", &json!({ "action": "start" })).await.is_err());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn no_studio_mcp_means_own_tools_only() {
    // Tanpa server Studio (bukan Windows, tanpa perintah) tool ProNesia tetap lengkap.
    let names: Vec<Value> = tools::definitions().iter().map(|d| d["name"].clone()).collect();
    assert!(names.contains(&json!("playtest")) && names.contains(&json!("studio_screenshot")));
}
