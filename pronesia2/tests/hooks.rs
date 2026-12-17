//! Hook per place: simpan/validasi, before_tool memblokir (perintah PC kode 2 dan Luau `return false`), keluaran
//! after_change sampai ke AI, answer_done jadi catatan, tombol Uji, batas waktu, dan CLI di terminal (MCP).
use pronesia2::{app::App, store::Store};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const P: &str = "place_hook";

struct Env {
    app: Arc<App>,
    base: String,
    http: reqwest::Client,
    cookie: String,
}

async fn start() -> Env {
    let root = std::env::temp_dir().join(format!("pn2-hooks-{}", pronesia2::util::new_id()));
    let app = App::new(Store::open(root.join("data")).unwrap());
    let (port, _) = pronesia2::serve(app.clone(), 0).await.unwrap();
    let base = format!("http://127.0.0.1:{port}");
    let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).no_proxy().build().unwrap();
    let open = http.get(app.launch_url()).send().await.unwrap();
    let cookie = open.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap().to_string();
    Env { app, base, http, cookie }
}

impl Env {
    async fn get(&self, path: &str) -> Value {
        let r = self.http.get(format!("{}{}", self.base, path)).header("cookie", &self.cookie).send().await.unwrap();
        assert!(r.status().is_success(), "{path}: {}", r.status());
        r.json().await.unwrap()
    }
    async fn window(&self, path: &str, body: Value) -> (u16, Value) {
        let r = self.http.post(format!("{}{}", self.base, path)).header("cookie", &self.cookie).header("origin", &self.base).json(&body).send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
    }
    async fn window_ok(&self, path: &str, body: Value) -> Value {
        let (status, value) = self.window(path, body).await;
        assert!(status < 300, "{path}: {status} {value}");
        value
    }
    async fn cli_ok(&self, path: &str, body: Value) -> Value {
        let r = self.http.post(format!("{}{}", self.base, path)).bearer_auth(&self.app.store.token).json(&body).send().await.unwrap();
        let status = r.status().as_u16();
        let value: Value = r.json().await.unwrap_or(Value::Null);
        assert!(status < 300, "{path}: {status} {value}");
        value
    }
    /// Satu jawaban lewat `pronesia2 ask` (tanpa kartu izin; run_luau diizinkan). Mengembalikan event dan chat.
    async fn ask(&self, message: &str) -> (Vec<Value>, Value) {
        let started = self.cli_ok("/ai/ask", json!({ "message": message, "allow": ["run_luau"], "provider": "custom", "model": "tiruan" })).await;
        let (mut after, mut events) = (0, Vec::new());
        for _ in 0..100 {
            let poll = self.cli_ok("/ai/ask/poll", json!({ "runId": started["runId"], "after": after, "wait": 5000 })).await;
            for event in poll["events"].as_array().unwrap() {
                after = event["seq"].as_u64().unwrap();
                events.push(event.clone());
            }
            if events.iter().any(|e| e["kind"] == "done") {
                let chat = pronesia2::ai::load_chat(&self.app, P, started["chatId"].as_str().unwrap()).unwrap();
                return (events, chat);
            }
        }
        panic!("tidak selesai: {events:?}");
    }
}

/// "ubah": run_luau; "baca": project_tree; "dokumen": list_docs; lalu teks.
async fn fake_provider() -> String {
    use axum::{routing::post, Json, Router};
    let app = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(body): Json<Value>| async move {
            let messages = body["messages"].as_array().unwrap().clone();
            let user = messages.iter().rev().find(|m| m["role"] == "user").map(|m| m["content"].as_str().unwrap_or("").to_string()).unwrap_or_default();
            let call = |name: &str, args: Value| {
                json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": format!("call_{name}"), "function": { "name": name, "arguments": args.to_string() } }] }, "finish_reason": "tool_calls" }] })
            };
            let chunk = if messages.last().unwrap()["role"] == "tool" {
                json!({ "choices": [{ "delta": { "content": "Beres." }, "finish_reason": "stop" }] })
            } else if user.contains("ubah") {
                call("run_luau", json!({ "code": "print(1)" }))
            } else if user.contains("baca") {
                call("project_tree", json!({ "path": ["Workspace"] }))
            } else {
                call("list_docs", json!({}))
            };
            ([("content-type", "text/event-stream")], format!("data: {chunk}\n\ndata: [DONE]\n\n"))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://127.0.0.1:{port}/v1")
}

/// Studio tiruan: hook Luau yang berisi "pohon dilarang" mengembalikan false; perintah lain berhasil.
fn fake_studio(env: &Env) -> Arc<Mutex<Vec<Value>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (http, base, token, log) = (env.http.clone(), env.base.clone(), env.app.store.token.clone(), seen.clone());
    tokio::spawn(async move {
        let post = |path: &str, body: Value| http.post(format!("{base}{path}")).bearer_auth(&token).json(&body).send();
        post("/connect", json!({ "project": P, "session": "s1", "label": "Hook" })).await.unwrap();
        loop {
            let Ok(r) = post("/sync", json!({ "project": P, "session": "s1", "wait": 1000 })).await else { break };
            let Ok(body) = r.json::<Value>().await else { break };
            for command in body["commands"].as_array().cloned().unwrap_or_default() {
                log.lock().unwrap().push(command.clone());
                let code = command["args"]["code"].as_str().unwrap_or("");
                let data = if code.contains("pohon dilarang") {
                    json!({ "output": "", "returned": "false, pohon dilarang" })
                } else if code.contains("hook.answer") {
                    json!({ "output": "jawaban dicatat", "returned": "nil" })
                } else {
                    json!({ "output": "1", "returned": "", "tree": [] })
                };
                post("/results", json!({ "project": P, "session": "s1", "id": command["id"], "ok": true, "data": data })).await.unwrap();
            }
        }
    });
    seen
}

