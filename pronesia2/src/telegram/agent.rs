//! AI ProNesia dari HP: sama dengan tab AI di PC (mode, model dan izin tool yang sama). Satu pesan dibalas satu
//! jawaban; langkah kerjanya hanya tampil di pesan status yang hilang sendiri.
use super::*;
use crate::ai::{self, SendOptions};

pub(super) fn defaults(app: &App) -> (String, String, String, String) {
    let config = app.store.ai_config();
    let d = &config["defaults"];
    let s = |k: &str| d[k].as_str().unwrap_or("").to_string();
    let mode = s("mode");
    let mode = if ["direct", "review", "plan"].contains(&mode.as_str()) { mode } else { "review".into() };
    (s("provider"), s("model"), mode, s("effort"))
}

pub(super) fn model_name(app: &App) -> String {
    let (provider, model, mode, _) = defaults(app);
    if provider.is_empty() || model.is_empty() {
        "model belum dipilih".into()
    } else {
        format!("{model}, mode {mode}")
    }
}

pub(super) async fn ask(app: &Arc<App>, chat: i64, message: i64, text: &str) -> Result<(), String> {
    let (provider, model, mode, effort) = defaults(app);
    if provider.is_empty() || model.is_empty() {
        return Err("AI ProNesia belum punya model. Pilih di tab AI di PC, atau pakai AI di terminal dengan /terminal.".into());
    }
    let Some((project, _)) = current_place(app) else {
        app.telegram.state().held.push((message, text.to_string()));
        return need_place(app, chat).await.map(|_| ());
    };
    let existing = app.telegram.state().chat.clone().filter(|id| ai::load_chat(app, &project, id).is_ok());
    let (chat_id, fresh) = match existing {
        Some(id) => (id, false),
        None => (ai::create_chat(app, &project).map_err(|e| e.message)?["id"].as_str().unwrap_or("").to_string(), true),
    };
    let options = SendOptions { text: text.to_string(), provider, model, mode, effort, headless: None, attachments: Vec::new() };
    let sent = ai::send_or_queue(app, &project, &chat_id, options).map_err(|e| e.message)?;
    app.telegram.state().chat = Some(chat_id.clone());
    remember(app);
    let Some(run) = sent["run"].as_str().map(String::from) else {
        // Masih menjawab pesan sebelumnya: yang ini menunggu di antrean (sama dengan panel di PC) dan dijawab
        // setelahnya. Cukup tanda di pesannya, tanpa pesan baru.
        let first = {
            let mut state = app.telegram.state();
            state.queue.push_back((message, text.to_string()));
            state.active.is_none()
        };
        let _ = call(app, "setMessageReaction", json!({ "chat_id": chat, "message_id": message, "reaction": [{ "type": "emoji", "emoji": "👀" }] })).await;
        // Yang sedang berjalan dimulai dari PC: ikuti sampai pesan ini mendapat giliran.
        if let (true, Some(run)) = (first, app.ai.active_run(&chat_id)) {
            app.telegram.state().active = Some(run.id.clone());
            tokio::spawn(follow(app.clone(), chat, run.id.clone(), project, None));
        }
        return Ok(());
    };
    if fresh {
        let _ = ai::rename_chat(app, &project, &chat_id, &format!("[HP] {}", clip(text.lines().next().unwrap_or("Chat").trim(), 56)));
    }
    app.telegram.state().active = Some(run.clone());
    tokio::spawn(follow(app.clone(), chat, run, project, Some(message)));
    Ok(())
}

/// Ikuti jawaban, lalu jawaban berikutnya dari antrean sampai habis.
async fn follow(app: Arc<App>, chat: i64, run: String, project: String, message: Option<i64>) {
    let mut next = Some((run, message));
    while let Some((run, message)) = next {
        next = follow_one(&app, chat, run, &project, message).await;
    }
}

