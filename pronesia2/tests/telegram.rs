//! Bot Telegram dengan server Telegram tiruan: pemasangan HP, perintah, agen AI dengan tombol izin, terminal,
//! dan pesan "bot dipakai program lain" (409) saat bot yang sama masih menyala di v1.
use pronesia2::{app::App, store::Store};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const TOKEN: &str = "123456789:AAEhBOweik6ad9r_QXMENQjcrGbqCr4K-ab";
const ME: i64 = 5550001;
const STRANGER: i64 = 7770002;

#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<(String, Value)>>,
    updates: Mutex<VecDeque<Value>>,
    next_update: Mutex<i64>,
    next_message: Mutex<i64>,
    conflict: Mutex<bool>,
}

impl Fake {
    fn push(&self, update: Value) {
        let mut id = self.next_update.lock().unwrap();
        *id += 1;
        let mut update = update;
        update["update_id"] = json!(*id);
        self.updates.lock().unwrap().push_back(update);
    }
    fn message(&self, chat: i64, text: &str) {
        let date = chrono::Utc::now().timestamp();
        self.push(json!({ "message": { "message_id": 1, "date": date, "text": text, "chat": { "id": chat, "type": "private" }, "from": { "id": chat, "username": "nesia" } } }));
    }
    fn press(&self, chat: i64, data: &str) {
        self.push(json!({ "callback_query": { "id": "cb", "data": data, "from": { "id": chat }, "message": { "message_id": 99, "chat": { "id": chat } } } }));
    }
    fn calls(&self) -> Vec<(String, Value)> {
        self.calls.lock().unwrap().clone()
    }
    /// Teks semua pesan yang dikirim/diedit ke satu chat.
    fn texts(&self, chat: i64) -> Vec<String> {
        self.calls()
            .into_iter()
            .filter(|(m, b)| (m == "sendMessage" || m == "editMessageText") && b["chat_id"] == chat)
            .map(|(_, b)| b["text"].as_str().unwrap_or("").to_string())
            .collect()
    }
}