fn tool_end<'a>(events: &'a [Value], name: &str) -> &'a Value {
    events.iter().rev().find(|e| e["kind"] == "tool" && e["name"] == name && e["status"] != "running").unwrap_or_else(|| panic!("{name}: {events:?}"))
}

fn tool_message<'a>(chat: &'a Value, name: &str) -> &'a str {
    chat["messages"].as_array().unwrap().iter().rev().find(|m| m["role"] == "tool" && m["name"] == name).unwrap()["content"].as_str().unwrap()
}

#[tokio::test]
async fn hooks_block_report_and_note() {
    let env = start().await;
    let windows = cfg!(windows);
    let env_line =
        if windows { "echo tool=%PRONESIA_HOOK_TOOL% event=%PRONESIA_HOOK_EVENT%" } else { "echo tool=$PRONESIA_HOOK_TOOL event=$PRONESIA_HOOK_EVENT" };
    let save_stdin = if windows { "more > before.json" } else { "cat > before.json" };

    // Validasi sama dengan v1, dan maks. 30 hook.
    let (status, error) =
        env.window("/api/hooks/save", json!({ "project": P, "hooks": [{ "name": "x", "event": "nanti", "action": "luau", "code": "1" }] })).await;
    assert_eq!(status, 400);
    assert_eq!(error["error"], "Hook \"x\": event must be before_tool, after_change, answer_done");
    let many: Vec<Value> = (0..31).map(|_| json!({ "event": "answer_done", "action": "luau", "code": "print(1)" })).collect();
    let (status, error) = env.window("/api/hooks/save", json!({ "project": P, "hooks": many })).await;
    assert_eq!((status, error["error"].as_str().unwrap()), (400, "Up to 30 hooks per place"));

    let saved = env
        .window_ok(
            "/api/hooks/save",
            json!({ "project": P, "hooks": [
                { "name": "Simpan data", "event": "before_tool", "action": "command", "tools": "run_luau", "command": save_stdin },
                { "name": "Cek", "event": "before_tool", "action": "command", "tools": "run_luau", "command": env_line },
                { "name": "Kunci dokumen", "event": "before_tool", "action": "command", "tools": "list_docs", "command": "echo dokumen dikunci 1>&2 && exit 2" },
                { "name": "Pohon", "event": "before_tool", "action": "luau", "tools": "project_*", "code": "return false, \"pohon dilarang\"" },
                { "name": "Selene", "event": "after_change", "action": "command", "command": "echo selene: 1 warning && exit 1" },
                { "name": "Mati", "event": "after_change", "action": "command", "command": "echo jangan jalan", "enabled": false },
                { "name": "Catat", "event": "answer_done", "action": "luau", "code": "print(hook.answer)" },
            ] }),
        )
        .await;
    assert_eq!(saved["hooks"].as_array().unwrap().len(), 7);
    // File sama dengan v1: projects/<place>/hooks.json.
    let dir = env.app.store.project_dir(P).unwrap();
    let file: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("hooks.json")).unwrap()).unwrap();
    assert_eq!(file["hooks"][4]["name"], "Selene");
    assert_eq!(saved["cwd"], dir.display().to_string());

    let studio = fake_studio(&env);
    for _ in 0..100 {
        if env.app.hub.is_connected(P) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    let url = fake_provider().await;
    env.window_ok("/api/ai/provider", json!({ "id": "custom", "baseUrl": url })).await;

    // run_luau: hook sebelum berjalan (data JSON di stdin, variabel PRONESIA_HOOK_*), keluaran after_change ke AI.
    let (events, chat) = env.ask("ubah lobi").await;
    assert_eq!(tool_end(&events, "run_luau")["status"], "done", "{events:?}");
    let content = tool_message(&chat, "run_luau");
    assert!(content.contains("\n\nHooks of this place:\n"), "{content}");
    assert!(content.contains("[hook Cek] tool=run_luau event=before_tool"), "{content}");
    assert!(content.contains("[hook Selene, failed] Exit code 1\nselene: 1 warning"), "{content}");
    assert!(!content.contains("jangan jalan"));
    let data: Value = serde_json::from_str(std::fs::read_to_string(dir.join("before.json")).unwrap().trim()).unwrap();
    assert_eq!(data["event"], "before_tool");
    assert_eq!(data["place"], P);
    assert_eq!(data["args"]["code"], "print(1)");
    assert!(events.iter().any(|e| e["kind"] == "notice" && e["text"].as_str().unwrap().starts_with("Hook: [hook Cek]")));
    // answer_done: Luau di Studio tanpa langkah Undo, hasilnya catatan.
    assert!(events.iter().any(|e| e["kind"] == "notice" && e["text"] == "Hook: [hook Catat] jawaban dicatat"), "{events:?}");
    let hook_luau = studio.lock().unwrap().iter().find(|c| c["args"]["code"].as_str().unwrap_or("").contains("hook.answer")).cloned().unwrap();
    assert_eq!(hook_luau["args"]["noUndo"], true);
    assert!(hook_luau["args"]["code"].as_str().unwrap().contains("\"answer\":\"Beres.\""));

    // Perintah PC keluar dengan kode 2: tool tidak berjalan, alasan dari stderr.
    let (events, chat) = env.ask("dokumen").await;
    assert_eq!(tool_end(&events, "list_docs")["status"], "error");
    let content = tool_message(&chat, "list_docs");
    assert!(content.starts_with("Error: Blocked by a hook of this place: dokumen dikunci"), "{content}");
    // Luau `return false, "alasan"` memblokir juga, dan perintahnya tidak sampai ke Studio.
    let before = studio.lock().unwrap().len();
    let (events, chat) = env.ask("baca").await;
    assert_eq!(tool_end(&events, "project_tree")["status"], "error");
    assert!(tool_message(&chat, "project_tree").contains("Blocked by a hook of this place: pohon dilarang"));
    let names: Vec<String> = studio.lock().unwrap()[before..].iter().map(|c| c["name"].as_str().or(c["tool"].as_str()).unwrap_or("").to_string()).collect();
    assert!(!names.iter().any(|n| n == "project_tree"), "{names:?}");

    // Hasil terakhir tiap hook tampil di jendela.
    let list = env.get(&format!("/api/hooks?project={P}")).await;
    let selene = list["hooks"].as_array().unwrap().iter().find(|h| h["name"] == "Selene").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(list["last"][&selene]["ok"], false);

    // Tombol Uji: tidak memblokir apa pun, batas waktu, dan Luau tanpa Studio.
    let test = env
        .window_ok(
            "/api/hooks/test",
            json!({ "project": P, "hook": { "event": "before_tool", "action": "command", "command": "echo tidak boleh 1>&2 && exit 2" } }),
        )
        .await;
    assert_eq!((test["ok"].as_bool(), test["blocks"].as_bool(), test["reason"].as_str()), (Some(true), Some(true), Some("tidak boleh")));
    let slow = if windows { "ping -n 6 127.0.0.1 >nul" } else { "sleep 5" };
    let started = std::time::Instant::now();
    let test = env
        .window_ok("/api/hooks/test", json!({ "project": P, "hook": { "event": "after_change", "action": "command", "command": slow, "timeout": 1 } }))
        .await;
    assert_eq!(test["ok"], false);
    assert!(test["output"].as_str().unwrap().starts_with("Timed out after 1 s"), "{test}");
    assert!(started.elapsed() < Duration::from_secs(4), "{:?} {test}", started.elapsed());
    let test =
        env.window_ok("/api/hooks/test", json!({ "project": "place_lain", "hook": { "event": "answer_done", "action": "luau", "code": "print(1)" } })).await;
    assert_eq!(test["output"], "Hook error: Studio is not connected, so the Luau hook could not run");
}

