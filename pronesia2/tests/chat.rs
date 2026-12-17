//! Ringkas chat (tombol dan otomatis), antrean pesan, cabang, cari, ekspor dan statistik lewat API jendela.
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
    let root = std::env::temp_dir().join(format!("pn2-chat-{}", pronesia2::util::new_id()));
    let app = App::new(Store::open(root.join("data")).unwrap());
    let (port, _) = pronesia2::serve(app.clone(), 0).await.unwrap();
    let base = format!("http://127.0.0.1:{port}");
    let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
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
    async fn post(&self, path: &str, body: Value) -> (u16, Value) {
        let r = self.http.post(format!("{}{}", self.base, path)).header("cookie", &self.cookie).header("origin", &self.base).json(&body).send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
    }
    async fn post_ok(&self, path: &str, body: Value) -> Value {
        let (status, value) = self.post(path, body).await;
        assert!(status < 300, "{path}: {status} {value}");
        value
    }
    async fn send(&self, chat: &str, text: &str) -> Value {
        self.post_ok("/api/ai/send", json!({ "project": P, "chat": chat, "text": text, "provider": "custom", "model": "tiruan", "mode": "plan" })).await
    }
    /// Tunggu run selesai; kembalikan semua event-nya.
    async fn finish(&self, run: &str) -> Vec<Value> {
        for _ in 0..400 {
            let events = self.get(&format!("/api/ai/events?run={run}&after=0")).await;
            let list = events["events"].as_array().cloned().unwrap_or_default();
            if list.iter().any(|e| e["kind"] == "done") {
                return list;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("run {run} did not finish");
    }
    async fn chat(&self, id: &str) -> Value {
        self.get(&format!("/api/ai/chat?project={P}&id={id}")).await
    }
}

const P: &str = "place-chat";

/// Provider tiruan: permintaan ringkasan dijawab dengan ringkasan; pesan berisi "lambat" dijawab setelah jeda.
async fn fake_provider(requests: Arc<Mutex<Vec<Value>>>) -> String {
    use axum::{routing::post, Json, Router};
    let app = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(body): Json<Value>| {
            let requests = requests.clone();
            async move {
                requests.lock().unwrap().push(body.clone());
                let system = body["messages"][0]["content"].as_str().unwrap_or("").to_string();
                let last = body["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap_or("").to_string();
                let reply = if system.contains("hand-off summary") {
                    "## Goals\nMembuat lobi.".to_string()
                } else {
                    if last.contains("lambat") {
                        tokio::time::sleep(Duration::from_millis(700)).await;
                    }
                    format!("Jawaban untuk: {last}")
                };
                let chunk = json!({ "choices": [{ "delta": { "content": reply }, "finish_reason": "stop" }] });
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

fn texts(chat: &Value, role: &str) -> Vec<String> {
    chat["messages"].as_array().unwrap().iter().filter(|m| m["role"] == role).map(|m| m["content"].as_str().unwrap_or("").to_string()).collect()
}

#[tokio::test]
async fn queue_compact_branch_search_export_and_stats() {
    let env = start().await;
    let requests = Arc::new(Mutex::new(Vec::new()));
    let url = fake_provider(requests.clone()).await;
    env.post_ok("/api/ai/provider", json!({ "id": "custom", "baseUrl": url })).await;
    let chat = env.post_ok("/api/ai/chats", json!({ "project": P })).await["id"].as_str().unwrap().to_string();

    // Jawaban pertama biasa.
    let run = env.send(&chat, "halo satu").await["run"].as_str().unwrap().to_string();
    env.finish(&run).await;

    // Antrean: pesan yang dikirim saat AI masih menjawab menunggu, lalu terkirim otomatis.
    let slow = env.send(&chat, "lambat dua").await["run"].as_str().unwrap().to_string();
    let queued = env.send(&chat, "tiga").await;
    assert_eq!(queued["queued"], true, "{queued}");
    assert_eq!(queued["position"], 1);
    assert_eq!(env.chat(&chat).await["queue"].as_array().unwrap().len(), 1);
    let events = env.finish(&slow).await;
    assert!(events.iter().any(|e| e["kind"] == "queue" && e["items"][0]["text"] == "tiga"), "{events:?}");
    let done = events.iter().find(|e| e["kind"] == "done").unwrap();
    assert_eq!(done["status"], "done");
    assert_eq!(done["sent"], "tiga");
    let next = done["next"].as_str().unwrap().to_string();
    env.finish(&next).await;
    let view = env.chat(&chat).await;
    assert_eq!(texts(&view, "user"), ["halo satu", "lambat dua", "tiga"]);
    assert_eq!(texts(&view, "assistant").last().unwrap(), "Jawaban untuk: tiga");
    assert!(view["queue"].as_array().unwrap().is_empty());

    // Stop: antrean dikembalikan ke panel, tidak ada yang dikirim sesudahnya.
    let slow = env.send(&chat, "lambat empat").await["run"].as_str().unwrap().to_string();
    assert_eq!(env.send(&chat, "lima").await["queued"], true);
    env.post_ok("/api/ai/stop", json!({ "run": slow })).await;
    let events = env.finish(&slow).await;
    let done = events.iter().find(|e| e["kind"] == "done").unwrap();
    assert_eq!(done["status"], "stopped");
    assert_eq!(done["returned"][0]["text"], "lima");
    assert!(done["next"].is_null());
    // Hapus dari antrean lewat tombolnya.
    let slow = env.send(&chat, "lambat enam").await["run"].as_str().unwrap().to_string();
    let item = env.send(&chat, "tujuh").await["queueId"].as_str().unwrap().to_string();
    let removed = env.post_ok("/api/ai/queue/remove", json!({ "project": P, "chat": chat, "id": item })).await;
    assert_eq!(removed["removed"][0]["text"], "tujuh");
    assert!(env.finish(&slow).await.iter().find(|e| e["kind"] == "done").unwrap()["next"].is_null());
    assert!(!texts(&env.chat(&chat).await, "user").contains(&"tujuh".to_string()));

    // Ringkas dengan tombol: pesan lama diganti ringkasan, aslinya masuk arsip.
    let before = env.chat(&chat).await["messages"].as_array().unwrap().len();
    let compact =
        env.post_ok("/api/ai/compact", json!({ "project": P, "chat": chat, "instructions": "ingat nama lobi" })).await["run"].as_str().unwrap().to_string();
    let events = env.finish(&compact).await;
    let compacted = events.iter().find(|e| e["kind"] == "compacted").expect("compacted event");
    assert_eq!(compacted["summary"], "## Goals\nMembuat lobi.");
    let view = env.chat(&chat).await;
    let messages = view["messages"].as_array().unwrap();
    assert_eq!(messages[0]["role"], "user");
    assert_eq!(messages[0]["compact"]["count"], compacted["count"]);
    assert!(messages[0]["content"].as_str().unwrap().contains("Membuat lobi."));
    assert_eq!(messages[1]["role"], "assistant");
    assert_eq!(messages.len(), before - compacted["count"].as_u64().unwrap() as usize + 2);
    let asked =
        requests.lock().unwrap().iter().rev().find(|r| r["messages"][0]["content"].as_str().unwrap_or("").contains("hand-off summary")).cloned().unwrap();
    let prompt = asked["messages"][1]["content"].as_str().unwrap();
    assert!(prompt.contains("ingat nama lobi") && prompt.contains("User: halo satu"), "{prompt}");
    assert!(asked["tools"].is_null() || asked["tools"].as_array().unwrap().is_empty());
    let archive = env.app.store.chats_dir(P).unwrap().join(format!("{chat}.archive.jsonl"));
    let lines = std::fs::read_to_string(&archive).unwrap();
    assert_eq!(lines.lines().count() as u64, compacted["count"].as_u64().unwrap());
    let stats = env.get(&format!("/api/ai/chat/stats?project={P}&id={chat}")).await;
    assert_eq!(stats["compactions"], 1);
    assert_eq!(stats["archived"], compacted["count"]);
    assert_eq!(stats["compactUsage"]["steps"], 1);
    // Tidak ada yang bisa diringkas lagi (hanya satu giliran sesudah ringkasan).
    let (status, error) = env.post("/api/ai/compact", json!({ "project": P, "chat": chat })).await;
    assert_eq!(status, 400, "{error}");

    // Meteran dan ukuran konteks yang diketik sendiri.
    let meter = env.chat(&chat).await["meter"].clone();
    assert_eq!(meter["window"], 128000, "{meter}");
    let info = env.post_ok("/api/ai/context-window", json!({ "provider": "custom", "model": "tiruan", "size": 1000 })).await;
    assert_eq!(info["window"], 1000);
    assert_eq!(env.chat(&chat).await["meter"]["level"], "full");
    let (status, _) = env.post("/api/ai/context-window", json!({ "provider": "custom", "model": "tiruan", "size": 10 })).await;
    assert_eq!(status, 400);

    // Ringkas otomatis: konteks penuh, pesan lama diringkas sebelum menjawab.
    let run = env.send(&chat, "delapan").await["run"].as_str().unwrap().to_string();
    let events = env.finish(&run).await;
    let auto = events.iter().position(|e| e["kind"] == "compacted" && e["auto"] == true).expect("auto compact");
    let text = events.iter().position(|e| e["kind"] == "text").unwrap();
    assert!(auto < text, "ringkas sebelum menjawab");
    let view = env.chat(&chat).await;
    assert_eq!(texts(&view, "user").last().unwrap(), "delapan");
    assert!(view["messages"][0]["compact"].is_object());
    assert_eq!(env.get(&format!("/api/ai/chat/stats?project={P}&id={chat}")).await["compactions"], 2);
    // Matikan ringkas otomatis.
    env.post_ok("/api/ai/settings", json!({ "autoCompact": false })).await;
    assert_eq!(env.get("/api/ai/config").await["defaults"]["autoCompact"], false);
    env.post_ok("/api/ai/context-window", json!({ "provider": "custom", "model": "tiruan", "size": 0 })).await;

    // Cabang dari jawaban pertama yang tersisa: chat baru dengan pesan sampai akhir jawaban itu.
    let view = env.chat(&chat).await;
    let index = view["messages"].as_array().unwrap().iter().position(|m| m["role"] == "assistant" && m["compact"].is_null()).unwrap();
    let branch = env.post_ok("/api/ai/chat/branch", json!({ "project": P, "chat": chat, "index": index })).await;
    assert!(branch["title"].as_str().unwrap().ends_with("(cabang)"));
    let copy = env.chat(branch["chatId"].as_str().unwrap()).await;
    assert_eq!(copy["branchOf"]["chatId"], chat.as_str());
    assert_eq!(copy["messages"].as_array().unwrap().len(), index + 1);
    let full = env.post_ok("/api/ai/chat/branch", json!({ "project": P, "chat": chat })).await;
    assert_eq!(full["messages"], view["messages"].as_array().unwrap().len());

    // Cari di semua chat.
    let found = env.get(&format!("/api/ai/search?project={P}&q=Delapan")).await;
    let ids: Vec<&str> = found["chats"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert!(ids.contains(&chat.as_str()), "{found}");
    assert!(found["chats"][0]["hits"].as_u64().unwrap() >= 1);
    let (status, _) = env.post("/api/ai/search", json!({})).await;
    assert_eq!(status, 405);

    // Ekspor ke dokumen, nama unik, termasuk pesan yang sudah diarsipkan.
    let first = env.post_ok("/api/ai/chat/export", json!({ "project": P, "chat": chat })).await["name"].as_str().unwrap().to_string();
    let second = env.post_ok("/api/ai/chat/export", json!({ "project": P, "chat": chat })).await["name"].as_str().unwrap().to_string();
    assert!(first.starts_with("Chat - ") && first.ends_with(".md"), "{first}");
    assert_eq!(second, first.replace(".md", "-2.md"));
    let doc = env.app.store.read_doc(P, &first).unwrap();
    assert!(doc.contains("halo satu"), "{doc}");
    let named = env.post_ok("/api/ai/chat/export", json!({ "project": P, "chat": chat, "name": "catatan lobi" })).await;
    assert_eq!(named["name"], "catatan lobi.md");

    // Hapus chat: arsipnya ikut terhapus.
    env.post_ok("/api/ai/chat/delete", json!({ "project": P, "id": chat })).await;
    assert!(!archive.exists());
}
