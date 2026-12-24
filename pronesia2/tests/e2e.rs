//! Uji ujung ke ujung: server sungguhan di port acak, plugin penghubung tiruan, dan provider AI tiruan (SSE).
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
    let root = std::env::temp_dir().join(format!("pn2-e2e-{}", pronesia2::util::new_id()));
    let app = App::new(Store::open(root.join("data")).unwrap());
    let (port, _) = pronesia2::serve(app.clone(), 0).await.unwrap();
    let base = format!("http://127.0.0.1:{port}");
    let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
    // Buka jendela: kode sekali pakai → cookie.
    let open = http.get(app.launch_url()).send().await.unwrap();
    assert_eq!(open.status(), 303);
    let cookie = open.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap().to_string();
    Env { app, base, http, cookie, root }
}

impl Env {
    async fn get(&self, path: &str) -> Value {
        let r = self.http.get(format!("{}{}", self.base, path)).header("cookie", &self.cookie).send().await.unwrap();
        assert!(r.status().is_success(), "{path}: {}", r.status());
        r.json().await.unwrap()
    }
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
    async fn plugin(&self, path: &str, body: Value) -> Value {
        let r = self.http.post(format!("{}{}", self.base, path)).bearer_auth(&self.app.store.token).json(&body).send().await.unwrap();
        assert!(r.status().is_success(), "{path}: {}", r.status());
        r.json().await.unwrap()
    }
}

/// Plugin penghubung tiruan: connect lalu loop /sync, menjawab perintah seperti StudioTools.
fn fake_studio(env: &Env, project: &str, applied: Arc<Mutex<Vec<Value>>>) {
    let http = env.http.clone();
    let base = env.base.clone();
    let token = env.app.store.token.clone();
    let project = project.to_string();
    tokio::spawn(async move {
        let session = "studio-1";
        let post = |path: &str, body: Value| http.post(format!("{base}{path}")).bearer_auth(&token).json(&body).send();
        post("/connect", json!({ "project": project, "session": session, "label": "Kampung Nelayan" })).await.unwrap();
        loop {
            let Ok(r) = post("/sync", json!({ "project": project, "session": session, "wait": 2000 })).await else { break };
            let Ok(body) = r.json::<Value>().await else { break };
            for command in body["commands"].as_array().cloned().unwrap_or_default() {
                let data = match command["name"].as_str().unwrap() {
                    "project_tree" => json!({ "tree": [{ "name": "ServerScriptService", "children": [{ "name": "Main", "className": "Script" }] }] }),
                    "explorer_children" => {
                        json!({ "children": [{ "name": "Workspace", "className": "Workspace", "childCount": 3, "isScript": false, "path": ["Workspace"] }] })
                    }
                    "anim_nesia" => {
                        applied.lock().unwrap().push(json!({ "anim_nesia": command["args"].clone() }));
                        json!({ "loaded": true, "mode": "native-nesia", "windows": { "NesiaAnimator": true } })
                    }
                    "validate_custom_plugin" => {
                        let code = command["args"]["code"].as_str().unwrap_or("");
                        json!({ "valid": !code.contains("syntax error"), "error": if code.contains("syntax error") { json!("=CustomPlugin:1: bad") } else { Value::Null }, "executed": false })
                    }
                    "execute_luau" => {
                        applied.lock().unwrap().push(json!({ "execute_luau": command["args"]["code"].clone() }));
                        json!({ "output": "halo", "returned": 3 })
                    }
                    "hosted_plugin" => {
                        applied.lock().unwrap().push(json!({ "hosted_plugin": command["args"].clone() }));
                        if command["args"]["operation"] == "list" {
                            json!({ "plugins": [{ "id": "selection-tools", "name": "Selection Tools", "version": 1, "enabled": true, "running": false, "logs": [] }], "offline": true })
                        } else {
                            json!({ "ok": true })
                        }
                    }
                    "apply_change" => {
                        applied.lock().unwrap().push(command["args"].clone());
                        json!({ "applied": true })
                    }
                    _ => json!({}),
                };
                post("/results", json!({ "project": project, "session": session, "id": command["id"], "ok": true, "data": data })).await.unwrap();
            }
        }
    });
}

