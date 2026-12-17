//! Tab AI: chat dengan provider pilihan, tool Studio, mode direct/review/plan, kartu persetujuan.
//! Chat disimpan di projects/<id>/chats/<chat>.json dengan format pesan netral yang sama dengan v1.
use crate::app::App;
use crate::providers::{self, Settings};
use crate::tools::{self, ToolCtx};
use crate::util::*;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::oneshot;

pub const MAX_STEPS: usize = 60;
pub const APPROVAL_TIMEOUT: Duration = Duration::from_secs(15 * 60);

pub struct Run {
    pub id: String,
    pub chat: String,
    pub project: String,
    pub events: Mutex<Vec<Value>>,
    pub status: Mutex<String>,
    pub cancel: AtomicBool,
}

impl Run {
    fn push(&self, app: &App, mut event: Value) {
        let mut events = self.events.lock().unwrap();
        event["seq"] = json!(events.len() + 1);
        event["at"] = json!(now_ms());
        events.push(event);
        if events.len() > 5000 {
            events.drain(0..1000);
        }
        drop(events);
        app.hub.wake();
    }
}

#[derive(Default)]
pub struct Ai {
    runs: Mutex<HashMap<String, Arc<Run>>>,
    approvals: Mutex<HashMap<String, (String, oneshot::Sender<String>)>>,
}

pub struct SendOptions {
    pub text: String,
    pub provider: String,
    pub model: String,
    pub mode: String,
    pub effort: String,
}

fn chat_file(app: &App, project: &str, id: &str) -> R<std::path::PathBuf> {
    Ok(app.store.chats_dir(project)?.join(format!("{}.json", safe_id(id)?)))
}

pub fn load_chat(app: &App, project: &str, id: &str) -> R<Value> {
    let file = chat_file(app, project, id)?;
    check(file.exists(), "Chat not found")?;
    let chat = read_json(&file, Value::Null);
    check(chat.is_object(), "Chat file is damaged")?;
    Ok(chat)
}

pub fn save_chat(app: &App, project: &str, chat: &Value) -> R<()> {
    let id = chat["id"].as_str().unwrap_or("");
    Ok(write_json(&chat_file(app, project, id)?, chat)?)
}

pub fn list_chats(app: &App, project: &str) -> R<Vec<Value>> {
    let mut rows = Vec::new();
    for entry in std::fs::read_dir(app.store.chats_dir(project)?)?.filter_map(|e| e.ok()) {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let chat = read_json(&path, Value::Null);
        if !chat.is_object() {
            continue;
        }
        rows.push(json!({ "id": chat["id"], "title": chat["title"], "updatedAt": chat["updatedAt"], "createdAt": chat["createdAt"],
            "provider": chat["provider"], "model": chat["model"], "messages": chat["messages"].as_array().map(|m| m.len()).unwrap_or(0) }));
    }
    rows.sort_by(|a, b| b["updatedAt"].as_str().cmp(&a["updatedAt"].as_str()));
    Ok(rows)
}

pub fn create_chat(app: &App, project: &str) -> R<Value> {
    let now = now_iso();
    let config = app.store.ai_config();
    let chat = json!({ "id": new_id(), "title": "Chat baru", "createdAt": now, "updatedAt": now,
        "provider": config["defaults"]["provider"], "model": config["defaults"]["model"], "messages": [], "permissions": {} });
    save_chat(app, project, &chat)?;
    app.hub.wake();
    Ok(chat)
}

pub fn delete_chat(app: &App, project: &str, id: &str) -> R<()> {
    check(app.ai.active_run(id).is_none(), "Stop the running answer first")?;
    let file = chat_file(app, project, id)?;
    check(file.exists(), "Chat not found")?;
    std::fs::remove_file(file)?;
    app.hub.wake();
    Ok(())
}

pub fn rename_chat(app: &App, project: &str, id: &str, title: &str) -> R<()> {
    let mut chat = load_chat(app, project, id)?;
    chat["title"] = json!(clip(title.trim(), 120));
    save_chat(app, project, &chat)
}

