//! Server HTTP lokal (127.0.0.1 dan ::1). Tiga pintu:
//! 1. Rute plugin penghubung (/connect, /sync, /results, /disconnect, /logs/push) dengan token koneksi.
//! 2. /rpc (MCP) dan /cli/* (kabar untuk bot Telegram) untuk CLI luar, dengan token sesi terminal.
//! 3. /api/* untuk jendela UI, dengan cookie dari kode sekali pakai, cek Host dan Origin.
use crate::ai::{self, SendOptions};
use crate::app::App;
use crate::flow;
use crate::providers;
use crate::skills;
use crate::tools::{self, ToolCtx};
use crate::util::*;
use axum::body::Body;
use axum::extract::{Path as UrlPath, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json as AxJson, Router};
use include_dir::{include_dir, Dir};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

static UI: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/ui");
type Q = Query<HashMap<String, String>>;
type S = State<Arc<App>>;

fn bearer(headers: &HeaderMap) -> String {
    headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).unwrap_or("").to_string()
}

fn connector_auth(app: &App, headers: &HeaderMap) -> R<()> {
    if token_eq(&bearer(headers), &app.store.token) {
        Ok(())
    } else {
        Err(ApiError::unauthorized("Invalid connection token. Reinstall the connector plugin with \"pronesia2 install\"."))
    }
}

fn q<'a>(query: &'a HashMap<String, String>, key: &str) -> R<&'a str> {
    query.get(key).map(|s| s.as_str()).ok_or_else(|| ApiError::bad(format!("{key} required")))
}

fn project_of(value: &Value) -> R<String> {
    safe_id(value["project"].as_str().unwrap_or(""))
}

pub fn router(app: Arc<App>) -> Router {
    let api = Router::new()
        .route("/api/state", get(api_state))
        .route("/api/sync", get(api_sync))
        .route("/api/terminal/start", post(term_start))
        .route("/api/terminal/list", get(term_list))
        .route("/api/terminal/screen", get(term_screen))
        .route("/api/terminal/text", get(term_text))
        .route("/api/terminal/input", post(term_input))
        .route("/api/terminal/resize", post(term_resize))
        .route("/api/terminal/close", post(term_close))
        .route("/api/terminal/history", get(term_history))
        .route("/api/terminal/drop", post(term_drop))
        .route("/api/terminal/lock", post(term_lock))
        .route("/api/terminal/resume", post(term_resume))
        .route("/api/ai/config", get(ai_config))
        .route("/api/ai/provider", post(ai_provider))
        .route("/api/ai/models", post(ai_models))
        .route("/api/ai/chats", get(ai_chats).post(ai_new_chat))
        .route("/api/ai/chat", get(ai_chat))
        .route("/api/ai/chat/delete", post(ai_delete_chat))
        .route("/api/ai/chat/rename", post(ai_rename_chat))
        .route("/api/ai/send", post(ai_send))
        .route("/api/ai/attach/chunk", post(ai_attach_chunk))
        .route("/api/ai/attach/commit", post(ai_attach_commit))
        .route("/api/ai/attachment", get(ai_attachment))
        .route("/api/ai/events", get(ai_events))
        .route("/api/ai/stop", post(ai_stop))
        .route("/api/ai/compact", post(ai_compact))
        .route("/api/ai/queue/remove", post(ai_queue_remove))
        .route("/api/ai/chat/branch", post(ai_branch))
        .route("/api/ai/chat/export", post(ai_export))
        .route("/api/ai/chat/stats", get(ai_stats))
        .route("/api/ai/search", get(ai_search))
        .route("/api/ai/settings", post(ai_settings))
        .route("/api/ai/context-window", post(ai_context_window))
        .route("/api/ai/approve", post(ai_approve))
        .route("/api/changes", get(changes_list))
        .route("/api/changes/decide", post(changes_decide))
        .route("/api/history", get(history))
        .route("/api/flow/boards", get(flow_boards))
        .route("/api/flow/get", post(flow_api))
        .route("/api/flow/save", post(flow_api))
        .route("/api/flow/layout", post(flow_api))
        .route("/api/flow/create", post(flow_api))
        .route("/api/flow/rename", post(flow_api))
        .route("/api/flow/delete", post(flow_api))
        .route("/api/flow/export", post(flow_api))
        .route("/api/flow/export-file", post(flow_api))
        .route("/api/flow/import", post(flow_api))
        .route("/api/snapshots", get(snapshots_list))
        .route("/api/snapshot/save", post(snapshot_save))
        .route("/api/snapshot/restore", post(snapshot_restore))
        .route("/api/snapshot/delete", post(snapshot_delete))
        .route("/api/snapshot/rename", post(snapshot_rename))
        .route("/api/ai/undo", post(ai_undo))
        .route("/api/docs", get(docs_list))
        .route("/api/doc", get(doc_read))
        .route("/api/doc/save", post(doc_save))
        .route("/api/doc/delete", post(doc_delete))
        .route("/api/doc/pin", post(doc_pin))
        .route("/api/studio/command", post(studio_command))
        .route("/api/logs", get(logs_list))
        .route("/api/screen", get(screen_get))
        .route("/api/logs/clear", post(logs_clear))
        .route("/api/logs/problems", get(logs_problems))
        .route("/api/audit", post(audit_run))
        .route("/api/window/new", post(window_new))
        .route("/api/scenarios", get(scenarios_list))
        .route("/api/scenarios/run", post(scenarios_run))
        .route("/api/scenarios/delete", post(scenarios_delete))
        .route("/api/luau-lsp/install", post(luau_lsp_install))
        .route("/api/luau-lsp/remove", post(luau_lsp_remove))
        .route("/api/luau-lsp/enable", post(luau_lsp_enable))
        .route("/api/skills", get(skills_list))
        .route("/api/skill", get(skill_read))
        .route("/api/skill/source", get(skill_source))
        .route("/api/skill/save", post(skill_save))
        .route("/api/skill/toggle", post(skill_toggle))
        .route("/api/skill/remove", post(skill_remove))
        .route("/api/skill/preview", post(skill_preview))
        .route("/api/skill/install", post(skill_install))
        .route("/api/agents", get(agents_list))
        .route("/api/agent", get(agent_read))
        .route("/api/agent/save", post(agent_save))
        .route("/api/agent/toggle", post(agent_toggle))
        .route("/api/agent/remove", post(agent_remove))
        .route("/api/hooks", get(hooks_list))
        .route("/api/hooks/save", post(hooks_save))
        .route("/api/hooks/test", post(hooks_test))
        .route("/api/settings", get(settings_get).post(settings_save))
        .route("/api/rules", get(rules_get).post(rules_save))
        .route("/api/plugin/install", post(plugin_install))
        .route("/api/plugin/animator", post(animator_install))
        .route("/api/plugins/custom", get(custom_list))
        .route("/api/plugins/custom/save", post(custom_save))
        .route("/api/plugins/custom/toggle", post(custom_toggle))
        .route("/api/plugins/custom/remove", post(custom_remove))
        .route("/api/plugins/custom/check", post(custom_check))
        .route("/api/plugins/custom/run", post(custom_run))
        .route("/api/plugins/hosted", post(hosted_command))
        .route("/api/plugins/hosted/example", get(hosted_example))
        .route("/api/plugin/animator/remove", post(animator_remove))
        .route("/api/quit", post(api_quit))
        .merge(crate::telegram::ui_routes())
        .route_layer(middleware::from_fn_with_state(app.clone(), ui_guard));

    Router::new()
        .route("/health", get(health))
        .route("/connect", post(connect))
        .route("/sync", post(sync))
        .route("/results", post(results))
        .route("/disconnect", post(disconnect))
        .route("/logs/push", post(logs_push))
        .route("/snapshots/chunk", post(plugin_snapshots))
        .route("/snapshots/commit", post(plugin_snapshots))
        .route("/snapshots/get", post(plugin_snapshots))
        .route("/ai/undo/chunk", post(plugin_snapshots))
        .route("/ai/undo/commit", post(plugin_snapshots))
        .route("/ai/undo/get", post(plugin_snapshots))
        .route("/screens/pixels", post(screens_pixels))
        .route("/places", post(cli_places))
        .route("/ai/ask", post(cli_ask))
        .route("/ai/ask/poll", post(cli_ask_poll))
        .route("/ai/ask/cancel", post(cli_ask_cancel))
        .route("/launch", post(launch))
        .route("/window/focus", post(window_focus))
        .route("/quit", post(quit))
        .route("/rpc", post(rpc))
        .route("/cli/:name", post(cli_event))
        .merge(crate::telegram::cli_routes())
        .route("/open", get(open))
        .route("/", get(index))
        .route("/assets/:file", get(asset))
        .merge(api)
        .layer(axum::extract::DefaultBodyLimit::max(8 * 1024 * 1024))
        .with_state(app)
}

