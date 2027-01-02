//! Roblox Studio dari HP: foto, Output, Play, tes singkat, usulan perubahan, dan dokumen place.
use super::*;
use crate::tools::{self, ToolCtx};
use base64::Engine;
use std::hash::{Hash, Hasher};

const SHOT_DEFAULT_S: u64 = 5;
const SHOT_MIN_S: u64 = 3;
const SHOT_MAX_S: u64 = 60;
const SHOT_AUTO: Duration = Duration::from_secs(10 * 60);

/// Foto Studio terakhir di chat: diperbarui di pesan yang sama.
pub(super) struct Shot {
    chat: i64,
    message: i64,
    hash: u64,
    /// (jeda, berhenti pada) kalau pembaruan otomatis menyala.
    auto: Option<(Duration, Instant)>,
    task: u64,
}

fn tool_ctx(app: &Arc<App>, project: &str) -> ToolCtx {
    ToolCtx { app: app.clone(), project: project.to_string(), mode: "review".into(), chat: None }
}

/// Jalankan pekerjaan yang bisa lama di latar, supaya bot tetap menjawab pesan lain. Galatnya dikirim ke HP.
fn later(app: &Arc<App>, chat: i64, job: impl std::future::Future<Output = Result<(), String>> + Send + 'static) {
    let app = app.clone();
    tokio::spawn(async move {
        if let Err(error) = job.await {
            if !error.is_empty() {
                say(&app, chat, Out::text(&error)).await;
            }
        }
    });
}

// ---------- foto ----------

struct Picture {
    bytes: Vec<u8>,
    mime: String,
    hash: u64,
    name: String,
}

async fn take_shot(app: &Arc<App>, chat: i64) -> Result<Picture, String> {
    let (project, name) = need_place(app, chat).await?;
    let mut value = tool_ctx(app, &project).execute("studio_screenshot", &json!({})).await.map_err(|e| format!("Foto Studio gagal: {}", e.message))?;
    let image = tools::take_images(&mut value).into_iter().next().ok_or_else(|| format!("Foto Studio gagal: {}", tools::result_text(&value)))?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(image.data.trim()).map_err(|_| "Foto Studio rusak.".to_string())?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    Ok(Picture { hash: hasher.finish(), bytes, mime: image.mime, name })
}

fn shot_out(name: &str, auto: Option<(Duration, Instant)>) -> Out {
    let mut text = format!("{name} · {}", chrono::Local::now().format("%H:%M:%S"));
    if let Some((interval, until)) = auto {
        let minutes = (until.saturating_duration_since(Instant::now()).as_secs() as f64 / 60.0).round().max(1.0);
        text.push_str(&format!("\nDiperbarui tiap {} detik, berhenti sendiri dalam {minutes} menit.", interval.as_secs()));
    }
    let second = if auto.is_some() { button("Berhenti", "f:stop") } else { button("Otomatis", "f:auto") };
    Out::text(&text).buttons(vec![vec![button("Perbarui", "f:now"), second]])
}

/// Ganti foto yang sudah ada. Ok(false) kalau pesannya sudah tidak ada (dihapus di HP).
async fn edit_shot(app: &App, chat: i64, message: i64, picture: &Picture, auto: Option<(Duration, Instant)>) -> Result<bool, api::TgError> {
    let out = shot_out(&picture.name, auto);
    let media = json!({ "type": "photo", "media": "attach://shot", "caption": out.html, "parse_mode": "HTML" });
    let fields = [
        ("chat_id", chat.to_string()),
        ("message_id", message.to_string()),
        ("media", media.to_string()),
        ("reply_markup", api::markup(&out.buttons).to_string()),
    ];
    let file = api::File { name: if picture.mime == "image/jpeg" { "studio.jpg" } else { "studio.png" }, mime: &picture.mime, bytes: &picture.bytes };
    match api::call_file(app, "editMessageMedia", &fields, "shot", &file).await {
        Ok(_) => Ok(true),
        Err(e) if e.message.contains("not modified") => Ok(true),
        Err(e) if e.message.contains("not found") || e.message.contains("can't be edited") => Ok(false),
        Err(e) => Err(e),
    }
}

