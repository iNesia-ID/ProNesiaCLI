//! `pronesia2 ask` / `places`: agen tanpa jendela lewat rute token koneksi (sama dengan bridge v1).
//! Tool yang mengubah place ditolak kecuali diizinkan, event poll punya kolom v1, Ctrl+C (cancel) menghentikan run.
use pronesia2::ask::{ask_at, parse_args, AskArgs};
use pronesia2::{app::App, store::Store};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Env {
    app: Arc<App>,
    base: String,
    http: reqwest::Client,
    cookie: String,
}

async fn start() -> Env {
    let root = std::env::temp_dir().join(format!("pn2-ask-{}", pronesia2::util::new_id()));
    let app = App::new(Store::open(root.join("data")).unwrap());
    let (port, _) = pronesia2::serve(app.clone(), 0).await.unwrap();
    let base = format!("http://127.0.0.1:{port}");
    let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).no_proxy().build().unwrap();
    let open = http.get(app.launch_url()).send().await.unwrap();
    let cookie = open.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap().to_string();
    Env { app, base, http, cookie }
}

impl Env {
    async fn window(&self, path: &str, body: Value) -> Value {
        let r = self.http.post(format!("{}{}", self.base, path)).header("cookie", &self.cookie).header("origin", &self.base).json(&body).send().await.unwrap();
        assert!(r.status().is_success(), "{path}: {}", r.status());
        r.json().await.unwrap()
    }
    async fn cli(&self, path: &str, body: Value) -> (u16, Value) {
        let r = self.http.post(format!("{}{}", self.base, path)).bearer_auth(&self.app.store.token).json(&body).send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
    }
    async fn cli_ok(&self, path: &str, body: Value) -> Value {
        let (status, value) = self.cli(path, body).await;
        assert!(status < 300, "{path}: {status} {value}");
        value
    }
    /// Poll seperti `pronesia ask` v1 sampai event done; kembalikan semua event dan status terakhir.
    async fn follow(&self, run: &str) -> (Vec<Value>, String) {
        let (mut after, mut events) = (0, Vec::new());
        for _ in 0..100 {
            let poll = self.cli_ok("/ai/ask/poll", json!({ "runId": run, "after": after, "wait": 5000 })).await;
            for event in poll["events"].as_array().unwrap() {
                after = event["seq"].as_u64().unwrap();
                events.push(event.clone());
            }
            if events.iter().any(|e| e["kind"] == "done") {
                assert_ne!(poll["status"], "running", "status sesudah done");
                return (events, poll["status"].as_str().unwrap().to_string());
            }
        }
        panic!("tidak selesai: {events:?}");
    }
}