fn host_ok(app: &App, headers: &HeaderMap) -> bool {
    let port = app.port();
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    [format!("127.0.0.1:{port}"), format!("localhost:{port}"), format!("[::1]:{port}")].iter().any(|h| h == host)
}

fn origin_ok(app: &App, headers: &HeaderMap) -> bool {
    match headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        None => true,
        Some(origin) => {
            let port = app.port();
            [format!("http://127.0.0.1:{port}"), format!("http://localhost:{port}"), format!("http://[::1]:{port}")].iter().any(|o| o == origin)
        }
    }
}

fn cookie_ok(app: &App, headers: &HeaderMap) -> bool {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|part| part.trim().strip_prefix("pn2_ui="))
        .any(|value| token_eq(value, &app.ui_token))
}

/// Penjaga /api: Host lokal (cegah DNS rebinding), Origin sendiri, cookie jendela UI.
async fn ui_guard(State(app): S, request: Request, next: Next) -> Response {
    let headers = request.headers();
    if !host_ok(&app, headers) {
        return ApiError::new(StatusCode::FORBIDDEN, "Wrong host").into_response();
    }
    if request.method() != Method::GET && !origin_ok(&app, headers) {
        return ApiError::new(StatusCode::FORBIDDEN, "Wrong origin").into_response();
    }
    if !cookie_ok(&app, headers) {
        return ApiError::unauthorized("Open this window from ProNesia CLI 2 (pronesia2.exe).").into_response();
    }
    next.run(request).await
}

// ---------- Plugin penghubung ----------

async fn health(State(app): S) -> impl IntoResponse {
    AxJson(json!({ "name": "ProNesia CLI 2", "version": crate::VERSION, "data": app.store.root }))
}

async fn connect(State(app): S, headers: HeaderMap, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    connector_auth(&app, &headers)?;
    let project = project_of(&body)?;
    let session = body["session"].as_str().unwrap_or("");
    let label = body["label"].as_str().unwrap_or("").trim();
    let result = app.hub.connect(&project, session, label)?;
    app.hub.set_connector(&project, session, body["connector"].as_str().unwrap_or(""));
    app.store.project_dir(&project)?;
    remember_place_name(&app, &project, label, body["placeId"].as_u64().unwrap_or(0));
    Ok(AxJson(result))
}

/// Nama terakhir tiap place (seperti di tab Studio), supaya place yang sedang tidak tersambung tetap tampil dengan
/// namanya, bukan kuncinya. Hanya ditulis kalau berubah.
fn remember_place_name(app: &App, project: &str, label: &str, place_id: u64) {
    if label.is_empty() {
        return;
    }
    let label = clip(label, 120);
    let state = app.store.state(project).unwrap_or_default();
    if state["placeName"] == label.as_str() && state["placeId"].as_u64().unwrap_or(0) == place_id {
        return;
    }
    let _ = app.store.update(project, |s| {
        s["placeName"] = json!(label);
        s["placeId"] = json!(place_id);
    });
}

/// Nama tersimpan per place untuk daftar Place.
fn place_names(app: &App, projects: &[String]) -> Value {
    let mut out = serde_json::Map::new();
    for project in projects {
        if let Ok(state) = app.store.state(project) {
            if let Some(name) = state["placeName"].as_str().filter(|n| !n.is_empty()) {
                out.insert(project.clone(), json!(name));
            }
        }
    }
    Value::Object(out)
}

async fn sync(State(app): S, headers: HeaderMap, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    connector_auth(&app, &headers)?;
    let project = project_of(&body)?;
    let wait = body["wait"].as_u64().unwrap_or(8000);
    Ok(AxJson(app.hub.sync(&project, body["session"].as_str().unwrap_or(""), wait).await?))
}

async fn results(State(app): S, headers: HeaderMap, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    connector_auth(&app, &headers)?;
    let project = project_of(&body)?;
    Ok(AxJson(app.hub.result(&project, body["session"].as_str().unwrap_or(""), &body)?))
}

async fn disconnect(State(app): S, headers: HeaderMap, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    connector_auth(&app, &headers)?;
    let project = project_of(&body)?;
    app.hub.disconnect(&project, body["session"].as_str().unwrap_or(""));
    Ok(AxJson(json!({ "ok": true })))
}

async fn logs_push(State(app): S, headers: HeaderMap, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    connector_auth(&app, &headers)?;
    let project = project_of(&body)?;
    Ok(AxJson(app.hub.push_logs(&project, &body["entries"])?))
}

async fn screens_pixels(State(app): S, headers: HeaderMap, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    connector_auth(&app, &headers)?;
    let project = project_of(&body)?;
    Ok(AxJson(crate::screens::pixels(&app.store, &project, body["id"].as_str().unwrap_or(""), body["width"].as_f64())?))
}

// ---------- pronesia2 ask / places (token koneksi, rute sama dengan bridge v1) ----------

async fn cli_places(State(app): S, headers: HeaderMap) -> R<AxJson<Value>> {
    connector_auth(&app, &headers)?;
    Ok(AxJson(json!({ "places": app.hub.places() })))
}

async fn cli_ask(State(app): S, headers: HeaderMap, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    connector_auth(&app, &headers)?;
    Ok(AxJson(crate::ask::start(&app, &body)?))
}

async fn cli_ask_poll(State(app): S, headers: HeaderMap, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    connector_auth(&app, &headers)?;
    Ok(AxJson(crate::ask::poll(&app, &body).await?))
}

async fn cli_ask_cancel(State(app): S, headers: HeaderMap, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    connector_auth(&app, &headers)?;
    Ok(AxJson(crate::ask::cancel(&app, &body)?))
}

/// Jendela kedua: exe yang dijalankan ulang meminta kode buka ke server yang sudah jalan.
async fn launch(State(app): S, headers: HeaderMap) -> R<AxJson<Value>> {
    connector_auth(&app, &headers)?;
    Ok(AxJson(json!({ "url": app.launch_url() })))
}

/// Klik dua kali lagi saat aplikasi punya jendela sendiri: munculkan jendela itu, jangan buka jendela kedua.
async fn window_focus(State(app): S, headers: HeaderMap) -> R<AxJson<Value>> {
    connector_auth(&app, &headers)?;
    Ok(AxJson(json!({ "ok": app.focus_window() })))
}

/// Exe versi lain meminta aplikasi yang sedang jalan berhenti (dengan token PC ini).
async fn quit(State(app): S, headers: HeaderMap) -> R<AxJson<Value>> {
    connector_auth(&app, &headers)?;
    app.quit();
    Ok(AxJson(json!({ "ok": true })))
}

async fn api_quit(State(app): S) -> R<AxJson<Value>> {
    app.quit();
    Ok(AxJson(json!({ "ok": true })))
}

// ---------- kabar dari CLI di terminal ----------