/// Foto baru, atau foto di `message` diganti di tempat.
async fn shoot(app: Arc<App>, chat: i64, message: Option<i64>, auto: Option<(Duration, Instant)>) -> Result<(), String> {
    api::typing(&app, chat).await;
    let picture = take_shot(&app, chat).await?;
    let edited = match message {
        Some(message) => edit_shot(&app, chat, message, &picture, auto).await.map_err(|e| e.message)?.then_some(message),
        None => None,
    };
    let message = match edited {
        Some(message) => message,
        None => api::photo(&app, chat, &picture.bytes, &picture.mime, &shot_out(&picture.name, auto)).await.map_err(|e| e.message)?,
    };
    let task = app.telegram.tasks.fetch_add(1, Ordering::Relaxed) + 1;
    app.telegram.state().shot = Some(Shot { chat, message, hash: picture.hash, auto, task });
    if auto.is_some() {
        tokio::spawn(shot_loop(app.clone(), app.telegram.generation(), task));
    }
    Ok(())
}

pub(super) fn shot_command(app: &Arc<App>, chat: i64, args: &[String]) {
    let word = args.first().map(|w| w.to_lowercase()).unwrap_or_default();
    if ["stop", "berhenti", "off"].contains(&word.as_str()) {
        let app = app.clone();
        later(&app.clone(), chat, async move {
            if stop_shot(&app, chat).await {
                Ok(())
            } else {
                Err("Tidak ada foto yang sedang diperbarui otomatis.".into())
            }
        });
        return;
    }
    let auto = if ["auto", "otomatis", "live"].contains(&word.as_str()) {
        let seconds = args.get(1).and_then(|s| s.parse::<u64>().ok()).unwrap_or(SHOT_DEFAULT_S).clamp(SHOT_MIN_S, SHOT_MAX_S);
        Some((Duration::from_secs(seconds), Instant::now() + SHOT_AUTO))
    } else {
        None
    };
    later(app, chat, shoot(app.clone(), chat, None, auto));
}

pub(super) fn shot_button(app: &Arc<App>, chat: i64, message: Option<i64>, action: &str) -> Result<String, String> {
    match action {
        "stop" => {
            let app = app.clone();
            tokio::spawn(async move { stop_shot(&app, chat).await });
            Ok("Dihentikan".into())
        }
        "auto" => {
            later(app, chat, shoot(app.clone(), chat, message, Some((Duration::from_secs(SHOT_DEFAULT_S), Instant::now() + SHOT_AUTO))));
            Ok("Diperbarui otomatis".into())
        }
        _ => {
            let auto = app.telegram.state().shot.as_ref().filter(|s| Some(s.message) == message).and_then(|s| s.auto);
            later(app, chat, shoot(app.clone(), chat, message, auto));
            Ok("Mengambil foto…".into())
        }
    }
}

/// Hentikan pembaruan otomatis. false kalau memang tidak berjalan.
async fn stop_shot(app: &App, chat: i64) -> bool {
    let message = {
        let mut state = app.telegram.state();
        let Some(shot) = state.shot.as_mut().filter(|s| s.auto.is_some()) else { return false };
        shot.auto = None;
        shot.task = 0;
        shot.message
    };
    let keys = api::markup(&shot_out("", None).buttons);
    let caption = format!("Berhenti diperbarui · {}", chrono::Local::now().format("%H:%M:%S"));
    let _ = call(app, "editMessageCaption", json!({ "chat_id": chat, "message_id": message, "caption": caption, "reply_markup": keys })).await;
    true
}

