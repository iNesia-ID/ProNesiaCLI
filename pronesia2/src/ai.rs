//! Tab AI: chat dengan provider pilihan, tool Studio, mode direct/review/plan, kartu persetujuan.
//! Chat disimpan di projects/<id>/chats/<chat>.json dengan format pesan netral yang sama dengan v1.
use crate::agents;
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
    let has_agents = agents::enabled(&ctx.app.store).iter().any(|a| ctx.mode != "plan" || !a.writes());
    let agents_rule = if has_agents {
        "\n- Sub-agents: for broad reading of a large place, a review, or a long self-contained build, call delegate(agent, task) instead of doing it all here; the sub-agent returns a short report. Give it the full task, since it cannot see this chat, and check its report before you tell the user something is done. The built-in sub-agents are shown to the user as Penjelajah, Peninjau and Pembangun."
    } else {
        ""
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
         - For a flowchart or diagram (game loop, player journey, UI/screen flow, state machine, client-server sequence, architecture) call draw_flow: it draws on the Flow tab. Read a board with read_flow before changing it with mode \"merge\". Never draw diagrams as text.\n\
         - For jobs with 3+ stages, keep update_tasks current. Load a matching skill with read_skill before specialised work.\n\
         - Keep client and server responsibilities separate; validate everything the client sends to the server.\n\
         - After the work, save a short handoff with remember_work.{agents_rule}\n\n\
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

async fn ask_approval(app: &Arc<App>, run: &Arc<Run>, name: &str, args: &Value, agent: Option<&str>) -> String {
    let (tx, rx) = oneshot::channel();
    let id = new_id();
    app.ai.approvals.lock().unwrap().insert(id.clone(), (run.id.clone(), tx));
    let preview = match name {
        "run_luau" => clip(args["code"].as_str().unwrap_or(""), 4000),
        _ => clip(&serde_json::to_string_pretty(args).unwrap_or_default(), 4000),
    };
    let mut event = json!({ "kind": "approval", "id": id, "tool": name, "preview": preview });
    if let Some(agent) = agent {
        event["agent"] = json!(agent);
    }
    run.push(app, event);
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
        "draw_flow" | "read_flow" => args["board"].as_str().unwrap_or("").to_string(),
        "delegate" => format!(
            "{}: {}",
            args["agent"].as_str().unwrap_or("sub-agen"),
            clip(&args["task"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" "), 100)
        ),
        _ => String::new(),
    }
}

async fn run_loop(app: &Arc<App>, run: &Arc<Run>, options: SendOptions) -> R<()> {
    let ctx = ToolCtx { app: app.clone(), project: run.project.clone(), mode: options.mode.clone(), chat: Some(run.chat.clone()) };
    let mut definitions = main_definitions(app, &options.mode).await;
    for step in 0..MAX_STEPS {
        if step > 0 && step % 10 == 0 {
            // Server MCP Studio bisa baru diaktifkan di tengah run: muat ulang daftar tool sesekali.
            definitions = main_definitions(app, &options.mode).await;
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
            let message = execute_call(app, run, &ctx, &options, &definitions, call, None).await?;
            let mut chat = load_chat(app, &run.project, &run.chat)?;
            chat["messages"].as_array_mut().unwrap().push(message);
            chat["updatedAt"] = json!(now_iso());
            save_chat(app, &run.project, &chat)?;
        }
    }
    run.push(app, json!({ "kind": "notice", "text": format!("Berhenti setelah {MAX_STEPS} langkah. Kirim \"lanjut\" untuk meneruskan.") }));
    Ok(())
}

/// Tool untuk agen utama tab AI: semua tool, ditambah `delegate` kalau ada sub-agen yang boleh dipakai di mode ini
/// (mode plan: hanya sub-agen yang membaca).
async fn main_definitions(app: &App, mode: &str) -> Vec<Value> {
    let mut definitions = tools::all_definitions(app).await;
    let agents: Vec<agents::Agent> = agents::enabled(&app.store).into_iter().filter(|a| mode != "plan" || !a.writes()).collect();
    if !agents.is_empty() {
        definitions.push(agents::delegate_tool(&agents));
    }
    definitions
}