/// Hook Claude Code, notify Codex dan hook Gemini CLI (lihat cliwatch.rs). Hanya dengan token sesi terminal.
async fn cli_event(State(app): S, headers: HeaderMap, UrlPath(cli): UrlPath<String>, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let terminal = app.terminals.by_token(&bearer(&headers)).ok_or_else(|| ApiError::unauthorized("Invalid or expired terminal token"))?;
    Ok(AxJson(crate::cliwatch::receive(&app, &terminal, &cli, body).await))
}

// ---------- MCP untuk CLI luar ----------

async fn rpc(State(app): S, headers: HeaderMap, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let terminal = app.terminals.by_token(&bearer(&headers)).ok_or_else(|| ApiError::unauthorized("Invalid or expired MCP task token"))?;
    match body["method"].as_str().unwrap_or("") {
        "tools/list" => Ok(AxJson(json!({ "tools": tools::public(&tools::all_definitions(&app).await) }))),
        "tools/call" => {
            let name = body["params"]["name"].as_str().unwrap_or("").to_string();
            let args = body["params"]["arguments"].clone();
            // CLI luar tidak punya kartu persetujuan: perubahan selalu lewat tab Changes (mode review).
            let ctx = ToolCtx { app: app.clone(), project: terminal.project.clone(), mode: "review".into(), chat: None };
            // Hook place ini juga berlaku untuk CLI luar: before_tool bisa memblokir, keluaran after_change kembali ke CLI.
            // propose_change/edit_script dari CLI hanya menaruh usulan di tab Perubahan, jadi belum dihitung sebagai perubahan.
            let changing = crate::ai::changes_place(&name, &tools::all_definitions(&app).await);
            let hook_args = if args.is_object() { args.clone() } else { json!({}) };
            let hook_ctx = crate::hooks::Ctx { tool: &name, args: Some(&hook_args), changing, ..Default::default() };
            let before = crate::hooks::run(&app, &terminal.project, "before_tool", &hook_ctx).await;
            if before.blocked {
                let text = format!("Blocked by a hook of this place: {}. Do not retry the same call.", before.reason);
                return Ok(AxJson(json!({ "isError": true, "content": [{ "type": "text", "text": text }] })));
            }
            let mut notes = before.notes;
            let result = ctx.execute(&name, &args).await;
            if result.is_ok() && changing && !tools::PROPOSALS.contains(&name.as_str()) {
                let after = crate::hooks::Ctx { changing: true, ..hook_ctx };
                notes.extend(crate::hooks::run(&app, &terminal.project, "after_change", &after).await.notes);
            }
            let hook_text = crate::hooks::notes_text(&notes);
            let hook_text = if hook_text.is_empty() { hook_text } else { format!("\n\nHooks of this place:\n{hook_text}") };
            let reply = match result {
                Ok(mut value) => {
                    let images = tools::take_images(&mut value);
                    let value = if images.is_empty() { value } else { value["result"].clone() };
                    let mut content = vec![json!({ "type": "text", "text": tools::result_text_limit(&value, tools::result_limit(&name)) + &hook_text })];
                    content.extend(images.into_iter().map(|i| json!({ "type": "image", "mimeType": i.mime, "data": i.data })));
                    json!({ "content": content })
                }
                Err(error) => json!({ "isError": true, "content": [{ "type": "text", "text": error.message + &hook_text }] }),
            };
            Ok(AxJson(reply))
        }
        _ => Err(ApiError::bad("Unknown MCP method")),
    }
}

// ---------- Jendela UI ----------

fn security_headers(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(
        "content-security-policy",
        HeaderValue::from_static("default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'"),
    );
    headers.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    headers.insert("cache-control", HeaderValue::from_static("no-store"));
    response
}

async fn open(State(app): S, headers: HeaderMap, query: Q) -> Response {
    if !host_ok(&app, &headers) || !app.use_launch_code(query.get("code").map(|s| s.as_str()).unwrap_or("")) {
        return security_headers((StatusCode::FORBIDDEN, axum::response::Html(NOT_AUTHORIZED)).into_response());
    }
    // Jendela tambahan untuk place tertentu: halaman dibuka langsung pada place itu.
    let target = match query.get("project").map(|p| safe_id(p)) {
        Some(Ok(project)) => format!("/?project={project}"),
        _ => "/".to_string(),
    };
    let mut response = Redirect::to(&target).into_response();
    let cookie = format!("pn2_ui={}; Path=/; HttpOnly; SameSite=Strict", app.ui_token);
    response.headers_mut().insert(header::SET_COOKIE, HeaderValue::from_str(&cookie).unwrap());
    security_headers(response)
}

const NOT_AUTHORIZED: &str = "<!doctype html><meta charset=utf-8><title>ProNesia CLI 2</title><body style=\"font-family:sans-serif;background:#0f1320;color:#dde3f0;padding:40px\"><h2>ProNesia CLI 2</h2><p>Halaman ini hanya bisa dibuka dari aplikasi: klik dua kali <b>pronesia2.exe</b> lagi, dan ProNesia CLI 2 akan terbuka di browser.</p></body>";

async fn index(State(app): S, headers: HeaderMap) -> Response {
    if !host_ok(&app, &headers) || !cookie_ok(&app, &headers) {
        return security_headers((StatusCode::UNAUTHORIZED, axum::response::Html(NOT_AUTHORIZED)).into_response());
    }
    let html = UI.get_file("index.html").and_then(|f| f.contents_utf8()).unwrap_or("");
    security_headers(axum::response::Html(html.to_string()).into_response())
}

async fn asset(axum::extract::Path(file): axum::extract::Path<String>) -> Response {
    let Some(found) = UI.get_file(&file).filter(|_| !file.contains("..") && file != "index.html") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mime = if file.ends_with(".js") {
        "text/javascript; charset=utf-8"
    } else if file.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if file.ends_with(".svg") {
        "image/svg+xml"
    } else {
        "application/octet-stream"
    };
    let mut response = Response::new(Body::from(found.contents().to_vec()));
    response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    security_headers(response)
}

fn status_json(app: &App, project: &str) -> R<Value> {
    let outdated = app.hub.connector(project).is_some_and(|build| build != crate::install::connector_build());
    Ok(json!({
        "revision": app.hub.revision(),
        "places": app.hub.places(),
        "connected": app.hub.is_connected(project),
        // Studio tersambung, tapi masih menjalankan plugin yang lebih lama dari yang terpasang (tetap berfungsi).
        "pluginOutdated": outdated,
        // Hanya saat plugin lama masih berjalan: apakah Studio akan memuat plugin baru sendiri.
        "studioReloadsPlugins": if outdated { json!(crate::install::studio_reloads_plugins()) } else { Value::Null },
        "pending": app.pending_count(project),
        "terminals": app.terminals.versions(project),
        "placeTabs": place_tabs(app, project),
        // Place yang sama dibuka di dua Studio: hanya yang pertama tersambung.
        "conflict": app.hub.conflict(),
    }))
}

/// Tab place: tiap Studio yang tersambung (dan place jendela ini), dengan apa yang sedang berjalan di sana, supaya
/// pindah tab tidak menghentikan apa pun dan place lain yang butuh perhatian terlihat.
fn place_tabs(app: &App, current: &str) -> Vec<Value> {
    let activity = app.ai.activity();
    let mut tabs: Vec<Value> = app.hub.places();
    if !tabs.iter().any(|p| p["project"] == current) {
        let name = app.store.state(current).ok().and_then(|s| s["placeName"].as_str().map(String::from)).unwrap_or_default();
        tabs.push(json!({ "project": current, "name": name }));
    }
    for tab in tabs.iter_mut() {
        let project = tab["project"].as_str().unwrap_or("").to_string();
        let (running, approvals) = activity.get(&project).copied().unwrap_or((0, 0));
        tab["connected"] = json!(app.hub.is_connected(&project));
        tab["placeId"] = app.store.state(&project).map(|s| s["placeId"].clone()).unwrap_or(Value::Null);
        tab["aiRunning"] = json!(running);
        tab["approvals"] = json!(approvals);
        tab["pending"] = json!(app.pending_count(&project));
        tab["terminals"] = json!(app.terminals.alive_in(&project));
    }
    tabs
}

