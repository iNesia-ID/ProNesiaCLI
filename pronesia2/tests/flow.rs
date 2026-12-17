//! Flow v2 harus menghasilkan diagram yang sama persis dengan v1 (bridge/flow.mjs).
//! tests/fixtures/v1_flow.json dibuat dengan menjalankan flow.mjs v1 untuk semua templat dan beberapa kasus draw_flow
//! (replace, merge yang menjaga posisi, swimlane LR, Mermaid dengan berbagai panah, dan siklus).
use pronesia2::flow;
use serde_json::{json, Value};

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/v1_flow.json")).unwrap()
}

#[test]
fn templates_match_v1() {
    let data = fixture();
    for (id, expected) in data["templates"].as_object().unwrap() {
        let flow = flow::template_flow(id).unwrap();
        assert_eq!(flow.to_value(), *expected, "templat {id}");
    }
}

#[test]
fn draw_flow_matches_v1() {
    let data = fixture();
    for (i, case) in data["cases"].as_array().unwrap().iter().enumerate() {
        let current = if case["current"].is_null() { flow::Flow::empty() } else { flow::validate(&case["current"]).unwrap() };
        let flow = flow::apply_draw(&current, &case["args"]).unwrap();
        assert_eq!(flow.to_value(), case["flow"], "kasus {i}");
        // Ekspor Mermaid lalu impor lagi menjaga node dan tautan.
        let again = flow::from_mermaid(&flow::to_mermaid(&flow)).unwrap();
        let ids = |f: &flow::Flow| f.nodes.iter().map(|n| (n.id.clone(), n.kind.clone())).collect::<Vec<_>>();
        let mut a = ids(&flow);
        let mut b = ids(&again);
        a.sort();
        b.sort();
        assert_eq!(a, b, "kasus {i} Mermaid");
        assert_eq!(again.edges.len(), flow.edges.len());
    }
    assert!(flow::apply_draw(&flow::Flow::empty(), &json!({ "nodes": [{ "label": "tanpa id" }] })).is_err());
}