fn system_prompt(ctx: &ToolCtx) -> String {
    let mode = match ctx.mode.as_str() {
        "plan" => "PLAN mode: read and analyse only. Do not change anything; end with a clear step-by-step plan the user can approve.",
        "direct" => {
            "DIRECT mode: propose_change is applied at once (the user can undo in Studio). Still read before you edit and keep changes small and correct."
        }
        _ => "REVIEW mode: propose_change only stages changes; the user applies them in the Changes tab. Never claim a pending change has been applied.",
    };
    let connected = if ctx.app.hub.is_connected(&ctx.project) {
        "Roblox Studio is connected for this place."
    } else {
        "Roblox Studio is NOT connected right now: Studio tools will fail until the user opens the place with the ProNesia Connector plugin. Docs, skills and memory still work."
    };
    let skills = crate::skills::index(&ctx.app.store, &ctx.project).unwrap_or_default();
    let rules = ctx.app.store.global_rules();
    let rules = if rules.is_empty() {
        String::new()
    } else {
        format!("\n\nThe user's global rules (every place on this PC; the place's own document.md wins on conflict):\n{rules}")
    };
    format!(
        "You are ProNesia, an expert Roblox game developer assistant inside ProNesia CLI 2, a desktop app that works with Roblox Studio through the ProNesia Connector plugin.\n\
         Place (project): {project}. {connected}\n{mode}\n\n\
         Rules:\n\
         - Reply in the user's language (often Indonesian). Be concise and concrete.\n\
         - Before project work, call get_context (section \"work\") and check the live map with project_tree. Never guess paths: search_scripts or project_tree first.\n\
         - Read a script with read_script before changing it, and pass its full original source as expectedSource.\n\
         - Use propose_change for script/instance/document edits; use run_luau only for builds or inspections the user asked for.\n\
         - You CAN test and look: playtest (start, stop, or test = play a few seconds, read the Output, stop), studio_output for prints/warnings/errors, studio_screenshot to see the viewport. After changing scripts, verify with playtest action \"test\" and fix errors your change caused (at most 2 rounds). Take a screenshot when the user asks you to look or after visual builds.\n\
         - For jobs with 3+ stages, keep update_tasks current. Load a matching skill with read_skill before specialised work.\n\
         - Keep client and server responsibilities separate; validate everything the client sends to the server.\n\
         - After the work, save a short handoff with remember_work.\n\n\
         Enabled skills (id: when to use):\n{skills}{rules}",
        project = ctx.project
    )
}

impl Ai {
    pub fn active_run(&self, chat: &str) -> Option<Arc<Run>> {
        self.runs.lock().unwrap().values().find(|r| r.chat == chat && *r.status.lock().unwrap() == "running").cloned()
    }

    /// Semua jawaban yang tercatat (yang masih berjalan maupun yang sudah selesai).
    pub fn runs(&self) -> Vec<Arc<Run>> {
        self.runs.lock().unwrap().values().cloned().collect()
    }

    pub fn run(&self, id: &str) -> R<Arc<Run>> {
        self.runs.lock().unwrap().get(id).cloned().ok_or_else(|| ApiError::bad("Run not found"))
    }

    pub fn latest_run(&self, chat: &str) -> Option<Arc<Run>> {
        let runs = self.runs.lock().unwrap();
        let mut list: Vec<&Arc<Run>> = runs.values().filter(|r| r.chat == chat).collect();
        list.sort_by_key(|r| r.events.lock().unwrap().first().and_then(|e| e["at"].as_i64()).unwrap_or(0));
        list.last().map(|r| (*r).clone())
    }

    pub fn stop(&self, run: &str) -> R<()> {
        let run = self.run(run)?;
        run.cancel.store(true, Ordering::Relaxed);
        let mut approvals = self.approvals.lock().unwrap();
        let ids: Vec<String> = approvals.iter().filter(|(_, (r, _))| *r == run.id).map(|(k, _)| k.clone()).collect();
        for id in ids {
            if let Some((_, tx)) = approvals.remove(&id) {
                let _ = tx.send("deny".into());
            }
        }
        Ok(())
    }

    pub fn answer_approval(&self, id: &str, decision: &str) -> R<()> {
        check(["once", "chat", "deny"].contains(&decision), "Decision: once, chat or deny")?;
        let (_, tx) = self.approvals.lock().unwrap().remove(id).ok_or_else(|| ApiError::bad("This approval is no longer waiting"))?;
        let _ = tx.send(decision.to_string());
        Ok(())
    }
}