async fn api_state(State(app): S, query: Q) -> R<AxJson<Value>> {
    let mut known = app.store.projects();
    for place in app.hub.places() {
        if let Some(p) = place["project"].as_str() {
            if !known.iter().any(|k| k == p) {
                known.push(p.to_string());
            }
        }
    }
    let project = query.get("project").cloned().unwrap_or_default();
    let names = place_names(&app, &known);
    let mut out = json!({ "version": crate::VERSION, "projects": known, "projectNames": names, "places": app.hub.places(), "revision": app.hub.revision(), "dataRoot": app.store.root,
        "notice": app.notice.lock().unwrap().clone(), "nativeWindow": app.has_window() });
    if !project.is_empty() {
        out["status"] = status_json(&app, &safe_id(&project)?)?;
    }
    Ok(AxJson(out))
}

/// Long-poll UI: kembali saat ada perubahan (output terminal, Studio, AI, Changes) atau setelah `wait` ms.
async fn api_sync(State(app): S, query: Q) -> R<AxJson<Value>> {
    let project = safe_id(q(&query, "project")?)?;
    let since: u64 = query.get("revision").and_then(|v| v.parse().ok()).unwrap_or(0);
    let wait: u64 = query.get("wait").and_then(|v| v.parse().ok()).unwrap_or(20000).min(25000);
    app.hub.wait_change(since, Duration::from_millis(wait)).await;
    Ok(AxJson(status_json(&app, &project)?))
}

async fn term_start(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    let shell = body["shell"].as_str().unwrap_or("");
    let cols = body["cols"].as_u64().unwrap_or(100) as u16;
    let rows = body["rows"].as_u64().unwrap_or(30) as u16;
    let terminal = crate::terminal::open(&app, &project, shell, cols, rows)?;
    Ok(AxJson(json!({ "id": terminal.id })))
}

/// Gambar atau berkas yang diseret/ditempel ke terminal: disimpan, lalu jalurnya diketik ke terminal oleh jendela.
async fn term_drop(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    let path = crate::attachments::commit_for_terminal(&app.store, &project, &body)?;
    Ok(AxJson(json!({ "path": path })))
}

async fn term_list(State(app): S, query: Q) -> R<AxJson<Value>> {
    let project = safe_id(q(&query, "project")?)?;
    let mut list = app.terminals.list(&project);
    // Terminal yang baru dibuka lagi dari kunci: cara melanjutkan CLI terakhirnya.
    let cwd = crate::termlock::terminal_dir(&app.store, &project)?;
    for row in list.iter_mut().filter(|r| !r["restored"].is_null()) {
        row["resume"] = crate::termlock::resume_info(&cwd, row["id"].as_str().unwrap_or(""));
    }
    Ok(AxJson(json!({ "terminals": list })))
}

/// Kunci atau lepas kunci terminal: yang dikunci dibuka lagi setiap kali aplikasi dinyalakan.
async fn term_lock(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let terminal = app.terminals.get(body["id"].as_str().unwrap_or(""))?;
    let locked = body["locked"].as_bool().unwrap_or(true);
    crate::termlock::set_lock(&app.store, &terminal.project, &terminal.id, &terminal.shell, terminal.size(), locked)?;
    terminal.locked.store(locked, std::sync::atomic::Ordering::Relaxed);
    if locked {
        app.terminals.save_snapshots();
    } else {
        let _ = std::fs::remove_file(crate::termlock::screen_file(&terminal.cwd, &terminal.id));
    }
    app.hub.wake();
    Ok(AxJson(json!({ "locked": locked })))
}

/// Pilihan di terminal yang dibuka lagi: lanjutkan sesi CLI terakhir (perintah resume resmi CLI itu diketik dan
/// dijalankan karena pengguna menekan tombolnya), atau mulai baru (catatan sesinya dilupakan).
async fn term_resume(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let terminal = app.terminals.get(body["id"].as_str().unwrap_or(""))?;
    let mut sent = Value::Null;
    match body["action"].as_str().unwrap_or("") {
        "resume" => {
            let info = crate::termlock::resume_info(&terminal.cwd, &terminal.id);
            let command = info["command"].as_str().unwrap_or("");
            check(!command.is_empty(), "This CLI cannot be resumed from here.")?;
            terminal.write(&format!("{command}\r"))?;
            sent = json!(command);
        }
        "fresh" => crate::termlock::forget_session(&terminal.cwd, &terminal.id),
        "dismiss" => {}
        _ => return Err(ApiError::bad("action: resume, fresh or dismiss")),
    }
    *terminal.restored.lock().unwrap() = None;
    app.hub.wake();
    Ok(AxJson(json!({ "ok": true, "command": sent })))
}

async fn term_screen(State(app): S, query: Q) -> R<AxJson<Value>> {
    let terminal = app.terminals.get(q(&query, "id")?)?;
    let scroll = query.get("scroll").and_then(|v| v.parse().ok()).unwrap_or(0usize).min(5000);
    Ok(AxJson(terminal.screen(scroll)))
}

/// Seluruh isi terminal (riwayat dan layar) sebagai teks polos, untuk "Salin semua isi terminal".
async fn term_text(State(app): S, query: Q) -> R<AxJson<Value>> {
    let terminal = app.terminals.get(q(&query, "id")?)?;
    Ok(AxJson(json!({ "text": terminal.transcript(10_000) })))
}

async fn term_input(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    app.terminals.get(body["id"].as_str().unwrap_or(""))?.write(body["data"].as_str().unwrap_or(""))?;
    Ok(AxJson(json!({ "ok": true })))
}

async fn term_resize(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let terminal = app.terminals.get(body["id"].as_str().unwrap_or(""))?;
    terminal.resize(body["cols"].as_u64().unwrap_or(100) as u16, body["rows"].as_u64().unwrap_or(30) as u16)?;
    app.hub.wake();
    Ok(AxJson(json!({ "ok": true })))
}

async fn term_close(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    // Menutup terminal dengan sengaja juga melepas kuncinya (jendela meminta konfirmasi lebih dulu).
    if let Ok(terminal) = app.terminals.get(body["id"].as_str().unwrap_or("")) {
        if terminal.locked.load(std::sync::atomic::Ordering::Relaxed) {
            crate::termlock::set_lock(&app.store, &terminal.project, &terminal.id, &terminal.shell, terminal.size(), false)?;
            let _ = std::fs::remove_file(crate::termlock::screen_file(&terminal.cwd, &terminal.id));
        }
    }
    app.terminals.close(body["id"].as_str().unwrap_or(""))?;
    app.hub.wake();
    Ok(AxJson(json!({ "ok": true })))
}

async fn term_history(State(app): S, query: Q) -> R<AxJson<Value>> {
    Ok(AxJson(json!({ "history": app.terminals.get(q(&query, "id")?)?.history() })))
}

async fn ai_config(State(app): S) -> R<AxJson<Value>> {
    let config = app.store.ai_config();
    let mut defaults = config["defaults"].clone();
    if !defaults.is_object() {
        defaults = json!({});
    }
    defaults["autoCompact"] = json!(ai::auto_compact(&config));
    Ok(AxJson(json!({ "providers": providers::catalog_json(&config), "defaults": defaults, "contextWindows": config["contextWindows"] })))
}

