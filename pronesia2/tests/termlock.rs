//! Kunci terminal: terminal yang dikunci dibuka lagi setelah aplikasi dinyalakan ulang, dengan isi layar
//! terakhirnya, dan sesi CLI terakhir dilanjutkan hanya saat pengguna menekan tombolnya.
#![cfg(unix)]
use pronesia2::{app::App, store::Store};
use serde_json::{json, Value};

struct Env {
    app: std::sync::Arc<App>,
    base: String,
    http: reqwest::Client,
    cookie: String,
}

async fn start(root: &std::path::Path) -> Env {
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
        self.http.get(format!("{}{}", self.base, path)).header("cookie", &self.cookie).send().await.unwrap().json().await.unwrap()
    }
    async fn post(&self, path: &str, body: Value) -> (u16, Value) {
        let r = self.http.post(format!("{}{}", self.base, path)).header("cookie", &self.cookie).header("origin", &self.base).json(&body).send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
    }
    async fn screen_has(&self, id: &str, needle: &str) -> bool {
        for _ in 0..100 {
            let text = self.app.terminals.get(id).map(|t| t.transcript(500)).unwrap_or_default();
            if text.contains(needle) {
                return true;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        false
    }
}

#[tokio::test]
async fn locked_terminals_come_back_after_a_restart() {
    let root = std::env::temp_dir().join(format!("pn2-lockrun-{}", pronesia2::util::new_id()));
    let env = start(&root).await;
    let (_, opened) = env.post("/api/terminal/start", json!({ "project": "place_9", "shell": "sh", "cols": 90, "rows": 20 })).await;
    let id = opened["id"].as_str().unwrap().to_string();
    let (_, other) = env.post("/api/terminal/start", json!({ "project": "place_9", "shell": "sh" })).await;
    let other = other["id"].as_str().unwrap().to_string();
    env.post("/api/terminal/input", json!({ "id": id, "data": "echo kerja-$((20+22))\r" })).await;
    assert!(env.screen_has(&id, "kerja-42").await);
    let (status, _) = env.post("/api/terminal/lock", json!({ "id": id, "locked": true })).await;
    assert_eq!(status, 200);
    let list = env.get("/api/terminal/list?project=place_9").await;
    let row = list["terminals"].as_array().unwrap().iter().find(|t| t["id"] == id.as_str()).cloned().unwrap();
    assert_eq!(row["locked"], true);
    // Shell mencatat CLI yang dijalankan di terminal ini (di Windows lewat skrip PowerShell).
    let cwd = env.app.store.project_dir("place_9").unwrap().join("terminal");
    let uuid = "550e8400-e29b-41d4-a716-446655440000";
    pronesia2::util::write_json(&pronesia2::termlock::session_file(&cwd, &id), &json!({ "cli": "claude", "session": uuid, "startedAt": 1 })).unwrap();
    pronesia2::util::write_json(
        &pronesia2::termlock::session_file(&cwd, &other),
        &json!({ "cli": "claude", "session": "660e8400-e29b-41d4-a716-446655440000", "startedAt": 1 }),
    )
    .unwrap();

    // Aplikasi berhenti (ditutup, diperbarui, PC mati): layar disimpan, semua shell berhenti.
    env.app.terminals.close_all();
    drop(env);

    // Aplikasi menyala lagi: hanya terminal terkunci yang kembali, dengan id dan isi layar lamanya.
    let env = start(&root).await;
    let list = env.get("/api/terminal/list?project=place_9").await;
    let rows = list["terminals"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "yang tidak dikunci tidak kembali: {rows:?}");
    let row = &rows[0];
    assert_eq!((row["id"].as_str(), row["locked"].as_bool()), (Some(id.as_str()), Some(true)));
    assert!(!row["restored"].is_null());
    assert_eq!(row["resume"]["command"], format!("claude --resume {uuid}"), "sesi terminal ini, bukan terminal lain");
    assert_eq!(row["resume"]["exact"], true);
    assert!(env.screen_has(&id, "kerja-42").await, "layar sebelum ditutup tampil lagi");
    assert!(env.screen_has(&id, "Terminal terkunci dibuka lagi").await);
    // Tidak ada perintah yang dijalankan sendiri: resume hanya setelah tombol ditekan.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!env.app.terminals.get(&id).unwrap().transcript(500).contains("--resume"));
    let (status, res) = env.post("/api/terminal/resume", json!({ "id": id, "action": "resume" })).await;
    assert_eq!(status, 200, "{res}");
    assert_eq!(res["command"], format!("claude --resume {uuid}"));
    assert!(env.screen_has(&id, &format!("claude --resume {uuid}")).await, "perintah resume diketik di shell");
    let list = env.get("/api/terminal/list?project=place_9").await;
    assert!(list["terminals"][0]["restored"].is_null(), "pesan lanjut hilang setelah memilih");

    // Mulai baru melupakan sesinya; menutup terminal terkunci melepas kuncinya.
    env.post("/api/terminal/resume", json!({ "id": id, "action": "fresh" })).await;
    assert!(!pronesia2::termlock::session_file(&cwd, &id).exists());
    env.post("/api/terminal/close", json!({ "id": id })).await;
    assert!(pronesia2::termlock::locks(&env.app.store, "place_9").is_empty());
    env.app.terminals.close_all();
    drop(env);
    let env = start(&root).await;
    assert!(env.get("/api/terminal/list?project=place_9").await["terminals"].as_array().unwrap().is_empty(), "terminal yang ditutup tidak kembali");
    env.app.terminals.close_all();
    let _ = std::fs::remove_dir_all(root);
}
