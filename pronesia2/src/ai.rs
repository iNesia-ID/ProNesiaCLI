//! Tab AI: chat dengan provider pilihan, tool Studio, mode direct/review/plan, kartu persetujuan.
//! Chat disimpan di projects/<id>/chats/<chat>.json dengan format pesan netral yang sama dengan v1.
use crate::agents;
use crate::app::App;
use crate::attachments;
use crate::chatctx;
use crate::hooks;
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
/// Pesan yang boleh menunggu di antrean satu chat selama AI masih menjawab (sama dengan v1).
pub const MAX_QUEUE: usize = 10;

pub struct Run {
    pub id: String,
    pub chat: String,
    pub project: String,
    pub events: Mutex<Vec<Value>>,
    pub status: Mutex<String>,
    pub cancel: AtomicBool,
    /// Ringkasan otomatis gagal sekali di jawaban ini: jangan dicoba lagi, pendekkan hasil tool saja.
    pub compact_failed: AtomicBool,
    /// Jawaban dari `pronesia2 ask` (tanpa jendela): hanya run seperti ini yang bisa diikuti lewat /ai/ask/poll.
    pub ask: AtomicBool,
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
    /// Antrean per chat (kunci project\0chat), hanya di memori seperti v1: aplikasi ditutup = antrean kosong.
    queues: Mutex<HashMap<String, Vec<Value>>>,
}

/// `pronesia2 ask`: tidak ada yang bisa menyetujui, jadi tool yang mengubah place ditolak kecuali diizinkan perintahnya.
#[derive(Clone, Default, Debug)]
pub struct Headless {
    pub allow: Vec<String>,
    pub allow_writes: bool,
}

#[derive(Clone, Default)]
pub struct SendOptions {
    pub text: String,
    pub provider: String,
    pub model: String,
    pub mode: String,
    pub effort: String,
    pub headless: Option<Headless>,
    /// Id lampiran (attachments.rs) untuk pesan ini.
    pub attachments: Vec<String>,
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
    let _ = std::fs::remove_file(archive_file(app, project, id)?);
    app.ai.queues.lock().unwrap().remove(&queue_key(project, id));
    app.hub.wake();
    Ok(())
}

pub fn rename_chat(app: &App, project: &str, id: &str, title: &str) -> R<()> {
    let mut chat = load_chat(app, project, id)?;
    chat["title"] = json!(clip(title.trim(), 120));
    save_chat(app, project, &chat)
}

/// Jangan mengarang, pakai ulang yang sudah ada, perbaiki akar masalah (permintaan Nesia 22 Des 2026). Dipakai di prompt
/// tab AI, sub-agen, petunjuk MCP dan berkas konteks terminal.
pub const GROUNDING_RULE: &str = "No guessing, no duplicates, no patches: \
(1) Never invent engine APIs, instance paths, script or module names, remotes, settings or results. Check them first with project_tree, search_scripts, read_script or read_roblox_doc, and say plainly what you could not verify. Never say something works or was tested unless a tool result showed it. \
(2) Before you write a new script, module, function, RemoteEvent or system, search the place for one that already does the job: search_scripts with the feature's key words and likely names, and project_tree of ServerScriptService, ReplicatedStorage, StarterPlayer and StarterGui. If one exists, reuse or extend it instead of making a second version, and tell the user which one you used. \
(3) Fix the root cause in the code that owns the behaviour. Do not hide a problem with a workaround: no extra script that undoes or overrides another script, no pcall or wait loop that swallows an error, no second handler for the same event, no hard-coded special case, no fix stacked on an earlier fix. If the right fix is bigger than what was asked, explain it and ask before doing it.";