async fn ai_provider(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let id = providers::find(body["id"].as_str().unwrap_or(""))?.id;
    let mut config = app.store.ai_config();
    if !config["providers"][id].is_object() {
        config["providers"][id] = json!({});
    }
    if let Some(key) = body["apiKey"].as_str() {
        check(key.len() <= 500 && !key.contains(char::is_whitespace), "API key looks wrong (no spaces, max 500 characters)")?;
        config["providers"][id]["apiKey"] = json!(key);
    }
    if let Some(url) = body["baseUrl"].as_str() {
        let url = url.trim();
        check(url.is_empty() || url.starts_with("http://") || url.starts_with("https://"), "Base URL must start with http:// or https://")?;
        config["providers"][id]["baseUrl"] = json!(url);
    }
    app.store.save_ai_config(&config)?;
    Ok(AxJson(json!({ "providers": providers::catalog_json(&config) })))
}

async fn ai_models(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let id = providers::find(body["provider"].as_str().unwrap_or(""))?.id;
    let models = providers::list_models(&app.store.ai_config(), id).await?;
    let mut config = app.store.ai_config();
    if !config["providers"][id].is_object() {
        config["providers"][id] = json!({});
    }
    config["providers"][id]["models"] = json!(models);
    config["providers"][id]["modelsAt"] = json!(now_iso());
    app.store.save_ai_config(&config)?;
    Ok(AxJson(json!({ "models": models })))
}

async fn ai_chats(State(app): S, query: Q) -> R<AxJson<Value>> {
    let project = safe_id(q(&query, "project")?)?;
    Ok(AxJson(json!({ "chats": ai::list_chats(&app, &project)? })))
}

async fn ai_new_chat(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    Ok(AxJson(ai::create_chat(&app, &project_of(&body)?)?))
}

async fn ai_chat(State(app): S, query: Q) -> R<AxJson<Value>> {
    let project = safe_id(q(&query, "project")?)?;
    let id = q(&query, "id")?;
    let mut chat = ai::load_chat(&app, &project, id)?;
    chat["meter"] = ai::meter(&app, &chat);
    chat["queue"] = ai::queue_view(&app, &project, id);
    if let Some(run) = app.ai.latest_run(id) {
        chat["run"] = json!({ "id": run.id, "status": *run.status.lock().unwrap(), "events": *run.events.lock().unwrap() });
    }
    Ok(AxJson(chat))
}

async fn ai_delete_chat(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    ai::delete_chat(&app, &project_of(&body)?, body["id"].as_str().unwrap_or(""))?;
    Ok(AxJson(json!({ "ok": true })))
}

async fn ai_rename_chat(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    ai::rename_chat(&app, &project_of(&body)?, body["id"].as_str().unwrap_or(""), body["title"].as_str().unwrap_or("Chat"))?;
    Ok(AxJson(json!({ "ok": true })))
}

async fn ai_send(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    let s = |k: &str| body[k].as_str().unwrap_or("").to_string();
    let options = SendOptions {
        text: s("text"),
        provider: s("provider"),
        model: s("model"),
        mode: if s("mode").is_empty() { "review".into() } else { s("mode") },
        effort: s("effort"),
        headless: None,
        attachments: body["attachments"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect(),
    };
    Ok(AxJson(ai::send_or_queue(&app, &project, body["chat"].as_str().unwrap_or(""), options)?))
}

async fn ai_attach_chunk(AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    Ok(AxJson(crate::attachments::chunk(&project_of(&body)?, &body)?))
}

async fn ai_attach_commit(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    Ok(AxJson(crate::attachments::commit(&app.store, &project_of(&body)?, &body)?))
}

/// Buka lampiran dari jendela (gambar, PDF atau teks), tidak pernah dijalankan sebagai halaman.
async fn ai_attachment(State(app): S, query: Q) -> R<Response> {
    let project = safe_id(q(&query, "project")?)?;
    let (bytes, mime, name) = crate::attachments::file(&app.store, &project, q(&query, "id")?)?;
    let mut response = Response::new(Body::from(bytes));
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_str(&mime).unwrap_or(HeaderValue::from_static("application/octet-stream")));
    let ascii: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || " ._-()".contains(c) { c } else { '_' }).collect();
    if let Ok(value) = HeaderValue::from_str(&format!("inline; filename=\"{ascii}\"")) {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=86400"));
    Ok(security_headers(response))
}

async fn ai_compact(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let s = |k: &str| body[k].as_str().unwrap_or("").to_string();
    let run = ai::compact(&app, &project_of(&body)?, &s("chat"), &s("provider"), &s("model"), &s("instructions"))?;
    Ok(AxJson(json!({ "run": run })))
}

async fn ai_queue_remove(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    let chat = body["chat"].as_str().unwrap_or("");
    let removed = ai::unqueue(&app, &project, chat, body["id"].as_str().unwrap_or(""));
    Ok(AxJson(json!({ "removed": removed, "queue": ai::queue_view(&app, &project, chat) })))
}

async fn ai_branch(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    Ok(AxJson(ai::branch(&app, &project_of(&body)?, body["chat"].as_str().unwrap_or(""), body["index"].as_i64().unwrap_or(-1))?))
}

async fn ai_export(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    Ok(AxJson(ai::export(&app, &project_of(&body)?, body["chat"].as_str().unwrap_or(""), body["name"].as_str().unwrap_or(""))?))
}

async fn ai_stats(State(app): S, query: Q) -> R<AxJson<Value>> {
    let project = safe_id(q(&query, "project")?)?;
    Ok(AxJson(ai::stats(&app, &project, q(&query, "id")?)?))
}

async fn ai_search(State(app): S, query: Q) -> R<AxJson<Value>> {
    let project = safe_id(q(&query, "project")?)?;
    Ok(AxJson(ai::search(&app, &project, q(&query, "q")?)?))
}

async fn ai_settings(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let enabled = body["autoCompact"].as_bool().ok_or_else(|| ApiError::bad("autoCompact: true or false"))?;
    Ok(AxJson(ai::set_auto_compact(&app, enabled)?))
}

async fn ai_context_window(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let size = body["size"].as_u64().ok_or_else(|| ApiError::bad("Context size must be 1000 to 10000000 tokens (0 = estimate)"))?;
    Ok(AxJson(ai::set_context_window(&app, body["provider"].as_str().unwrap_or(""), body["model"].as_str().unwrap_or(""), size)?))
}

async fn ai_events(State(app): S, query: Q) -> R<AxJson<Value>> {
    let run = app.ai.run(q(&query, "run")?)?;
    let after: u64 = query.get("after").and_then(|v| v.parse().ok()).unwrap_or(0);
    let events: Vec<Value> = run.events.lock().unwrap().iter().filter(|e| e["seq"].as_u64().unwrap_or(0) > after).cloned().collect();
    Ok(AxJson(json!({ "status": *run.status.lock().unwrap(), "events": events })))
}

async fn ai_stop(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    app.ai.stop(body["run"].as_str().unwrap_or(""))?;
    Ok(AxJson(json!({ "ok": true })))
}

async fn ai_approve(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    app.ai.answer_approval(body["id"].as_str().unwrap_or(""), body["decision"].as_str().unwrap_or(""))?;
    Ok(AxJson(json!({ "ok": true })))
}

async fn changes_list(State(app): S, query: Q) -> R<AxJson<Value>> {
    let project = safe_id(q(&query, "project")?)?;
    Ok(AxJson(json!({ "proposals": app.list_proposals(&project)? })))
}

async fn changes_decide(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    let id = body["id"].as_str().unwrap_or("").to_string();
    match body["decision"].as_str().unwrap_or("") {
        "reject" => Ok(AxJson(app.reject_proposal(&project, &id)?)),
        "apply" => {
            let p = app.proposal(&project, &id)?;
            check(p["status"] == "pending", "Proposal is not pending")?;
            if p["kind"] != "update_document" {
                check(app.hub.is_connected(&project), "Roblox Studio is not connected for this place.")?;
            }
            let worker = app.clone();
            let task_id = id.clone();
            tokio::spawn(async move {
                let _ = worker.apply_proposal(&project, &task_id).await;
            });
            Ok(AxJson(json!({ "id": id, "status": "applying" })))
        }
        _ => Err(ApiError::bad("Decision: apply or reject")),
    }
}