#[tokio::test]
async fn window_needs_launch_code_host_and_origin() {
    let env = start().await;
    let plain = env.http.get(format!("{}/api/state", env.base)).send().await.unwrap();
    assert_eq!(plain.status(), 401, "tanpa cookie ditolak");
    let reused = env.http.get(format!("{}/open?code=abc", env.base)).send().await.unwrap();
    assert_eq!(reused.status(), 403, "kode salah ditolak");
    let evil = env
        .http
        .post(format!("{}/api/doc/save", env.base))
        .header("cookie", &env.cookie)
        .header("origin", "http://evil.example")
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(evil.status(), 403, "origin lain ditolak");
    let rebind = env.http.get(format!("{}/api/state", env.base)).header("cookie", &env.cookie).header("host", "evil.example").send().await.unwrap();
    assert_eq!(rebind.status(), 403, "host lain ditolak");
    // Jendela tambahan untuk place lain: kode sekali pakai baru, lalu halaman langsung pada place itu.
    let extra = env.post_ok("/api/window/new", json!({ "project": "place_77" })).await;
    assert_eq!(extra["opened"], false, "tanpa jendela sendiri: halaman membuka alamatnya");
    let url = extra["url"].as_str().unwrap();
    assert!(url.contains("/open?code=") && url.ends_with("&project=place_77"), "{url}");
    let opened = env.http.get(url).send().await.unwrap();
    assert_eq!(opened.headers()["location"], "/?project=place_77");
    assert!(env.post("/api/window/new", json!({ "project": "../x" })).await.status().is_client_error());
    let odd = env.app.launch_url() + "&project=a%2Fb";
    assert_eq!(env.http.get(odd).send().await.unwrap().headers()["location"], "/", "kunci place tidak sah diabaikan");
    // Tab place: dua Studio tersambung, keduanya jadi tab dengan aktivitasnya; place jendela ini ikut walau tidak tersambung.
    env.app.hub.connect("place_a", "s1", "Game A").unwrap();
    env.app.hub.connect("place_b", "s2", "Game B").unwrap();
    let state = env.get("/api/state?project=place_77").await;
    let tabs = state["status"]["placeTabs"].as_array().unwrap();
    let names: Vec<&str> = tabs.iter().map(|t| t["project"].as_str().unwrap()).collect();
    assert_eq!(names, ["place_a", "place_b", "place_77"], "{tabs:?}");
    assert_eq!((tabs[0]["connected"].as_bool(), tabs[2]["connected"].as_bool()), (Some(true), Some(false)));
    assert_eq!((tabs[1]["aiRunning"].as_u64(), tabs[1]["pending"].as_u64(), tabs[1]["terminals"].as_u64()), (Some(0), Some(0), Some(0)));
    // Nama place dari Studio diingat: place yang tidak tersambung tetap tampil dengan namanya, dan nama baru
    // (place disimpan dengan nama lain) menggantikan yang lama.
    let token = env.app.store.token.clone();
    let connect = |label: &str, place_id: u64| {
        env.http
            .post(format!("{}/connect", env.base))
            .bearer_auth(&token)
            .json(&json!({ "project": "place_77", "session": "s77", "label": label, "placeId": place_id }))
            .send()
    };
    assert!(connect("Baseplate", 0).await.unwrap().status().is_success());
    assert!(connect("Obby Nesia", 4242).await.unwrap().status().is_success());
    env.app.hub.disconnect("place_77", "s77");
    let state = env.get("/api/state?project=place_77").await;
    assert_eq!(state["projectNames"]["place_77"], "Obby Nesia");
    let current = state["status"]["placeTabs"].as_array().unwrap().iter().find(|t| t["project"] == "place_77").cloned().unwrap();
    assert_eq!((current["name"].as_str(), current["placeId"].as_u64(), current["connected"].as_bool()), (Some("Obby Nesia"), Some(4242), Some(false)));
    // Studio kedua membuka place yang sama: aplikasi tahu, dan memberitahu di jendela.
    env.app.hub.connect("place_dup", "w1", "Kota").unwrap();
    assert!(env.app.hub.connect("place_dup", "w2", "Kota").is_err());
    assert_eq!(env.get("/api/state?project=place_dup").await["status"]["conflict"]["name"], "Kota");
    let page = env.http.get(format!("{}/", env.base)).header("cookie", &env.cookie).send().await.unwrap();
    assert_eq!(page.status(), 200);
    assert!(page.text().await.unwrap().contains("/assets/app.js"));
    let js = env.http.get(format!("{}/assets/app.js", env.base)).send().await.unwrap();
    assert_eq!(js.status(), 200);
    let health: Value = env.http.get(format!("{}/health", env.base)).send().await.unwrap().json().await.unwrap();
    assert_eq!(health["name"], "ProNesia CLI 2");
    let wrong = env.http.post(format!("{}/connect", env.base)).bearer_auth("00").json(&json!({ "project": "p" })).send().await.unwrap();
    assert_eq!(wrong.status(), 401, "plugin dengan token salah ditolak");
    let _ = std::fs::remove_dir_all(&env.root);
}