/// Provider tiruan. "baca": project_tree lalu teks; "ubah": run_luau lalu teks; "lambat": jeda dulu.
async fn fake_provider(requests: Arc<Mutex<Vec<Value>>>) -> String {
    use axum::{routing::post, Json, Router};
    let app = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(body): Json<Value>| {
            let requests = requests.clone();
            async move {
                requests.lock().unwrap().push(body.clone());
                let messages = body["messages"].as_array().unwrap().clone();
                let user = messages.iter().rev().find(|m| m["role"] == "user").map(|m| m["content"].as_str().unwrap_or("").to_string()).unwrap_or_default();
                let last = messages.last().unwrap().clone();
                let call = |name: &str, args: Value| {
                    json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": format!("call_{name}"), "function": { "name": name, "arguments": args.to_string() } }] }, "finish_reason": "tool_calls" }] })
                };
                let text = |t: &str| json!({ "choices": [{ "delta": { "content": t }, "finish_reason": "stop" }], "usage": { "prompt_tokens": 100, "completion_tokens": 7 } });
                if user.contains("lambat") {
                    tokio::time::sleep(Duration::from_millis(1500)).await;
                }
                let chunk = if last["role"] == "tool" {
                    let result = last["content"].as_str().unwrap_or("");
                    text(if result.contains("--allow") { "Tidak boleh mengubah place." } else { "Selesai: satu script, Main." })
                } else if user.contains("baca") {
                    call("project_tree", json!({ "depth": 2 }))
                } else if user.contains("ubah") {
                    call("run_luau", json!({ "code": "print(1)" }))
                } else {
                    text("Halo.")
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

fn fake_studio(env: &Env, project: &str, label: &str) -> Arc<Mutex<Vec<String>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (http, base, token, project, label, log) =
        (env.http.clone(), env.base.clone(), env.app.store.token.clone(), project.to_string(), label.to_string(), seen.clone());
    tokio::spawn(async move {
        let post = |path: &str, body: Value| http.post(format!("{base}{path}")).bearer_auth(&token).json(&body).send();
        post("/connect", json!({ "project": project, "session": "s1", "label": label })).await.unwrap();
        loop {
            let Ok(r) = post("/sync", json!({ "project": project, "session": "s1", "wait": 1000 })).await else { break };
            let Ok(body) = r.json::<Value>().await else { break };
            for command in body["commands"].as_array().cloned().unwrap_or_default() {
                log.lock().unwrap().push(command["tool"].as_str().or(command["name"].as_str()).unwrap_or("").to_string());
                let data = json!({ "tree": [{ "name": "ServerScriptService", "children": [{ "name": "Main", "className": "Script" }] }], "output": "1" });
                post("/results", json!({ "project": project, "session": "s1", "id": command["id"], "ok": true, "data": data })).await.unwrap();
            }
        }
    });
    seen
}

async fn connected(env: &Env, project: &str) {
    for _ in 0..100 {
        if env.app.hub.is_connected(project) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    panic!("{project} tidak tersambung");
}

fn tool_events<'a>(events: &'a [Value], name: &str) -> Vec<&'a Value> {
    events.iter().filter(|e| e["kind"] == "tool" && e["name"] == name).collect()
}

#[tokio::test]
async fn ask_runs_the_agent_without_the_window() {
    let env = start().await;
    // Belum ada place: pesan v1.
    let (status, error) = env.cli("/ai/ask", json!({ "message": "baca" })).await;
    assert_eq!(status, 400);
    assert!(error["error"].as_str().unwrap().starts_with("No place is connected"), "{error}");
    // Tanpa token: ditolak.
    let r = env.http.post(format!("{}/places", env.base)).json(&json!({})).send().await.unwrap();
    assert_eq!(r.status().as_u16(), 401);

    fake_studio(&env, "place_lobi", "Lobi Utama");
    connected(&env, "place_lobi").await;
    let requests = Arc::new(Mutex::new(Vec::new()));
    let url = fake_provider(requests.clone()).await;
    env.window("/api/ai/provider", json!({ "id": "custom", "baseUrl": url })).await;
    let places = env.cli_ok("/places", json!({})).await;
    assert_eq!(places["places"][0]["name"], "Lobi Utama");
    assert_eq!(places["places"][0]["project"], "place_lobi");

    // Tanpa provider/model di config dan di perintah: pesan jelas.
    let (status, error) = env.cli("/ai/ask", json!({ "message": "baca" })).await;
    assert_eq!(status, 400);
    assert!(error["error"].as_str().unwrap().contains("--provider"), "{error}");
    let (status, error) = env.cli("/ai/ask", json!({ "message": "baca", "place": "gudang", "provider": "custom", "model": "tiruan" })).await;
    assert_eq!(status, 400);
    assert_eq!(error["error"], "No connected place is named \"gudang\". Connected: \"Lobi Utama\".");
    let (status, _) = env.cli("/ai/ask", json!({ "message": "baca", "allow": ["run luau"], "provider": "custom", "model": "tiruan" })).await;
    assert_eq!(status, 400);
    let before = env.app.store.ai_config()["defaults"].clone();

    // Membaca: tool jalan tanpa izin, event punya status v1, usage dijumlahkan, chat bernama "[ask] …".
    let started = env.cli_ok("/ai/ask", json!({ "message": "baca  semua script", "place": "lobi", "provider": "custom", "model": "tiruan" })).await;
    assert_eq!(started["place"], "Lobi Utama");
    assert_eq!(started["mode"], "review");
    let run = started["runId"].as_str().unwrap();
    let (events, status) = env.follow(run).await;
    assert_eq!(status, "completed");
    let tree = tool_events(&events, "project_tree");
    assert_eq!(tree.iter().map(|e| e["status"].as_str().unwrap()).collect::<Vec<_>>(), ["running", "done"]);
    let done = events.iter().find(|e| e["kind"] == "done").unwrap();
    assert_eq!(done["cancelled"], false);
    assert_eq!(done["usage"]["output"], 7, "{done}");
    let saved = pronesia2::ai::load_chat(&env.app, "place_lobi", started["chatId"].as_str().unwrap()).unwrap();
    assert_eq!(saved["title"], "[ask] baca semua script");
    // Pilihan bawaan jendela tidak berubah oleh perintah terminal.
    assert_eq!(env.app.store.ai_config()["defaults"], before);
    // Run dari jendela tidak bisa dibaca lewat rute ask.
    let (status, error) = env.cli("/ai/ask/poll", json!({ "runId": "tidak-ada", "after": 0 })).await;
    assert_eq!(status, 400);
    assert!(error["error"].as_str().unwrap().contains("not running here any more"));

    // Mengubah place: ditolak tanpa --allow, tidak sampai ke Studio.
    let started = env.cli_ok("/ai/ask", json!({ "message": "ubah sesuatu", "provider": "custom", "model": "tiruan" })).await;
    let (events, status) = env.follow(started["runId"].as_str().unwrap()).await;
    assert_eq!(status, "completed");
    let luau = tool_events(&events, "run_luau");
    assert_eq!(luau.last().unwrap()["status"], "error");
    assert!(luau.last().unwrap()["error"].as_str().unwrap().contains("--allow run_luau"), "{:?}", luau);
    // Dengan --allow run_luau: dijalankan tanpa menunggu izin (mode review).
    let started = env.cli_ok("/ai/ask", json!({ "message": "ubah sesuatu", "allow": ["run_luau"], "provider": "custom", "model": "tiruan" })).await;
    let (events, _) = env.follow(started["runId"].as_str().unwrap()).await;
    assert_eq!(tool_events(&events, "run_luau").last().unwrap()["status"], "done", "{events:?}");
    assert!(!events.iter().any(|e| e["kind"] == "approval"), "tidak ada permintaan izin");

    // Ctrl+C: cancel menghentikan run, done.cancelled true, status cancelled.
    let started = env.cli_ok("/ai/ask", json!({ "message": "lambat sekali", "provider": "custom", "model": "tiruan" })).await;
    let run = started["runId"].as_str().unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    env.cli_ok("/ai/ask/cancel", json!({ "runId": run })).await;
    let (events, status) = env.follow(run).await;
    assert_eq!(status, "cancelled");
    assert_eq!(events.iter().find(|e| e["kind"] == "done").unwrap()["cancelled"], true);

    // Klien terminal (sama dengan `pronesia2 ask --json`).
    let token = env.app.store.token.clone();
    let options = AskArgs { message: "baca".into(), json: true, provider: Some("custom".into()), model: Some("tiruan".into()), ..Default::default() };
    let result = ask_at(&env.base, &token, &options).await;
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(result["status"], "completed");
    assert_eq!(result["place"], "Lobi Utama");
    assert_eq!(result["answer"], "Selesai: satu script, Main.");
    assert_eq!(result["tools"][0]["name"], "project_tree");
    assert_eq!(result["tools"][0]["status"], "done");
    let options = AskArgs { message: "ubah".into(), json: true, provider: Some("custom".into()), model: Some("tiruan".into()), ..Default::default() };
    let result = ask_at(&env.base, &token, &options).await;
    assert_eq!(result["tools"][0]["status"], "error");
    assert!(result["tools"][0]["error"].as_str().unwrap().contains("--allow"));
    let wrong = ask_at(&env.base, "token-salah", &options).await;
    assert_eq!(wrong["ok"], false);
    assert!(wrong["error"].as_str().unwrap().contains("Invalid connection token"), "{wrong}");

    // Dua place: harus dipilih dengan --place.
    fake_studio(&env, "place_arena", "Arena");
    connected(&env, "place_arena").await;
    let (status, error) = env.cli("/ai/ask", json!({ "message": "baca", "provider": "custom", "model": "tiruan" })).await;
    assert_eq!(status, 400);
    assert_eq!(error["error"], "More than one place is connected (\"Arena\", \"Lobi Utama\"). Pick one with --place <name>.");
    let started = env.cli_ok("/ai/ask", json!({ "message": "halo", "place": "arena", "provider": "custom", "model": "tiruan" })).await;
    assert_eq!(started["project"], "place_arena");
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn ask_arguments_match_v1() {
    let parsed = parse_args(&args(&["cari", "RemoteEvent", "--place", "Lobi", "--json", "--allow", "run_luau, propose_change", "--mode", "plan"])).unwrap();
    assert_eq!(parsed.message, "cari RemoteEvent");
    assert_eq!(parsed.place.as_deref(), Some("Lobi"));
    assert!(parsed.json);
    assert_eq!(parsed.allow, ["run_luau", "propose_change"]);
    assert_eq!(parsed.mode.as_deref(), Some("plan"));
    let parsed = parse_args(&args(&["--allow-writes", "--provider", "openai", "--model", "gpt", "--", "--bukan-opsi"])).unwrap();
    assert!(parsed.allow_writes);
    assert_eq!(parsed.message, "--bukan-opsi");
    assert!(parse_args(&args(&["--mode", "cepat"])).unwrap_err().contains("--mode"));
    assert!(parse_args(&args(&["--place"])).unwrap_err().contains("--place butuh nilai"));
    assert!(parse_args(&args(&["--warna"])).unwrap_err().contains("Opsi tidak dikenal"));
    assert!(parse_args(&args(&["--allow", "run luau"])).unwrap_err().contains("tidak sah"));
    assert_eq!(parse_args(&args(&[])).unwrap().message, "");
}