#[tokio::test]
async fn hooks_apply_to_terminal_clis() {
    if cfg!(windows) {
        return;
    }
    let env = start().await;
    env.window_ok(
        "/api/hooks/save",
        json!({ "project": P, "hooks": [
            { "name": "Kunci", "event": "before_tool", "action": "command", "tools": "save_doc", "command": "echo dokumen dikunci >&2; exit 2" },
            { "name": "Lihat", "event": "before_tool", "action": "command", "tools": "list_docs", "command": "echo dilihat $PRONESIA_HOOK_TOOL" },
        ] }),
    )
    .await;
    let started = env.window_ok("/api/terminal/start", json!({ "project": P, "shell": "sh", "cols": 80, "rows": 20 })).await;
    let terminal = env.app.terminals.get(started["id"].as_str().unwrap()).unwrap();
    let http = reqwest::Client::new();
    let call = |name: &str, args: Value| {
        pronesia2::mcp::handle(
            &http,
            &env.base,
            &terminal.run_token,
            json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } }),
        )
    };
    let blocked = call("save_doc", json!({ "name": "x.md", "content": "x" })).await.unwrap();
    assert_eq!(blocked["result"]["isError"], true, "{blocked}");
    assert_eq!(blocked["result"]["content"][0]["text"], "Blocked by a hook of this place: dokumen dikunci. Do not retry the same call.");
    let listed = call("list_docs", json!({})).await.unwrap();
    let text = listed["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("document.md") && text.ends_with("Hooks of this place:\n[hook Lihat] dilihat list_docs"), "{text}");
    env.window_ok("/api/terminal/close", json!({ "id": started["id"] })).await;
}
