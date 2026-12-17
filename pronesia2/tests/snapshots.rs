//! Snapshot dan "Batalkan jawaban ini": plugin tiruan mengunggah dan mengunduh lewat rute yang sama dengan plugin
//! v1 (/snapshots/*, /ai/undo/*), jendela menyimpan/memulihkan snapshot, dan jawaban AI mendapat tombol batalkan.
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
    let root = std::env::temp_dir().join(format!("pn2-snap-{}", pronesia2::util::new_id()));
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
    async fn post_ok(&self, path: &str, body: Value) -> Value {
        let r = self.http.post(format!("{}{}", self.base, path)).header("cookie", &self.cookie).header("origin", &self.base).json(&body).send().await.unwrap();
        let status = r.status();
        let value: Value = r.json().await.unwrap();
        assert!(status.is_success(), "{path}: {status} {value}");
        value
    }
}

/// Isi place tiruan: script (path -> source) dan instance yang dibuat AI.
#[derive(Default)]
struct Place {
    scripts: Vec<(String, String)>,
    created: Vec<String>,
    tracked: Option<Vec<(String, String)>>,
    calls: Vec<String>,
}

fn rows(place: &Place) -> Vec<Value> {
    place.scripts.iter().map(|(p, s)| json!({ "path": p.split('/').collect::<Vec<_>>(), "className": "Script", "nth": 1, "source": s })).collect()
}

/// Plugin tiruan: menjawab perintah snapshot/undo seperti Extras.luau, mengunggah dalam potongan kecil.
fn fake_studio(env: &Env, project: &str, place: Arc<Mutex<Place>>) {
    let http = env.http.clone();
    let base = env.base.clone();
    let token = env.app.store.token.clone();
    let project = project.to_string();
    tokio::spawn(async move {
        let post = |path: String, body: Value| http.post(format!("{base}{path}")).bearer_auth(&token).json(&body).send();
        let request = |path: &str, mut body: Value| {
            body["project"] = json!(project);
            body["session"] = json!("s1");
            let fut = post(path.to_string(), body);
            async move {
                let r = fut.await.unwrap();
                let status = r.status();
                let v: Value = r.json().await.unwrap();
                assert!(status.is_success(), "{v}");
                v
            }
        };
        let upload = |prefix: &'static str, body: Value, extra: Value| {
            let text = body.to_string();
            let id = pronesia2::util::new_id();
            async move {
                let mut index = 0;
                let mut rest = text.as_str();
                while !rest.is_empty() {
                    let mut cut = rest.len().min(50);
                    while !rest.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    request(&format!("{prefix}/chunk"), json!({ "upload": id, "index": index, "data": &rest[..cut] })).await;
                    rest = &rest[cut..];
                    index += 1;
                }
                let mut commit = extra;
                commit["upload"] = json!(id);
                commit["total"] = json!(index);
                request(&format!("{prefix}/commit"), commit).await
            }
        };
        let download = |path: &'static str, id: Value| async move {
            let mut text = String::new();
            let mut offset = json!(0);
            loop {
                let part = request(path, json!({ "id": id, "offset": offset })).await;
                text.push_str(part["data"].as_str().unwrap());
                if part["next"].is_null() {
                    break;
                }
                offset = part["next"].clone();
            }
            serde_json::from_str::<Value>(&text).unwrap()
        };
        post("/connect".into(), json!({ "project": project, "session": "s1", "label": "Tes" })).await.unwrap();
        loop {
            let Ok(r) = post("/sync".into(), json!({ "project": project, "session": "s1", "wait": 1000 })).await else { break };
            let Ok(body) = r.json::<Value>().await else { break };
            for command in body["commands"].as_array().cloned().unwrap_or_default() {
                let name = command["name"].as_str().unwrap().to_string();
                let args = command["args"].clone();
                place.lock().unwrap().calls.push(name.clone());
                let data = match name.as_str() {
                    "snapshot_save" => {
                        let scripts = rows(&place.lock().unwrap());
                        upload("/snapshots", json!({ "scripts": scripts }), json!({ "label": args["label"], "auto": false })).await
                    }
                    "snapshot_restore" => {
                        let saved = download("/snapshots/get", args["id"].clone()).await;
                        let mut p = place.lock().unwrap();
                        let mut update = 0;
                        for s in saved["scripts"].as_array().unwrap() {
                            let path = s["path"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect::<Vec<_>>().join("/");
                            let source = s["source"].as_str().unwrap().to_string();
                            if let Some(row) = p.scripts.iter_mut().find(|(k, _)| *k == path) {
                                if row.1 != source {
                                    update += 1;
                                    if args["preview"] != true {
                                        row.1 = source;
                                    }
                                }
                            }
                        }
                        json!({ "update": update, "create": 0, "items": [], "newerCount": 0, "applied": args["preview"] != true })
                    }
                    "answer_start" => {
                        let mut p = place.lock().unwrap();
                        p.tracked = Some(p.scripts.clone());
                        json!({ "tracking": true })
                    }
                    "answer_finish" => {
                        let (before, now, created) = {
                            let mut p = place.lock().unwrap();
                            (p.tracked.take().unwrap_or_default(), p.scripts.clone(), p.created.clone())
                        };
                        let mut scripts = Vec::new();
                        for (path, source) in &now {
                            let old = before.iter().find(|(k, _)| k == path).map(|(_, s)| s.clone());
                            if old.as_deref() != Some(source.as_str()) {
                                scripts.push(json!({ "path": path.split('/').collect::<Vec<_>>(), "className": "Script", "before": old, "after": source }));
                            }
                        }
                        let created: Vec<Value> = created.iter().map(|c| json!({ "path": c.split('/').collect::<Vec<_>>(), "className": "Model" })).collect();
                        if scripts.is_empty() && created.is_empty() {
                            json!({ "none": true })
                        } else {
                            let saved = upload(
                                "/ai/undo",
                                json!({ "scripts": scripts, "created": created }),
                                json!({ "chatId": args["chat"], "label": args["label"] }),
                            )
                            .await;
                            json!({ "id": saved["answer"]["id"], "summary": "1 script diubah, 1 instance baru" })
                        }
                    }
                    "answer_undo" => {
                        let record = download("/ai/undo/get", args["id"].clone()).await;
                        let mut p = place.lock().unwrap();
                        if args["preview"] == true {
                            json!({ "steps": 2, "conflicts": [] })
                        } else {
                            for s in record["scripts"].as_array().unwrap() {
                                let path = s["path"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect::<Vec<_>>().join("/");
                                if let Some(row) = p.scripts.iter_mut().find(|(k, _)| *k == path) {
                                    row.1 = s["before"].as_str().unwrap().to_string();
                                }
                            }
                            p.created.clear();
                            json!({ "steps": 2, "conflicts": [], "applied": true, "counts": { "update": 1, "removeInstance": 1 } })
                        }
                    }
                    "execute_luau" => {
                        let mut p = place.lock().unwrap();
                        p.scripts[0].1 = "print('baru')".into();
                        p.created.push("Workspace/Jembatan".into());
                        json!({ "output": "ok" })
                    }
                    _ => json!({}),
                };
                post("/results".into(), json!({ "project": project, "session": "s1", "id": command["id"], "ok": true, "data": data })).await.unwrap();
            }
        }
    });
}

