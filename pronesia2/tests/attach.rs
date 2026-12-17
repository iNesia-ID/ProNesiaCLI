//! Lampiran di tab AI: unggah per potongan, gambar/PDF/teks ke model, read_attachment, model tanpa vision,
//! dan hanya 2 pesan terbaru yang membawa gambar (sama dengan v1).
use base64::Engine;
use pronesia2::{app::App, store::Store};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const P: &str = "place-lampiran";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nPIKSEL";

struct Env {
    app: Arc<App>,
    base: String,
    http: reqwest::Client,
    cookie: String,
}

async fn start() -> Env {
    let root = std::env::temp_dir().join(format!("pn2-attach-e2e-{}", pronesia2::util::new_id()));
    let app = App::new(Store::open(root.join("data")).unwrap());
    let (port, _) = pronesia2::serve(app.clone(), 0).await.unwrap();
    let base = format!("http://127.0.0.1:{port}");
    let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).no_proxy().build().unwrap();
    let open = http.get(app.launch_url()).send().await.unwrap();
    let cookie = open.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap().to_string();
    Env { app, base, http, cookie }
}

impl Env {
    async fn get_raw(&self, path: &str) -> reqwest::Response {
        self.http.get(format!("{}{}", self.base, path)).header("cookie", &self.cookie).send().await.unwrap()
    }
    async fn get(&self, path: &str) -> Value {
        let r = self.get_raw(path).await;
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
    /// Unggah seperti jendela: base64 dalam potongan kecil, lalu commit.
    async fn upload(&self, name: &str, bytes: &[u8]) -> Value {
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        let upload = format!("up-{}", &pronesia2::util::new_id()[..12]);
        let parts: Vec<String> = data.as_bytes().chunks(8).map(|c| String::from_utf8(c.to_vec()).unwrap()).collect();
        for (index, part) in parts.iter().enumerate() {
            self.post_ok("/api/ai/attach/chunk", json!({ "project": P, "upload": upload, "index": index, "data": part })).await;
        }
        self.post_ok("/api/ai/attach/commit", json!({ "project": P, "upload": upload, "total": parts.len(), "name": name })).await
    }
    async fn send(&self, chat: &str, text: &str, files: &[&Value]) -> Vec<Value> {
        let ids: Vec<&Value> = files.iter().map(|f| &f["id"]).collect();
        let sent = self
            .post_ok(
                "/api/ai/send",
                json!({ "project": P, "chat": chat, "text": text, "provider": "custom", "model": "tiruan", "mode": "review", "attachments": ids }),
            )
            .await;
        let run = sent["run"].as_str().unwrap().to_string();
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

/// Provider tiruan (Chat Completions). "tolak": menolak gambar seperti model tanpa vision. "baca berkas <id>": read_attachment.
async fn fake_provider(requests: Arc<Mutex<Vec<Value>>>) -> String {
    use axum::{http::StatusCode, response::IntoResponse, routing::post, Json, Router};
    let app = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(body): Json<Value>| {
            let requests = requests.clone();
            async move {
                requests.lock().unwrap().push(body.clone());
                let messages = body["messages"].as_array().unwrap().clone();
                let last = messages.last().unwrap().clone();
                let user = messages.iter().rev().find(|m| m["role"] == "user").unwrap();
                let user_text = match &user["content"] {
                    Value::Array(parts) => parts[0]["text"].as_str().unwrap_or("").to_string(),
                    other => other.as_str().unwrap_or("").to_string(),
                };
                if user_text.starts_with("tolak") && body.to_string().contains("image_url") {
                    let error = json!({ "error": { "message": "This model does not support image input." } });
                    return (StatusCode::BAD_REQUEST, Json(error)).into_response();
                }
                let chunk = if let Some(id) = user_text.strip_prefix("baca berkas ").filter(|_| last["role"] != "tool") {
                    let args = json!({ "id": id.trim(), "startLine": 2, "lineCount": 1 });
                    json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "call_r", "function": { "name": "read_attachment", "arguments": args.to_string() } }] }, "finish_reason": "tool_calls" }] })
                } else {
                    json!({ "choices": [{ "delta": { "content": "Sudah kulihat." }, "finish_reason": "stop" }] })
                };
                ([("content-type", "text/event-stream")], format!("data: {chunk}\n\ndata: [DONE]\n\n")).into_response()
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

fn user_parts(request: &Value) -> Vec<Value> {
    let user = request["messages"].as_array().unwrap().iter().rev().find(|m| m["role"] == "user").unwrap();
    user["content"].as_array().cloned().unwrap_or_else(|| vec![json!({ "type": "text", "text": user["content"] })])
}