async fn history(State(app): S, query: Q) -> R<AxJson<Value>> {
    let project = safe_id(q(&query, "project")?)?;
    Ok(AxJson(json!({ "history": app.store.history(&project, 200)? })))
}

async fn flow_boards(State(app): S, query: Q) -> R<AxJson<Value>> {
    let project = safe_id(q(&query, "project")?)?;
    Ok(AxJson(json!({ "boards": flow::list_boards(&app.store, &project)?, "templates": flow::templates(), "folder": flow::default_folder() })))
}

/// Tab Flow: papan, simpan, tata letak, templat, ekspor/impor (rute sama dengan /flow/* di v1).
async fn flow_api(State(app): S, uri: axum::http::Uri, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    let store = &app.store;
    let board = body["board"].as_str().unwrap_or("");
    let brief = |b: &Value| json!({ "id": b["id"], "name": b["name"], "rev": b["rev"], "by": b["by"], "flow": b["flow"] });
    let out = match uri.path().trim_start_matches("/api/flow/") {
        "get" => brief(&flow::get_board(store, &project, board)?),
        "save" => {
            let mermaid = body["format"] == "mermaid";
            // Panel mengirim rev yang ia lihat; kalau AI sudah menggambar di papan ini sejak itu, jangan ditimpa.
            if let Some(rev) = body["rev"].as_i64() {
                let current = flow::get_board(store, &project, board)?;
                if current["rev"].as_i64() != Some(rev) {
                    return Err(ApiError::new(
                        StatusCode::CONFLICT,
                        "This board changed since you opened it (for example the AI drew on it). Reload the board.",
                    ));
                }
            }
            let clean = if mermaid { flow::from_mermaid(&text_arg(&body, "content", 200_000)?)? } else { flow::validate(&body["flow"])? };
            let saved = flow::save_board(store, &project, board, &clean, "panel")?;
            if mermaid {
                store.journal(
                    &project,
                    json!({ "kind": "flow", "summary": format!("Imported flow \"{}\" ({} nodes)", saved["name"].as_str().unwrap_or(""), clean.nodes.len()) }),
                )?;
            }
            brief(&saved)
        }
        "layout" => json!({ "flow": flow::layout(&flow::validate(&body["flow"])?, body["direction"].as_str()) }),
        "create" => {
            let created = flow::create_board(store, &project, &body["name"], body["template"].as_str().filter(|t| !t.is_empty()).unwrap_or("blank"), "panel")?;
            let mut out = brief(&created);
            out["boards"] = json!(flow::list_boards(store, &project)?);
            out
        }
        "rename" => {
            let renamed = flow::rename_board(store, &project, board, &body["name"])?;
            let mut out = brief(&renamed);
            out["boards"] = json!(flow::list_boards(store, &project)?);
            out
        }
        "delete" => json!({ "boards": flow::delete_board(store, &project, board)? }),
        "export" => flow::export_text(store, &project, board, body["format"] == "mermaid")?,
        "export-file" => {
            let result = flow::export_boards(store, &project, &body)?;
            #[cfg(windows)]
            if body["reveal"] == true {
                if let Some(file) = result["file"].as_str() {
                    let _ = std::process::Command::new("explorer.exe").arg(format!("/select,{file}")).spawn();
                }
            }
            result
        }
        "import" => {
            let files = match body["paths"].as_array() {
                Some(paths) => flow::read_paths(paths)?,
                None => body["files"].as_array().cloned().unwrap_or_default(),
            };
            flow::import_files(store, &project, &files)?
        }
        _ => return Err(ApiError::new(StatusCode::NOT_FOUND, "Not found")),
    };
    Ok(AxJson(out))
}

async fn docs_list(State(app): S, query: Q) -> R<AxJson<Value>> {
    let project = safe_id(q(&query, "project")?)?;
    Ok(AxJson(json!({ "docs": app.store.list_docs(&project)? })))
}

async fn screen_get(State(app): S, query: Q) -> R<Response> {
    let project = safe_id(q(&query, "project")?)?;
    let id = q(&query, "id")?;
    let name = crate::screens::file_name(&app.store, &project, id)?;
    let bytes = crate::screens::read(&app.store, &project, &name)?;
    let mut response = Response::new(Body::from(bytes));
    response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(crate::screens::mime_of(&name)));
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=86400"));
    Ok(security_headers(response))
}

async fn doc_read(State(app): S, query: Q) -> R<AxJson<Value>> {
    let project = safe_id(q(&query, "project")?)?;
    let name = q(&query, "name")?;
    Ok(AxJson(json!({ "name": name, "content": app.store.read_doc(&project, name)? })))
}

async fn doc_save(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    let name = app.store.save_doc(&project, body["name"].as_str().unwrap_or(""), body["content"].as_str().unwrap_or(""))?;
    app.hub.wake();
    Ok(AxJson(json!({ "name": name })))
}

async fn doc_delete(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    app.store.delete_doc(&project_of(&body)?, body["name"].as_str().unwrap_or(""))?;
    app.hub.wake();
    Ok(AxJson(json!({ "ok": true })))
}

async fn doc_pin(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    app.store.pin_doc(&project, body["name"].as_str().unwrap_or(""), body["pinned"].as_bool().unwrap_or(true))?;
    crate::terminal::refresh_context(&app, &project, false);
    Ok(AxJson(json!({ "ok": true })))
}

/// Perintah Studio untuk tab Explorer. Hanya perintah baca dan buka/pilih yang boleh dari UI.
async fn studio_command(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    let name = body["name"].as_str().unwrap_or("");
    check(
        ["explorer_children", "read_script", "get_selection", "select_path", "open_script", "studio_info", "project_tree", "search_scripts", "anim_nesia"]
            .contains(&name),
        "Command not allowed from the window",
    )?;
    if name == "anim_nesia" {
        // Dari jendela hanya membuka dan membaca editor; aksi editor lewat AI (dengan persetujuan) atau di Studio.
        let operation = body["args"]["operation"].as_str().unwrap_or("");
        check(["open", "status"].contains(&operation), "Command not allowed from the window")?;
        let window = body["args"]["data"]["window"].as_str().unwrap_or("NesiaAnimator");
        check(["NesiaAnimator", "CharacterInserter", "Welder"].contains(&window), "Unknown animator window")?;
        return Ok(AxJson(app.hub.command(&project, name, json!({ "operation": operation, "data": { "window": window } })).await?));
    }
    let mut args = body["args"].clone();
    if args.get("path").is_some() {
        args["path"] = json!(crate::changes::normalize_path(&args["path"]));
    }
    Ok(AxJson(app.hub.command(&project, name, args).await?))
}

// ---------- Snapshot dan batalkan jawaban ----------

/// Unggah/unduh snapshot dan catatan jawaban dari plugin penghubung (format sama dengan v1).
async fn plugin_snapshots(State(app): S, uri: axum::http::Uri, headers: HeaderMap, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    connector_auth(&app, &headers)?;
    let project = project_of(&body)?;
    let store = &app.store;
    Ok(AxJson(match uri.path() {
        "/snapshots/chunk" | "/ai/undo/chunk" => crate::snapshots::chunk(&project, &body)?,
        "/snapshots/commit" => crate::snapshots::commit(store, &project, &body)?,
        "/snapshots/get" => crate::snapshots::get(store, &project, &body)?,
        "/ai/undo/commit" => crate::snapshots::commit_answer(store, &project, &body)?,
        _ => crate::snapshots::get_answer(store, &project, &body)?,
    }))
}

const SNAPSHOT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(180);

async fn snapshots_list(State(app): S, query: Q) -> R<AxJson<Value>> {
    Ok(AxJson(crate::snapshots::list(&app.store, &safe_id(q(&query, "project")?)?)?))
}