#[tokio::test]
async fn animator_editor_from_window_and_tool() {
    let env = start().await;
    let project = "place-anim";
    let sent = Arc::new(Mutex::new(Vec::new()));
    fake_studio(&env, project, sent.clone());
    for _ in 0..50 {
        if env.app.hub.is_connected(project) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Jendela: hanya buka atau baca status, dengan nama jendela yang dikenal.
    let opened = env
        .post_ok(
            "/api/studio/command",
            json!({ "project": project, "name": "anim_nesia", "args": { "operation": "open", "data": { "window": "Welder" }, "extra": 1 } }),
        )
        .await;
    assert_eq!(opened["mode"], "native-nesia");
    assert_eq!(sent.lock().unwrap()[0]["anim_nesia"], json!({ "operation": "open", "data": { "window": "Welder" } }));
    for args in [json!({ "operation": "action", "action": "Save" }), json!({ "operation": "open", "data": { "window": "Explorer" } })] {
        let blocked = env.post("/api/studio/command", json!({ "project": project, "name": "anim_nesia", "args": args })).await;
        assert_eq!(blocked.status(), 400, "jendela tidak menjalankan aksi editor: {args}");
    }
    let settings = env.get("/api/settings").await;
    assert!(settings["animatorInstalled"].is_boolean());

    // Tool AI: mengubah editor, jadi perlu persetujuan dan diblokir di mode plan; data JSON teks diurai.
    let def = pronesia2::tools::definitions().into_iter().find(|d| d["name"] == "anim_nesia").expect("anim_nesia");
    assert!(!pronesia2::agents::read_only(&def));
    assert!(pronesia2::tools::NEEDS_APPROVAL.contains(&"anim_nesia"));
    let plan = pronesia2::tools::ToolCtx { app: env.app.clone(), project: project.into(), mode: "plan".into(), chat: None };
    assert!(plan.execute("anim_nesia", &json!({ "operation": "status" })).await.is_err());
    let ctx = pronesia2::tools::ToolCtx { app: env.app.clone(), project: project.into(), mode: "review".into(), chat: None };
    let missing = ctx.execute("anim_nesia", &json!({ "operation": "action" })).await.unwrap_err();
    assert!(missing.message.contains("Native action required"));
    assert!(ctx.execute("anim_nesia", &json!({ "operation": "fly" })).await.is_err());
    ctx.execute("anim_nesia", &json!({ "operation": "action", "action": "AddKeyframe", "data": "{\"frame\":12}" })).await.unwrap();
    assert_eq!(sent.lock().unwrap()[1]["anim_nesia"], json!({ "operation": "action", "action": "AddKeyframe", "data": { "frame": 12 } }));
    let _ = std::fs::remove_dir_all(&env.root);
}

#[tokio::test]
async fn build_kit_is_preloaded_for_run_luau_and_inspect_build() {
    let env = start().await;
    let project = "place-build";
    let sent = Arc::new(Mutex::new(Vec::new()));
    fake_studio(&env, project, sent.clone());
    for _ in 0..50 {
        if env.app.hub.is_connected(project) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let ctx = pronesia2::tools::ToolCtx { app: env.app.clone(), project: project.into(), mode: "direct".into(), chat: None };
    let codes = || sent.lock().unwrap().iter().filter_map(|v| v["execute_luau"].as_str().map(String::from)).collect::<Vec<_>>();
    // Kode yang memakai Build. mendapat Build kit di depannya; kode lain dikirim apa adanya (sama dengan v1).
    ctx.execute("run_luau", &json!({ "code": "local m = Build.model(\"Kursi\") return Build.finish(m)" })).await.unwrap();
    ctx.execute("run_luau", &json!({ "code": "print(1)" })).await.unwrap();
    let sent_codes = codes();
    assert_eq!(sent_codes[0], format!("{} local m = Build.model(\"Kursi\") return Build.finish(m)", pronesia2::buildkit::kit()));
    assert_eq!(sent_codes[1], "print(1)");
    // inspect_build hanya membaca: laporan dari Build.report, hasilnya nilai yang dikembalikan.
    let report = ctx.execute("inspect_build", &json!({ "path": ["Workspace", "Kursi"] })).await.unwrap();
    assert_eq!(report, json!(3));
    assert!(codes()[2].ends_with("return Build.report(target)") && codes()[2].contains("\"Kursi\""));
    assert!(!pronesia2::tools::CHANGING.contains(&"inspect_build"));
    let _ = std::fs::remove_dir_all(&env.root);
}

#[tokio::test]
async fn custom_commands_and_hosted_plugins() {
    let env = start().await;
    let project = "place-plug";
    let sent = Arc::new(Mutex::new(Vec::new()));
    fake_studio(&env, project, sent.clone());
    for _ in 0..50 {
        if env.app.hub.is_connected(project) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Perintah kustom: disimpan di custom-plugins.json (format v1), versi dijaga, dicek lalu dijalankan.
    let saved = env.post_ok("/api/plugins/custom/save", json!({ "project": project, "name": " Rapikan ", "code": "print('hai')" })).await;
    assert_eq!((saved["name"].as_str(), saved["version"].as_i64(), saved["enabled"].as_bool()), (Some("Rapikan"), Some(1), Some(true)));
    let id = saved["id"].as_str().unwrap().to_string();
    let stale =
        env.post("/api/plugins/custom/save", json!({ "project": project, "id": id, "name": "Rapikan", "code": "print(2)", "expectedVersion": 0 })).await;
    assert_eq!(stale.status(), 400, "versi lama ditolak");
    env.post_ok("/api/plugins/custom/save", json!({ "project": project, "id": id, "name": "Rapikan", "code": "print(2)", "expectedVersion": 1 })).await;
    let file = env.app.store.project_dir(project).unwrap().join("custom-plugins.json");
    let stored: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(stored[0]["version"], 2);
    let ran = env.post_ok("/api/plugins/custom/run", json!({ "project": project, "id": id })).await;
    assert_eq!(ran["output"], "halo");
    let code = sent.lock().unwrap().iter().find_map(|v| v["execute_luau"].as_str().map(String::from)).unwrap();
    assert!(code.starts_with("-- SDK v1") && code.contains("\nprint(2)\nend\n"), "SDK v1 membungkus perintah");
    let listed = env.get(&format!("/api/plugins/custom?project={project}")).await;
    assert_eq!(listed["plugins"][0]["lastRun"]["status"], "completed");
    assert_eq!(listed["plugins"][0]["lastRun"]["returned"], "3");
    assert_eq!(listed["plugins"][0]["validation"]["valid"], true);
    env.post_ok("/api/plugins/custom/toggle", json!({ "project": project, "id": id, "enabled": false })).await;
    assert_eq!(env.post("/api/plugins/custom/run", json!({ "project": project, "id": id })).await.status(), 400, "nonaktif tidak jalan");

    // Lewat tool AI: run perlu persetujuan, save tercatat, kode yang gagal dikompilasi tidak dijalankan.
    assert!(pronesia2::tools::NEEDS_APPROVAL.contains(&"run_custom_plugin") && pronesia2::tools::NEEDS_APPROVAL.contains(&"manage_hosted_plugin"));
    let ctx = pronesia2::tools::ToolCtx { app: env.app.clone(), project: project.into(), mode: "review".into(), chat: None };
    let broken = ctx.execute("save_custom_plugin", &json!({ "name": "Rusak", "code": "syntax error" })).await.unwrap();
    let before = sent.lock().unwrap().len();
    let err = ctx.execute("run_custom_plugin", &json!({ "id": broken["id"] })).await.unwrap_err();
    assert!(err.message.contains("bad"), "{}", err.message);
    assert!(sent.lock().unwrap()[before..].iter().all(|v| v.get("execute_luau").is_none()), "tidak dieksekusi");
    let checked = ctx.execute("check_custom_plugin", &json!({ "id": broken["id"] })).await.unwrap();
    assert_eq!((checked["valid"].as_bool(), checked["executed"].as_bool()), (Some(false), Some(false)));
    let plan = pronesia2::tools::ToolCtx { app: env.app.clone(), project: project.into(), mode: "plan".into(), chat: None };
    assert!(plan.execute("save_custom_plugin", &json!({ "name": "x", "code": "y" })).await.is_err());
    assert!(plan.execute("list_custom_plugins", &json!({})).await.is_ok());
    let reference = ctx.execute("custom_plugin_reference", &json!({})).await.unwrap();
    assert!(reference.as_str().unwrap().contains("nesia-plugin-v1"));

    // Pustaka hosted: perintah hosted_plugin ke Studio, paket JSON teks diurai.
    let list = env.post_ok("/api/plugins/hosted", json!({ "project": project, "operation": "list" })).await;
    assert_eq!(list["plugins"][0]["id"], "selection-tools");
    let example = env.get("/api/plugins/hosted/example").await;
    env.post_ok("/api/plugins/hosted", json!({ "project": project, "operation": "install", "package": example })).await;
    ctx.execute("manage_hosted_plugin", &json!({ "operation": "install", "package": example.to_string(), "expectedVersion": 1 })).await.unwrap();
    ctx.execute("manage_hosted_plugin", &json!({ "operation": "open", "id": "selection-tools" })).await.unwrap();
    assert!(ctx.execute("manage_hosted_plugin", &json!({ "operation": "list" })).await.is_err());
    let hosted: Vec<Value> = sent.lock().unwrap().iter().filter_map(|v| v.get("hosted_plugin").cloned()).collect();
    assert_eq!(hosted[1]["package"]["id"], "selection-tools");
    assert!(hosted[1].get("expectedVersion").is_none());
    assert_eq!(hosted[2]["expectedVersion"], 1);
    assert_eq!(hosted[3], json!({ "operation": "open", "id": "selection-tools" }));
    let bad = env.post("/api/plugins/hosted", json!({ "project": project, "operation": "execute" })).await;
    assert_eq!(bad.status(), 400);
    env.post_ok("/api/plugins/custom/remove", json!({ "project": project, "id": id })).await;
    let _ = std::fs::remove_dir_all(&env.root);
}

#[tokio::test]
async fn studio_explorer_docs_and_proposal_apply() {
    let env = start().await;
    let project = "place-123";
    let applied = Arc::new(Mutex::new(Vec::new()));
    fake_studio(&env, project, applied.clone());
    for _ in 0..50 {
        if env.app.hub.is_connected(project) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let state = env.get(&format!("/api/state?project={project}")).await;
    assert_eq!(state["status"]["connected"], true);
    assert_eq!(state["places"][0]["name"], "Kampung Nelayan");
    assert_eq!(state["status"]["pluginOutdated"], true, "plugin tanpa sidik dianggap versi lama, tetap tersambung");
    // Plugin terbaru mengirim sidiknya saat menyambung ulang dengan sesi yang sama.
    let reconnect = env
        .http
        .post(format!("{}/connect", env.base))
        .bearer_auth(&env.app.store.token)
        .json(&json!({ "project": project, "session": "studio-1", "label": "Kampung Nelayan", "connector": pronesia2::install::connector_build() }))
        .send()
        .await
        .unwrap();
    assert!(reconnect.status().is_success());
    let state = env.get(&format!("/api/state?project={project}")).await;
    assert_eq!(state["status"]["pluginOutdated"], false);
    assert_eq!(state["places"][0]["connector"], pronesia2::install::connector_build());

    let tree = env.post_ok("/api/studio/command", json!({ "project": project, "name": "explorer_children", "args": { "path": [] } })).await;
    assert_eq!(tree["children"][0]["name"], "Workspace");
    let blocked = env.post("/api/studio/command", json!({ "project": project, "name": "execute_luau", "args": { "code": "print(1)" } })).await;
    assert_eq!(blocked.status(), 400, "jendela tidak boleh menjalankan Luau langsung");

    env.post_ok("/api/doc/save", json!({ "project": project, "name": "catatan.md", "content": "# Catatan\n" })).await;
    let docs = env.get(&format!("/api/docs?project={project}")).await;
    assert!(docs["docs"].as_array().unwrap().iter().any(|d| d["name"] == "catatan.md"));

    // Usulan dari AI/CLI → tab Perubahan → Terapkan → perintah apply_change ke Studio.
    let ctx = pronesia2::tools::ToolCtx { app: env.app.clone(), project: project.into(), mode: "review".into(), chat: None };
    let proposed = ctx
        .execute("propose_change", &json!({ "kind": "create_instance", "parent": ["ServerScriptService"], "name": "Hujan", "className": "Script", "source": "print('hujan')", "reason": "Tambah efek hujan" }))
        .await
        .unwrap();
    let id = proposed["id"].as_str().unwrap().to_string();
    assert!(proposed.get("warnings").is_none(), "kode bersih tanpa peringatan: {proposed}");
    let list = env.get(&format!("/api/changes?project={project}")).await;
    assert_eq!(list["proposals"][0]["status"], "pending");
    env.post_ok("/api/changes/decide", json!({ "project": project, "id": id, "decision": "apply" })).await;
    let mut status = Value::Null;
    for _ in 0..60 {
        status = env.get(&format!("/api/changes?project={project}")).await["proposals"][0]["status"].clone();
        if status == "applied" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(status, "applied");
    // Kode yang tidak bisa dikompilasi tidak diusulkan; kesalahan Roblox yang umum menjadi peringatan.
    let broken = ctx
        .execute("propose_change", &json!({ "kind": "create_instance", "parent": ["ServerScriptService"], "name": "Rusak", "className": "Script", "source": "syntax error here", "reason": "r" }))
        .await
        .unwrap_err();
    assert!(broken.message.contains("does not compile") && broken.message.contains("Script:1: bad"), "{}", broken.message);
    let warned = ctx
        .execute("propose_change", &json!({ "kind": "create_instance", "parent": ["ServerScriptService"], "name": "Lama", "className": "LocalScript", "source": "wait(1)", "reason": "r" }))
        .await
        .unwrap();
    let warnings = warned["warnings"].to_string();
    assert!(warnings.contains("`wait` is deprecated") && warnings.contains("does not run in ServerScriptService"), "{warnings}");
    env.post_ok("/api/changes/decide", json!({ "project": project, "id": warned["id"], "decision": "reject" })).await;
    let checked = ctx.execute("check_luau", &json!({ "code": "spawn(f)" })).await.unwrap();
    assert_eq!(checked["compiles"], true);
    assert!(checked["warnings"][0].as_str().unwrap().contains("`spawn` is deprecated"));
    assert_eq!(ctx.execute("check_luau", &json!({ "code": "syntax error" })).await.unwrap()["compiles"], false);
    assert_eq!(applied.lock().unwrap()[0]["name"], "Hujan");
    env.plugin("/logs/push", json!({ "project": project, "session": "studio-1", "entries": [{ "message": "Halo dari Studio", "type": "MessageOutput" }] }))
        .await;
    let logs = env.get(&format!("/api/logs?project={project}")).await;
    assert!(logs["entries"].to_string().contains("Halo dari Studio"));
    // Galat yang menyebut script diberi lokasi mode edit (bisa diklik di tab Output) dan masuk ringkasan.
    env.plugin("/logs/push", json!({ "project": project, "session": "studio-1", "entries": [{ "message": "Players.Ana.PlayerScripts.UI:7: attempt to call a nil value", "type": "MessageError", "source": "client" }] }))
        .await;
    let logs = env.get(&format!("/api/logs?project={project}")).await;
    let error = logs["entries"].as_array().unwrap().iter().find(|e| e["type"] == "MessageError").unwrap().clone();
    assert_eq!(error["location"], json!({ "script": ["StarterPlayer", "StarterPlayerScripts", "UI"], "line": 7 }));
    let plain = logs["entries"].as_array().unwrap().iter().find(|e| e["message"] == "Halo dari Studio").unwrap().clone();
    assert!(plain.get("location").is_none(), "biasa tanpa lokasi: {plain}");
    let problems = env.get(&format!("/api/logs/problems?project={project}")).await;
    assert_eq!(problems["errors"], 1);
    let history = env.get(&format!("/api/history?project={project}")).await;
    assert!(history["history"].as_array().unwrap().iter().any(|e| e["kind"] == "change" && e["status"] == "applied"));
    let _ = std::fs::remove_dir_all(&env.root);
}

/// Provider tiruan berformat OpenAI: giliran pertama memanggil project_tree, giliran kedua menjawab teks.
async fn fake_provider(requests: Arc<Mutex<Vec<Value>>>) -> String {
    use axum::{routing::post, Json, Router};
    let app = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(body): Json<Value>| {
            let requests = requests.clone();
            async move {
                let turn = {
                    let mut r = requests.lock().unwrap();
                    r.push(body);
                    r.len()
                };
                let chunks: Vec<Value> = if turn == 1 {
                    vec![
                        json!({ "choices": [{ "delta": { "content": "Saya cek dulu. " } }] }),
                        json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "call_1", "function": { "name": "project_tree", "arguments": "{\"dep" } }] } }] }),
                        json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "function": { "arguments": "th\":2}" } }] }, "finish_reason": "tool_calls" }] }),
                    ]
                } else {
                    vec![json!({ "choices": [{ "delta": { "content": "Ada script Main di ServerScriptService." }, "finish_reason": "stop" }] })]
                };
                let mut text = String::new();
                for chunk in chunks {
                    text.push_str(&format!("data: {chunk}\n\n"));
                }
                text.push_str("data: [DONE]\n\n");
                ([("content-type", "text/event-stream")], text)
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