/// Pembaruan otomatis: mengedit foto yang sama, hanya kalau gambarnya berubah, dan berhenti sendiri.
async fn shot_loop(app: Arc<App>, generation: u64, task: u64) {
    loop {
        let now = app.telegram.state().shot.as_ref().filter(|s| s.task == task).and_then(|s| s.auto.map(|a| (s.chat, s.message, a)));
        let Some((chat, message, (interval, until))) = now else { return };
        tokio::select! {
            _ = tokio::time::sleep(interval) => {}
            _ = until_stopped(&app, generation) => return,
        }
        if Instant::now() >= until {
            stop_shot(&app, chat).await;
            return;
        }
        let Ok(picture) = take_shot(&app, chat).await else { continue };
        let Some(hash) = app.telegram.state().shot.as_ref().filter(|s| s.task == task).map(|s| s.hash) else { return };
        if picture.hash == hash {
            continue;
        }
        match edit_shot(&app, chat, message, &picture, Some((interval, until))).await {
            Ok(true) => {
                if let Some(shot) = app.telegram.state().shot.as_mut().filter(|s| s.task == task) {
                    shot.hash = picture.hash;
                }
            }
            Ok(false) => {
                app.telegram.state().shot = None;
                return;
            }
            Err(e) if e.code == 429 => tokio::time::sleep(Duration::from_secs(e.retry_after.max(1))).await,
            Err(e) => app.telegram.set_error(e.message),
        }
    }
}

// ---------- Output dan Play ----------

fn log_line(row: &Value) -> String {
    let mark = match row["type"].as_str().unwrap_or("") {
        "MessageError" => "✗ ",
        "MessageWarning" => "! ",
        _ => "",
    };
    format!("{mark}{}", row["message"].as_str().unwrap_or(""))
}

/// Judul dan isi log dalam satu pesan; log yang panjang dipotong dari atas (yang terbaru yang penting).
fn log_out(title: &str, lines: &[String]) -> Out {
    let text = lines.join("\n");
    let skip = text.chars().count().saturating_sub(3000);
    let tail: String = text.chars().skip(skip).collect();
    let tail = if skip > 0 { tail.split_once('\n').map(|(_, rest)| rest.to_string()).unwrap_or(tail) } else { tail };
    Out::html(format!("{}\n<pre>{}</pre>", format::escape(title), format::escape(&tail)))
}

pub(super) async fn output_command(app: &App, chat: i64, arg: &str) -> Result<(), String> {
    let (project, name) = need_place(app, chat).await?;
    let limit: usize = arg.parse().unwrap_or(25).clamp(1, 100);
    let rows = app.hub.logs(&project, 0, 3000);
    if rows.is_empty() {
        return Err(format!("Belum ada Output dari {name}. Output terkirim selama Studio terhubung lewat plugin ProNesia Connector."));
    }
    let lines: Vec<String> = rows[rows.len().saturating_sub(limit)..].iter().map(log_line).collect();
    say(app, chat, log_out(&format!("Output {name}, {} baris terakhir", lines.len()), &lines)).await;
    Ok(())
}

pub(super) fn play_command(app: &Arc<App>, chat: i64, arg: &str) -> Result<(), String> {
    let stop = ["stop", "berhenti", "off"].contains(&arg.to_lowercase().as_str());
    let app = app.clone();
    later(&app.clone(), chat, async move {
        let (project, _) = need_place(&app, chat).await?;
        api::typing(&app, chat).await;
        let action = if stop { "stop" } else { "start" };
        tool_ctx(&app, &project).execute("playtest", &json!({ "action": action })).await.map_err(|e| format!("Play gagal: {}", e.message))?;
        let text = if stop { "Play dihentikan." } else { "Play berjalan. Lihat dengan /foto, hentikan dengan /play stop." };
        say(&app, chat, Out::text(text)).await;
        Ok(())
    });
    Ok(())
}