/// Simpan snapshot sekarang: Studio mengumpulkan semua script lalu mengunggahnya.
async fn snapshot_save(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    let label = clip(body["label"].as_str().unwrap_or("").trim(), 120);
    Ok(AxJson(app.hub.command_with_timeout(&project, "snapshot_save", json!({ "label": label }), SNAPSHOT_TIMEOUT).await?))
}

/// Pulihkan snapshot. `preview: true` hanya menghitung apa yang akan berubah, tanpa mengubah place.
async fn snapshot_restore(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    let id = safe_id(body["id"].as_str().unwrap_or(""))?;
    let preview = body["preview"] == true;
    let result = app.hub.command_with_timeout(&project, "snapshot_restore", json!({ "id": id, "preview": preview }), SNAPSHOT_TIMEOUT).await?;
    if !preview {
        let label =
            crate::snapshots::list(&app.store, &project)?["snapshots"].as_array().and_then(|rows| rows.iter().find(|r| r["id"] == id.as_str()).cloned());
        let label = label.map(|r| r["label"].as_str().unwrap_or("").to_string()).unwrap_or_default();
        app.store.journal(&project, json!({ "kind": "restore", "summary": format!("Restored snapshot: {label}") }))?;
    }
    Ok(AxJson(result))
}

async fn snapshot_delete(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    Ok(AxJson(crate::snapshots::remove(&app.store, &project, body["id"].as_str().unwrap_or(""))?))
}

async fn snapshot_rename(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    Ok(AxJson(crate::snapshots::rename(&app.store, &project, body["id"].as_str().unwrap_or(""), &body["label"])?))
}

async fn ai_undo(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    let id = safe_id(body["id"].as_str().unwrap_or(""))?;
    Ok(AxJson(ai::undo_answer(&app, &project, body["chat"].as_str().unwrap_or(""), &id, body["preview"] == true).await?))
}

async fn logs_list(State(app): S, query: Q) -> R<AxJson<Value>> {
    let project = safe_id(q(&query, "project")?)?;
    let after: u64 = query.get("after").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut entries = app.hub.logs(&project, after, 1000);
    // Baris yang menyebut script dan baris diberi lokasinya di mode edit, supaya bisa diklik di tab Output.
    for entry in entries.iter_mut() {
        if let Some((script, line)) = entry["message"].as_str().and_then(crate::playtest::location) {
            entry["location"] = json!({ "script": script, "line": line });
        }
    }
    Ok(AxJson(json!({ "entries": entries })))
}

/// luau-lsp (cek tipe): diunduh hanya saat pengguna menekan tombolnya di Pengaturan.
async fn luau_lsp_install(State(app): S) -> R<AxJson<Value>> {
    Ok(AxJson(crate::luaulsp::install(&app.store).await?))
}

async fn luau_lsp_remove(State(app): S) -> R<AxJson<Value>> {
    Ok(AxJson(crate::luaulsp::remove(&app.store)?))
}

async fn luau_lsp_enable(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    crate::luaulsp::set_enabled(&app.store, body["enabled"].as_bool().unwrap_or(true))?;
    Ok(AxJson(crate::luaulsp::status(&app.store)))
}

/// Audit keamanan dan performa dari tab Output (hanya membaca di Studio).
async fn audit_run(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    let ctx = ToolCtx { app: app.clone(), project, mode: "review".into(), chat: None };
    Ok(AxJson(ctx.audit().await?))
}

/// Jendela tambahan untuk place lain (Studio kedua). Dengan jendela sendiri (Windows), exe ini dijalankan lagi
/// sebagai jendela saja; di browser, halaman membuka alamatnya sendiri. Server tetap satu, jadi semua Studio memakai
/// port dan token yang sama, dan tiap jendela memegang place-nya sendiri.
async fn window_new(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    if cfg!(windows) && app.has_window() {
        let spawned = std::process::Command::new(&app.exe).args(["window", "--project", &project]).spawn();
        if spawned.is_ok() {
            return Ok(AxJson(json!({ "opened": true })));
        }
    }
    Ok(AxJson(json!({ "opened": false, "url": format!("{}&project={project}", app.launch_url()) })))
}

/// Tes skenario yang tersimpan untuk place ini (tab Output).
async fn scenarios_list(State(app): S, query: Q) -> R<AxJson<Value>> {
    let project = safe_id(q(&query, "project")?)?;
    Ok(AxJson(json!({ "scenarios": crate::scenario::listing(&app.store, &project)? })))
}

/// Jalankan ulang satu skenario tersimpan dari tombol di tab Output.
async fn scenarios_run(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    let name = body["name"].as_str().unwrap_or("").to_string();
    let steps = crate::scenario::get(&app.store, &project, &name)?["steps"].clone();
    let ctx = ToolCtx { app: app.clone(), project, mode: "review".into(), chat: None };
    let mut result = ctx.run_scenario(name.trim(), &steps).await?;
    let images = crate::tools::take_images(&mut result);
    result["images"] = json!(images.iter().map(|i| format!("data:{};base64,{}", i.mime, i.data)).collect::<Vec<_>>());
    Ok(AxJson(result))
}

async fn scenarios_delete(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    Ok(AxJson(json!({ "removed": crate::scenario::remove(&app.store, &project, body["name"].as_str().unwrap_or(""))? })))
}

/// Ringkasan galat Output untuk tombol "Perbaiki dengan AI".
async fn logs_problems(State(app): S, query: Q) -> R<AxJson<Value>> {
    let project = safe_id(q(&query, "project")?)?;
    Ok(AxJson(crate::playtest::problems(&app.hub.logs(&project, 0, 3000), None)))
}

async fn logs_clear(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    app.hub.clear_logs(&project_of(&body)?);
    Ok(AxJson(json!({ "ok": true })))
}

async fn skills_list(State(app): S, query: Q) -> R<AxJson<Value>> {
    let project = safe_id(q(&query, "project")?)?;
    Ok(AxJson(json!({ "skills": skills::list(&app.store, &project)? })))
}

async fn skill_read(State(app): S, query: Q) -> R<AxJson<Value>> {
    let project = safe_id(q(&query, "project")?)?;
    Ok(AxJson(json!({ "content": skills::content(&app.store, &project, q(&query, "id")?)? })))
}

async fn skill_source(State(app): S, query: Q) -> R<AxJson<Value>> {
    let project = safe_id(q(&query, "project")?)?;
    Ok(AxJson(skills::local_source(&app.store, &project, q(&query, "id")?)?))
}

async fn skill_save(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    let entry = skills::save_local(&app.store, &project, &body, "user")?;
    app.hub.wake();
    crate::terminal::refresh_context(&app, &project, false);
    Ok(AxJson(entry))
}

async fn skill_toggle(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    let enabled = body["enabled"].as_bool().unwrap_or(true);
    if body["all"] == true {
        for skill in skills::list(&app.store, &project)? {
            skills::toggle(&app.store, &project, skill["id"].as_str().unwrap_or(""), enabled)?;
        }
    } else {
        skills::toggle(&app.store, &project, body["id"].as_str().unwrap_or(""), enabled)?;
    }
    crate::terminal::refresh_context(&app, &project, false);
    Ok(AxJson(json!({ "ok": true })))
}

async fn skill_preview(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    let existing = match body["existingId"].as_str() {
        Some(id) if !id.is_empty() => Some(safe_id(id)?),
        _ => None,
    };
    let preview = app.skill_github.preview(&app.store, &project, body["source"].as_str().unwrap_or(""), existing.as_deref()).await?;
    Ok(AxJson(preview))
}

async fn skill_install(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    let entry = app.skill_github.install(&app.store, &project, body["previewId"].as_str().unwrap_or(""))?;
    app.hub.wake();
    crate::terminal::refresh_context(&app, &project, false);
    Ok(AxJson(entry))
}

async fn skill_remove(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    skills::remove(&app.store, &project, body["id"].as_str().unwrap_or(""))?;
    crate::terminal::refresh_context(&app, &project, false);
    Ok(AxJson(json!({ "ok": true })))
}