/// Tab Flow lewat /api seperti jendela, lalu tool AI draw_flow/read_flow di papan yang sama.
#[tokio::test]
async fn flow_tab_and_ai_tools() {
    use pronesia2::{app::App, store::Store, tools::ToolCtx};
    let root = std::env::temp_dir().join(format!("pn2-flow-e2e-{}", pronesia2::util::new_id()));
    let app = App::new(Store::open(root.join("data")).unwrap());
    let (port, _) = pronesia2::serve(app.clone(), 0).await.unwrap();
    let base = format!("http://127.0.0.1:{port}");
    let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
    let open = http.get(app.launch_url()).send().await.unwrap();
    let cookie = open.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap().to_string();
    let post = |path: &str, body: Value| http.post(format!("{base}{path}")).header("cookie", &cookie).header("origin", &base).json(&body).send();
    let project = "place-flow";

    // Tanpa cookie jendela ditolak.
    let blocked = http.get(format!("{base}/api/flow/boards?project={project}")).send().await.unwrap();
    assert_eq!(blocked.status(), 401);
    let boards: Value = http.get(format!("{base}/api/flow/boards?project={project}")).header("cookie", &cookie).send().await.unwrap().json().await.unwrap();
    assert_eq!(boards["boards"][0]["name"], "Main");
    assert_eq!(boards["templates"].as_array().unwrap().len(), 5);

    let created: Value =
        post("/api/flow/create", json!({ "project": project, "name": "Core loop", "template": "core_loop" })).await.unwrap().json().await.unwrap();
    assert_eq!(created["id"], "core_loop");
    assert_eq!(created["boards"].as_array().unwrap().len(), 2);
    let mut flow_value = created["flow"].clone();
    flow_value["nodes"][0]["x"] = json!(1234);
    let saved: Value =
        post("/api/flow/save", json!({ "project": project, "board": "core_loop", "flow": flow_value, "rev": 1 })).await.unwrap().json().await.unwrap();
    assert_eq!(saved["rev"], 2);
    assert_eq!(saved["flow"]["nodes"][0]["x"], 1234);
    // Rev lama: ditolak supaya gambar AI tidak tertimpa.
    let stale = post("/api/flow/save", json!({ "project": project, "board": "core_loop", "flow": flow_value, "rev": 1 })).await.unwrap();
    assert_eq!(stale.status(), 409);
    let laid: Value = post("/api/flow/layout", json!({ "project": project, "flow": flow_value, "direction": "LR" })).await.unwrap().json().await.unwrap();
    assert_eq!(laid["flow"]["direction"], "LR");
    let mermaid: Value =
        post("/api/flow/export", json!({ "project": project, "board": "Core loop", "format": "mermaid" })).await.unwrap().json().await.unwrap();
    assert!(mermaid["content"].as_str().unwrap().starts_with("flowchart TD\n"));
    let imported: Value =
        post("/api/flow/import", json!({ "project": project, "files": [{ "name": "toko.mmd", "content": "flowchart LR\n a[Beli] --> b{Koin cukup?}" }] }))
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(imported["imported"], json!(["toko"]));
    let folder = root.join("ekspor");
    let exported: Value = post("/api/flow/export-file", json!({ "project": project, "all": true, "folder": folder.to_string_lossy(), "label": "Semua" }))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(exported["count"], 3);
    assert!(folder.join("Semua.flows.json").exists());
    let renamed: Value = post("/api/flow/rename", json!({ "project": project, "board": "toko", "name": "Toko" })).await.unwrap().json().await.unwrap();
    assert_eq!(renamed["name"], "Toko");
    let bad = post("/api/flow/save", json!({ "project": project, "board": "core_loop", "flow": { "nodes": [{ "id": "a" }, { "id": "a" }] } })).await.unwrap();
    assert_eq!(bad.status(), 400);

    // Tool AI.
    let ctx = |mode: &str| ToolCtx { app: app.clone(), project: project.into(), mode: mode.into(), chat: None };
    let names: Vec<String> = pronesia2::tools::definitions().iter().map(|d| d["name"].as_str().unwrap().to_string()).collect();
    assert!(names.contains(&"draw_flow".to_string()) && names.contains(&"read_flow".to_string()));
    let plan = ctx("plan").execute("draw_flow", &json!({ "board": "Toko", "nodes": [] })).await;
    assert!(plan.unwrap_err().message.contains("Plan mode"));
    let before = app.hub.revision();
    let drawn = ctx("review")
        .execute("draw_flow", &json!({ "board": "Toko", "mode": "merge", "nodes": [{ "id": "c", "label": "Kurangi koin", "kind": "action" }], "edges": [{ "from": "b", "to": "c", "label": "Ya" }] }))
        .await
        .unwrap();
    assert_eq!((drawn["board"].as_str(), drawn["nodes"].as_i64(), drawn["links"].as_i64()), (Some("Toko"), Some(3), Some(2)));
    assert!(app.hub.revision() > before, "jendela diberi tahu supaya tab Flow memuat ulang");
    let read = ctx("plan").execute("read_flow", &json!({ "board": "toko" })).await.unwrap();
    assert_eq!(read["nodes"][2], json!({ "id": "c", "label": "Kurangi koin", "kind": "process" }));
    assert_eq!(read["edges"][1]["label"], "Ya");
    let list = ctx("plan").execute("read_flow", &json!({})).await.unwrap();
    assert_eq!(list["boards"].as_array().unwrap().len(), 3);
    let context = ctx("plan").execute("get_context", &json!({ "section": "flow" })).await.unwrap();
    assert_eq!(context["boards"].as_array().unwrap().len(), 3);
    let history = app.store.history(project, 20).unwrap();
    assert!(history.iter().any(|h| h["kind"] == "flow" && h["summary"].as_str().unwrap().contains("Toko")));
    let deleted: Value = post("/api/flow/delete", json!({ "project": project, "board": "Toko" })).await.unwrap().json().await.unwrap();
    assert_eq!(deleted["boards"].as_array().unwrap().len(), 2);
    let _ = std::fs::remove_dir_all(&root);
}