async fn fake_telegram(fake: Arc<Fake>) -> String {
    use axum::{extract::Path, routing::post, Router};
    let app = Router::new().route(
        "/:bot/:method",
        post(move |Path((bot, method)): Path<(String, String)>, body: axum::body::Bytes| {
            let fake = fake.clone();
            async move {
                assert_eq!(bot, format!("bot{TOKEN}"));
                let body: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({ "multipart": body.len() }));
                fake.calls.lock().unwrap().push((method.clone(), body.clone()));
                let result = match method.as_str() {
                    "getMe" => json!({ "id": 1, "username": "pn2bot", "first_name": "PN2" }),
                    "getUpdates" => {
                        if *fake.conflict.lock().unwrap() {
                            return axum::Json(json!({ "ok": false, "error_code": 409, "description": "Conflict: terminated by other getUpdates request" }));
                        }
                        let offset = body["offset"].as_i64().unwrap_or(0);
                        fake.updates.lock().unwrap().retain(|u| u["update_id"].as_i64().unwrap() >= offset);
                        let mut out = Vec::new();
                        for _ in 0..20 {
                            out = fake.updates.lock().unwrap().iter().cloned().collect();
                            if !out.is_empty() {
                                break;
                            }
                            tokio::time::sleep(Duration::from_millis(50)).await;
                        }
                        json!(out)
                    }
                    "sendMessage" | "sendPhoto" => {
                        let mut id = fake.next_message.lock().unwrap();
                        *id += 1;
                        json!({ "message_id": 100 + *id })
                    }
                    _ => json!(true),
                };
                axum::Json(json!({ "ok": true, "result": result }))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://127.0.0.1:{port}")
}

struct Env {
    app: Arc<App>,
    base: String,
    http: reqwest::Client,
    cookie: String,
    root: std::path::PathBuf,
    fake: Arc<Fake>,
}

async fn start() -> Env {
    let root = std::env::temp_dir().join(format!("pn2-tg-{}", pronesia2::util::new_id()));
    let app = App::new(Store::open(root.join("data")).unwrap());
    let fake = Arc::new(Fake::default());
    app.telegram.set_api_base(&fake_telegram(fake.clone()).await);
    let (port, _) = pronesia2::serve(app.clone(), 0).await.unwrap();
    let base = format!("http://127.0.0.1:{port}");
    let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
    let open = http.get(app.launch_url()).send().await.unwrap();
    let cookie = open.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap().to_string();
    Env { app, base, http, cookie, root, fake }
}

impl Env {
    async fn post(&self, path: &str, body: Value) -> reqwest::Response {
        self.http.post(format!("{}{}", self.base, path)).header("cookie", &self.cookie).header("origin", &self.base).json(&body).send().await.unwrap()
    }
    async fn post_ok(&self, path: &str, body: Value) -> Value {
        let r = self.post(path, body).await;
        let status = r.status();
        let value: Value = r.json().await.unwrap();
        assert!(status.is_success(), "{path}: {status} {value}");
        value
    }
    async fn cli_status(&self) -> Value {
        self.http.post(format!("{}/telegram/status", self.base)).bearer_auth(&self.app.store.token).json(&json!({})).send().await.unwrap().json().await.unwrap()
    }
    /// Tunggu sampai sebuah pesan ke chat ini memuat teks tertentu.
    async fn wait_text(&self, chat: i64, needle: &str) -> String {
        for _ in 0..200 {
            if let Some(text) = self.fake.texts(chat).into_iter().find(|t| t.contains(needle)) {
                return text;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("tidak ada pesan berisi {needle:?}; pesan: {:#?}", self.fake.texts(chat));
    }
    async fn enable(&self) {
        let bad = self.post("/api/telegram/token", json!({ "token": "bukan-token" })).await;
        assert_eq!(bad.status(), 400, "token salah ditolak");
        let status = self.post_ok("/api/telegram/token", json!({ "token": TOKEN })).await;
        assert_eq!(status["hasToken"], true);
        assert!(status.get("token").is_none(), "token tidak pernah dikirim balik ke jendela");
        self.post_ok("/api/telegram/enable", json!({ "enabled": true })).await;
        for _ in 0..100 {
            let status = self.cli_status().await;
            if status["bot"] == "@pn2bot" {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("bot tidak tersambung");
    }
}

/// Provider tiruan: giliran pertama memanggil run_luau (perlu izin), giliran kedua menjawab teks.
async fn fake_provider() -> String {
    use axum::{routing::post, Json, Router};
    let turns = Arc::new(Mutex::new(0));
    let app = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(_body): Json<Value>| {
            let turns = turns.clone();
            async move {
                let turn = {
                    let mut t = turns.lock().unwrap();
                    *t += 1;
                    *t
                };
                let chunk = if turn == 1 {
                    json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "call_1", "function": { "name": "run_luau", "arguments": "{\"code\":\"print(1)\"}" } }] }, "finish_reason": "tool_calls" }] })
                } else {
                    json!({ "choices": [{ "delta": { "content": "Sudah saya jalankan." }, "finish_reason": "stop" }] })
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

/// Plugin penghubung tiruan supaya ada place yang terhubung.
fn fake_studio(env: &Env, project: &str) {
    let http = env.http.clone();
    let base = env.base.clone();
    let token = env.app.store.token.clone();
    let project = project.to_string();
    tokio::spawn(async move {
        let post = |path: &str, body: Value| http.post(format!("{base}{path}")).bearer_auth(&token).json(&body).send();
        post("/connect", json!({ "project": project, "session": "s1", "label": "Kampung Nelayan" })).await.unwrap();
        loop {
            let Ok(r) = post("/sync", json!({ "project": project, "session": "s1", "wait": 1000 })).await else { break };
            let Ok(body) = r.json::<Value>().await else { break };
            for command in body["commands"].as_array().cloned().unwrap_or_default() {
                post("/results", json!({ "project": project, "session": "s1", "id": command["id"], "ok": true, "data": { "output": "1" } })).await.unwrap();
            }
        }
    });
}

#[tokio::test]
async fn pairs_phone_and_runs_agent_with_approval_buttons() {
    let env = start().await;
    env.enable().await;

    // Sebelum dipasangkan: hanya ada petunjuk.
    env.fake.message(STRANGER, "/start");
    env.wait_text(STRANGER, "belum dipasangkan").await;

    let code = env.post_ok("/api/telegram/pair", json!({})).await["code"].as_str().unwrap().to_string();
    assert_eq!(code.len(), 6);
    env.fake.message(ME, "/pair 999999x");
    env.fake.message(ME, if code == "000000" { "/pair 111111" } else { "/pair 000000" });
    env.wait_text(ME, "Kode salah.").await;
    env.fake.message(ME, &format!("/pair {code}"));
    env.wait_text(ME, "Terpasang").await;
    let shared: Value = serde_json::from_str(&std::fs::read_to_string(env.app.store.root.join("telegram.json")).unwrap()).unwrap();
    assert_eq!(shared["chatId"], ME, "HP tersimpan di telegram.json yang dipakai bersama v1");
    assert_eq!(shared["token"], TOKEN);

    // Chat lain diabaikan tanpa balasan.
    let before = env.fake.texts(STRANGER).len();
    env.fake.message(STRANGER, "/status");
    env.fake.message(ME, "/status");
    env.wait_text(ME, "Pesan biasa ke: agen AI").await;
    assert_eq!(env.fake.texts(STRANGER).len(), before, "chat yang tidak dipasangkan tidak dibalas");

    // Place yang terhubung, lalu agen AI dengan tombol izin.
    let project = "place-tg";
    fake_studio(&env, project);
    for _ in 0..50 {
        if env.app.hub.is_connected(project) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    env.fake.message(ME, "/places");
    env.wait_text(ME, "Kampung Nelayan (Studio terhubung)").await;
    let url = fake_provider().await;
    env.post_ok("/api/ai/provider", json!({ "id": "custom", "baseUrl": url })).await;
    env.fake.message(ME, "/model custom tiruan");
    env.wait_text(ME, "Model diganti ke custom tiruan").await;
    env.fake.message(ME, "Jalankan print(1)");
    env.wait_text(ME, "Izinkan run_luau?").await;
    let approval = env
        .fake
        .calls()
        .into_iter()
        .filter_map(|(_, b)| b["reply_markup"]["inline_keyboard"][0][0]["callback_data"].as_str().map(String::from))
        .find(|d| d.starts_with("ap:") && d.ends_with(":once"))
        .expect("tombol izin terkirim");
    // Pesan yang datang selagi agen masih menjawab masuk antrean: satu pemberitahuan saja, sisanya cukup reaksi.
    env.fake.message(ME, "Lanjut satu");
    env.fake.message(ME, "Lanjut dua");
    env.wait_text(ME, "aku antrekan").await;
    for _ in 0..100 {
        if env.fake.calls().iter().filter(|(m, _)| m == "setMessageReaction").count() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(env.fake.calls().iter().filter(|(m, _)| m == "setMessageReaction").count(), 2);
    assert_eq!(env.fake.texts(ME).iter().filter(|t| t.contains("aku antrekan")).count(), 1);
    assert!(!env.fake.texts(ME).iter().any(|t| t.contains("Masih menjawab perintah sebelumnya")));
    env.fake.press(ME, &approval);
    env.wait_text(ME, "Sudah saya jalankan.").await;
    let progress = env.wait_text(ME, "] selesai.").await;
    assert!(progress.contains("✓ run_luau"), "{progress}");
    // Antrean dijawab berurutan, masing-masing dengan pesan progresnya sendiri.
    env.wait_text(ME, "«Lanjut satu» selesai.").await;
    env.wait_text(ME, "«Lanjut dua» selesai.").await;
    assert!(env.fake.calls().iter().any(|(m, _)| m == "answerCallbackQuery"));

    // Notifikasi izin dari PC disimpan di berkas milik v2, bukan di telegram.json milik v1.
    env.fake.message(ME, "/notif on");
    env.wait_text(ME, "Notifikasi izin dinyalakan.").await;
    let own: Value = serde_json::from_str(&std::fs::read_to_string(env.app.store.root.join("telegram-v2.json")).unwrap()).unwrap();
    assert_eq!(own["notify"], true);
    assert_eq!(own["enabled"], true);

    // Perintah dari terminal PC memakai token koneksi.
    let denied = env.http.post(format!("{}/telegram/status", env.base)).json(&json!({})).send().await.unwrap();
    assert_eq!(denied.status(), 401);
    let status: Value =
        env.http.post(format!("{}/telegram/status", env.base)).bearer_auth(&env.app.store.token).json(&json!({})).send().await.unwrap().json().await.unwrap();
    assert_eq!(status["paired"], true);
    assert!(pronesia2::telegram::describe(&status).contains("HP: terpasang (@nesia)"));

    env.post_ok("/api/telegram/unpair", json!({})).await;
    env.post_ok("/api/telegram/enable", json!({ "enabled": false })).await;
    let _ = std::fs::remove_dir_all(&env.root);
}

#[tokio::test]
async fn terminal_from_phone() {
    if cfg!(windows) {
        return;
    }
    let env = start().await;
    std::fs::write(env.app.store.root.join("telegram.json"), json!({ "token": TOKEN, "chatId": ME, "userName": "@nesia" }).to_string()).unwrap();
    env.post_ok("/api/telegram/enable", json!({ "enabled": true })).await;
    env.fake.message(ME, "/place place-term");
    env.wait_text(ME, "tidak ditemukan").await;
    std::fs::create_dir_all(env.app.store.project_dir("place-term").unwrap()).unwrap();
    env.fake.message(ME, "/place place-term");
    env.wait_text(ME, "Place dipilih").await;
    // Belum ada terminal di place ini: /terminal membuka yang baru.
    env.fake.message(ME, "/terminal sh");
    env.wait_text(ME, "Terminal sh baru terbuka").await;
    env.fake.message(ME, "echo pn2-$((40+2))");
    env.wait_text(ME, "pn2-42").await;
    // Balasan terminal dikirim sebagai teks chat: tanpa <pre>, tanpa gema perintah.
    let reply = env.fake.calls().into_iter().find(|(_, b)| b["text"].as_str().unwrap_or("").contains("pn2-42")).unwrap().1;
    assert!(reply["parse_mode"].is_null(), "{reply}");
    assert!(!reply["text"].as_str().unwrap().contains("echo"), "{reply}");
    assert_eq!(reply["reply_markup"]["inline_keyboard"][0][0]["callback_data"], "tk:enter");
    // /terminal menyambung ke terminal yang sudah terbuka, bukan membuka yang baru.
    env.fake.message(ME, "/ai");
    env.wait_text(ME, "Kembali ke terminal").await;
    env.fake.message(ME, "/terminal");
    env.wait_text(ME, "Tersambung ke terminal sh yang sudah terbuka").await;
    assert_eq!(env.app.terminals.list("place-term").len(), 1);
    env.fake.message(ME, "/terminalbaru sh");
    for _ in 0..100 {
        if env.app.terminals.list("place-term").len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(env.app.terminals.list("place-term").len(), 2);
    env.fake.message(ME, "/tutup");
    env.wait_text(ME, "Terminal ditutup").await;
    env.post_ok("/api/telegram/enable", json!({ "enabled": false })).await;
    let _ = std::fs::remove_dir_all(&env.root);
}

#[tokio::test]
async fn conflict_with_v1_is_explained() {
    let env = start().await;
    *env.fake.conflict.lock().unwrap() = true;
    std::fs::write(env.app.store.root.join("telegram.json"), json!({ "token": TOKEN, "enabled": true }).to_string()).unwrap();
    env.post_ok("/api/telegram/enable", json!({ "enabled": true })).await;
    let mut status = Value::Null;
    for _ in 0..100 {
        status = env.cli_status().await;
        if status["lastError"].is_string() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(status["lastError"].as_str().unwrap_or("").contains("pronesia telegram off"), "{status}");
    assert_eq!(status["v1Enabled"], true);
    env.post_ok("/api/telegram/enable", json!({ "enabled": false })).await;
    let _ = std::fs::remove_dir_all(&env.root);
}