fn system_prompt(ctx: &ToolCtx) -> String {
    let mode = match ctx.mode.as_str() {
        "plan" => "PLAN mode: read and analyse only. Do not change anything; end with a clear step-by-step plan the user can approve.",
        "direct" => {
            "DIRECT mode: propose_change and edit_script are applied at once (the user can undo in Studio). Still read before you edit and keep changes small and correct."
        }
        _ => "REVIEW mode: propose_change and edit_script only stage changes; the user applies them in the Changes tab. Never claim a pending change has been applied.",
    };
    let connected = if ctx.app.hub.is_connected(&ctx.project) {
        "Roblox Studio is connected for this place."
    } else {
        "Roblox Studio is NOT connected right now: Studio tools will fail until the user opens the place with the ProNesia Connector plugin. Docs, skills and memory still work."
    };
    // Alat pembuat aset Studio hanya ada kalau server MCP Studio aktif.
    let asset_rule = if ctx.app.studio_mcp.available() { format!("\n- {}", crate::studio_mcp::asset_rule("roblox_", "run_luau")) } else { String::new() };
    let skills = crate::skills::index(&ctx.app.store, &ctx.project).unwrap_or_default();
    // Aturan global, AGENTS.md dari folder Rojo dan dokumen yang disematkan, sama dengan memoryRules v1.
    let rules: String = crate::memory::rules(&ctx.app.store, &ctx.project).iter().map(|r| format!("\n\n{r}")).collect();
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
         - Before project work, call get_context (section \"work\") and project_map (every script, module, remote and who uses what), then project_tree for the area you work on. Never guess paths: search_scripts or project_tree first.\n\
         - {grounding_rule}\n\
         - {modern_rule}\n\
         - Read a script with read_script before changing it. To change part of a script, use edit_script with the exact lines to replace (it fills in expectedSource for you); use propose_change update_script with the full original source as expectedSource only to rewrite most of a script. Both compile the new code in Studio first and refuse code that does not compile; fix any warnings they return that are real mistakes (check_luau checks code without changing anything).\n\
         - Use edit_script or propose_change for script/instance/document edits; use run_luau only for builds or inspections the user asked for.\n\
         - GUI work (ScreenGui, HUD, shop, inventory, menu, popup, loading screen, buttons, any interface): use the RbxUI pipeline, never hand-written Instance.new UI code. read_skill(\"roblox-ui-studio\") once per chat; write the whole screen as one rbxui document; ui_check it; ui_install it (needs the user's approval). Existing GUI: ui_pull first, edit that JSON, install again. ui_examples has complete templates: start from the full JSON and adapt names, texts, colours and content instead of writing a thinner version. A finished screen looks like a hit game, never a bare box: styled header, real content (cards with icon, name, price and a button), the player's currency, depth (UICorner, UIStroke, UIGradient) in one palette and one FontFace. Then screenshot the viewport (StarterGui shows in edit mode), compare with the request and the checklist, fix and install again (2-4 rounds is normal). Images: rbxassetid://… or attachment:<id> of an image the user attached (uploaded to Roblox for them); text stays in TextLabels.\n\
         - Animation (walk, run, idle, attack, dance, emote, door/rig motions): read_skill(\"roblox-animation\") once, anim_rig to get the joint names, then anim_build with real keyframes (needs the user's approval). It saves like the Animation Editor and, when the ProNesia Animator plugin is installed, opens in its editor where the user can play, tweak and publish; anim_nesia drives that editor (status first).\n\
         - {docs_rule}\n\
         - {plugin_rule}\n\
         - You CAN test and look: playtest (start, stop, or test = play a few seconds, read the Output, stop), studio_output for prints/warnings/errors, studio_screenshot to see the viewport. After changing scripts, verify with playtest action \"test\" and fix errors your change caused (at most 2 rounds). For gameplay (a shop, a door, a quest, damage), check it as a player with run_scenario: walk_to the place, act through server/client code or studio input, expect the result; give it a name so it is saved, and run saved scenarios again (list_scenarios) after changing the scripts they cover. Take a screenshot when the user asks you to look or after visual builds. Before a 3D build, write the plan in one line (overall size W x H x D in studs, main parts, where it stands); after it, call inspect_build with expect = that size (and bottom = the ground height) and fix what it lists, then call studio_screenshot with views [\"all\"] and model = the built model, compare the sheet with the request or reference image part by part, and fix the differences (at most 3 rounds).\n\
         - For a flowchart or diagram (game loop, player journey, UI/screen flow, state machine, client-server sequence, architecture) call draw_flow: it draws on the Flow tab. Read a board with read_flow before changing it with mode \"merge\". Never draw diagrams as text.\n\
         - For jobs with 3+ stages, keep update_tasks current. Load a matching skill with read_skill before specialised work.\n\
         - Keep client and server responsibilities separate; validate everything the client sends to the server.\n\
         - Reference files: the user can attach images (shown to you), PDFs and text/code files (inside <attached_file> tags; call read_attachment for parts that were cut off). For files, follow what they specify. Never say you cannot see an attached image that was shown to you.\n\
         - {build_rule}{asset_rule}\n\
         - After the work, save a short handoff with remember_work.{agents_rule}\n\n\
         Enabled skills (id: when to use):\n{skills}{rules}",
        project = ctx.project,
        docs_rule = crate::robloxdocs::DOCS_RULE,
        grounding_rule = GROUNDING_RULE,
        modern_rule = crate::deprecated::MODERN_RULE,
        build_rule = crate::buildkit::rules("run_luau"),
        plugin_rule = crate::plugins::PLUGIN_RULE
    )
}

impl Ai {
    /// Per place: jawaban AI yang sedang berjalan, dan berapa yang menunggu persetujuan (untuk tab place).
    pub fn activity(&self) -> HashMap<String, (usize, usize)> {
        let runs = self.runs.lock().unwrap();
        let mut out: HashMap<String, (usize, usize)> = HashMap::new();
        for run in runs.values().filter(|r| *r.status.lock().unwrap() == "running") {
            out.entry(run.project.clone()).or_default().0 += 1;
        }
        for (run_id, _) in self.approvals.lock().unwrap().values() {
            if let Some(run) = runs.get(run_id) {
                out.entry(run.project.clone()).or_default().1 += 1;
            }
        }
        out
    }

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
    validate(app, &options)?;
    check(app.ai.active_run(chat_id).is_none(), "This chat is still answering. Stop it or wait.")?;
    let config = app.store.ai_config();
    // Lampiran: teks dimasukkan ke pesan, gambar dan PDF dikirim ke model (seperti v1).
    let composed = if options.attachments.is_empty() { None } else { Some(attachments::compose(&app.store, project, &options.attachments, &options.text)?) };
    let mut chat = load_chat(app, project, chat_id)?;
    let messages = chat["messages"].as_array_mut().ok_or_else(|| ApiError::bad("Chat file is damaged"))?;
    let first = messages.is_empty();
    // Hasil tool lama yang panjang dipendekkan sekaligus (jarang, supaya cache prompt provider tetap terpakai), seperti v1.
    let frozen = chatctx::freeze_history(messages, 2, chatctx::COMPACT_AT);
    // Gambar/PDF lampiran tetap terlihat di 2 pesan terbaru yang berlampiran; yang lebih lama diganti catatan (v1).
    let with_media: Vec<usize> = (0..messages.len()).filter(|&i| messages[i]["role"] == "user" && has_user_media(&messages[i])).collect();
    for &i in with_media.iter().take(with_media.len().saturating_sub(1)) {
        strip_user_media(
            &mut messages[i],
            "\n(reference images/PDFs attached earlier are no longer shown — ask the user to attach them again if you need them)",
        );
    }
    let message = match &composed {
        Some(c) => {
            let mut m = json!({ "role": "user", "content": c["content"], "display": c["display"], "attachments": c["attachments"] });
            for key in ["images", "docs"] {
                if c[key].as_array().is_some_and(|a| !a.is_empty()) {
                    m[key] = c[key].clone();
                }
            }
            m
        }
        None => json!({ "role": "user", "content": options.text }),
    };
    messages.push(message);
    if frozen && chat["context"].is_object() {
        chat["context"]["stale"] = json!(true);
    }
    if first || chat["title"] == "Chat baru" {
        let names =
            composed.as_ref().map(|c| c["attachments"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect::<Vec<_>>().join(", "));
        let title = options.text.lines().map(str::trim).find(|l| !l.is_empty()).map(String::from).or(names).unwrap_or_else(|| "Chat".into());
        chat["title"] = json!(clip(&title, 60));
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

    let run = new_run(app, project, chat_id);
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
        finish_run(&app, &run, status, json!({}));
    });
    Ok(id)
}