/// Satu jawaban. `message`: pesan HP yang dijawab (None: pertanyaannya dari PC, jawabannya tidak dikirim).
/// Mengembalikan jawaban berikutnya dari antrean.
async fn follow_one(app: &Arc<App>, chat: i64, run_id: String, project: &str, message: Option<i64>) -> Option<(String, Option<i64>)> {
    let run = app.ai.run(&run_id).ok()?;
    let mut status = api::Status::new(chat, vec![vec![button("Hentikan", "s:ai")]]);
    let before = studio::pending(app, project).len();
    let mut after = 0u64;
    let (mut answer, mut last, mut step) = (String::new(), String::new(), "Berpikir".to_string());
    let mut notices: Vec<String> = Vec::new();
    let mut picture: Option<String> = None;
    let mut asks: Vec<String> = Vec::new();
    loop {
        let revision = app.hub.revision();
        let events: Vec<Value> = run.events.lock().unwrap().iter().filter(|e| e["seq"].as_u64().unwrap_or(0) > after).cloned().collect();
        for event in events {
            after = after.max(event["seq"].as_u64().unwrap_or(0));
            let text = |key: &str| event[key].as_str().unwrap_or("").to_string();
            match event["kind"].as_str().unwrap_or("") {
                "text" => {
                    answer.push_str(&text("text"));
                    last.push_str(&text("text"));
                    step = "Menulis jawaban".into();
                }
                "tool" if event["phase"] == "start" => {
                    last.clear();
                    let (name, summary) = (cliwatch::step_text(&text("name"), &json!({})), text("summary"));
                    step = if summary.is_empty() { name } else { clip(&format!("{name}: {summary}"), 120) };
                }
                "tool" => {
                    if let Some(image) = event["images"].as_array().and_then(|i| i.last()).and_then(|i| i.as_str()) {
                        picture = Some(image.to_string());
                    }
                }
                "approval" if message.is_some() => {
                    let (title, _) = cliwatch::ask_text(&text("tool"), &json!({}));
                    asks.push(text("id"));
                    let ask = cliwatch::Ask { id: text("id"), title, detail: text("preview"), options: Vec::new(), always: true, prose: false };
                    show_ask(app, chat, "AI ProNesia", None, ask).await;
                }
                "approval_done" => {
                    asks.retain(|a| *a != text("id"));
                    let outcome = if event["decision"] == "deny" { "✗ Ditolak" } else { "✓ Diizinkan" };
                    settle_ask(app, chat, &text("id"), outcome).await;
                }
                "notice" => notices.push(text("text")),
                "error" => notices.push(format!("Gagal: {}", text("text"))),
                "done" => {
                    for ask in asks.drain(..) {
                        settle_ask(app, chat, &ask, "Sudah tidak ditunggu").await;
                    }
                    let next = event["next"].as_str().map(String::from);
                    let waiting = {
                        let mut state = app.telegram.state();
                        if state.active.as_deref() == Some(run_id.as_str()) {
                            state.active = next.clone();
                        }
                        let sent = text("sent");
                        let found = state.queue.iter().position(|(_, t)| next.is_some() && *t == sent);
                        let found = found.and_then(|i| state.queue.remove(i));
                        if next.is_none() {
                            state.queue.clear();
                        }
                        found
                    };
                    let returned: Vec<String> =
                        event["returned"].as_array().into_iter().flatten().filter_map(|q| q["text"].as_str()).map(|t| format!("- {}", clip(t, 80))).collect();
                    if !returned.is_empty() {
                        notices.push(format!("Belum dikerjakan:\n{}", returned.join("\n")));
                    }
                    if message.is_some() || !returned.is_empty() {
                        let body = if last.trim().is_empty() { answer.trim() } else { last.trim() };
                        finish(app, chat, project, message, &notices, body, picture.take(), before).await;
                    }
                    status.clear(app).await;
                    return next.map(|run| (run, waiting.map(|(id, _)| id)));
                }
                _ => {}
            }
        }
        if !asks.is_empty() {
            status.clear(app).await;
        } else if message.is_some() {
            status.tick(app, &step).await;
        }
        app.hub.wait_change(revision, Duration::from_millis(900)).await;
    }
}