#[tokio::test]
async fn ai_chat_runs_tools_through_studio() {
    let env = start().await;
    let project = "place-ai";
    fake_studio(&env, project, Arc::new(Mutex::new(Vec::new())));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let url = fake_provider(requests.clone()).await;
    env.post_ok("/api/ai/provider", json!({ "id": "custom", "baseUrl": url })).await;
    let config = env.get("/api/ai/config").await;
    assert!(config["providers"].as_array().unwrap().iter().all(|p| p.get("apiKey").is_none()), "kunci API tidak pernah dikirim ke jendela");

    let chat = env.post_ok("/api/ai/chats", json!({ "project": project })).await;
    let chat_id = chat["id"].as_str().unwrap().to_string();
    for _ in 0..50 {
        if env.app.hub.is_connected(project) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let sent = env
        .post_ok(
            "/api/ai/send",
            json!({ "project": project, "chat": chat_id, "text": "Apa isi ServerScriptService?", "provider": "custom", "model": "tiruan", "mode": "review" }),
        )
        .await;
    let run = sent["run"].as_str().unwrap().to_string();
    let mut events = Value::Null;
    for _ in 0..100 {
        events = env.get(&format!("/api/ai/events?run={run}&after=0")).await;
        if events["status"] != "running" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(events["status"], "done", "{events}");
    let kinds: Vec<&str> = events["events"].as_array().unwrap().iter().map(|e| e["kind"].as_str().unwrap()).collect();
    assert!(kinds.contains(&"tool") && kinds.contains(&"text") && kinds.last() == Some(&"done"), "{kinds:?}");

    let requests = requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    let second = requests[1]["messages"].as_array().unwrap();
    let tool_reply = second.iter().find(|m| m["role"] == "tool").expect("hasil tool dikirim balik ke model");
    assert_eq!(tool_reply["tool_call_id"], "call_1");
    assert!(tool_reply["content"].as_str().unwrap().contains("Main"));

    let saved = env.get(&format!("/api/ai/chat?project={project}&id={chat_id}")).await;
    let roles: Vec<&str> = saved["messages"].as_array().unwrap().iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["user", "assistant", "tool", "assistant"]);
    assert_eq!(saved["title"], "Apa isi ServerScriptService?");
    let _ = std::fs::remove_dir_all(&env.root);
}

#[tokio::test]
async fn terminal_runs_and_mcp_bridge_answers() {
    if cfg!(windows) {
        return;
    }
    let env = start().await;
    let project = "place-term";
    let started = env.post_ok("/api/terminal/start", json!({ "project": project, "shell": "sh", "cols": 80, "rows": 20 })).await;
    let id = started["id"].as_str().unwrap().to_string();
    env.post_ok("/api/terminal/input", json!({ "id": id, "data": "echo pn2-$((40+2))\r" })).await;
    let mut seen = false;
    for _ in 0..60 {
        let screen = env.get(&format!("/api/terminal/screen?id={id}")).await;
        if screen["lines"].to_string().contains("pn2-42") {
            seen = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(seen, "output shell tampil di layar");

    // CLI di terminal memakai token sesi terminal untuk /rpc (lewat `pronesia2 mcp`).
    let terminal = env.app.terminals.get(&id).unwrap();
    let http = reqwest::Client::new();
    let init = pronesia2::mcp::handle(
        &http,
        &env.base,
        &terminal.run_token,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }),
    )
    .await
    .unwrap();
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    let tools = pronesia2::mcp::handle(&http, &env.base, &terminal.run_token, json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).await.unwrap();
    assert!(tools["result"]["tools"].as_array().unwrap().iter().any(|t| t["name"] == "propose_change"));
    let call = pronesia2::mcp::handle(
        &http,
        &env.base,
        &terminal.run_token,
        json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "list_docs", "arguments": {} } }),
    )
    .await
    .unwrap();
    assert!(call["result"]["content"][0]["text"].as_str().unwrap().contains("document.md"));
    let denied = pronesia2::mcp::handle(&http, &env.base, "wrong-token", json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/list" })).await.unwrap();
    assert!(denied["error"].is_object());
    let notification = pronesia2::mcp::handle(&http, &env.base, &terminal.run_token, json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await;
    assert!(notification.is_none());
    env.post_ok("/api/terminal/close", json!({ "id": id })).await;
    let _ = std::fs::remove_dir_all(&env.root);
}

#[tokio::test]
async fn screenshots_are_served_to_the_window_only() {
    use base64::Engine;
    let env = start().await;
    let image = pronesia2::studio_mcp::Image { mime: "image/png".into(), data: base64::engine::general_purpose::STANDARD.encode(b"\x89PNG test") };
    let id = pronesia2::screens::save(&env.app.store, "place_9", &image).unwrap();
    let url = format!("{}/api/screen?project=place_9&id={id}", env.base);
    let r = env.http.get(&url).header("cookie", &env.cookie).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["content-type"], "image/png");
    assert_eq!(&r.bytes().await.unwrap()[..], b"\x89PNG test");
    // Tanpa cookie jendela: ditolak.
    assert!(!env.http.get(&url).send().await.unwrap().status().is_success());
    let bad = env.http.get(format!("{}/api/screen?project=place_9&id=..%2Fstate.json", env.base)).header("cookie", &env.cookie).send().await.unwrap();
    assert!(!bad.status().is_success());
    let _ = std::fs::remove_dir_all(&env.root);
}