/// Mulai jawaban baru di sebuah chat. Mengembalikan id run.
pub fn send(app: &Arc<App>, project: &str, chat_id: &str, options: SendOptions) -> R<String> {
    check(!options.text.trim().is_empty() && options.text.chars().count() <= 100_000, "Write a message (max 100000 characters)")?;
    check(["direct", "review", "plan"].contains(&options.mode.as_str()), "Mode: direct, review or plan")?;
    check(app.ai.active_run(chat_id).is_none(), "This chat is still answering. Stop it or wait.")?;
    let config = app.store.ai_config();
    // Validasi provider/model/kunci sebelum mulai, supaya galat langsung terlihat.
    Settings::from_config(&config, &options.provider, &options.model, &options.effort)?;
    let mut chat = load_chat(app, project, chat_id)?;
    let messages = chat["messages"].as_array_mut().ok_or_else(|| ApiError::bad("Chat file is damaged"))?;
    let first = messages.is_empty();
    messages.push(json!({ "role": "user", "content": options.text }));
    if first || chat["title"] == "Chat baru" {
        chat["title"] = json!(clip(options.text.lines().next().unwrap_or("Chat").trim(), 60));
    }
    chat["provider"] = json!(options.provider);
    chat["model"] = json!(options.model);
    chat["mode"] = json!(options.mode);
    chat["updatedAt"] = json!(now_iso());
    save_chat(app, project, &chat)?;
    // Ingat pilihan terakhir sebagai default, seperti v1.
    let mut config = config;
    config["defaults"]["provider"] = json!(options.provider);
    config["defaults"]["model"] = json!(options.model);
    config["defaults"]["mode"] = json!(options.mode);
    config["defaults"]["effort"] = json!(options.effort);
    app.store.save_ai_config(&config)?;

    let run = Arc::new(Run {
        id: new_id(),
        chat: chat_id.to_string(),
        project: project.to_string(),
        events: Mutex::new(Vec::new()),
        status: Mutex::new("running".into()),
        cancel: AtomicBool::new(false),
    });
    app.ai.runs.lock().unwrap().insert(run.id.clone(), run.clone());
    run.push(app, json!({ "kind": "status", "text": "Berpikir…" }));
    let id = run.id.clone();
    let app = app.clone();
    let (mode, label) = (options.mode.clone(), clip(options.text.trim(), 100));
    tokio::spawn(async move {
        let tracking = begin_answer(&app, &run, &mode).await;
        let outcome = run_loop(&app, &run, options).await;
        if tracking {
            finish_answer(&app, &run, &label).await;
        }
        let status = match outcome {
            Ok(()) if run.cancel.load(Ordering::Relaxed) => {
                run.push(&app, json!({ "kind": "notice", "text": "Dihentikan." }));
                "stopped"
            }
            Ok(()) => "done",
            Err(error) => {
                run.push(&app, json!({ "kind": "error", "text": error.message }));
                "error"
            }
        };
        *run.status.lock().unwrap() = status.to_string();
        run.push(&app, json!({ "kind": "done", "status": status }));
    });
    Ok(id)
}

async fn ask_approval(app: &Arc<App>, run: &Arc<Run>, name: &str, args: &Value) -> String {
    let (tx, rx) = oneshot::channel();
    let id = new_id();
    app.ai.approvals.lock().unwrap().insert(id.clone(), (run.id.clone(), tx));
    let preview = match name {
        "run_luau" => clip(args["code"].as_str().unwrap_or(""), 4000),
        _ => clip(&serde_json::to_string_pretty(args).unwrap_or_default(), 4000),
    };
    run.push(app, json!({ "kind": "approval", "id": id, "tool": name, "preview": preview }));
    let decision = match tokio::time::timeout(APPROVAL_TIMEOUT, rx).await {
        Ok(Ok(decision)) => decision,
        _ => "deny".into(),
    };
    app.ai.approvals.lock().unwrap().remove(&id);
    run.push(app, json!({ "kind": "approval_done", "id": id, "decision": decision }));
    decision
}