/// Provider tiruan: giliran pertama menjalankan Luau (mengubah place), giliran kedua menjawab.
async fn fake_provider() -> String {
    use axum::{routing::post, Json, Router};
    let app = Router::new().route(
        "/v1/chat/completions",
        post(|Json(body): Json<Value>| async move {
            let last = body["messages"].as_array().unwrap().last().unwrap().clone();
            let chunk = if last["role"] == "tool" {
                json!({ "choices": [{ "delta": { "content": "Selesai: jembatan dibuat." }, "finish_reason": "stop" }] })
            } else {
                let args = json!({ "code": "-- buat jembatan" }).to_string();
                json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "call_1", "function": { "name": "run_luau", "arguments": args } }] }, "finish_reason": "tool_calls" }] })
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

#[tokio::test]
async fn snapshots_and_answer_undo() {
    let env = start().await;
    let project = "place-snap";
    let place = Arc::new(Mutex::new(Place { scripts: vec![("ServerScriptService/Main".into(), "print('lama') -- ✓".into())], ..Default::default() }));
    fake_studio(&env, project, place.clone());
    for _ in 0..50 {
        if env.app.hub.is_connected(project) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Snapshot manual dari jendela.
    let saved = env.post_ok("/api/snapshot/save", json!({ "project": project, "label": "Sebelum eksperimen" })).await;
    assert_eq!(saved["snapshot"]["count"], 1);
    let id = saved["snapshot"]["id"].as_str().unwrap().to_string();
    let list = env.get(&format!("/api/snapshots?project={project}")).await;
    assert_eq!(list["snapshots"][0]["label"], "Sebelum eksperimen");

    // Jawaban AI mengubah script dan membuat instance; jawabannya mendapat catatan pembatalan.
    let url = fake_provider().await;
    env.post_ok("/api/ai/provider", json!({ "id": "custom", "baseUrl": url })).await;
    let chat = env.post_ok("/api/ai/chats", json!({ "project": project })).await["id"].as_str().unwrap().to_string();
    let sent = env
        .post_ok(
            "/api/ai/send",
            json!({ "project": project, "chat": chat, "text": "Buat jembatan", "provider": "custom", "model": "tiruan", "mode": "direct" }),
        )
        .await;
    let run = sent["run"].as_str().unwrap().to_string();
    let mut events = Value::Null;
    for _ in 0..200 {
        events = env.get(&format!("/api/ai/events?run={run}&after=0")).await;
        if events["status"] != "running" {
            break;
        }
        let list = events["events"].as_array().unwrap();
        if let Some(ask) = list.iter().find(|e| e["kind"] == "approval" && !list.iter().any(|d| d["kind"] == "approval_done" && d["id"] == e["id"])) {
            env.post_ok("/api/ai/approve", json!({ "id": ask["id"], "decision": "once" })).await;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(events["status"], "done", "{events}");
    let undo = events["events"].as_array().unwrap().iter().find(|e| e["kind"] == "undo").cloned().expect("event undo");
    let answer = undo["id"].as_str().unwrap().to_string();
    let calls = place.lock().unwrap().calls.clone();
    assert_eq!(calls.iter().filter(|c| c.starts_with("answer_")).cloned().collect::<Vec<_>>(), ["answer_start", "answer_finish"]);
    let saved_chat = env.get(&format!("/api/ai/chat?project={project}&id={chat}")).await;
    let last = saved_chat["messages"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["undo"], answer.as_str());

    // Batalkan jawaban: script kembali, instance hilang, ditandai sudah dibatalkan.
    let preview = env.post_ok("/api/ai/undo", json!({ "project": project, "chat": chat, "id": answer, "preview": true })).await;
    assert_eq!(preview["steps"], 2);
    let done = env.post_ok("/api/ai/undo", json!({ "project": project, "chat": chat, "id": answer })).await;
    assert_eq!(done["applied"], true);
    assert_eq!(place.lock().unwrap().scripts[0].1, "print('lama') -- ✓");
    assert!(place.lock().unwrap().created.is_empty());
    let saved_chat = env.get(&format!("/api/ai/chat?project={project}&id={chat}")).await;
    assert_eq!(saved_chat["messages"].as_array().unwrap().last().unwrap()["undone"], true);
    let again = env
        .http
        .post(format!("{}/api/ai/undo", env.base))
        .header("cookie", &env.cookie)
        .json(&json!({ "project": project, "chat": chat, "id": answer }))
        .send()
        .await
        .unwrap();
    assert_eq!(again.status(), 400, "tidak bisa dibatalkan dua kali");

    // Pulihkan snapshot setelah script diubah lagi.
    place.lock().unwrap().scripts[0].1 = "rusak".into();
    let preview = env.post_ok("/api/snapshot/restore", json!({ "project": project, "id": id, "preview": true })).await;
    assert_eq!(preview["update"], 1);
    assert_eq!(place.lock().unwrap().scripts[0].1, "rusak", "pratinjau tidak mengubah place");
    env.post_ok("/api/snapshot/restore", json!({ "project": project, "id": id })).await;
    assert_eq!(place.lock().unwrap().scripts[0].1, "print('lama') -- ✓");
    let history = env.get(&format!("/api/history?project={project}")).await;
    let kinds: Vec<String> = history["history"].as_array().unwrap().iter().filter_map(|e| e["kind"].as_str().map(String::from)).collect();
    for kind in ["snapshot", "undo", "restore"] {
        assert!(kinds.contains(&kind.to_string()), "{kind} di riwayat: {kinds:?}");
    }

    // Plugin dengan token salah tidak bisa membaca snapshot.
    let wrong = env.http.post(format!("{}/snapshots/get", env.base)).bearer_auth("salah").json(&json!({ "project": project, "id": id })).send().await.unwrap();
    assert_eq!(wrong.status(), 401);
    env.post_ok("/api/snapshot/delete", json!({ "project": project, "id": id })).await;
    let _ = std::fs::remove_dir_all(&env.root);
}