#[tokio::test]
async fn github_skills_from_the_window() {
    let env = start().await;
    let project = "place-skill";
    let sha = "89abcdef0123456789abcdef0123456789abcdef";
    *env.app.skill_github.fake.lock().unwrap() = Some(Arc::new(move |url: &str| match url {
        "https://api.github.com/repos/acme/skills/commits/HEAD" => Ok((200, format!("{{\"sha\":\"{sha}\"}}"))),
        u if u == format!("https://raw.githubusercontent.com/acme/skills/{sha}/SKILL.md") => {
            Ok((200, "---\nname: Inventory\ndescription: Use for inventories\n---\nBody".into()))
        }
        _ => Ok((404, String::new())),
    }));
    let bad = env.post("/api/skill/preview", json!({ "project": project, "source": "https://example.com/acme/skills" })).await;
    assert_eq!(bad.status().as_u16(), 400);
    let preview = env.post_ok("/api/skill/preview", json!({ "project": project, "source": "https://github.com/acme/skills" })).await;
    assert_eq!(preview["name"], "Inventory");
    let entry = env.post_ok("/api/skill/install", json!({ "project": project, "previewId": preview["id"] })).await;
    assert_eq!(entry["enabled"], false);
    let list = env.get(&format!("/api/skills?project={project}")).await;
    assert!(list["skills"].as_array().unwrap().iter().any(|s| s["id"] == entry["id"] && s["commit"] == sha));
    let again = env.post("/api/skill/install", json!({ "project": project, "previewId": preview["id"] })).await;
    assert_eq!(again.status().as_u16(), 400, "pratinjau sekali pakai");
}

