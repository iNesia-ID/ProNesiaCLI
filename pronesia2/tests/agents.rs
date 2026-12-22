//! Sub-agen: agen utama memanggil delegate, sub-agen Penjelajah bekerja dengan konteks dan tool sendiri, laporannya
//! kembali sebagai hasil tool, dan langkahnya tersimpan di chat.
use pronesia2::{app::App, store::Store};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Env {
    app: Arc<App>,
    base: String,
    http: reqwest::Client,
    cookie: String,
    root: std::path::PathBuf,
}

async fn start() -> Env {
    let root = std::env::temp_dir().join(format!("pn2-agents-{}", pronesia2::util::new_id()));
    let app = App::new(Store::open(root.join("data")).unwrap());
    let (port, _) = pronesia2::serve(app.clone(), 0).await.unwrap();
    let base = format!("http://127.0.0.1:{port}");
    let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
    let open = http.get(app.launch_url()).send().await.unwrap();
    let cookie = open.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap().to_string();
    Env { app, base, http, cookie, root }
}

impl Env {
    async fn get(&self, path: &str) -> Value {
        let r = self.http.get(format!("{}{}", self.base, path)).header("cookie", &self.cookie).send().await.unwrap();
        assert!(r.status().is_success(), "{path}: {}", r.status());
        r.json().await.unwrap()
    }
    async fn post(&self, path: &str, body: Value) -> (u16, Value) {
        let r = self.http.post(format!("{}{}", self.base, path)).header("cookie", &self.cookie).header("origin", &self.base).json(&body).send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
    }
    async fn post_ok(&self, path: &str, body: Value) -> Value {
        let (status, value) = self.post(path, body).await;
        assert!(status < 300, "{path}: {status} {value}");
        value
    }
    async fn ask(&self, project: &str, text: &str, mode: &str) -> (String, Value) {
        let chat = self.post_ok("/api/ai/chats", json!({ "project": project })).await["id"].as_str().unwrap().to_string();
        let sent = self
            .post_ok("/api/ai/send", json!({ "project": project, "chat": chat, "text": text, "provider": "custom", "model": "tiruan", "mode": mode }))
            .await;
        let run = sent["run"].as_str().unwrap().to_string();
        let mut events = Value::Null;
        for _ in 0..200 {
            events = self.get(&format!("/api/ai/events?run={run}&after=0")).await;
            if events["status"] != "running" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(events["status"], "done", "{events}");
        (chat, events)
    }
}

fn tool_names(body: &Value) -> Vec<String> {
    body["tools"].as_array().map(|a| a.iter().filter_map(|t| t["function"]["name"].as_str().map(String::from)).collect()).unwrap_or_default()
}

/// Provider tiruan: agen utama mendelegasikan ke Penjelajah, Penjelajah membaca project_tree lalu melapor.
async fn fake_provider(requests: Arc<Mutex<Vec<Value>>>) -> String {
    use axum::{routing::post, Json, Router};
    let app = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(body): Json<Value>| {
            let requests = requests.clone();
            async move {
                requests.lock().unwrap().push(body.clone());
                let system = body["messages"][0]["content"].as_str().unwrap_or("").to_string();
                let last = body["messages"].as_array().unwrap().last().unwrap().clone();
                let call = |name: &str, args: Value| {
                    json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": format!("call_{name}"), "function": { "name": name, "arguments": args.to_string() } }] }, "finish_reason": "tool_calls" }] })
                };
                let text = |t: &str| json!({ "choices": [{ "delta": { "content": t }, "finish_reason": "stop" }] });
                let chunk = if system.contains("sub-agent of the ProNesia assistant") {
                    if last["role"] == "tool" {
                        text("Peta: ServerScriptService.Main adalah satu-satunya script.")
                    } else {
                        call("project_tree", json!({ "depth": 2 }))
                    }
                } else if last["role"] == "tool" {
                    text("Penjelajah menemukan satu script: Main.")
                } else {
                    call("delegate", json!({ "agent": "explorer", "task": "Petakan semua script di place ini." }))
                };
                ([("content-type", "text/event-stream")], format!("data: {chunk}\n\ndata: [DONE]\n\n"))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://127.0.0.1:{port}/v1")
}

fn fake_studio(env: &Env, project: &str) {
    let http = env.http.clone();
    let base = env.base.clone();
    let token = env.app.store.token.clone();
    let project = project.to_string();
    tokio::spawn(async move {
        let post = |path: &str, body: Value| http.post(format!("{base}{path}")).bearer_auth(&token).json(&body).send();
        post("/connect", json!({ "project": project, "session": "s1", "label": "Tes" })).await.unwrap();
        loop {
            let Ok(r) = post("/sync", json!({ "project": project, "session": "s1", "wait": 1000 })).await else { break };
            let Ok(body) = r.json::<Value>().await else { break };
            for command in body["commands"].as_array().cloned().unwrap_or_default() {
                let data = json!({ "tree": [{ "name": "ServerScriptService", "children": [{ "name": "Main", "className": "Script" }] }] });
                post("/results", json!({ "project": project, "session": "s1", "id": command["id"], "ok": true, "data": data })).await.unwrap();
            }
        }
    });
}

#[tokio::test]
async fn main_agent_delegates_to_a_sub_agent() {
    let env = start().await;
    let project = "place-agents";
    fake_studio(&env, project);
    let requests = Arc::new(Mutex::new(Vec::new()));
    let url = fake_provider(requests.clone()).await;
    env.post_ok("/api/ai/provider", json!({ "id": "custom", "baseUrl": url })).await;
    for _ in 0..50 {
        if env.app.hub.is_connected(project) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let (chat, events) = env.ask(project, "Ada script apa saja?", "review").await;
    let all = requests.lock().unwrap().clone();
    assert_eq!(all.len(), 4, "utama, sub-agen x2, utama");
    let main_tools = tool_names(&all[0]);
    assert!(main_tools.contains(&"delegate".to_string()));
    let sub_tools = tool_names(&all[1]);
    assert!(sub_tools.contains(&"project_tree".to_string()));
    for hidden in ["delegate", "update_tasks", "propose_change", "run_luau"] {
        assert!(!sub_tools.contains(&hidden.to_string()), "Penjelajah hanya membaca: {hidden} tidak ditawarkan");
    }
    assert_eq!(all[1]["messages"][1]["content"], "Petakan semua script di place ini.", "sub-agen tidak melihat chat");
    // Aturan jangan mengarang / pakai ulang / tanpa tambal sulam ada di prompt utama dan sub-agen.
    let system = |i: usize| all[i]["messages"][0]["content"].as_str().unwrap().to_string();
    assert!(system(0).contains(pronesia2::ai::GROUNDING_RULE) && system(1).contains(pronesia2::ai::GROUNDING_RULE));
    assert!(system(0).contains("Build with run_luau."), "aturan model 3D di prompt utama");
    assert!(!system(1).contains("Build with"), "Penjelajah tanpa tool Luau tidak mendapat aturan membangun");
    let report = all[3]["messages"].as_array().unwrap().iter().find(|m| m["role"] == "tool").unwrap()["content"].as_str().unwrap().to_string();
    assert!(report.starts_with("Report from the Penjelajah sub-agent (1 tool call)"), "{report}");
    assert!(report.contains("ServerScriptService.Main"));

    let tagged = events["events"].as_array().unwrap().iter().filter(|e| e["kind"] == "tool" && e["agent"] == "Penjelajah").count();
    assert_eq!(tagged, 2, "langkah sub-agen tampil di jendela dengan namanya");
    let saved = env.get(&format!("/api/ai/chat?project={project}&id={chat}")).await;
    let delegate = saved["messages"].as_array().unwrap().iter().find(|m| m["name"] == "delegate").unwrap().clone();
    assert_eq!(delegate["steps"][0]["name"], "project_tree");
    assert_eq!(delegate["steps"][0]["agent"], "Penjelajah");
    assert!(delegate["summary"].as_str().unwrap().starts_with("explorer: Petakan"));

    // Mode rencana: hanya sub-agen yang membaca; sub-agen yang dimatikan tidak ditawarkan.
    requests.lock().unwrap().clear();
    env.post_ok("/api/agent/toggle", json!({ "id": "peninjau", "enabled": false })).await;
    env.ask(project, "Rencanakan", "plan").await;
    let first = requests.lock().unwrap()[0].clone();
    let delegate = first["tools"].as_array().unwrap().iter().find(|t| t["function"]["name"] == "delegate").unwrap().clone();
    assert_eq!(delegate["function"]["parameters"]["properties"]["agent"]["enum"], json!(["penjelajah"]));

    // Kelola dari jendela: bawaan tidak bisa diubah, buatan sendiri bisa.
    let listed = env.get("/api/agents").await;
    assert_eq!(listed["agents"].as_array().unwrap().len(), 3);
    let template = listed["template"].as_str().unwrap().to_string();
    let saved = env.post_ok("/api/agent/save", json!({ "content": template })).await;
    assert_eq!(saved["id"], "auditor-script");
    let (status, _) = env.post("/api/agent/save", json!({ "id": "penjelajah", "content": template })).await;
    assert_eq!(status, 400);
    let read = env.get("/api/agent?id=builder").await;
    assert_eq!(read["id"], "pembangun");
    assert_eq!(read["editable"], false);
    env.post_ok("/api/agent/remove", json!({ "id": "auditor-script" })).await;
    let _ = std::fs::remove_dir_all(&env.root);
}
