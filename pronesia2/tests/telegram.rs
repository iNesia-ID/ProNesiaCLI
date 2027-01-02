//! Bot Telegram dengan server Telegram tiruan yang mencatat isi chat seperti tampak di HP: pesan yang ada, mana yang
//! berbunyi, yang diedit dan yang dihapus. Skenarionya mengulang keadaan yang dulu membuat bot berantakan: CLI AI
//! dengan layar penuh animasi, pekerjaan dari PC, izin, antrean, dan pesan yang datang saat aplikasi mati.
use pronesia2::{app::App, store::Store, terminal::Terminal};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TOKEN: &str = "123456789:AAEhBOweik6ad9r_QXMENQjcrGbqCr4K-ab";
const ME: i64 = 5550001;
const STRANGER: i64 = 7770002;

/// Satu pesan bot di chat.
#[derive(Clone, Debug)]
struct Msg {
    id: i64,
    chat: i64,
    text: String,
    rings: bool,
    buttons: Vec<(String, String)>,
    reply_to: Option<i64>,
    edits: usize,
    deleted: bool,
}

#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<(String, Value)>>,
    chat: Mutex<Vec<Msg>>,
    updates: Mutex<VecDeque<Value>>,
    ids: Mutex<i64>,
    conflict: Mutex<bool>,
    /// Jawaban galat untuk sendMessage berikutnya (kode, keterangan).
    fail: Mutex<VecDeque<(i64, &'static str)>>,
}

fn buttons(markup: &Value) -> Vec<(String, String)> {
    let cell = |b: &Value| (b["text"].as_str().unwrap_or("").to_string(), b["callback_data"].as_str().unwrap_or("").to_string());
    markup["inline_keyboard"].as_array().into_iter().flatten().flat_map(|r| r.as_array().into_iter().flatten().map(cell)).collect()
}

impl Fake {
    fn id(&self) -> i64 {
        let mut id = self.ids.lock().unwrap();
        *id += 1;
        *id
    }
    fn push(&self, mut update: Value) {
        update["update_id"] = json!(self.id());
        self.updates.lock().unwrap().push_back(update);
    }
    /// Pesan dari HP. Mengembalikan id pesannya.
    fn message(&self, chat: i64, text: &str) -> i64 {
        self.message_at(chat, json!({ "text": text }), 0)
    }
    fn message_at(&self, chat: i64, extra: Value, seconds_ago: i64) -> i64 {
        let id = self.id();
        let date = chrono::Utc::now().timestamp() - seconds_ago;
        let mut message = json!({ "message_id": id, "date": date, "chat": { "id": chat, "type": "private" }, "from": { "id": chat, "username": "nesia" } });
        message.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        self.push(json!({ "message": message }));
        id
    }
    /// Tekan tombol dengan tulisan ini di pesan terbaru yang memilikinya.
    fn press(&self, label: &str) {
        let found = self.chat(ME).into_iter().rev().find_map(|m| m.buttons.iter().find(|(t, _)| t.starts_with(label)).map(|(_, d)| (m.id, d.clone())));
        let (message, data) = found.unwrap_or_else(|| panic!("tombol {label:?} tidak ada: {:#?}", self.chat(ME)));
        self.press_data(message, &data);
    }
    fn press_data(&self, message: i64, data: &str) {
        self.push(json!({ "callback_query": { "id": "cb", "data": data, "from": { "id": ME }, "message": { "message_id": message, "chat": { "id": ME } } } }));
    }
    fn count(&self, method: &str) -> usize {
        self.calls.lock().unwrap().iter().filter(|(m, _)| m == method).count()
    }
    /// Pesan yang masih ada di chat.
    fn chat(&self, chat: i64) -> Vec<Msg> {
        self.chat.lock().unwrap().iter().filter(|m| m.chat == chat && !m.deleted).cloned().collect()
    }
    /// Semua pesan yang pernah dikirim ke HP sejak pesan ke-`from`, termasuk yang sudah dihapus.
    fn since(&self, from: usize) -> Vec<Msg> {
        self.chat.lock().unwrap().iter().filter(|m| m.chat == ME).skip(from).cloned().collect()
    }
    fn total(&self) -> usize {
        self.chat.lock().unwrap().iter().filter(|m| m.chat == ME).count()
    }