#[tokio::test]
async fn ai_rules_from_the_window() {
    let env = start().await;
    let project = "place-rules";
    let rojo = env.root.join("rojo-game");
    std::fs::create_dir_all(&rojo).unwrap();
    std::fs::write(rojo.join("AGENTS.md"), "Kode di src/server.").unwrap();
    let saved = env.post_ok("/api/rules", json!({ "project": project, "global": "Jawab singkat.", "rojoFolder": rojo.to_string_lossy() })).await;
    assert_eq!(saved["global"], "Jawab singkat.");
    assert_eq!(saved["agents"]["file"], "AGENTS.md");
    let view = env.get(&format!("/api/rules?project={project}")).await;
    assert_eq!(view["rojoFolder"], rojo.to_string_lossy().as_ref());
    let bad = env.post("/api/rules", json!({ "project": project, "rojoFolder": "bukan/path/penuh" })).await;
    assert_eq!(bad.status().as_u16(), 400);
    let lines = pronesia2::memory::rules(&env.app.store, project);
    assert!(lines.iter().any(|l| l.contains("Jawab singkat.")) && lines.iter().any(|l| l.contains("Kode di src/server.")));
    let cleared = env.post_ok("/api/rules", json!({ "project": project, "global": "", "rojoFolder": "" })).await;
    assert!(cleared["agents"].is_null() && cleared["global"] == "");
}