/// Tool yang mengubah place (seperti `gated` v1): perlu persetujuan, atau propose_change.
pub fn changes_place(name: &str, definitions: &[Value]) -> bool {
    tools::PROPOSALS.contains(&name) || tools::needs_approval(name, definitions)
}

fn headless_refusal(options: &SendOptions, name: &str, definitions: &[Value]) -> Option<String> {
    let headless = options.headless.as_ref()?;
    if !changes_place(name, definitions) || headless.allow_writes || headless.allow.iter().any(|a| tools::names_for(name).contains(&a.as_str())) {
        return None;
    }
    Some(format!(
        "{name} changes the place and this answer runs without the window (pronesia2 ask), so it is not allowed unless the command was started with --allow {name} or --allow-writes. Do not retry it; do what you can read-only and say which flag would allow it."
    ))
}

fn validate(app: &App, options: &SendOptions) -> R<()> {
    check(
        (!options.text.trim().is_empty() || !options.attachments.is_empty()) && options.text.chars().count() <= 100_000,
        "Write a message (max 100000 characters)",
    )?;
    check(options.attachments.len() <= attachments::MAX_ATTACHMENTS, &format!("Up to {} attachments per message", attachments::MAX_ATTACHMENTS))?;
    check(["direct", "review", "plan"].contains(&options.mode.as_str()), "Mode: direct, review or plan")?;
    // Validasi provider/model/kunci sebelum mulai, supaya galat langsung terlihat.
    Settings::from_config(&app.store.ai_config(), &options.provider, &options.model, &options.effort)?;
    Ok(())
}

fn new_run(app: &App, project: &str, chat_id: &str) -> Arc<Run> {
    let run = Arc::new(Run {
        id: new_id(),
        chat: chat_id.to_string(),
        project: project.to_string(),
        events: Mutex::new(Vec::new()),
        status: Mutex::new("running".into()),
        cancel: AtomicBool::new(false),
        compact_failed: AtomicBool::new(false),
        ask: AtomicBool::new(false),
    });
    let mut runs = app.ai.runs.lock().unwrap();
    // Simpan paling banyak 50 run selesai, seperti v1.
    if runs.len() >= 50 {
        let mut old: Vec<(i64, String)> = runs
            .iter()
            .filter(|(_, r)| *r.status.lock().unwrap() != "running")
            .map(|(k, r)| (r.events.lock().unwrap().first().and_then(|e| e["at"].as_i64()).unwrap_or(0), k.clone()))
            .collect();
        old.sort();
        let extra = runs.len() - 49;
        for (_, key) in old.into_iter().take(extra) {
            runs.remove(&key);
        }
    }
    runs.insert(run.id.clone(), run.clone());
    run
}

/// Kirim, atau taruh di antrean kalau chat ini masih menjawab. Pesan di antrean dikirim otomatis setelah jawaban selesai.
pub fn send_or_queue(app: &Arc<App>, project: &str, chat_id: &str, options: SendOptions) -> R<Value> {
    validate(app, &options)?;
    load_chat(app, project, chat_id)?;
    if app.ai.active_run(chat_id).is_none() {
        return Ok(json!({ "run": send(app, project, chat_id, options)? }));
    }
    let key = queue_key(project, chat_id);
    let mut queues = app.ai.queues.lock().unwrap();
    let list = queues.entry(key).or_default();
    check(list.len() < MAX_QUEUE, &format!("Up to {MAX_QUEUE} messages can wait. Send the rest after this answer."))?;
    for key in &options.attachments {
        attachments::meta(&app.store, project, key)?;
    }
    let item = json!({ "id": new_id(), "at": now_iso(), "text": options.text, "provider": options.provider, "model": options.model,
        "mode": options.mode, "effort": options.effort, "attachments": options.attachments });
    list.push(item.clone());
    let position = list.len();
    drop(queues);
    announce_queue(app, project, chat_id);
    Ok(json!({ "queued": true, "queueId": item["id"], "position": position }))
}

fn queue_key(project: &str, chat: &str) -> String {
    format!("{project}\u{0}{chat}")
}

/// Antrean seperti yang ditampilkan panel.
pub fn queue_view(app: &App, project: &str, chat_id: &str) -> Value {
    let queues = app.ai.queues.lock().unwrap();
    let list = queues.get(&queue_key(project, chat_id)).cloned().unwrap_or_default();
    json!(list
        .iter()
        .map(|q| json!({ "id": q["id"], "text": clip(q["text"].as_str().unwrap_or(""), 300), "at": q["at"], "attachments": q["attachments"].as_array().map(|a| a.len()).unwrap_or(0) }))
        .collect::<Vec<_>>())
}

fn announce_queue(app: &App, project: &str, chat_id: &str) {
    if let Some(run) = app.ai.latest_run(chat_id) {
        run.push(app, json!({ "kind": "queue", "items": queue_view(app, project, chat_id) }));
    }
    app.hub.wake();
}

/// Hapus satu pesan dari antrean (atau semuanya kalau id kosong). Mengembalikan teks yang dihapus.
pub fn unqueue(app: &App, project: &str, chat_id: &str, id: &str) -> Vec<Value> {
    let key = queue_key(project, chat_id);
    let mut queues = app.ai.queues.lock().unwrap();
    let list = queues.remove(&key).unwrap_or_default();
    let (removed, keep): (Vec<Value>, Vec<Value>) = list.into_iter().partition(|q| id.is_empty() || q["id"] == id);
    if !keep.is_empty() {
        queues.insert(key, keep);
    }
    drop(queues);
    if !removed.is_empty() {
        announce_queue(app, project, chat_id);
    }
    removed.iter().map(|q| returned_item(app, project, q)).collect()
}

/// Pesan antrean yang dikembalikan ke panel, dengan lampirannya supaya bisa dikirim lagi.
fn returned_item(app: &App, project: &str, item: &Value) -> Value {
    let rows: Vec<Value> = item["attachments"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|id| attachments::meta(&app.store, project, id.as_str().unwrap_or("")).ok())
        .map(|m| json!({ "id": m["id"], "name": m["name"], "kind": m["kind"], "sizeLabel": m["sizeLabel"] }))
        .collect();
    json!({ "id": item["id"], "text": item["text"], "attachments": rows })
}