/// Jawaban akhir: satu pesan berisi teks, dengan gambar Studio terakhir kalau ada.
#[allow(clippy::too_many_arguments)]
async fn finish(app: &App, chat: i64, project: &str, message: Option<i64>, notices: &[String], body: &str, picture: Option<String>, before: usize) {
    let mut parts: Vec<&str> = notices.iter().map(String::as_str).filter(|n| !n.trim().is_empty()).collect();
    if !body.is_empty() {
        parts.push(body);
    }
    let text = if parts.is_empty() { "Selesai.".to_string() } else { parts.join("\n\n") };
    let pending = studio::pending(app, project).len();
    let buttons = if pending > before { vec![vec![button(format!("Periksa {pending} perubahan"), "m:ch")]] } else { Vec::new() };
    let reply_to = message.filter(|m| app.telegram.state().latest != *m);
    if let Some(name) = picture {
        if let Ok(bytes) = crate::screens::read(&app.store, project, &name) {
            let caption = format::to_html(&text, 1000);
            // Jawaban pendek menjadi keterangan gambarnya; yang panjang dikirim sendiri setelah gambar tanpa bunyi.
            let short = caption.len() == 1;
            let out = Out {
                html: if short { caption[0].clone() } else { String::new() },
                silent: !short,
                reply_to,
                buttons: if short { buttons.clone() } else { Vec::new() },
            };
            if api::photo(app, chat, &bytes, crate::screens::mime_of(&name), &out).await.is_ok() && short {
                return;
            }
        }
    }
    if let Err(e) = api::answer(app, chat, &text, reply_to, buttons).await {
        app.telegram.set_error(e.message);
    }
}

// ---------- mode, model, izin tool ----------

const MODES: &[(&str, &str, &str)] = &[
    ("review", "Review", "perubahan diusulkan dulu, kamu yang menerapkan"),
    ("direct", "Direct", "langsung diterapkan di Studio"),
    ("plan", "Plan", "hanya membaca dan membuat rencana"),
];

pub(super) fn mode_out(app: &App) -> Out {
    let (_, _, mode, _) = defaults(app);
    let lines: Vec<String> =
        MODES.iter().map(|(id, name, what)| if *id == mode { format!("<b>✓ {name}</b>: {what}") } else { format!("{name}: {what}") }).collect();
    Out::html(format!("Mode AI ProNesia\n\n{}", lines.join("\n"))).buttons(vec![MODES.iter().map(|(id, name, _)| button(*name, format!("md:{id}"))).collect()])
}

pub(super) fn set_mode(app: &App, mode: &str) -> Result<(), String> {
    let mode = match mode {
        "review" | "tinjau" => "review",
        "direct" | "langsung" => "direct",
        "plan" | "rencana" => "plan",
        _ => return Err("Pilih review, direct, atau plan.".into()),
    };
    let mut config = app.store.ai_config();
    config["defaults"]["mode"] = json!(mode);
    app.store.save_ai_config(&config).map(|_| ()).map_err(|e| e.message)
}

pub(super) async fn mode_command(app: &App, chat: i64, wanted: &str) -> Result<(), String> {
    if !wanted.is_empty() {
        set_mode(app, &wanted.to_lowercase())?;
    }
    say(app, chat, mode_out(app)).await;
    Ok(())
}

pub(super) async fn model_command(app: &App, chat: i64, args: &[String]) -> Result<(), String> {
    let mut config = app.store.ai_config();
    let text = match args {
        [] => {
            let (provider, model, _, _) = defaults(app);
            let ready: Vec<String> = crate::providers::catalog_json(&config)
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| p["hasKey"] == true || p["needsKey"] == false)
                .filter_map(|p| p["id"].as_str().map(String::from))
                .collect();
            let now = if provider.is_empty() || model.is_empty() { "belum dipilih".into() } else { format!("{provider} {model}") };
            let ready = if ready.is_empty() { "belum ada (isi kuncinya di tab AI di PC)".into() } else { ready.join(", ") };
            format!("Model: {now}\nProvider yang siap: {ready}\n\nGanti dengan /model <provider> <nama model>.")
        }
        [provider, model] => {
            let provider = crate::providers::find(provider).map_err(|e| e.message)?.id;
            config["defaults"]["provider"] = json!(provider);
            config["defaults"]["model"] = json!(model);
            app.store.save_ai_config(&config).map_err(|e| e.message)?;
            format!("Model diganti ke {provider} {model}.")
        }
        _ => return Err("Tulis /model <provider> <nama model>, misalnya /model openrouter anthropic/claude-sonnet-4".into()),
    };
    say(app, chat, Out::text(&text)).await;
    Ok(())
}