/// Play sebentar di latar, lalu satu pesan berisi Output-nya.
pub(super) fn test_command(app: &Arc<App>, chat: i64, arg: &str) -> Result<(), String> {
    let seconds: u64 = arg.parse().unwrap_or(6).clamp(1, 60);
    let app = app.clone();
    later(&app.clone(), chat, async move {
        let (project, _) = need_place(&app, chat).await?;
        let mut status = api::Status::new(chat, Vec::new());
        let ctx = tool_ctx(&app, &project);
        let args = json!({ "action": "test", "seconds": seconds });
        let run = ctx.execute("playtest", &args);
        tokio::pin!(run);
        let result = loop {
            tokio::select! {
                result = &mut run => break result,
                _ = tokio::time::sleep(Duration::from_millis(900)) => status.tick(&app, &format!("Play {seconds} detik")).await,
            }
        };
        let out = match result {
            Ok(value) => {
                let entries = value["entries"].as_array().cloned().unwrap_or_default();
                let count = |kind: &str| entries.iter().filter(|r| r["type"] == kind).count();
                let (errors, warnings) = (count("MessageError"), count("MessageWarning"));
                let mut lines: Vec<String> = entries[entries.len().saturating_sub(40)..].iter().map(log_line).collect();
                if lines.is_empty() {
                    lines.push(
                        value["studioConsole"].as_str().filter(|c| !c.trim().is_empty()).map(|c| clip(c, 3000)).unwrap_or_else(|| "(tidak ada Output)".into()),
                    );
                }
                let head = match (errors, warnings) {
                    (0, 0) => "Tes selesai tanpa galat.".to_string(),
                    _ => format!("Tes selesai: {errors} galat, {warnings} peringatan."),
                };
                let stopped = value["stopped"].as_str().map(|s| format!(" {}", clip(s, 300))).unwrap_or_default();
                log_out(&format!("{head}{stopped}"), &lines)
            }
            Err(e) => Out::text(&format!("Tes gagal: {}", e.message)),
        };
        say(&app, chat, out).await;
        status.clear(&app).await;
        Ok(())
    });
    Ok(())
}

// ---------- usulan perubahan ----------

pub(super) fn pending(app: &App, project: &str) -> Vec<Value> {
    app.list_proposals(project).unwrap_or_default().into_iter().filter(|p| p["status"] == "pending").collect()
}

fn proposal_target(p: &Value) -> String {
    if let Some(path) = p["path"].as_array() {
        return path.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join("/");
    }
    if let Some(parent) = p["parent"].as_array() {
        let mut parts: Vec<String> = parent.iter().filter_map(|v| v.as_str().map(String::from)).collect();
        parts.push(p["name"].as_str().unwrap_or("").to_string());
        return parts.join("/");
    }
    p["docName"].as_str().unwrap_or("").to_string()
}

/// Usulan perubahan satu per satu di pesan yang sama. `note`: hasil tombol sebelumnya.
fn change_out(app: &App, project: &str, index: usize, note: &str) -> Out {
    let rows = pending(app, project);
    let head = if note.is_empty() { String::new() } else { format!("{}\n\n", format::escape(note)) };
    if rows.is_empty() {
        let text = if note.is_empty() { "Tidak ada perubahan yang menunggu." } else { "Semua perubahan sudah diperiksa." };
        return Out::html(format!("{head}{text}"));
    }
    let index = index.min(rows.len() - 1);
    let p = &rows[index];
    let id = p["id"].as_str().unwrap_or("");
    let diff = match (p["source"].as_str(), p["expectedSource"].as_str()) {
        (Some(new), old) => format!("\n<pre><code class=\"language-diff\">{}</code></pre>", format::escape(&short_diff(old.unwrap_or(""), new, 2500))),
        _ => String::new(),
    };
    let reason = p["reason"].as_str().filter(|r| !r.trim().is_empty()).map(|r| format!("\n{}", format::escape(&clip(r, 500)))).unwrap_or_default();
    let count = if rows.len() > 1 { format!("Perubahan {} dari {}: ", index + 1, rows.len()) } else { String::new() };
    let target = proposal_target(p);
    let target = if target.is_empty() { p["kind"].as_str().unwrap_or("perubahan").replace('_', " ") } else { target };
    let mut buttons = vec![vec![button("Terapkan", format!("ch:{id}:apply")), button("Tolak", format!("ch:{id}:reject"))]];
    if rows.len() > 1 {
        buttons.push(vec![button("‹ Sebelumnya", format!("ch:{id}:prev")), button("Berikutnya ›", format!("ch:{id}:next"))]);
    }
    Out::html(format!("{head}{count}<b>{}</b>{reason}{diff}", format::escape(&target))).buttons(buttons)
}

pub(super) async fn changes_command(app: &App, chat: i64) -> Result<(), String> {
    let (project, _) = need_place(app, chat).await?;
    say(app, chat, change_out(app, &project, 0, "")).await;
    Ok(())
}