fn summary(name: &str, args: &Value) -> String {
    let path = |key: &str| crate::changes::normalize_path(&args[key]).join("/");
    match name {
        "read_script" | "anim_rig" => path("path"),
        "project_tree" => {
            let p = path("path");
            if p.is_empty() {
                "semua layanan".into()
            } else {
                p
            }
        }
        "search_scripts" => format!("\"{}\"", clip(args["query"].as_str().unwrap_or(""), 60)),
        "propose_change" => clip(args["reason"].as_str().unwrap_or(""), 100),
        "read_doc" => args["name"].as_str().unwrap_or("").to_string(),
        "read_skill" | "read_skill_file" => args["id"].as_str().unwrap_or("").to_string(),
        "playtest" => args["action"].as_str().unwrap_or("").to_string(),
        _ => String::new(),
    }
}

async fn run_loop(app: &Arc<App>, run: &Arc<Run>, options: SendOptions) -> R<()> {
    let ctx = ToolCtx { app: app.clone(), project: run.project.clone(), mode: options.mode.clone(), chat: Some(run.chat.clone()) };
    let mut definitions = tools::all_definitions(app).await;
    for step in 0..MAX_STEPS {
        if step > 0 && step % 10 == 0 {
            // Server MCP Studio bisa baru diaktifkan di tengah run: muat ulang daftar tool sesekali.
            definitions = tools::all_definitions(app).await;
        }
        if run.cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        let config = app.store.ai_config();
        let settings = Settings::from_config(&config, &options.provider, &options.model, &options.effort)?;
        let mut chat = load_chat(app, &run.project, &run.chat)?;
        let history = with_turn_images(app, &run.project, sanitize(chat["messages"].as_array().cloned().unwrap_or_default()));
        let system = system_prompt(&ctx);
        let pusher = run.clone();
        let app_for_text = app.clone();
        let mut on_text = move |delta: &str| pusher.push(&app_for_text, json!({ "kind": "text", "text": delta }));
        let turn = providers::chat(&settings, &system, &history, &definitions, &mut on_text).await?;
        let mut assistant =
            json!({ "role": "assistant", "content": turn.content, "toolCalls": turn.tool_calls, "usage": turn.usage, "mode": options.mode, "run": run.id });
        if !turn.thinking.is_empty() {
            assistant["thinking"] = json!(turn.thinking);
        }
        chat["messages"].as_array_mut().unwrap().push(assistant);
        chat["updatedAt"] = json!(now_iso());
        save_chat(app, &run.project, &chat)?;
        if turn.tool_calls.is_empty() {
            return Ok(());
        }
        for call in &turn.tool_calls {
            let name = call["name"].as_str().unwrap_or("").to_string();
            let args = call["args"].clone();
            let call_id = call["id"].clone();
            let short = summary(&name, &args);
            run.push(app, json!({ "kind": "tool", "phase": "start", "id": call_id, "name": name, "summary": short }));
            let mut approval = Value::Null;
            let outcome = if run.cancel.load(Ordering::Relaxed) {
                Err(ApiError::bad("Stopped by the user"))
            } else if tools::needs_approval(&name, &definitions) && options.mode != "plan" {
                let allowed = load_chat(app, &run.project, &run.chat)?["permissions"][&name] == "allow";
                let decision = if allowed { "chat".to_string() } else { ask_approval(app, run, &name, &args).await };
                approval = json!(decision);
                if decision == "chat" && !allowed {
                    let mut chat = load_chat(app, &run.project, &run.chat)?;
                    if !chat["permissions"].is_object() {
                        chat["permissions"] = json!({});
                    }
                    chat["permissions"][&name] = json!("allow");
                    save_chat(app, &run.project, &chat)?;
                }
                if decision == "deny" {
                    Err(ApiError::bad("The user denied this action. Do not retry it; ask or suggest another way."))
                } else {
                    ctx.execute(&name, &args).await
                }
            } else {
                ctx.execute(&name, &args).await
            };
            let mut images: Vec<String> = Vec::new();
            let (ok, content) = match outcome {
                Ok(mut value) => {
                    for image in tools::take_images(&mut value) {
                        if let Ok(id) = crate::screens::save(&app.store, &run.project, &image) {
                            images.push(id);
                        }
                    }
                    let value = if images.is_empty() { value } else { value["result"].clone() };
                    (true, tools::result_text(&value))
                }
                Err(error) => (false, format!("Error: {}", error.message)),
            };
            if name == "update_tasks" && ok {
                run.push(app, json!({ "kind": "tasks", "tasks": args["tasks"] }));
            }
            let mut message = json!({ "role": "tool", "toolCallId": call_id, "name": name, "content": content, "summary": short });
            if !approval.is_null() {
                message["approval"] = approval;
            }
            if !images.is_empty() {
                message["images"] = json!(images);
            }
            let mut chat = load_chat(app, &run.project, &run.chat)?;
            chat["messages"].as_array_mut().unwrap().push(message);
            chat["updatedAt"] = json!(now_iso());
            save_chat(app, &run.project, &chat)?;
            run.push(app, json!({ "kind": "tool", "phase": "end", "id": call_id, "name": name, "ok": ok, "summary": short, "result": clip(&content, 600), "images": images }));
        }
    }
    run.push(app, json!({ "kind": "notice", "text": format!("Berhenti setelah {MAX_STEPS} langkah. Kirim \"lanjut\" untuk meneruskan.") }));
    Ok(())
}