#[tokio::test]
async fn attachments_reach_the_model() {
    let env = start().await;
    let requests = Arc::new(Mutex::new(Vec::new()));
    let url = fake_provider(requests.clone()).await;
    env.post_ok("/api/ai/provider", json!({ "id": "custom", "baseUrl": url })).await;

    let image = env.upload("C:\\Users\\nesia\\lobi.png", PNG).await;
    assert_eq!(image["name"], "lobi.png");
    assert_eq!(image["kind"], "image");
    let pdf = env.upload("gdd.pdf", b"%PDF-1.4 desain").await;
    let lua = env.upload("Main.lua", b"local a = 1\nprint(a)\nreturn a").await;
    assert_eq!(lua["kind"], "text");
    assert_eq!(lua["lines"], 3);
    let (status, error) = env.post("/api/ai/attach/commit", json!({ "project": P, "upload": "up-tidakada1", "total": 1, "name": "x" })).await;
    assert_eq!(status, 400, "{error}");

    // Jendela bisa membuka lampiran: gambar dengan jenisnya, berkas teks sebagai teks biasa.
    let r = env.get_raw(&format!("/api/ai/attachment?project={P}&id={}", image["id"].as_str().unwrap())).await;
    assert_eq!(r.headers()["content-type"], "image/png");
    assert_eq!(r.bytes().await.unwrap().as_ref(), PNG);
    let r = env.get_raw(&format!("/api/ai/attachment?project={P}&id={}", lua["id"].as_str().unwrap())).await;
    assert!(r.headers()["content-type"].to_str().unwrap().starts_with("text/plain"));
    assert_eq!(env.get_raw(&format!("/api/ai/attachment?project={P}&id=..%2Fstate")).await.status().as_u16(), 400);

    // Kirim dengan tiga lampiran (pesan kosong pun boleh). Provider custom tidak membaca PDF: catatan + pemberitahuan.
    let chat = env.post_ok("/api/ai/chats", json!({ "project": P })).await["id"].as_str().unwrap().to_string();
    let events = env.send(&chat, "", &[&image, &pdf, &lua]).await;
    assert!(events.iter().any(|e| e["kind"] == "notice" && e["text"].as_str().unwrap().contains("tidak bisa membaca PDF")), "{events:?}");
    let parts = user_parts(requests.lock().unwrap().last().unwrap());
    let text = parts[0]["text"].as_str().unwrap();
    assert!(text.starts_with("Use the attached reference files."), "{text}");
    assert!(text.contains("<attached_file name=\"Main.lua\""));
    assert!(text.contains("PDF \"gdd.pdf\" could not be shown"));
    let png64 = base64::engine::general_purpose::STANDARD.encode(PNG);
    assert_eq!(parts[1]["image_url"]["url"], format!("data:image/png;base64,{png64}"));
    let view = env.chat(&chat).await;
    let first = &view["messages"][0];
    assert_eq!(view["title"], "lobi.png, gdd.pdf, Main.lua");
    assert_eq!(first["display"], "");
    assert_eq!(first["attachments"].as_array().unwrap().len(), 3);
    assert_eq!(first["images"][0]["id"], image["id"]);
    assert_eq!(first["docs"][0]["name"], "gdd.pdf");
    assert!(first.get("imageData").is_none(), "data gambar tidak disimpan di chat");

    // read_attachment membaca bagian berkas teks.
    let events = env.send(&chat, &format!("baca berkas {}", lua["id"].as_str().unwrap()), &[]).await;
    let tool = events.iter().find(|e| e["kind"] == "tool" && e["phase"] == "end").unwrap();
    assert_eq!(tool["ok"], true, "{tool}");
    let view = env.chat(&chat).await;
    let result = view["messages"].as_array().unwrap().iter().find(|m| m["role"] == "tool").unwrap();
    assert!(result["content"].as_str().unwrap().contains("Main.lua lines 2-2 of 3:\nprint(a)"), "{result}");

    // Gambar tetap terlihat di 2 pesan terbaru yang berlampiran; yang lebih lama diganti catatan.
    let second = env.upload("kedua.png", PNG).await;
    env.send(&chat, "kedua", &[&second]).await;
    let third = env.upload("ketiga.png", PNG).await;
    env.send(&chat, "ketiga", &[&third]).await;
    let request = requests.lock().unwrap().last().unwrap().clone();
    let with_images = request["messages"].as_array().unwrap().iter().filter(|m| m["content"].is_array()).count();
    assert_eq!(with_images, 2, "{request}");
    let view = env.chat(&chat).await;
    assert!(view["messages"][0].get("images").is_none());
    assert!(view["messages"][0]["content"].as_str().unwrap().ends_with("ask the user to attach them again if you need them)"));
    assert_eq!(view["messages"][0]["attachments"].as_array().unwrap().len(), 3, "daftar lampiran tetap untuk panel");

    // Model tanpa vision: dijawab lagi tanpa gambar, dengan pemberitahuan.
    let chat2 = env.post_ok("/api/ai/chats", json!({ "project": P })).await["id"].as_str().unwrap().to_string();
    let fourth = env.upload("tolak.png", PNG).await;
    let before = requests.lock().unwrap().len();
    let events = env.send(&chat2, "tolak gambar ini", &[&fourth]).await;
    assert_eq!(events.last().unwrap()["status"], "done", "{events:?}");
    assert!(events.iter().any(|e| e["kind"] == "notice" && e["text"].as_str().unwrap().contains("tidak bisa membaca gambar/PDF")));
    assert_eq!(requests.lock().unwrap().len(), before + 2);
    let view = env.chat(&chat2).await;
    assert!(view["messages"][0]["content"].as_str().unwrap().contains("this model cannot read them"));

    // Batas: 10 lampiran per pesan, lampiran yang tidak ada ditolak.
    let ids: Vec<&Value> = (0..11).map(|_| &lua["id"]).collect();
    let (status, _) =
        env.post("/api/ai/send", json!({ "project": P, "chat": chat2, "text": "x", "provider": "custom", "model": "tiruan", "attachments": ids })).await;
    assert_eq!(status, 400);
    let (status, error) = env
        .post("/api/ai/send", json!({ "project": P, "chat": chat2, "text": "x", "provider": "custom", "model": "tiruan", "attachments": ["tidak-ada"] }))
        .await;
    assert_eq!(status, 400);
    assert_eq!(error["error"], "Attachment not found");
    let _ = &env.app;
}