// ---------- Hook per place (sama dengan v1, file hooks.json dipakai bersama) ----------

fn hooks_view(app: &App, project: &str, hooks: Vec<Value>) -> R<Value> {
    Ok(json!({ "hooks": hooks, "events": crate::hooks::EVENTS, "max": crate::hooks::MAX_HOOKS,
               "cwd": crate::hooks::cwd(app, project)?.display().to_string(), "last": crate::hooks::last_results(project) }))
}

async fn hooks_list(State(app): S, query: Q) -> R<AxJson<Value>> {
    let project = q(&query, "project")?.to_string();
    Ok(AxJson(hooks_view(&app, &project, crate::hooks::list(&app, &project)?)?))
}

async fn hooks_save(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    let hooks = crate::hooks::save(&app, &project, &body["hooks"])?;
    Ok(AxJson(hooks_view(&app, &project, hooks)?))
}

async fn hooks_test(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    Ok(AxJson(crate::hooks::test(&app, &project_of(&body)?, &body["hook"]).await?))
}

async fn agents_list(State(app): S) -> R<AxJson<Value>> {
    let agents: Vec<Value> = crate::agents::list(&app.store).iter().map(|a| a.json()).collect();
    Ok(AxJson(json!({ "agents": agents, "template": crate::agents::template() })))
}

async fn agent_read(State(app): S, query: Q) -> R<AxJson<Value>> {
    Ok(AxJson(crate::agents::read(&app.store, q(&query, "id")?)?))
}

async fn agent_save(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    Ok(AxJson(crate::agents::save(&app.store, body["id"].as_str(), body["content"].as_str().unwrap_or(""))?))
}

async fn agent_toggle(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    Ok(AxJson(crate::agents::toggle(&app.store, body["id"].as_str().unwrap_or(""), body["enabled"].as_bool().unwrap_or(true))?))
}

async fn agent_remove(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    Ok(AxJson(crate::agents::remove(&app.store, body["id"].as_str().unwrap_or(""))?))
}

async fn settings_get(State(app): S) -> R<AxJson<Value>> {
    let plugins = crate::install::plugins_dir();
    let installed = plugins.as_ref().map(|d| d.join(crate::install::PLUGIN_FILE).exists()).unwrap_or(false);
    Ok(AxJson(json!({
        "version": crate::VERSION, "dataRoot": app.store.root, "port": app.port(),
        "cliPaths": app.store.config()["cliPaths"], "pluginsDir": plugins, "pluginInstalled": installed,
        "animatorInstalled": crate::install::animator_installed(None),
        "studioReloadsPlugins": crate::install::studio_reloads_plugins(),
        "luauLsp": crate::luaulsp::status(&app.store),
        "exe": app.exe,
    })))
}

async fn rules_get(State(app): S, query: Q) -> R<AxJson<Value>> {
    let project = safe_id(q(&query, "project")?)?;
    Ok(AxJson(crate::memory::view(&app.store, &project)?))
}

/// Simpan aturan global (semua place) dan/atau folder Rojo place ini; terminal yang terbuka mendapatkannya di berkas konteksnya.
async fn rules_save(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    let global = body.get("global").and_then(|v| v.as_str());
    if let Some(global) = global {
        crate::memory::save_global_rules(&app.store, global)?;
    }
    if let Some(folder) = body.get("rojoFolder").and_then(|v| v.as_str()) {
        crate::memory::set_rojo_folder(&app.store, &project, folder)?;
    }
    crate::terminal::refresh_context(&app, &project, global.is_some());
    Ok(AxJson(crate::memory::view(&app.store, &project)?))
}

async fn settings_save(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let mut config = app.store.config();
    if let Some(paths) = body["cliPaths"].as_object() {
        let mut clean = serde_json::Map::new();
        for name in ["claude", "codex", "gemini", "opencode", "devin"] {
            if let Some(value) = paths.get(name).and_then(|v| v.as_str()) {
                check(value.len() <= 500 && !value.contains(['\r', '\n', '"']), "CLI path looks wrong")?;
                clean.insert(name.into(), json!(value.trim()));
            }
        }
        config["cliPaths"] = Value::Object(clean);
    }
    app.store.save_config(&config)?;
    Ok(AxJson(json!({ "ok": true })))
}

// ---------- Plugin kustom (perintah Luau per place) dan pustaka plugin hosted ----------
async fn custom_list(State(app): S, query: Q) -> R<AxJson<Value>> {
    let project = safe_id(q(&query, "project")?)?;
    Ok(AxJson(json!({ "plugins": crate::plugins::list(&app.store, &project)? })))
}

async fn custom_save(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    Ok(AxJson(app.plugins.save(&app.store, &project_of(&body)?, &body)?))
}

async fn custom_toggle(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    Ok(AxJson(app.plugins.toggle(&app.store, &project_of(&body)?, body["id"].as_str().unwrap_or(""), body["enabled"].as_bool())?))
}

async fn custom_remove(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    Ok(AxJson(app.plugins.remove(&app.store, &project_of(&body)?, body["id"].as_str().unwrap_or(""))?))
}

async fn custom_check(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    Ok(AxJson(app.plugins.validate(&app, &project_of(&body)?, body["id"].as_str().unwrap_or("")).await?))
}

/// Dijalankan dari jendela oleh pengguna sendiri, jadi tanpa kartu izin (sama dengan tombol Run di v1).
async fn custom_run(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    Ok(AxJson(app.plugins.run(&app, &project_of(&body)?, body["id"].as_str().unwrap_or("")).await?))
}

async fn hosted_command(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    let project = project_of(&body)?;
    let payload = crate::plugins::hosted_payload(&body, crate::plugins::WINDOW_OPERATIONS)?;
    Ok(AxJson(app.hub.command(&project, "hosted_plugin", payload).await?))
}

async fn hosted_example() -> AxJson<Value> {
    AxJson(crate::plugins::hosted_example())
}

async fn animator_install() -> R<AxJson<Value>> {
    let written = crate::install::install_animator(None)?;
    let message = if written.is_none() {
        "ProNesia Animator sudah terbaru."
    } else if crate::install::studio_reloads_plugins() == Some(true) {
        "ProNesia Animator terpasang. Studio memuatnya sendiri tanpa ditutup."
    } else {
        "ProNesia Animator terpasang. Buka lagi place di Roblox Studio supaya termuat."
    };
    Ok(AxJson(json!({ "path": written, "message": message })))
}

async fn animator_remove() -> R<AxJson<Value>> {
    let removed = crate::install::remove_animator(None)?;
    let message = if removed { "ProNesia Animator dilepas. Berlaku setelah Studio dibuka ulang." } else { "ProNesia Animator memang belum terpasang." };
    Ok(AxJson(json!({ "removed": removed, "message": message })))
}

async fn plugin_install(State(app): S) -> R<AxJson<Value>> {
    let path = crate::install::install(&app.store, None)?;
    *app.notice.lock().unwrap() = None;
    let message = match crate::install::studio_reloads_plugins() {
        Some(true) => "Plugin penghubung terpasang. Studio memuat plugin baru sendiri (setelan \"Reload plugin on file changes\" menyala), tanpa ditutup.",
        _ if app.hub.places().is_empty() => "Plugin penghubung terpasang. Studio yang sudah terbuka memuat plugin baru saat place dibuka lagi; setelah itu plugin menyambung sendiri setiap kali aplikasi atau Studio dibuka.",
        _ => "Plugin penghubung diperbarui. Studio tetap tersambung dengan plugin yang sedang berjalan; versi baru dipakai saat place dibuka lagi. Supaya berikutnya langsung dipakai: di Studio buka File > Studio Settings, tab Studio, nyalakan \"Reload plugin on file changes\".",
    };
    Ok(AxJson(json!({ "path": path, "message": message })))
}