/// Izin tool tersimpan per percakapan (sama dengan "Selalu di chat ini" di PC).
pub(super) async fn permission_command(app: &App, chat: i64, args: &[String]) -> Result<(), String> {
    let (project, _) = need_place(app, chat).await?;
    let chat_id = app.telegram.state().chat.clone().filter(|id| ai::load_chat(app, &project, id).is_ok());
    let Some(chat_id) = chat_id else {
        return Err("Belum ada percakapan. Izin tool berlaku per percakapan: kirim pesan dulu, lalu pilih Selalu saat diminta izin.".into());
    };
    let mut saved = ai::load_chat(app, &project, &chat_id).map_err(|e| e.message)?;
    if !saved["permissions"].is_object() {
        saved["permissions"] = json!({});
    }
    let map = saved["permissions"].as_object_mut().unwrap();
    let text = match args {
        [] => {
            let rows: Vec<String> = map.iter().map(|(k, v)| format!("{k}: {}", v.as_str().unwrap_or(""))).collect();
            let rows = if rows.is_empty() { "belum ada, semua tool yang mengubah place minta izin dulu".into() } else { rows.join("\n") };
            format!("Izin tool di percakapan ini:\n{rows}\n\nUbah dengan /izin <tool> allow, hapus dengan /izin <tool> hapus.")
        }
        [tool, what] if ["allow", "hapus"].contains(&what.as_str()) => {
            check(tool.len() <= 80 && tool.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'), "Nama tool tidak valid").map_err(|e| e.message)?;
            let text = if what == "hapus" {
                map.remove(tool);
                format!("Izin {tool} dihapus.")
            } else {
                map.insert(tool.clone(), json!("allow"));
                format!("{tool} sekarang diizinkan di percakapan ini.")
            };
            ai::save_chat(app, &project, &saved).map_err(|e| e.message)?;
            text
        }
        _ => return Err("Tulis /izin <tool> allow atau /izin <tool> hapus".into()),
    };
    say(app, chat, Out::text(&text)).await;
    Ok(())
}

// ---------- izin dari AI ProNesia di PC (/notif on) ----------

/// Permintaan izin dari jawaban yang berjalan di PC dikirim ke HP kalau /notif menyala, dan pesannya dirapikan saat
/// sudah dijawab di salah satu tempat.
pub(super) async fn notify_loop(app: Arc<App>, generation: u64) {
    let mut sent: HashMap<String, ()> = HashMap::new();
    loop {
        if !alive(&app, generation) {
            return;
        }
        let revision = app.hub.revision();
        scan(&app, &mut sent).await;
        tokio::select! {
            _ = app.hub.wait_change(revision, Duration::from_secs(30)) => {}
            _ = until_stopped(&app, generation) => return,
        }
    }
}

async fn scan(app: &Arc<App>, sent: &mut HashMap<String, ()>) {
    let active = app.telegram.state().active.clone();
    let mut pending: Vec<(Value, String)> = Vec::new();
    for run in app.ai.runs() {
        if Some(&run.id) == active.as_ref() || *run.status.lock().unwrap() != "running" {
            continue;
        }
        let events = run.events.lock().unwrap();
        for event in events.iter().filter(|e| e["kind"] == "approval") {
            if !events.iter().any(|e| e["kind"] == "approval_done" && e["id"] == event["id"]) {
                pending.push((event.clone(), run.project.clone()));
            }
        }
    }
    if pending.is_empty() && sent.is_empty() {
        return;
    }
    let c = config(app);
    let Some(chat) = c.chat_id else { return };
    let gone: Vec<String> = sent.keys().filter(|id| !pending.iter().any(|(e, _)| e["id"] == id.as_str())).cloned().collect();
    for id in gone {
        sent.remove(&id);
        settle_ask(app, chat, &id, "Sudah dijawab di PC").await;
    }
    if !c.notify {
        return;
    }
    for (event, project) in pending {
        let id = event["id"].as_str().unwrap_or("").to_string();
        if sent.insert(id.clone(), ()).is_some() {
            continue;
        }
        let (title, _) = cliwatch::ask_text(event["tool"].as_str().unwrap_or(""), &json!({}));
        let detail = event["preview"].as_str().unwrap_or("").to_string();
        let who = format!("AI ProNesia di PC ({})", place_name(app, &project));
        show_ask(app, chat, &who, None, cliwatch::Ask { id, title, detail, options: Vec::new(), always: true, prose: false }).await;
    }
}