/// Screenshot dari tool sejak pesan pengguna terakhir dikirim ke model (giliran ini saja, maks 3), supaya riwayat tetap ringan.
fn with_turn_images(app: &App, project: &str, mut history: Vec<Value>) -> Vec<Value> {
    let start = history.iter().rposition(|m| m["role"] == "user").unwrap_or(0);
    let mut budget = 3;
    for message in history[start..].iter_mut().rev() {
        if message["role"] != "tool" || budget == 0 {
            continue;
        }
        let ids: Vec<String> = message["images"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
        let data: Vec<Value> = ids.iter().take(budget).filter_map(|id| crate::screens::load_for_model(&app.store, project, id)).collect();
        if !data.is_empty() {
            budget -= data.len();
            message["imageData"] = Value::Array(data);
        }
    }
    history
}

/// Riwayat yang aman dikirim ke provider: setiap toolCall asisten punya hasil tool (run yang dihentikan
/// bisa meninggalkan panggilan tanpa hasil), dan hasil tool tanpa panggilan dibuang.
pub fn sanitize(messages: Vec<Value>) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::with_capacity(messages.len());
    let mut open: Vec<(Value, String)> = Vec::new();
    let close = |out: &mut Vec<Value>, open: &mut Vec<(Value, String)>| {
        for (id, name) in open.drain(..) {
            out.push(json!({ "role": "tool", "toolCallId": id, "name": name, "content": "Error: interrupted before this tool finished." }));
        }
    };
    for message in messages {
        if message["role"] == "tool" {
            if let Some(index) = open.iter().position(|(id, _)| *id == message["toolCallId"]) {
                open.remove(index);
                out.push(message);
            }
            continue;
        }
        close(&mut out, &mut open);
        if message["role"] == "assistant" {
            for call in message["toolCalls"].as_array().cloned().unwrap_or_default() {
                open.push((call["id"].clone(), call["name"].as_str().unwrap_or("").to_string()));
            }
        }
        out.push(message);
    }
    close(&mut out, &mut open);
    out
}

// ---------- Batalkan jawaban ini (seperti v1) ----------

const UNDO_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// Sebelum agen bekerja: Studio mencatat isi semua script dan memantau instance baru (mode rencana tidak mengubah
/// apa-apa, jadi dilewati). Mode langsung juga menyimpan snapshot otomatis, dilewati kalau tidak ada yang berubah.
async fn begin_answer(app: &Arc<App>, run: &Arc<Run>, mode: &str) -> bool {
    if mode == "plan" || !app.hub.is_connected(&run.project) {
        return false;
    }
    let args = json!({ "run": run.id, "autoSnapshot": mode == "direct", "label": format!("Before AI task {}", chrono::Local::now().format("%H:%M")) });
    match app.hub.command_with_timeout(&run.project, "answer_start", args, UNDO_TIMEOUT).await {
        Ok(result) => {
            if let Some(error) = result["snapshotError"].as_str() {
                run.push(app, json!({ "kind": "notice", "text": format!("Snapshot otomatis dilewati: {error}") }));
            }
            true
        }
        Err(error) if error.message.contains("Unsupported Studio command") => {
            run.push(app, json!({ "kind": "notice", "text": "Pasang ulang plugin penghubung (Pengaturan) supaya jawaban ini bisa dibatalkan nanti." }));
            false
        }
        Err(_) => false,
    }
}