#[tokio::test]
async fn files_dropped_on_the_terminal_are_saved_for_the_cli() {
    let env = start().await;
    use base64::Engine;
    let png = base64::engine::general_purpose::STANDARD.encode(b"\x89PNG\r\n\x1a\nfake image bytes");
    env.post_ok("/api/ai/attach/chunk", json!({ "project": "place_5", "upload": "up-terminal-1", "index": 0, "data": png })).await;
    let r = env
        .post_ok("/api/terminal/drop", json!({ "project": "place_5", "upload": "up-terminal-1", "total": 1, "name": "C:\\Users\\me\\Desktop\\layar 1.png" }))
        .await;
    let path = std::path::PathBuf::from(r["path"].as_str().unwrap());
    assert!(path.ends_with("terminal/dropped/layar 1.png") || path.ends_with("terminal\\dropped\\layar 1.png"), "{path:?}");
    assert!(std::fs::read(&path).unwrap().starts_with(b"\x89PNG"));
    // Nama yang sama tidak menimpa berkas sebelumnya.
    env.post_ok("/api/ai/attach/chunk", json!({ "project": "place_5", "upload": "up-terminal-2", "index": 0, "data": png })).await;
    let again = env.post_ok("/api/terminal/drop", json!({ "project": "place_5", "upload": "up-terminal-2", "total": 1, "name": "layar 1.png" })).await;
    assert_ne!(again["path"], r["path"]);
    // Unggahan place lain tidak bisa dipakai.
    env.post_ok("/api/ai/attach/chunk", json!({ "project": "place_5", "upload": "up-terminal-3", "index": 0, "data": png })).await;
    assert!(env
        .post("/api/terminal/drop", json!({ "project": "place_6", "upload": "up-terminal-3", "total": 1, "name": "x.png" }))
        .await
        .status()
        .is_client_error());
    let _ = std::fs::remove_dir_all(&env.root);
}