    fn answer(&self, method: &str, body: &Value) -> Value {
        self.calls.lock().unwrap().push((method.to_string(), body.clone()));
        let mut list = self.chat.lock().unwrap();
        let target = body["message_id"].as_i64();
        let found = list.iter_mut().find(|m| Some(m.id) == target && !m.deleted);
        match (method, found) {
            ("sendMessage" | "sendPhoto" | "sendDocument", _) => {
                if let Some((code, text)) = self.fail.lock().unwrap().pop_front() {
                    return json!({ "ok": false, "error_code": code, "description": text, "parameters": { "retry_after": 1 } });
                }
                let id = self.id();
                list.push(Msg {
                    id,
                    chat: body["chat_id"].as_i64().unwrap_or(ME),
                    text: body["text"].as_str().unwrap_or(method).to_string(),
                    rings: body["disable_notification"] != true && method != "sendDocument",
                    buttons: buttons(&body["reply_markup"]),
                    reply_to: body["reply_parameters"]["message_id"].as_i64(),
                    edits: 0,
                    deleted: false,
                });
                json!({ "ok": true, "result": { "message_id": id } })
            }
            ("editMessageText", Some(m)) => {
                m.text = body["text"].as_str().unwrap_or("").to_string();
                m.buttons = buttons(&body["reply_markup"]);
                m.edits += 1;
                json!({ "ok": true, "result": true })
            }
            ("editMessageReplyMarkup", Some(m)) => {
                m.buttons = buttons(&body["reply_markup"]);
                json!({ "ok": true, "result": true })
            }
            ("deleteMessage", Some(m)) => {
                m.deleted = true;
                json!({ "ok": true, "result": true })
            }
            ("editMessageText" | "editMessageReplyMarkup" | "deleteMessage", None) => {
                json!({ "ok": false, "error_code": 400, "description": "Bad Request: message not found" })
            }
            _ => json!({ "ok": true, "result": true }),
        }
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
                let body: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({ "multipart": String::from_utf8_lossy(&body) }));
                axum::Json(match method.as_str() {
                    "getMe" => json!({ "ok": true, "result": { "id": 1, "username": "pn2bot", "first_name": "PN2" } }),
                    "getUpdates" if *fake.conflict.lock().unwrap() => {
                        json!({ "ok": false, "error_code": 409, "description": "Conflict: terminated by other getUpdates request" })
                    }
                    "getUpdates" => {
                        let offset = body["offset"].as_i64().unwrap_or(0);
                        fake.updates.lock().unwrap().retain(|u| u["update_id"].as_i64().unwrap() >= offset);
                        let mut out: Vec<Value> = Vec::new();
                        for _ in 0..40 {
                            out = fake.updates.lock().unwrap().iter().cloned().collect();
                            if !out.is_empty() {
                                break;
                            }
                            tokio::time::sleep(Duration::from_millis(25)).await;
                        }
                        json!({ "ok": true, "result": out })
                    }
                    _ => fake.answer(&method, &body),
                })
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

impl Drop for Env {
    fn drop(&mut self) {
        pronesia2::telegram::stop(&self.app);
        self.app.terminals.close_all();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Aplikasi dengan bot tiruan. `paired`: HP sudah dipasangkan dan bot sudah menyala, seperti setelah aplikasi dibuka lagi.
async fn start(paired: bool) -> Env {
    let root = std::env::temp_dir().join(format!("pn2-tg-{}", pronesia2::util::new_id()));
    let app = App::new(Store::open(root.join("data")).unwrap());
    let fake = Arc::new(Fake::default());
    app.telegram.set_api_base(&fake_telegram(fake.clone()).await);
    if paired {
        std::fs::write(app.store.root.join("telegram.json"), json!({ "token": TOKEN, "chatId": ME, "userName": "@nesia" }).to_string()).unwrap();
        std::fs::write(app.store.root.join("telegram-v2.json"), json!({ "enabled": true }).to_string()).unwrap();
    }
    let (port, _) = pronesia2::serve(app.clone(), 0).await.unwrap();
    let base = format!("http://127.0.0.1:{port}");
    let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).no_proxy().build().unwrap();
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
    /// Tunggu sampai sebuah pesan di chat (sejak pesan ke-`from`) memenuhi syarat.
    async fn wait(&self, from: usize, what: &str, test: impl Fn(&Msg) -> bool) -> Msg {
        let end = Instant::now() + Duration::from_secs(25);
        while Instant::now() < end {
            if let Some(message) = self.fake.since(from).into_iter().find(|m| test(m)) {
                return message;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        let screen = self.terminal().map(|t| t.text()).unwrap_or_default();
        panic!("tidak ada pesan: {what}\nchat: {:#?}\nlayar:\n{screen}", self.fake.since(from));
    }
    async fn wait_text(&self, chat: i64, needle: &str) -> Msg {
        let end = Instant::now() + Duration::from_secs(15);
        while Instant::now() < end {
            if let Some(message) = self.fake.chat(chat).into_iter().find(|m| m.text.contains(needle)) {
                return message;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        panic!("tidak ada pesan berisi {needle:?}: {:#?}", self.fake.chat(chat));
    }
    /// Kirim pesan dari HP dan tunggu balasannya yang memuat `needle`.
    async fn say(&self, text: &str, needle: &str) -> Msg {
        let from = self.fake.total();
        self.fake.message(ME, text);
        self.wait(from, needle, |m| m.text.contains(needle)).await
    }
    fn terminal(&self) -> Option<Arc<Terminal>> {
        self.app.terminals.alive().into_iter().next()
    }
    async fn wait_screen(&self, needle: &str) {
        let end = Instant::now() + Duration::from_secs(25);
        while Instant::now() < end {
            if self.terminal().is_some_and(|t| t.text().contains(needle)) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        panic!("layar tidak memuat {needle:?}:\n{}", self.terminal().map(|t| t.text()).unwrap_or_default());
    }
    /// Ketik di terminal dari PC.
    async fn on_pc(&self, text: &str) {
        let terminal = self.terminal().unwrap();
        terminal.write(text).unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        terminal.write("\r").unwrap();
    }
    /// Buka terminal dari HP, lalu CLI AI tiruan di dalamnya: `claude` lewat alias ProNesia di Windows PowerShell.
    async fn open_cli(&self, events: bool) {
        std::fs::create_dir_all(self.app.store.project_dir("place-cli").unwrap()).unwrap();
        let script = format!("{}/tests/fixtures/cli_tiruan.mjs", env!("CARGO_MANIFEST_DIR"));
        if cfg!(windows) {
            let shim = self.root.join("claude.cmd");
            std::fs::write(&shim, format!("@node \"{script}\" {} %*\r\n", if events { "" } else { "--tanpa-kabar" })).unwrap();
            std::fs::write(self.app.store.root.join("settings.json"), json!({ "cliPaths": { "claude": shim.to_string_lossy() } }).to_string()).unwrap();
            self.say("/terminal", "Terminal baru terbuka").await;
            self.wait_screen("ProNesia CLI 2 siap").await;
            tokio::time::sleep(Duration::from_millis(1500)).await;
            self.say("claude", "terbuka").await;
        } else {
            self.say("/terminal sh", "Terminal baru terbuka").await;
            tokio::time::sleep(Duration::from_millis(400)).await;
            let settings = if events { "--settings pronesia.claude.json" } else { "--tanpa-kabar" };
            self.say(&format!("node {script} {settings}"), "terbuka").await;
        }
        self.wait_screen("for shortcuts").await;
    }
}

/// Provider tiruan: giliran pertama memanggil run_luau (perlu izin), giliran berikutnya menjawab teks.
async fn fake_provider() -> String {
    use axum::{routing::post, Json, Router};
    let turns = Arc::new(Mutex::new(0));
    let app = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(body): Json<Value>| {
            let turns = turns.clone();
            async move {
                let turn = {
                    let mut t = turns.lock().unwrap();
                    *t += 1;
                    *t
                };
                // "LAMA" di pertanyaan terakhir: cukup lama supaya pesan susulannya masuk antrean.
                if body["messages"].as_array().and_then(|m| m.last()).is_some_and(|m| m.to_string().contains("LAMA")) {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
                let chunk = if turn == 1 {
                    json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "call_1", "function": { "name": "run_luau", "arguments": "{\"code\":\"print(1)\"}" } }] }, "finish_reason": "tool_calls" }] })
                } else {
                    json!({ "choices": [{ "delta": { "content": format!("Sudah **dijalankan** ({turn}).") }, "finish_reason": "stop" }] })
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

/// Jumlah pesan yang membuat HP berbunyi.
fn rings(messages: &[Msg]) -> usize {
    messages.iter().filter(|m| m.rings).count()
}

#[tokio::test]
async fn pairs_phone_and_answers_with_the_pronesia_agent() {
    let env = start(false).await;
    let bad = env.post("/api/telegram/token", json!({ "token": "bukan-token" })).await;
    assert_eq!(bad.status(), 400, "token salah ditolak");
    let status = env.post_ok("/api/telegram/token", json!({ "token": TOKEN })).await;
    assert_eq!(status["hasToken"], true);
    assert!(status.get("token").is_none(), "token tidak pernah dikirim balik ke jendela");
    env.post_ok("/api/telegram/enable", json!({ "enabled": true })).await;

    // Sebelum dipasangkan: hanya ada petunjuk untuk /start; selebihnya diam.
    env.fake.message(STRANGER, "halo");
    env.fake.message(STRANGER, "/start");
    env.wait_text(STRANGER, "belum dipasangkan").await;
    assert_eq!(env.fake.chat(STRANGER).len(), 1);

    let code = env.post_ok("/api/telegram/pair", json!({})).await["code"].as_str().unwrap().to_string();
    assert_eq!(code.len(), 6);
    env.fake.message(ME, if code == "000000" { "111111" } else { "000000" });
    env.wait_text(ME, "Kodenya salah").await;
    // Cukup kodenya saja. Balasannya satu pesan pendek dengan tombol, dan menu perintah terpasang di HP.
    env.fake.message(ME, &code);
    let welcome = env.wait_text(ME, "sudah terpasang").await;
    assert!(welcome.text.lines().count() <= 5 && welcome.buttons.iter().any(|(t, _)| t.contains("Terminal")), "{welcome:?}");
    assert_eq!(env.fake.count("setMyCommands"), 1);
    let shared: Value = serde_json::from_str(&std::fs::read_to_string(env.app.store.root.join("telegram.json")).unwrap()).unwrap();
    assert_eq!((shared["chatId"].as_i64(), shared["token"].as_str()), (Some(ME), Some(TOKEN)), "HP tersimpan di telegram.json yang dipakai bersama v1");

    // Chat lain diabaikan tanpa balasan.
    env.fake.message(STRANGER, "/menu");
    env.say("/menu", "Pesanmu dijawab: <b>AI ProNesia</b>").await;
    assert_eq!(env.fake.chat(STRANGER).len(), 1, "chat yang tidak dipasangkan tidak dibalas");
    env.say("/tidakada", "Perintah itu tidak ada").await;

    let project = "place-tg";
    fake_studio(&env, project);
    for _ in 0..100 {
        if env.app.hub.is_connected(project) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    env.say("halo", "belum punya model").await;
    let url = fake_provider().await;
    env.post_ok("/api/ai/provider", json!({ "id": "custom", "baseUrl": url })).await;
    env.say("/model custom tiruan", "Model diganti ke custom tiruan").await;
    env.say("/menu", "Place: <b>Kampung Nelayan</b>").await;

    // Satu pertanyaan yang butuh izin, lalu dua pesan susulan selagi izinnya belum dijawab dari tombol.
    let from = env.fake.total();
    let first = env.fake.message(ME, "Jalankan print(1)");
    let approval = env.wait(from, "izin", |m| m.text.contains("Izinkan AI ProNesia menjalankan Luau di Studio?")).await;
    assert!(approval.text.contains("print(1)") && approval.rings, "{approval:?}");
    env.fake.press("Izinkan");
    let answer = env.wait(from, "jawaban", |m| m.text.contains("Sudah <b>dijalankan</b>")).await;
    assert!(answer.rings && answer.reply_to.is_none(), "{answer:?}");
    let now = env.fake.since(from);
    assert_eq!(now.len(), 2, "satu izin dan satu jawaban, tidak ada yang lain: {now:#?}");
    assert!(now[0].text.starts_with("✓ Diizinkan") && now[0].buttons.is_empty(), "{:?}", now[0]);
    assert!(first > 0);

    // Perintah dari terminal PC memakai token koneksi.
    let denied = env.http.post(format!("{}/telegram/status", env.base)).json(&json!({})).send().await.unwrap();
    assert_eq!(denied.status(), 401);
    let status = env.cli_status().await;
    assert_eq!(status["paired"], true);
    assert!(pronesia2::telegram::describe(&status).contains("HP: terpasang (@nesia)"));

    // Pilihan di HP diingat di berkas milik v2, dan dilupakan saat HP dilepas.
    env.say("/notif on", "juga dikirim ke sini").await;
    let own = |env: &Env| -> Value { serde_json::from_str(&std::fs::read_to_string(env.app.store.root.join("telegram-v2.json")).unwrap()).unwrap() };
    assert_eq!((own(&env)["notify"].as_bool(), own(&env)["phone"]["place"].as_str()), (Some(true), Some(project)));
    env.post_ok("/api/telegram/unpair", json!({})).await;
    assert!(own(&env)["phone"].is_null() && own(&env)["enabled"] == true);
}

/// Pesan susulan masuk antrean tanpa pesan baru (cukup reaksi), lalu dijawab satu per satu sebagai kutipan.
#[tokio::test]
async fn queued_messages_get_one_answer_each() {
    let env = start(true).await;
    fake_studio(&env, "place-tg");
    let url = fake_provider().await;
    env.post_ok("/api/ai/provider", json!({ "id": "custom", "baseUrl": url })).await;
    env.say("/model custom tiruan", "Model diganti").await;
    while !env.app.hub.is_connected("place-tg") {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let from = env.fake.total();
    env.fake.message(ME, "Jalankan print(1)");
    env.wait(from, "izin", |m| m.text.contains("Izinkan AI ProNesia")).await;
    // Selagi izin ditunggu, pesan lain tidak bisa dianggap jawaban.
    env.say("lanjutkan nanti", "Jawab ya atau tidak dulu").await;
    env.fake.message(ME, "ya");
    env.wait(from, "jawaban", |m| m.text.contains("dijalankan</b> (2)")).await;
    let from = env.fake.total();
    let ids: Vec<i64> = ["LAMA satu", "dua", "tiga"].iter().map(|t| env.fake.message(ME, t)).collect();
    env.wait(from, "jawaban ketiga", |m| m.text.contains("dijalankan</b> (5)")).await;
    let now = env.fake.since(from);
    let quotes: Vec<Option<i64>> = now.iter().map(|m| m.reply_to).collect();
    assert_eq!(quotes, vec![Some(ids[0]), Some(ids[1]), None], "tiga jawaban, yang lama mengutip pertanyaannya: {now:#?}");
    assert_eq!(env.fake.count("setMessageReaction"), 2, "dua pesan yang mengantre cukup ditandai");
}

#[tokio::test]
async fn shell_commands_from_phone_read_like_chat() {
    if cfg!(windows) {
        return; // perintahnya sh; PowerShell diuji lewat CLI tiruan di bawah
    }
    let env = start(true).await;
    env.say("/terminal", "Belum ada place").await;
    std::fs::create_dir_all(env.app.store.project_dir("place-term").unwrap()).unwrap();
    // Belum ada terminal: /terminal membuka yang baru. Satu pesan, bukan dua.
    let from = env.fake.total();
    env.say("/terminal sh", "Terminal baru terbuka").await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(env.fake.since(from).len(), 1);

    let from = env.fake.total();
    let reply = env.say("echo pn2-$((40+2))", "pn2-42").await;
    assert_eq!(reply.text, "<pre>pn2-42</pre>", "hanya keluarannya: tanpa gema perintah, prompt atau tombol");
    assert!(reply.buttons.is_empty());
    env.say("cd /tmp", "Selesai.").await;
    env.say("pwd", "<pre>/tmp</pre>").await;
    // Keluaran yang datang bertahap tetap satu pesan.
    env.say("for i in 1 2 3 4; do echo langkah-$i; sleep 0.8; done", "langkah-4").await;
    // Keluaran panjang: bagian akhirnya, lengkapnya lewat tombol.
    let long = env.say("seq 1 2000", "2000").await;
    assert!(long.text.chars().count() < 4096 && long.text.contains("tidak ditampilkan"), "{}", long.text.len());
    env.fake.press("Kirim lengkap");
    for _ in 0..100 {
        if env.fake.count("sendDocument") == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let file = env.fake.calls.lock().unwrap().iter().find(|(m, _)| m == "sendDocument").unwrap().1["multipart"].to_string();
    assert!(file.contains("\\n1\\n2\\n3\\n") && file.contains("1999"), "berkasnya lengkap");
    // Program yang bertanya di tengah jalan.
    env.say("printf 'Siapa namamu? '; read nama; echo halo $nama", "Terminal menunggu jawabanmu").await;
    env.say("Nesia", "halo Nesia").await;
    let now = env.fake.since(from);
    assert_eq!(now.len(), 8, "satu balasan untuk tiap pesan, ditambah berkasnya: {now:#?}");
    assert!(now.iter().all(|m| m.edits == 0));

    // Perintah lama: satu pesan status tanpa bunyi, dihapus saat selesai. /stop menghentikannya.
    let from = env.fake.total();
    env.fake.message(ME, "echo mulai; sleep 60");
    let status = env.wait(from, "status", |m| m.text.starts_with("⏳")).await;
    assert!(!status.rings && status.text.contains("mulai"), "{status:?}");
    env.fake.message(ME, "/stop");
    env.wait(from, "berhenti", |m| m.rings).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let now = env.fake.since(from);
    assert_eq!((now.len(), now[0].deleted), (2, true), "{now:#?}");

    // /terminal menyambung ke terminal yang sudah terbuka, /terminalbaru membuka yang lain.
    env.say("/ai", "dijawab AI ProNesia").await;
    env.say("/terminal", "Tersambung ke <b>terminal sh</b>").await;
    assert_eq!(env.app.terminals.list("place-term").len(), 1);
    env.say("/terminalbaru sh", "Terminal baru terbuka").await;
    assert_eq!(env.app.terminals.list("place-term").len(), 2);
    env.say("/tutup", "Terminal ditutup").await;
    assert_eq!(env.app.terminals.list("place-term").len(), 1);

    // Terminal yang dipakai HP ditutup di PC: tidak ada pesan sampai dipakai lagi, lalu pesannya tidak hilang.
    env.say("/terminal", "Tersambung").await;
    let from = env.fake.total();
    let id = env.terminal().unwrap().id.clone();
    env.app.terminals.close(&id).unwrap();
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(env.fake.since(from).len(), 0, "menutup terminal di PC tidak membunyikan HP");
    env.say("echo tertahan", "Pesanmu dikirim ke mana?").await;
    env.fake.press("Terminal baru");
    env.wait(from, "pesan yang tertahan", |m| m.text.contains("<pre>tertahan</pre>")).await;
}

/// Skenario yang dulu membuat spam: CLI AI dengan animasi, pesan lama, dan pekerjaan dari PC.
#[tokio::test]
async fn cli_answers_once_and_stays_quiet_about_the_rest() {
    let env = start(true).await;
    env.open_cli(true).await;
    let from = env.fake.total();
    let answer = env.say("Halo toko", "Halo toko</b>").await;
    assert_eq!(answer.text, "Selesai: <b>Halo toko</b>", "jawaban CLI-nya sendiri, bukan isi layar");
    env.say("LAMA sekali", "LAMA sekali</b>").await;
    // Dikerjakan di PC: tidak dikirim ke HP.
    env.on_pc("LAMA ini dari PC").await;
    env.wait_screen("Selesai: **LAMA ini dari PC**").await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    let now = env.fake.since(from);
    assert_eq!(rings(&now), 2, "dua pertanyaan, dua bunyi: {now:#?}");
    assert_eq!(now.len(), 3, "ditambah satu pesan status untuk yang lama: {now:#?}");
    let status = now.iter().find(|m| !m.rings).unwrap();
    assert!(status.deleted && status.text.starts_with("⏳") && status.edits <= 2, "{status:?}");
    assert!(now.iter().all(|m| !m.text.contains("tokens") && !m.text.contains("Tip")), "animasi tidak pernah terkirim: {now:#?}");

    // Pesan beberapa baris terkirim utuh sebagai satu pesan.
    env.say("baris satu\nbaris dua", "baris satu baris dua</b>").await;

    // Dua pesan beruntun: keduanya dijawab, yang pertama mengutip pertanyaannya.
    let from = env.fake.total();
    let first = env.fake.message(ME, "LAMA pertama");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    env.fake.message(ME, "kedua");
    env.wait(from, "jawaban kedua", |m| m.text.contains("kedua</b>")).await;
    let now: Vec<Msg> = env.fake.since(from).into_iter().filter(|m| m.rings).collect();
    assert_eq!(now.iter().map(|m| m.reply_to).collect::<Vec<_>>(), vec![Some(first), None], "{now:#?}");

    // Dihentikan dari HP: satu kabar, dan pesan berikutnya tidak tersambung ke pesan yang dihentikan.
    let from = env.fake.total();
    env.fake.message(ME, "LAMA batal saja");
    tokio::time::sleep(Duration::from_millis(1800)).await;
    env.fake.message(ME, "/stop");
    env.wait(from, "berhenti", |m| m.text == "Dihentikan.").await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let answer = env.say("sesudahnya", "sesudahnya").await;
    assert_eq!(answer.text, "Selesai: <b>sesudahnya</b>");
    assert_eq!(rings(&env.fake.since(from)), 2);
    env.say("/stop", "Tidak ada yang sedang berjalan").await;

    // CLI ditutup: pesan berikutnya masuk ke shell lagi.
    env.say("/exit", "ditutup. Pesanmu sekarang masuk ke terminal").await;
    env.say("echo kembali", "<pre>kembali</pre>").await;
}

/// Izin dan pertanyaan: bisa dijawab di HP (tombol atau tulisan) maupun di PC, yang duluan berlaku.
#[tokio::test]
async fn cli_permissions_are_answered_from_either_side() {
    let env = start(true).await;
    env.open_cli(true).await;
    let from = env.fake.total();
    env.fake.message(ME, "IZIN dong");
    let ask = env.wait(from, "izin", |m| m.text.contains("Izinkan Claude Code menjalankan perintah?")).await;
    assert!(ask.rings && ask.text.contains("<pre>npm test</pre>"), "{ask:?}");
    env.fake.press("Izinkan");
    env.wait(from, "jawaban", |m| m.text == "Tes lulus.").await;
    let now = env.fake.since(from);
    assert_eq!(now.len(), 2, "satu izin, satu jawaban: {now:#?}");
    assert_eq!((now[0].text.as_str(), now[0].buttons.len()), ("✓ Diizinkan: npm test", 0));

    // Ditulis, bukan ditekan.
    let from = env.fake.total();
    env.fake.message(ME, "IZIN lagi");
    env.wait(from, "izin", |m| m.text.contains("Izinkan Claude Code")).await;
    env.fake.message(ME, "tidak");
    env.wait(from, "jawaban", |m| m.text == "Oke, tidak jadi.").await;

    // Dijawab di PC: tombol di HP hilang, dan jawabannya tetap datang.
    let from = env.fake.total();
    env.fake.message(ME, "IZIN di PC");
    env.wait(from, "izin", |m| m.text.contains("Izinkan Claude Code")).await;
    env.terminal().unwrap().write("\r").unwrap();
    env.wait(from, "jawaban", |m| m.text == "Tes lulus.").await;
    let closed = env.wait(from, "izin tertutup", |m| m.text.starts_with("Sudah dijawab di PC")).await;
    assert!(closed.buttons.is_empty(), "{closed:?}");

    // Pertanyaan berpilihan.
    let from = env.fake.total();
    env.fake.message(ME, "TANYA warna");
    let ask = env.wait(from, "pertanyaan", |m| m.text.contains("Warna tombolnya apa?")).await;
    assert_eq!(ask.buttons.iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), vec!["Merah", "Biru"]);
    env.fake.press("Biru");
    env.wait(from, "jawaban", |m| m.text == "Warnanya Biru.").await;

    // /stop selagi izinnya ditunggu, lalu langsung pesan lain: satu kabar berhenti, satu jawaban.
    let from = env.fake.total();
    env.fake.message(ME, "IZIN lalu batal");
    env.wait(from, "izin", |m| m.text.contains("Izinkan Claude Code")).await;
    env.fake.message(ME, "/stop");
    env.fake.message(ME, "yang baru");
    env.wait(from, "jawaban", |m| m.text == "Selesai: <b>yang baru</b>").await;
    let now = env.fake.since(from);
    assert_eq!(now.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["Dibatalkan: npm test", "Dihentikan.", "Selesai: <b>yang baru</b>"]);

    // Pekerjaan di PC: izinnya hanya sampai ke HP kalau /notif menyala.
    let from = env.fake.total();
    env.on_pc("IZIN dari PC").await;
    env.wait_screen("Jalankan npm test?").await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(env.fake.since(from).len(), 0);
    env.terminal().unwrap().write("\r").unwrap();
    env.wait_screen("Tes lulus.").await;
    env.say("/notif on", "juga dikirim ke sini").await;
    let from = env.fake.total();
    env.on_pc("IZIN dari PC lagi").await;
    env.wait(from, "izin", |m| m.text.contains("Claude Code di PC (place-cli)")).await;
    env.fake.press("Tolak");
    env.wait_screen("Oke, tidak jadi.").await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(env.fake.since(from).len(), 1, "jawaban untuk pekerjaan di PC tetap di PC");
}

/// Daftar pilihan di layar CLI menjadi tombol, di satu pesan yang berganti isi; pesan lain menunggu gilirannya.
#[tokio::test]
async fn lists_on_the_screen_become_buttons() {
    let env = start(true).await;
    env.open_cli(true).await;
    let from = env.fake.total();
    env.fake.message(ME, "/model");
    let list = env.wait(from, "daftar", |m| m.text.contains("menunggu pilihanmu")).await;
    assert!(list.text.contains("Pilih model"), "{list:?}");
    assert_eq!(list.buttons.iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), vec!["Cepat", "Cerdas", "Hemat", "Batal"]);
    env.say("pesan tertahan", "pesanmu kukirim setelahnya").await;
    env.fake.press("Cerdas");
    env.wait(from, "daftar kedua", |m| m.text.contains("Seberapa teliti?") && m.id == list.id && m.buttons.len() == 3).await;
    env.fake.press("Tinggi");
    env.wait(from, "pesan yang tertahan", |m| m.text.contains("pesan tertahan</b>")).await;
    assert!(env.terminal().unwrap().text().contains("Model: Cerdas"));
    let now = env.fake.since(from);
    assert_eq!(now.len(), 3, "daftar, pemberitahuan, dan jawaban: {now:#?}");
    // Tombol lama tidak menekan apa pun di terminal.
    env.fake.press_data(list.id, &list.buttons[0].1);
    env.wait(from, "tombol lama", |m| m.id == list.id && m.text.contains("sudah tidak tampil")).await;
    // Daftar juga bisa dijawab dengan tulisan, termasuk membatalkannya; pesan setelah itu berjalan biasa.
    let from = env.fake.total();
    env.fake.message(ME, "/model");
    env.wait(from, "daftar lagi", |m| m.text.contains("menunggu pilihanmu")).await;
    env.fake.message(ME, "batal");
    env.wait(from, "dibatalkan", |m| m.text.contains("Dibatalkan") && m.buttons.is_empty()).await;
    env.say("sesudah daftar", "Selesai: <b>sesudah daftar</b>").await;
    assert_eq!(env.fake.since(from).len(), 2, "{:#?}", env.fake.since(from));
}

/// CLI yang tidak bisa mengabari: isi baru di layar dikirim sekali, setelah layarnya tenang.
#[tokio::test]
async fn cli_without_events_is_read_from_the_screen_once() {
    let env = start(true).await;
    env.open_cli(false).await;
    let from = env.fake.total();
    env.fake.message(ME, "LAMA tanpa kabar");
    let answer = env.wait(from, "jawaban", |m| m.text.contains("Selesai:")).await;
    assert!(answer.text.contains("LAMA tanpa kabar") && !answer.text.contains("Memikirkan") && !answer.text.contains("Cooked"), "{answer:?}");
    env.on_pc("dari PC").await;
    env.wait_screen("Selesai: **dari PC**").await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(rings(&env.fake.since(from)), 1);

    // Izinnya hanya ada di layar: "ya" memilih jawaban setujunya.
    let from = env.fake.total();
    env.fake.message(ME, "IZIN tes");
    env.wait(from, "izin", |m| m.text.contains("Jalankan npm test?") && m.buttons.len() == 3).await;
    env.fake.message(ME, "ya");
    env.wait(from, "hasil", |m| m.text.contains("Tes lulus.")).await;
    // Pesan yang dikirim langsung setelah /stop tidak tercampur dengan yang dihentikan.
    let from = env.fake.total();
    env.fake.message(ME, "LAMA batal");
    tokio::time::sleep(Duration::from_millis(1800)).await;
    env.fake.message(ME, "/stop");
    env.fake.message(ME, "penggantinya");
    let answer = env.wait(from, "pengganti", |m| m.text.contains("Selesai:")).await;
    assert!(answer.text.contains("penggantinya") && !answer.text.contains("LAMA batal"), "{answer:?}");
    assert_eq!(env.fake.since(from).iter().filter(|m| !m.deleted).map(|m| m.text.contains("Dihentikan.")).collect::<Vec<_>>(), [true, false]);
}

/// Pesan yang datang saat aplikasi mati, album foto, dan gangguan dari Telegram.
#[tokio::test]
async fn hiccups_do_not_become_noise() {
    let env = start(true).await;
    env.say("/ai", "AI ProNesia").await;
    let from = env.fake.total();
    env.fake.message_at(ME, json!({ "text": "hapus semua" }), 900);
    env.fake.message_at(ME, json!({ "text": "halo?" }), 800);
    let notice = env.wait(from, "pemberitahuan", |m| m.text.contains("2 pesanmu datang saat ProNesia di PC sedang mati")).await;
    assert!(!notice.rings);
    // Album tiga foto: satu balasan.
    for _ in 0..3 {
        env.fake.message_at(ME, json!({ "photo": [], "media_group_id": "a1" }), 0);
    }
    env.say("/bantuan", "/menu").await;
    assert_eq!(env.fake.since(from).len(), 3, "{:#?}", env.fake.since(from));
    // Telegram meminta pelan-pelan, lalu menolak HTML-nya: pesannya tetap sampai, sekali.
    env.fake.fail.lock().unwrap().extend([(429, "Too Many Requests"), (400, "Bad Request: can't parse entities")]);
    let from = env.fake.total();
    env.say("/menu", "Pesanmu dijawab: AI ProNesia").await;
    assert_eq!(env.fake.since(from).len(), 1);
}

/// Usulan perubahan diperiksa di satu pesan, place dipilih dengan tombol, dan pesan yang menunggu pilihan tidak hilang.
#[tokio::test]
async fn changes_and_places_stay_in_one_message() {
    let env = start(true).await;
    for project in ["place-a", "place-b"] {
        std::fs::create_dir_all(env.app.store.project_dir(project).unwrap()).unwrap();
    }
    let url = fake_provider().await;
    env.post_ok("/api/ai/provider", json!({ "id": "custom", "baseUrl": url })).await;
    env.say("/model custom tiruan", "Model diganti").await;
    // Ada dua place dan belum ada yang dipilih: ditanya dulu, lalu pesannya dijalankan di place itu.
    fake_studio(&env, "place-b");
    fake_studio(&env, "place-a");
    while !(env.app.hub.is_connected("place-a") && env.app.hub.is_connected("place-b")) {
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    let from = env.fake.total();
    env.fake.message(ME, "Jalankan print(1)");
    let picker = env.wait(from, "pilihan place", |m| m.text.contains("Untuk place yang mana?")).await;
    env.fake.press(&picker.buttons[0].0);
    env.wait(from, "izin", |m| m.text.contains("Izinkan AI ProNesia")).await;
    env.fake.press("Izinkan");
    env.wait(from, "jawaban", |m| m.text.contains("dijalankan")).await;
    assert_eq!(env.fake.since(from).len(), 3, "{:#?}", env.fake.since(from));

    let own: Value = serde_json::from_str(&std::fs::read_to_string(env.app.store.root.join("telegram-v2.json")).unwrap()).unwrap();
    let project = own["phone"]["place"].as_str().unwrap().to_string();
    for name in ["Hujan", "Salju", "Angin"] {
        let change = json!({ "id": pronesia2::util::new_id(), "status": "pending", "at": pronesia2::util::now_iso(), "kind": "create_instance", "parent": ["ServerScriptService"], "name": name, "className": "Script", "source": format!("print('{name}')"), "reason": format!("Tambah efek {name}") });
        env.app.add_proposal(&project, change, None).unwrap();
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let from = env.fake.total();
    let first = env.say("/perubahan", "Perubahan 1 dari 3").await;
    assert!(first.text.contains("ServerScriptService/Angin") && first.text.contains("+ print('Angin')"), "{}", first.text);
    env.fake.press("Berikutnya");
    env.wait(from, "perubahan kedua", |m| m.text.contains("Perubahan 2 dari 3") && m.text.contains("Salju")).await;
    env.fake.press("Tolak");
    env.wait(from, "ditolak", |m| m.text.contains("ServerScriptService/Salju ditolak") && m.text.contains("dari 2")).await;
    env.fake.press("Terapkan");
    env.wait(from, "diterapkan", |m| m.text.contains("diterapkan") && !m.text.contains("dari 2")).await;
    env.fake.press("Tolak");
    env.wait(from, "selesai", |m| m.text.contains("Semua perubahan sudah diperiksa")).await;
    assert_eq!(env.fake.since(from).len(), 1, "semuanya di satu pesan: {:#?}", env.fake.since(from));

    // Dokumen dibaca lewat tombol, sebagai teks yang rapi.
    env.app.store.save_doc(&project, "catatan.md", "# Rencana\n\n- **pet** baru").unwrap();
    env.say("/docs", "Dokumen di").await;
    let from = env.fake.total();
    env.fake.press("catatan.md");
    let doc = env.wait(from, "dokumen", |m| m.text.contains("Rencana")).await;
    assert!(doc.text.contains("<b>Rencana</b>") && doc.text.contains("• <b>pet</b> baru"), "{}", doc.text);
}

#[tokio::test]
async fn conflict_with_v1_is_explained() {
    let env = start(false).await;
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
}