/// Setelah agen selesai (juga kalau dihentikan atau gagal): simpan apa yang diubah jawaban ini dan pasang tombol
/// "Batalkan jawaban ini" di pesan terakhirnya.
async fn finish_answer(app: &Arc<App>, run: &Arc<Run>, label: &str) {
    let args = json!({ "run": run.id, "chat": run.chat, "label": if label.is_empty() { "Jawaban AI" } else { label } });
    let result = match app.hub.command_with_timeout(&run.project, "answer_finish", args, UNDO_TIMEOUT).await {
        Ok(result) => result,
        Err(error) => {
            run.push(app, json!({ "kind": "notice", "text": format!("Catatan pembatalan untuk jawaban ini tidak bisa disimpan: {}", error.message) }));
            return;
        }
    };
    let Some(id) = result["id"].as_str() else { return };
    let summary = result["summary"].as_str().unwrap_or("").to_string();
    if let Ok(mut chat) = load_chat(app, &run.project, &run.chat) {
        if let Some(messages) = chat["messages"].as_array_mut() {
            let index = messages.iter().rposition(|m| m["role"] == "assistant" && m["run"] == run.id.as_str());
            if let Some(message) = index.map(|i| &mut messages[i]) {
                message["undo"] = json!(id);
                message["undoSummary"] = json!(summary);
                message.as_object_mut().map(|m| m.remove("undone"));
                let _ = save_chat(app, &run.project, &chat);
            }
        }
    }
    run.push(app, json!({ "kind": "undo", "id": id, "summary": summary }));
}

/// Tombol "Batalkan jawaban ini": Studio mengembalikan script yang diubah jawaban itu dan menghapus yang dibuatnya,
/// sebagai satu langkah Undo Studio. Yang diedit lagi sesudahnya dibiarkan dan disebutkan. `preview` hanya menghitung.
pub async fn undo_answer(app: &Arc<App>, project: &str, chat_id: &str, id: &str, preview: bool) -> R<Value> {
    let record = crate::snapshots::answer(&app.store, project, id)?;
    check(record["undone"] != true, "Jawaban ini sudah dibatalkan sebelumnya")?;
    let result = app.hub.command_with_timeout(project, "answer_undo", json!({ "id": id, "preview": preview }), UNDO_TIMEOUT).await?;
    if !preview && result["applied"] == true {
        crate::snapshots::mark_answer(&app.store, project, id, true)?;
        let chat_id = record["chatId"].as_str().unwrap_or(chat_id);
        if let Ok(mut chat) = load_chat(app, project, chat_id) {
            if let Some(message) = chat["messages"].as_array_mut().and_then(|m| m.iter_mut().find(|m| m["undo"] == id)) {
                message["undone"] = json!(true);
                let _ = save_chat(app, project, &chat);
            }
        }
        app.store.journal(project, json!({ "kind": "undo", "summary": format!("Undid an AI answer ({id})") }))?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_fills_missing_tool_results() {
        let history = vec![
            json!({ "role": "user", "content": "hai" }),
            json!({ "role": "assistant", "content": "", "toolCalls": [{ "id": "a", "name": "project_tree", "args": {} }, { "id": "b", "name": "read_script", "args": {} }] }),
            json!({ "role": "tool", "toolCallId": "a", "name": "project_tree", "content": "ok" }),
            json!({ "role": "tool", "toolCallId": "zz", "name": "x", "content": "orphan" }),
            json!({ "role": "user", "content": "lanjut" }),
        ];
        let clean = sanitize(history);
        let roles: Vec<&str> = clean.iter().map(|m| m["role"].as_str().unwrap()).collect();
        assert_eq!(roles, ["user", "assistant", "tool", "tool", "user"]);
        assert_eq!(clean[3]["toolCallId"], "b");
        assert!(clean[3]["content"].as_str().unwrap().contains("interrupted"));
    }
}