/// Satu panggilan tool dengan persetujuan, gambar dan event untuk jendela. Dipakai agen utama dan sub-agennya
/// (`agent` = sub-agen yang memanggil, ditampilkan di tab AI). Mengembalikan pesan tool.
async fn execute_call(
    app: &Arc<App>,
    run: &Arc<Run>,
    ctx: &ToolCtx,
    options: &SendOptions,
    definitions: &[Value],
    call: &Value,
    agent: Option<&agents::Agent>,
) -> R<Value> {
    let name = call["name"].as_str().unwrap_or("").to_string();
    let args = call["args"].clone();
    let call_id = call["id"].clone();
    let short = summary(&name, &args);
    let tag = |mut event: Value| {
        if let Some(agent) = agent {
            event["agent"] = json!(agent.name);
        }
        event
    };
    run.push(app, tag(json!({ "kind": "tool", "phase": "start", "id": call_id, "name": name, "summary": short })));
    let mut approval = Value::Null;
    let mut steps: Vec<Value> = Vec::new();
    let known = definitions.iter().any(|t| t["name"] == name.as_str());
    let outcome = if run.cancel.load(Ordering::Relaxed) {
        Err(ApiError::bad("Stopped by the user"))
    } else if !known && agent.is_some() {
        Err(ApiError::bad(format!("{name} is not available to the {} sub-agent.", agent.map(|a| a.name.as_str()).unwrap_or(""))))
    } else if name == "delegate" && agent.is_none() {
        match Box::pin(run_subagent(app, run, ctx, options, definitions, &args)).await {
            Ok((report, rows)) => {
                steps = rows;
                Ok(json!(report))
            }
            Err(error) => Err(error),
        }
    } else if tools::needs_approval(&name, definitions) && options.mode != "plan" {
        let allowed = load_chat(app, &run.project, &run.chat)?["permissions"][&name] == "allow";
        let decision = if allowed { "chat".to_string() } else { ask_approval(app, run, &name, &args, agent.map(|a| a.name.as_str())).await };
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
    if name == "update_tasks" && ok && agent.is_none() {
        run.push(app, json!({ "kind": "tasks", "tasks": args["tasks"] }));
    }
    let mut message = json!({ "role": "tool", "toolCallId": call_id, "name": name, "content": content, "summary": short });
    if !approval.is_null() {
        message["approval"] = approval;
    }
    if !images.is_empty() {
        message["images"] = json!(images);
    }
    if !steps.is_empty() {
        // Langkah sub-agen ikut disimpan supaya tetap terlihat saat chat dibuka lagi.
        message["steps"] = json!(steps);
    }
    run.push(
        app,
        tag(
            json!({ "kind": "tool", "phase": "end", "id": call_id, "name": name, "ok": ok, "summary": short, "result": clip(&content, 600), "images": images }),
        ),
    );
    Ok(message)
}

/// `delegate`: menjalankan satu sub-agen dengan pesan sendiri (ia tidak melihat chat ini) dan mengembalikan laporan
/// akhirnya sebagai hasil tool. Panggilan tool-nya lewat `execute_call`, jadi mode dan persetujuan sama persis dengan
/// agen utama; jendela menampilkannya di chat ini dengan nama sub-agen.
async fn run_subagent(app: &Arc<App>, run: &Arc<Run>, ctx: &ToolCtx, options: &SendOptions, definitions: &[Value], args: &Value) -> R<(String, Vec<Value>)> {
    let agent = agents::get(&app.store, args["agent"].as_str().unwrap_or(""))?;
    let task = args["task"].as_str().unwrap_or("").trim().to_string();
    check(!task.is_empty(), "delegate needs a task: write the complete task for the sub-agent")?;
    check(task.chars().count() <= 20_000, "The task is too long (max 20000 characters): pass only what the sub-agent needs")?;
    check(
        options.mode != "plan" || !agent.writes(),
        &format!("Plan mode is read-only: the {} sub-agent can change the place, so it is not available. Use a read-only sub-agent.", agent.name),
    )?;
    let context = clip(args["context"].as_str().unwrap_or("").trim(), 10_000);
    // Tool-nya: yang dimiliki agen utama sekarang, tanpa delegate (tidak bersarang) dan update_tasks (daftar tugas
    // chat), dibatasi daftar tool definisinya, dan hanya membaca untuk agen read.
    let tools: Vec<Value> = definitions
        .iter()
        .filter(|t| {
            let name = t["name"].as_str().unwrap_or("");
            name != "delegate" && name != "update_tasks" && agents::allows(&agent, name) && (agent.writes() || agents::read_only(t))
        })
        .cloned()
        .collect();
    let installed: Vec<Value> = crate::skills::list(&app.store, &run.project).unwrap_or_default();
    let mut skill_text = String::new();
    for skill in &agent.skills {
        if !installed.iter().any(|s| s["id"] == skill.as_str()) {
            skill_text.push_str(&format!("\n\n(Skill {skill} is not installed.)"));
            continue;
        }
        match crate::skills::read(&app.store, &run.project, skill) {
            Ok(text) => skill_text.push_str(&format!("\n\n## Skill {skill}\n{}", clip(&text, 15_000))),
            Err(e) => skill_text.push_str(&format!("\n\n(Skill {skill} could not be read: {})", e.message)),
        }
    }
    let docs: Vec<String> = app.store.list_docs(&run.project).unwrap_or_default().iter().filter_map(|d| d["name"].as_str().map(String::from)).collect();
    let writes = agent.writes() && options.mode != "plan";
    let mode_rule = if !writes {
        "You are read-only: you cannot change the place. Investigate and report."
    } else if options.mode == "direct" {
        "Changes you make are applied immediately (the user can undo in Studio). Some tools first ask the user for approval; if one is declined, do not retry it."
    } else {
        "Review mode: propose_change proposals wait for the user in the Changes tab (never say they are applied); tools that run code ask the user first, and a declined call must not be retried."
    };
    let mut parts = vec![
        format!("You are \"{}\", a sub-agent of the ProNesia assistant working inside the user's open Roblox Studio place ({}). The main assistant gave you one task. You cannot talk to the user and you do not see their chat: do the task with your tools, then end with one final report for the main assistant (no tool call in that last message).", agent.name, run.project),
        mode_rule.to_string(),
        "The ProNesiaCLI folder (ReplicatedStorage/ServerStorage) is the plugin's data, not game code: never edit it.".to_string(),
        format!("## Your instructions\n{}{skill_text}", agent.body),
    ];
    if !docs.is_empty() {
        parts.push(format!("Project documents: {} (read with read_doc when the task touches their topic).", docs.join(", ")));
    }
    if tools.iter().any(|t| t["name"] == "read_skill") {
        if let Ok(index) = crate::skills::index(&app.store, &run.project) {
            if !index.trim().is_empty() {
                parts.push(format!("ProNesia skills (read_skill(id) when the task matches one):\n{}", clip(&index, 4000)));
            }
        }
    }
    parts.push("Work efficiently: read only what the task needs (search first, then read the relevant lines). Your final report is short and concrete: what you found or did, with script paths and line numbers, what you could not do, and anything the main assistant must check. No greeting, no narration of your steps.".to_string());
    let system = parts.join("\n\n");
    let first = if context.is_empty() { task } else { format!("{task}\n\nContext from the main assistant:\n{context}") };
    let mut messages = vec![json!({ "role": "user", "content": first })];
    let mut steps: Vec<Value> = Vec::new();
    let mut limited = false;
    let mut report = String::new();
    for step in 0..=agent.steps {
        if run.cancel.load(Ordering::Relaxed) {
            return Err(ApiError::bad("Stopped by the user"));
        }
        let last = step == agent.steps;
        if last {
            limited = true;
            if let Some(tail) = messages.last_mut() {
                let text = format!(
                    "{}\n\n(Step limit reached. Do not call more tools: write your final report now, including what is still unfinished.)",
                    tail["content"].as_str().unwrap_or("")
                );
                tail["content"] = json!(text);
            }
        }
        let config = app.store.ai_config();
        let settings = Settings::from_config(&config, &options.provider, &options.model, &options.effort)?;
        let history = with_turn_images(app, &run.project, messages.clone());
        let offered: &[Value] = if last { &[] } else { &tools };
        let turn = providers::chat(&settings, &system, &history, offered, &mut |_: &str| {}).await?;
        let calls: Vec<Value> = if last { Vec::new() } else { turn.tool_calls.clone() };
        messages.push(json!({ "role": "assistant", "content": turn.content, "toolCalls": calls }));
        if calls.is_empty() {
            report = turn.content.trim().to_string();
            break;
        }
        for call in &calls {
            let message = execute_call(app, run, ctx, options, &tools, call, Some(&agent)).await?;
            let ok = !message["content"].as_str().unwrap_or("").starts_with("Error:");
            steps.push(json!({ "name": message["name"], "summary": message["summary"], "ok": ok, "images": message["images"] }));
            messages.push(message);
        }
    }
    if report.is_empty() {
        report = "(The sub-agent ended without a report.)".into();
    }
    let report = clip(&report, agents::REPORT_MAX);
    let count = steps.len();
    Ok((
        format!(
            "Report from the {} sub-agent ({count} tool call{}{}):\n\n{report}",
            agent.name,
            if count == 1 { "" } else { "s" },
            if limited { ", stopped at its step limit" } else { "" }
        ),
        steps
            .into_iter()
            .map(|mut s| {
                s["agent"] = json!(agent.name);
                s
            })
            .collect(),
    ))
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