/// Akhir sebuah run. Selesai normal: pesan pertama di antrean langsung dikirim dan event done menyebut run berikutnya.
/// Dihentikan atau galat: antrean dikembalikan ke panel (returned) supaya teksnya tidak hilang dan tidak ada yang jalan
/// setelah Stop.
fn finish_run(app: &Arc<App>, run: &Arc<Run>, status: &str, mut done: Value) {
    *run.status.lock().unwrap() = status.to_string();
    done["kind"] = json!("done");
    done["status"] = json!(status);
    if status == "done" {
        let next = {
            let mut queues = app.ai.queues.lock().unwrap();
            let key = queue_key(&run.project, &run.chat);
            let item = queues.get_mut(&key).filter(|l| !l.is_empty()).map(|l| l.remove(0));
            if queues.get(&key).is_some_and(|l| l.is_empty()) {
                queues.remove(&key);
            }
            item
        };
        if let Some(item) = next {
            let s = |k: &str| item[k].as_str().unwrap_or("").to_string();
            let ids = item["attachments"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
            let options = SendOptions {
                text: s("text"),
                provider: s("provider"),
                model: s("model"),
                mode: s("mode"),
                effort: s("effort"),
                headless: None,
                attachments: ids,
            };
            match send(app, &run.project, &run.chat, options) {
                Ok(next) => {
                    done["next"] = json!(next);
                    done["sent"] = json!(item["text"]);
                }
                Err(error) => {
                    run.push(app, json!({ "kind": "error", "text": format!("Pesan di antrean tidak terkirim: {}", error.message) }));
                    done["returned"] = json!([returned_item(app, &run.project, &item)]);
                    done["returned"].as_array_mut().unwrap().extend(unqueue(app, &run.project, &run.chat, ""));
                }
            }
        }
    } else {
        let returned = unqueue(app, &run.project, &run.chat, "");
        if !returned.is_empty() {
            done["returned"] = json!(returned);
        }
    }
    done["queue"] = queue_view(app, &run.project, &run.chat);
    run.push(app, done);
}

async fn ask_approval(app: &Arc<App>, run: &Arc<Run>, name: &str, args: &Value, agent: Option<&str>) -> String {
    let (tx, rx) = oneshot::channel();
    let id = new_id();
    app.ai.approvals.lock().unwrap().insert(id.clone(), (run.id.clone(), tx));
    let preview = match name {
        "run_luau" => clip(args["code"].as_str().unwrap_or(""), 4000),
        // Kartu izin GUI: nama layar dulu, lalu dokumennya (rapi) supaya pengguna tahu apa yang dipasang.
        "ui_install" => match crate::rbxui::parse_doc(&args["rbxui"]) {
            Ok((doc, _)) => {
                let names: Vec<&str> = doc["screens"].as_array().map(|s| s.iter().filter_map(|g| g["Name"].as_str()).collect()).unwrap_or_default();
                let images = crate::rbxui::image_refs(&doc).len();
                let mut head = format!("ScreenGui di StarterGui: {}", names.join(", "));
                if images > 0 {
                    head.push_str(&format!("\n{images} gambar lampiran akan diunggah ke Roblox atas nama akun Studio."));
                }
                clip(&format!("{head}\n\n{}", serde_json::to_string_pretty(&doc).unwrap_or_default()), 4000)
            }
            Err(e) => clip(&format!("{}\n\n{}", e.message, args["rbxui"].as_str().map(String::from).unwrap_or_else(|| args["rbxui"].to_string())), 4000),
        },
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
        "propose_change" | "edit_script" => clip(args["reason"].as_str().unwrap_or(""), 100),
        "read_doc" => args["name"].as_str().unwrap_or("").to_string(),
        "read_skill" | "read_skill_file" => args["id"].as_str().unwrap_or("").to_string(),
        "playtest" => args["action"].as_str().unwrap_or("").to_string(),
        "run_scenario" => args["name"].as_str().unwrap_or("").to_string(),
        "anim_nesia" => [args["operation"].as_str().unwrap_or(""), args["action"].as_str().unwrap_or("")]
            .iter()
            .filter(|w| !w.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" "),
        "draw_flow" | "read_flow" => args["board"].as_str().unwrap_or("").to_string(),
        "delegate" => format!(
            "{}: {}",
            args["agent"].as_str().unwrap_or("sub-agen"),
            clip(&args["task"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" "), 100)
        ),
        _ => String::new(),
    }
}

fn media_rejected(message: &str) -> bool {
    let lower = message.to_lowercase();
    ["image", "vision", "multimodal", "content type", "unsupported", "pdf", "document", "file"].iter().any(|w| lower.contains(w))
}

/// Lepas semua gambar/PDF dari chat (lampiran pengguna dan screenshot tool), dengan catatan untuk model.
/// Mengembalikan true kalau ada lampiran pengguna yang dilepas.
fn drop_media(app: &App, run: &Run) -> R<bool> {
    let mut chat = load_chat(app, &run.project, &run.chat)?;
    let mut user_media = false;
    for m in chat["messages"].as_array_mut().into_iter().flatten() {
        if m["role"] == "user" && has_user_media(m) {
            user_media = true;
            strip_user_media(
                m,
                "\n(The attached images/PDFs could not be shown: this model cannot read them. Tell the user to pick a vision model, e.g. GPT-4o/Claude/Gemini.)",
            );
        } else if m["role"] == "tool" && m["images"].as_array().is_some_and(|a| !a.is_empty()) && m["noVision"] != true {
            // Gambarnya tetap untuk panel; model hanya mendapat catatan.
            m["noVision"] = json!(true);
            let content = format!(
                "{}\n(The screenshot was not shown: this model cannot read images. Use a vision model, e.g. GPT-4o/Claude/Gemini, to check visuals.)",
                m["content"].as_str().unwrap_or("")
            );
            m["content"] = json!(content);
        }
    }
    save_chat(app, &run.project, &chat)?;
    Ok(user_media)
}

async fn run_loop(app: &Arc<App>, run: &Arc<Run>, options: SendOptions) -> R<()> {
    let ctx = ToolCtx { app: app.clone(), project: run.project.clone(), mode: options.mode.clone(), chat: Some(run.chat.clone()) };
    let last_docs = load_chat(app, &run.project, &run.chat)?["messages"]
        .as_array()
        .and_then(|m| m.last())
        .is_some_and(|m| m["docs"].as_array().is_some_and(|d| !d.is_empty()));
    if last_docs && !attachments::PDF_PROVIDERS.contains(&options.provider.as_str()) {
        let name = providers::find(&options.provider).map(|p| p.name).unwrap_or("Provider ini");
        run.push(
            app,
            json!({ "kind": "notice", "text": format!("{name} tidak bisa membaca PDF. Pakai Claude, OpenAI atau OpenRouter, atau lampirkan halamannya sebagai gambar / teksnya sebagai .txt.") }),
        );
    }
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
        if auto_compact(&config) {
            keep_room(app, run, &config, &options).await?;
        }
        if run.cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        let mut chat = load_chat(app, &run.project, &run.chat)?;
        let history = with_turn_images(app, &run.project, sanitize(chat["messages"].as_array().cloned().unwrap_or_default()));
        let system = system_prompt(&ctx);
        let pusher = run.clone();
        let app_for_text = app.clone();
        let mut on_text = move |delta: &str| pusher.push(&app_for_text, json!({ "kind": "text", "text": delta }));
        let turn = match providers::chat(&settings, &system, &history, &definitions, &mut on_text).await {
            Ok(turn) => turn,
            // Model tanpa vision menolak gambar/PDF: jawab lagi tanpa itu (seperti v1).
            Err(error) if history.iter().any(|m| m["imageData"].is_array() || m["docData"].is_array()) && media_rejected(&error.message) => {
                let user_media = drop_media(app, run)?;
                run.push(
                    app,
                    json!({ "kind": "notice", "text": if user_media {
                        "Model ini tidak bisa membaca gambar/PDF yang dilampirkan, jadi dilewati. Pilih model vision (GPT-4o, Claude, Gemini) untuk memakainya."
                    } else {
                        "Model ini tidak bisa membaca gambar, jadi screenshot dilewati."
                    } }),
                );
                // Muat ulang supaya catatan dari drop_media ikut tersimpan bersama jawaban.
                chat = load_chat(app, &run.project, &run.chat)?;
                let history = with_turn_images(app, &run.project, sanitize(chat["messages"].as_array().cloned().unwrap_or_default()));
                providers::chat(&settings, &system, &history, &definitions, &mut on_text).await?
            }
            Err(error) => return Err(error),
        };
        let mut assistant =
            json!({ "role": "assistant", "content": turn.content, "toolCalls": turn.tool_calls, "usage": turn.usage, "mode": options.mode, "run": run.id });
        if !turn.thinking.is_empty() {
            assistant["thinking"] = json!(turn.thinking);
        }
        chat["messages"].as_array_mut().unwrap().push(assistant);
        chat["updatedAt"] = json!(now_iso());
        // Yang dihitung provider untuk permintaan ini = konteks yang terpakai (meteran di panel).
        let input = turn.usage["input"].as_u64().unwrap_or(0);
        if input > 0 {
            let used = input + turn.usage["output"].as_u64().unwrap_or(0);
            chat["context"] = chatctx::measure_context(chat["messages"].as_array().unwrap(), used);
        }
        save_chat(app, &run.project, &chat)?;
        if turn.tool_calls.is_empty() {
            answer_done(app, run, &turn.content).await;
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
    let last = load_chat(app, &run.project, &run.chat)?["messages"]
        .as_array()
        .and_then(|m| m.iter().rev().find(|m| m["role"] == "assistant").map(|m| m["content"].as_str().unwrap_or("").to_string()))
        .unwrap_or_default();
    answer_done(app, run, &last).await;
    Ok(())
}

/// Hook `answer_done`: keluarannya tampil sebagai catatan di bawah jawaban; tidak pernah mengubah jawaban.
async fn answer_done(app: &Arc<App>, run: &Run, answer: &str) {
    let done = hooks::run(app, &run.project, "answer_done", &hooks::Ctx { answer, chat: &run.chat, ..Default::default() }).await;
    let text = hooks::notes_text(&done.notes);
    if !text.is_empty() {
        run.push(app, json!({ "kind": "notice", "text": format!("Hook: {}", clip(&text, 1500)) }));
    }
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
    let mut hook_note = String::new();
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
    } else if let Some(refusal) = headless_refusal(options, &name, definitions) {
        Err(ApiError::bad(refusal))
    } else if options.headless.is_some() {
        // Diizinkan perintahnya (--allow / --allow-writes), atau tool yang hanya membaca: tidak ada yang perlu ditanya.
        hooked(app, run, ctx, definitions, &name, &args, &mut hook_note).await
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
            hooked(app, run, ctx, definitions, &name, &args, &mut hook_note).await
        }
    } else {
        hooked(app, run, ctx, definitions, &name, &args, &mut hook_note).await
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
            (true, tools::result_text_limit(&value, tools::result_limit(&name)))
        }
        Err(error) => (false, format!("Error: {}", error.message)),
    };
    let content = if hook_note.is_empty() {
        content
    } else {
        let who = agent.map(|a| format!(" ({})", a.name)).unwrap_or_default();
        run.push(app, json!({ "kind": "notice", "text": format!("Hook{who}: {}", clip(&hook_note, 400)) }));
        format!("{content}\n\nHooks of this place:\n{hook_note}")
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

/// Satu tool dengan hook place ini: `before_tool` bisa memblokir, keluaran `after_change` ditambahkan ke hasilnya
/// (sama dengan v1). Proposal di mode Tinjau belum mengubah place, jadi tidak memicu `after_change`.
async fn hooked(app: &Arc<App>, run: &Run, ctx: &ToolCtx, definitions: &[Value], name: &str, args: &Value, note: &mut String) -> R<Value> {
    let changing = changes_place(name, definitions);
    if ctx.mode == "plan" && (changing || tools::CHANGING.contains(&name)) {
        // Mode Rencana menolaknya sebelum hook mana pun berjalan.
        return ctx.execute(name, args).await;
    }
    let before = hooks::run(app, &run.project, "before_tool", &hooks::Ctx { tool: name, args: Some(args), changing, ..Default::default() }).await;
    *note = hooks::notes_text(&before.notes);
    if before.blocked {
        return Err(ApiError::bad(format!(
            "Blocked by a hook of this place: {}. Do not retry the same call; change the approach or tell the user.",
            before.reason
        )));
    }
    let result = ctx.execute(name, args).await;
    if result.is_ok() && changing && !(tools::PROPOSALS.contains(&name) && ctx.mode != "direct") {
        let after = hooks::run(app, &run.project, "after_change", &hooks::Ctx { tool: name, args: Some(args), changing: true, ..Default::default() }).await;
        let text = hooks::notes_text(&after.notes);
        if !text.is_empty() {
            *note = if note.is_empty() { text } else { format!("{note}\n{text}") };
        }
    }
    result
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
        "Review mode: propose_change and edit_script proposals wait for the user in the Changes tab (never say they are applied); tools that run code ask the user first, and a declined call must not be retried."
    };
    let mut parts = vec![
        format!("You are \"{}\", a sub-agent of the ProNesia assistant working inside the user's open Roblox Studio place ({}). The main assistant gave you one task. You cannot talk to the user and you do not see their chat: do the task with your tools, then end with one final report for the main assistant (no tool call in that last message).", agent.name, run.project),
        mode_rule.to_string(),
        "The ProNesiaCLI folder (ReplicatedStorage/ServerStorage) is the plugin's data, not game code: never edit it.".to_string(),
        format!("## Your instructions\n{}{skill_text}", agent.body),
        GROUNDING_RULE.to_string(),
        crate::deprecated::MODERN_RULE.to_string(),
    ];
    if !docs.is_empty() {
        parts.push(format!("Project documents: {} (read with read_doc when the task touches their topic).", docs.join(", ")));
    }
    parts.extend(crate::memory::rules(&app.store, &run.project));
    if tools.iter().any(|t| t["name"] == "read_roblox_doc" || t["name"] == "search_roblox_docs") {
        parts.push(crate::robloxdocs::DOCS_RULE.to_string());
    }
    if tools.iter().any(|t| t["name"] == "run_luau" || t["name"] == "roblox_execute_luau") {
        let tool = if tools.iter().any(|t| t["name"] == "run_luau") { "run_luau" } else { "roblox_execute_luau" };
        parts.push(crate::buildkit::rules(tool));
    }
    if tools.iter().any(|t| t["name"] == "manage_hosted_plugin" || t["name"] == "list_hosted_plugins") {
        parts.push(crate::plugins::PLUGIN_RULE.to_string());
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

fn has_user_media(message: &Value) -> bool {
    message["images"].as_array().is_some_and(|a| !a.is_empty()) || message["docs"].as_array().is_some_and(|a| !a.is_empty())
}

/// Lepas gambar/PDF lampiran dari pesan pengguna dan beri catatan untuk model (daftar lampiran tetap untuk panel).
fn strip_user_media(message: &mut Value, note: &str) {
    if let Some(object) = message.as_object_mut() {
        object.remove("images");
        object.remove("docs");
    }
    let content = format!("{}{note}", message["content"].as_str().unwrap_or(""));
    message["content"] = json!(content);
}

/// Gambar dan PDF untuk model. Lampiran pengguna (paling banyak di 2 pesan terbaru, lihat send) selalu dikirim;
/// screenshot dari tool hanya sejak pesan pengguna terakhir (giliran ini saja, maks 3), supaya riwayat tetap ringan.
fn with_turn_images(app: &App, project: &str, mut history: Vec<Value>) -> Vec<Value> {
    for message in history.iter_mut().filter(|m| m["role"] == "user" && has_user_media(m)) {
        let images: Vec<Value> = message["images"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| crate::screens::load_for_model(&app.store, project, i["id"].as_str().unwrap_or("")))
            .collect();
        let docs: Vec<Value> = message["docs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|d| {
                let data = attachments::pdf_data(&app.store, project, d["id"].as_str().unwrap_or("")).ok()?;
                Some(json!({ "name": d["name"], "data": data }))
            })
            .collect();
        if !images.is_empty() {
            message["imageData"] = Value::Array(images);
        }
        if !docs.is_empty() {
            message["docData"] = Value::Array(docs);
        }
    }
    let start = history.iter().rposition(|m| m["role"] == "user").unwrap_or(0);
    let mut budget = 3;
    for message in history[start..].iter_mut().rev() {
        if message["role"] != "tool" || budget == 0 || message["noVision"] == true {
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

// ---------- Konteks: ringkas, meteran, cabang, cari, ekspor, statistik ----------

/// Ringkas otomatis (bawaan nyala): sebelum tiap permintaan model, pesan lama diringkas saat konteks ~80% penuh.
pub fn auto_compact(config: &Value) -> bool {
    config["defaults"]["autoCompact"] != json!(false)
}

pub fn window_info(config: &Value, provider: &str, model: &str) -> Value {
    chatctx::context_window(provider, model, &config["contextWindows"])
}

/// Meteran konteks sebuah chat (null kalau chat belum punya provider dan model).
pub fn meter(app: &App, chat: &Value) -> Value {
    let (Some(provider), Some(model)) = (chat["provider"].as_str(), chat["model"].as_str()) else { return Value::Null };
    if provider.is_empty() || model.is_empty() {
        return Value::Null;
    }
    chatctx::context_status(chat, &window_info(&app.store.ai_config(), provider, model))
}

pub fn set_auto_compact(app: &App, enabled: bool) -> R<Value> {
    let mut config = app.store.ai_config();
    config["defaults"]["autoCompact"] = json!(enabled);
    app.store.save_ai_config(&config)?;
    Ok(json!({ "autoCompact": enabled }))
}

/// Ukuran konteks yang diketik pengguna untuk satu model (0 = kembali ke perkiraan).
pub fn set_context_window(app: &App, provider: &str, model: &str, size: u64) -> R<Value> {
    let provider = providers::find(provider)?.id;
    let model = model.trim();
    check(!model.is_empty() && model.chars().count() <= 300, "Choose a model")?;
    check(size == 0 || (1000..=10_000_000).contains(&size), "Context size must be 1000 to 10000000 tokens (0 = estimate)")?;
    let mut config = app.store.ai_config();
    if !config["contextWindows"].is_object() {
        config["contextWindows"] = json!({});
    }
    let key = format!("{provider}|{model}");
    if size > 0 {
        config["contextWindows"][&key] = json!(size);
    } else {
        config["contextWindows"].as_object_mut().unwrap().remove(&key);
    }
    app.store.save_ai_config(&config)?;
    Ok(window_info(&config, provider, model))
}

fn archive_file(app: &App, project: &str, id: &str) -> R<std::path::PathBuf> {
    Ok(app.store.chats_dir(project)?.join(format!("{}.archive.jsonl", safe_id(id)?)))
}

/// Pesan yang sudah diringkas, disimpan utuh di <chat>.archive.jsonl (sama dengan v1) untuk ekspor dan statistik.
pub fn archived(app: &App, project: &str, id: &str) -> Vec<Value> {
    let Ok(file) = archive_file(app, project, id) else { return Vec::new() };
    std::fs::read_to_string(file).unwrap_or_default().lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()).filter(|m| m.is_object()).collect()
}

fn archive(app: &App, project: &str, id: &str, messages: &[Value]) -> R<()> {
    use std::io::Write;
    let mut lines = String::new();
    for m in messages.iter().filter(|m| !chatctx::truthy(&m["compact"])) {
        let mut copy = m.clone();
        if let Some(object) = copy.as_object_mut() {
            for key in ["images", "docs", "thinking"] {
                object.remove(key);
            }
        }
        lines.push_str(&copy.to_string());
        lines.push('\n');
    }
    if !lines.is_empty() {
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(archive_file(app, project, id)?)?;
        file.write_all(lines.as_bytes())?;
    }
    Ok(())
}

/// Ringkas messages[0..cut) dengan model chat. Mengembalikan jumlah pesan yang diringkas dan ringkasannya.
async fn summarize(app: &App, project: &str, chat_id: &str, settings: &Settings, cut: usize, instructions: &str) -> R<(usize, String)> {
    let chat = load_chat(app, project, chat_id)?;
    let messages = chat["messages"].as_array().cloned().unwrap_or_default();
    let request = chatctx::compact_request(&messages[..cut.min(messages.len())], instructions);
    let turn = providers::chat(settings, chatctx::COMPACT_SYSTEM, &request, &[], &mut |_: &str| {}).await?;
    let summary = turn.content.trim().to_string();
    check(!summary.is_empty(), "The model returned an empty summary")?;
    // Muat ulang: chat bisa berubah selama model meringkas (misalnya diganti nama).
    let mut chat = load_chat(app, project, chat_id)?;
    let messages = chat["messages"].as_array_mut().ok_or_else(|| ApiError::bad("Chat file is damaged"))?;
    let (removed, count) = chatctx::apply_summary(messages, cut, &summary, &now_iso());
    archive(app, project, chat_id, &removed)?;
    let input = turn.usage["input"].as_f64().unwrap_or(0.0);
    let output = turn.usage["output"].as_f64().unwrap_or(0.0);
    let old = &chat["compactUsage"];
    let add = |key: &str, value: f64| chatctx::number(old[key].as_f64().unwrap_or(0.0) + value);
    chat["compactUsage"] = json!({ "input": add("input", input), "cached": add("cached", 0.0), "written": add("written", 0.0), "output": add("output", output), "steps": add("steps", 1.0) });
    chat["compactions"] = json!(chat["compactions"].as_u64().unwrap_or(0) + 1);
    if !chat["context"].is_object() {
        chat["context"] = json!({});
    }
    chat["context"]["stale"] = json!(true);
    chat["updatedAt"] = json!(now_iso());
    save_chat(app, project, &chat)?;
    Ok((count, summary))
}

/// Sebelum tiap permintaan model sebuah jawaban: sisakan ruang di jendela konteks.
async fn keep_room(app: &Arc<App>, run: &Arc<Run>, config: &Value, options: &SendOptions) -> R<()> {
    let info = window_info(config, &options.provider, &options.model);
    let window = info["window"].as_f64().unwrap_or(0.0);
    let used = |chat: &Value| chatctx::context_status(chat, &info)["used"].as_f64().unwrap_or(0.0);
    let chat = load_chat(app, &run.project, &run.chat)?;
    if used(&chat) < window * chatctx::AUTO_COMPACT_AT {
        return Ok(());
    }
    let messages = chat["messages"].as_array().cloned().unwrap_or_default();
    let cut = chatctx::turn_cut(&messages, 1);
    if !run.compact_failed.load(Ordering::Relaxed) && messages[..cut].iter().any(|m| !chatctx::truthy(&m["compact"])) {
        let percent = chatctx::context_status(&chat, &info)["percent"].clone();
        run.push(app, json!({ "kind": "notice", "text": format!("Konteks sudah {percent}% penuh. Pesan lama diringkas dulu supaya jawabannya muat.") }));
        run.push(app, json!({ "kind": "status", "text": "Meringkas pesan lama…" }));
        let settings = Settings::from_config(config, &options.provider, &options.model, "")?;
        match summarize(app, &run.project, &run.chat, &settings, cut, "").await {
            Ok((count, summary)) => {
                let chat = load_chat(app, &run.project, &run.chat)?;
                run.push(app, json!({ "kind": "compacted", "count": count, "summary": summary, "auto": true, "context": meter(app, &chat) }));
            }
            Err(error) => {
                run.compact_failed.store(true, Ordering::Relaxed);
                run.push(
                    app,
                    json!({ "kind": "notice", "text": format!("Pesan lama tidak bisa diringkas ({}). Hasil tool lama dipendekkan saja.", error.message) }),
                );
            }
        }
    }
    let mut chat = load_chat(app, &run.project, &run.chat)?;
    if used(&chat) >= window * chatctx::AUTO_COMPACT_AT {
        let messages = chat["messages"].as_array_mut().unwrap();
        let shortened = chatctx::freeze_history(messages, 1, 0) || chatctx::shorten_current(messages, 4) > 0;
        if shortened {
            if !chat["context"].is_object() {
                chat["context"] = json!({});
            }
            chat["context"]["stale"] = json!(true);
            save_chat(app, &run.project, &chat)?;
        }
    }
    Ok(())
}

/// Tombol Ringkas (/compact v1): ringkas semua pesan sebelum giliran terakhir. Berjalan seperti jawaban, dengan event.
pub fn compact(app: &Arc<App>, project: &str, chat_id: &str, provider: &str, model: &str, instructions: &str) -> R<String> {
    let chat = load_chat(app, project, chat_id)?;
    check(app.ai.active_run(chat_id).is_none(), "Wait for the answer to finish, then compact")?;
    check(instructions.chars().count() <= 2000, "Instructions: max 2000 characters")?;
    let provider = if provider.is_empty() { chat["provider"].as_str().unwrap_or("") } else { provider }.to_string();
    let model = if model.trim().is_empty() { chat["model"].as_str().unwrap_or("") } else { model }.trim().to_string();
    let settings = Settings::from_config(&app.store.ai_config(), &provider, &model, "")?;
    let messages = chat["messages"].as_array().cloned().unwrap_or_default();
    let cut = chatctx::turn_cut(&messages, 1);
    check(messages[..cut].iter().any(|m| !chatctx::truthy(&m["compact"])), "Nothing to compact yet: the chat has only one turn")?;
    let run = new_run(app, project, chat_id);
    run.push(app, json!({ "kind": "status", "text": "Meringkas…" }));
    let id = run.id.clone();
    let (app, instructions) = (app.clone(), instructions.to_string());
    tokio::spawn(async move {
        match summarize(&app, &run.project, &run.chat, &settings, cut, &instructions).await {
            Ok((count, summary)) => {
                let context = load_chat(&app, &run.project, &run.chat).map(|c| meter(&app, &c)).unwrap_or(Value::Null);
                run.push(&app, json!({ "kind": "compacted", "count": count, "summary": summary, "context": context }));
                if run.cancel.load(Ordering::Relaxed) {
                    finish_run(&app, &run, "stopped", json!({ "compacted": true }));
                } else {
                    finish_run(&app, &run, "done", json!({ "compacted": true }));
                }
            }
            Err(error) => {
                run.push(&app, json!({ "kind": "error", "text": format!("Gagal meringkas: {}", error.message) }));
                finish_run(&app, &run, "error", json!({ "compacted": false }));
            }
        }
    });
    Ok(id)
}

/// Cabang: chat baru berisi semua pesan sampai akhir jawaban yang memuat pesan `index` (-1 = semuanya).
pub fn branch(app: &App, project: &str, chat_id: &str, index: i64) -> R<Value> {
    let chat = load_chat(app, project, chat_id)?;
    let messages = chat["messages"].as_array().cloned().unwrap_or_default();
    let at = if index < 0 { messages.len() as i64 - 1 } else { index };
    let copy = chatctx::branch_messages(&messages, at).filter(|m| !m.is_empty()).ok_or_else(|| ApiError::bad("Pick a message to branch from"))?;
    let now = now_iso();
    let title = format!("{} (cabang)", chat["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Chat"));
    let branch = json!({ "id": new_id(), "title": clip(&title, 80), "createdAt": now, "updatedAt": now, "provider": chat["provider"], "model": chat["model"],
        "mode": chat["mode"], "branchOf": { "chatId": chat["id"], "index": at }, "messages": copy, "permissions": {} });
    save_chat(app, project, &branch)?;
    app.hub.wake();
    Ok(json!({ "chatId": branch["id"], "title": branch["title"], "messages": copy.len() }))
}

/// Cari teks di semua chat place ini (judul dan pesan).
pub fn search(app: &App, project: &str, query: &str) -> R<Value> {
    let query = query.trim();
    check(query.chars().count() >= 2 && query.chars().count() <= 200, "Type at least 2 characters")?;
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
        if let Some(found) = chatctx::search_chat(&chat, query) {
            let mut row =
                json!({ "id": chat["id"], "title": chat["title"], "updatedAt": chat["updatedAt"], "provider": chat["provider"], "model": chat["model"] });
            for (key, value) in found.as_object().into_iter().flatten() {
                row[key] = value.clone();
            }
            rows.push(row);
        }
    }
    rows.sort_by(|a, b| b["updatedAt"].as_str().unwrap_or("").cmp(a["updatedAt"].as_str().unwrap_or("")));
    rows.truncate(50);
    Ok(json!({ "query": query, "chats": rows }))
}

/// Ekspor chat (termasuk pesan yang sudah diringkas) ke dokumen Markdown baru di tab Dokumen.
pub fn export(app: &App, project: &str, chat_id: &str, name: &str) -> R<Value> {
    let chat = load_chat(app, project, chat_id)?;
    let wanted = chatctx::export_name(chat["title"].as_str().unwrap_or(""), &clip(name, 80));
    let taken: Vec<String> = app.store.list_docs(project)?.iter().filter_map(|d| d["name"].as_str().map(|n| n.to_lowercase())).collect();
    let mut doc = crate::store::doc_name(&wanted)?;
    let (base, ext) = match doc.rfind('.') {
        Some(dot) => (doc[..dot].to_string(), doc[dot..].to_string()),
        None => (doc.clone(), String::new()),
    };
    let mut n = 2;
    while taken.contains(&doc.to_lowercase()) {
        doc = crate::store::doc_name(&format!("{}-{n}{ext}", base.chars().take(70).collect::<String>()))?;
        n += 1;
    }
    let text = chatctx::chat_markdown(&chat, &archived(app, project, chat_id), &now_iso());
    let saved = app.store.save_doc(project, &doc, &text.chars().take(500_000).collect::<String>())?;
    app.hub.wake();
    Ok(json!({ "name": saved }))
}

pub fn stats(app: &App, project: &str, chat_id: &str) -> R<Value> {
    let chat = load_chat(app, project, chat_id)?;
    let mut out = json!({ "id": chat["id"], "title": chat["title"], "provider": chat["provider"], "model": chat["model"], "context": meter(app, &chat) });
    for (key, value) in chatctx::chat_stats(&chat, &archived(app, project, chat_id)).as_object().into_iter().flatten() {
        out[key] = value.clone();
    }
    Ok(out)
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