pub(super) async fn change_button(app: &Arc<App>, chat: i64, message: Option<i64>, id: &str, action: &str) -> Result<String, String> {
    let (project, _) = need_place(app, chat).await?;
    let rows = pending(app, &project);
    let Some(index) = rows.iter().position(|p| p["id"] == id) else {
        let _ = edit_or_send(app, chat, message, change_out(app, &project, 0, "")).await;
        return Err("Perubahan ini sudah tidak menunggu.".into());
    };
    let name = proposal_target(&rows[index]);
    match action {
        "next" | "prev" => {
            let to = if action == "next" { (index + 1) % rows.len() } else { (index + rows.len() - 1) % rows.len() };
            let _ = edit_or_send(app, chat, message, change_out(app, &project, to, "")).await;
            Ok(String::new())
        }
        "reject" => {
            app.reject_proposal(&project, id).map_err(|e| e.message)?;
            let _ = edit_or_send(app, chat, message, change_out(app, &project, index, &format!("✗ {name} ditolak."))).await;
            Ok("Ditolak".into())
        }
        "apply" => {
            let (app, id) = (app.clone(), id.to_string());
            let doc = rows[index]["kind"] == "update_document";
            tokio::spawn(async move {
                let note = if !doc && !app.hub.is_connected(&project) {
                    "Roblox Studio belum terhubung untuk place ini, jadi belum bisa diterapkan.".to_string()
                } else {
                    match app.apply_proposal(&project, &id).await {
                        Ok(result) if result["status"] == "applied" => format!("✓ {name} diterapkan."),
                        Ok(result) => format!("{name} {}: {}", result["status"].as_str().unwrap_or("gagal"), clip(&tools::result_text(&result["result"]), 500)),
                        Err(e) => format!("{name} gagal diterapkan: {}", clip(&e.message, 500)),
                    }
                };
                let _ = edit_or_send(&app, chat, message, change_out(&app, &project, index, &note)).await;
            });
            Ok("Menerapkan…".into())
        }
        _ => Err("Tombol ini sudah tidak berlaku.".into()),
    }
}

// ---------- dokumen ----------

fn doc_names(app: &App, project: &str) -> Result<Vec<String>, String> {
    let docs = app.store.list_docs(project).map_err(|e| e.message)?;
    Ok(docs.iter().filter_map(|d| d["name"].as_str().map(String::from)).collect())
}

pub(super) async fn docs_command(app: &App, chat: i64) -> Result<(), String> {
    let (project, name) = need_place(app, chat).await?;
    let names = doc_names(app, &project)?;
    if names.is_empty() {
        return Err(format!("Belum ada dokumen di {name}."));
    }
    let buttons = names.iter().take(20).map(|n| vec![button(clip(n, 40), format!("d:{}", key(n)))]).collect();
    say(app, chat, Out::text(&format!("Dokumen di {name}")).buttons(buttons)).await;
    Ok(())
}

async fn send_doc(app: &App, chat: i64, project: &str, name: &str) -> Result<(), String> {
    let content = app.store.read_doc(project, name).map_err(|e| e.message)?;
    let text = if content.trim().is_empty() { "(kosong)" } else { content.trim() };
    api::answer(app, chat, &format!("**{name}**\n\n{text}"), None, Vec::new()).await.map_err(|e| e.message)
}

pub(super) async fn doc_command(app: &App, chat: i64, wanted: &str) -> Result<(), String> {
    let wanted = wanted.to_lowercase();
    if wanted.is_empty() {
        return docs_command(app, chat).await;
    }
    let (project, _) = need_place(app, chat).await?;
    let names = doc_names(app, &project)?;
    let found = names
        .iter()
        .find(|n| n.to_lowercase() == wanted || n.to_lowercase().trim_end_matches(".md") == wanted)
        .or_else(|| names.iter().find(|n| n.to_lowercase().contains(&wanted)))
        .ok_or_else(|| format!("Dokumen \"{wanted}\" tidak ada. Daftarnya di /docs."))?;
    send_doc(app, chat, &project, found).await
}

pub(super) async fn doc_button(app: &App, chat: i64, wanted: &str) -> Result<(), String> {
    let (project, _) = need_place(app, chat).await?;
    let found = doc_names(app, &project)?.into_iter().find(|n| key(n) == wanted).ok_or("Dokumen itu sudah tidak ada.")?;
    send_doc(app, chat, &project, &found).await
}
