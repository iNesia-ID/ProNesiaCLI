//! Hook per place: "kalau X terjadi, jalankan Y" (port hooks.mjs v1, file `projects/<place>/hooks.json` dipakai bersama).
//! Disimpan lokal saja, jadi place dari orang lain (Team Create, file .rbxl) tidak pernah bisa menjalankan perintah di PC ini.
//!
//! Event:
//! - `before_tool`: sebelum tool agen berjalan. Bisa memblokir: Luau `return false, "alasan"`, atau perintah PC yang keluar
//!   dengan kode 2.
//! - `after_change`: setelah tool yang mengubah place berhasil. Keluarannya ditambahkan ke hasil tool supaya AI bisa
//!   memperbaiki (misalnya peringatan Selene).
//! - `answer_done`: setelah jawaban di tab AI selesai. Keluarannya tampil sebagai catatan di chat.
//!
//! Aksi: `luau` (di Studio, DataModel edit, dengan tabel `hook`) atau `command` (di PC: cmd.exe di Windows, data hook
//! sebagai JSON di stdin dan variabel PRONESIA_HOOK_*).
use crate::app::App;
use crate::util::*;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const EVENTS: &[&str] = &["before_tool", "after_change", "answer_done"];
pub const ACTIONS: &[&str] = &["luau", "command"];
pub const MAX_HOOKS: usize = 30;
const OUTPUT_LIMIT: usize = 4000;
const DEFAULT_TIMEOUT: u64 = 30;

/// Hasil terakhir tiap hook (tampil di jendela; v1 tidak menyimpannya). Kunci: place + id hook.
static LAST: Mutex<Option<HashMap<(String, String), Value>>> = Mutex::new(None);

/// "propose_change, roblox_*" → cocok dengan nama tool (tanpa beda huruf besar). Kosong = semua tool yang mengubah place;
/// "*" = semua tool.
pub fn tool_matches(pattern: &str, name: &str, changing: bool) -> bool {
    let parts: Vec<&str> = pattern.split(|c: char| c == ',' || c.is_whitespace()).filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return changing;
    }
    crate::tools::names_for(name).iter().any(|name| {
        let name = name.to_lowercase();
        parts.iter().any(|part| glob(&part.to_lowercase(), &name))
    })
}

fn glob(pattern: &str, text: &str) -> bool {
    let pieces: Vec<&str> = pattern.split('*').collect();
    if pieces.len() == 1 {
        return pattern == text;
    }
    let (first, last) = (pieces[0], pieces[pieces.len() - 1]);
    if !text.starts_with(first) || !text[first.len()..].ends_with(last) || text.len() < first.len() + last.len() {
        return false;
    }
    let mut rest = &text[first.len()..text.len() - last.len()];
    for piece in &pieces[1..pieces.len() - 1] {
        match rest.find(piece) {
            Some(at) => rest = &rest[at + piece.len()..],
            None => return false,
        }
    }
    true
}

/// Satu hook yang valid, dengan aturan dan pesan yang sama dengan cleanHook v1.
pub fn clean(raw: &Value, index: usize) -> R<Value> {
    check(raw.is_object(), "Each hook must be an object")?;
    let collapsed = raw["name"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    let name = if collapsed.is_empty() { format!("Hook {}", index + 1) } else { collapsed.chars().take(60).collect() };
    let event = raw["event"].as_str().unwrap_or("");
    check(EVENTS.contains(&event), &format!("Hook \"{name}\": event must be {}", EVENTS.join(", ")))?;
    let action = raw["action"].as_str().unwrap_or("");
    check(ACTIONS.contains(&action), &format!("Hook \"{name}\": action must be luau or command"))?;
    let tools = raw["tools"].as_str().unwrap_or("").trim().to_string();
    check(
        tools.chars().count() <= 300 && tools.chars().all(|c| c.is_ascii_alphanumeric() || "_.*,- \t".contains(c)),
        &format!("Hook \"{name}\": tools may only hold tool names, *, commas and spaces"),
    )?;
    let mut hook = json!({ "id": "", "name": name, "event": event, "tools": tools, "action": action });
    if action == "luau" {
        let code = raw["code"].as_str().unwrap_or("");
        check(!code.trim().is_empty() && code.chars().count() <= 50_000, &format!("Hook \"{name}\": Luau code required (up to 50,000 characters)"))?;
        hook["code"] = json!(code);
    } else {
        let command = raw["command"].as_str().unwrap_or("");
        check(
            !command.trim().is_empty() && command.chars().count() <= 2000 && !command.contains(['\r', '\n']),
            &format!("Hook \"{name}\": one command line required (up to 2,000 characters)"),
        )?;
        hook["command"] = json!(command.trim());
    }
    let timeout = match &raw["timeout"] {
        Value::Number(n) => n.as_f64().unwrap_or(0.0).round(),
        Value::String(s) => s.trim().parse::<f64>().unwrap_or(0.0).round(),
        _ => 0.0,
    };
    let timeout = if timeout == 0.0 { DEFAULT_TIMEOUT as f64 } else { timeout };
    check((1.0..=120.0).contains(&timeout), &format!("Hook \"{name}\": timeout must be 1-120 seconds"))?;
    hook["timeout"] = json!(timeout as u64);
    let id = raw["id"].as_str().filter(|id| (1..=60).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'));
    hook["id"] = json!(id.map(String::from).unwrap_or_else(new_id));
    hook["enabled"] = json!(raw["enabled"] != false);
    Ok(hook)
}

fn file(app: &App, project: &str) -> R<PathBuf> {
    Ok(app.store.project_dir(project)?.join("hooks.json"))
}

/// Hook place ini; entri yang rusak dilewati (sama dengan v1).
pub fn list(app: &App, project: &str) -> R<Vec<Value>> {
    let raw = read_json(&file(app, project)?, json!({ "hooks": [] }));
    Ok(raw["hooks"].as_array().into_iter().flatten().enumerate().filter_map(|(index, hook)| clean(hook, index).ok()).collect())
}

pub fn save(app: &App, project: &str, hooks: &Value) -> R<Vec<Value>> {
    // Luau mengirim tabel kosong sebagai [] atau {}.
    let rows: Vec<Value> = match hooks {
        Value::Array(rows) => rows.clone(),
        Value::Object(map) if map.is_empty() => Vec::new(),
        _ => return Err(ApiError::bad("Hooks must be a list")),
    };
    check(rows.len() <= MAX_HOOKS, &format!("Up to {MAX_HOOKS} hooks per place"))?;
    let mut clean_rows = rows.iter().enumerate().map(|(index, hook)| clean(hook, index)).collect::<R<Vec<_>>>()?;
    let mut ids = std::collections::HashSet::new();
    for hook in &mut clean_rows {
        if !ids.insert(hook["id"].as_str().unwrap_or("").to_string()) {
            hook["id"] = json!(new_id());
            ids.insert(hook["id"].as_str().unwrap_or("").to_string());
        }
    }
    write_json(&file(app, project)?, &json!({ "hooks": clean_rows }))?;
    Ok(clean_rows)
}

/// Folder kerja perintah PC: folder Rojo place ini kalau diatur (supaya StyLua/Selene membaca konfigurasi repo), selain
/// itu folder data place.
pub fn cwd(app: &App, project: &str) -> R<PathBuf> {
    let state = app.store.state(project)?;
    if let Some(rojo) = state["rojoFolder"].as_str().filter(|r| !r.is_empty()) {
        let path = PathBuf::from(rojo);
        if path.is_dir() {
            return Ok(path);
        }
    }
    app.store.project_dir(project)
}

/// Hasil terakhir tiap hook untuk jendela: { id: { at, ok, text, ms } }.
pub fn last_results(project: &str) -> Value {
    let guard = LAST.lock().unwrap();
    let mut out = serde_json::Map::new();
    for ((place, id), value) in guard.iter().flat_map(|m| m.iter()) {
        if place == project {
            out.insert(id.clone(), value.clone());
        }
    }
    Value::Object(out)
}

fn remember(project: &str, hook: &Value, ok: bool, text: &str, ms: u128) {
    let mut guard = LAST.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    map.insert(
        (project.to_string(), hook["id"].as_str().unwrap_or("").to_string()),
        json!({ "at": now_iso(), "ok": ok, "text": clip(text, 400), "ms": ms as u64 }),
    );
}

/// Data satu kejadian: tool dan argumennya, atau jawaban AI.
#[derive(Default)]
pub struct Ctx<'a> {
    pub tool: &'a str,
    pub args: Option<&'a Value>,
    pub changing: bool,
    pub answer: &'a str,
    pub chat: &'a str,
}

pub struct Note {
    pub hook: String,
    pub ok: bool,
    pub text: String,
}

#[derive(Default)]
pub struct Outcome {
    pub blocked: bool,
    pub reason: String,
    pub notes: Vec<Note>,
}

struct Ran {
    ok: bool,
    block: bool,
    reason: String,
    text: String,
}

fn cap(text: &str, max: usize) -> String {
    if text.chars().count() > max {
        format!("{}\n…(truncated)", text.chars().take(max).collect::<String>())
    } else {
        text.to_string()
    }
}

/// Path yang disentuh tool, kalau tool menyebutnya (propose_change, read_script, …).
pub fn target_path(args: &Value) -> String {
    let join = |rows: &Vec<Value>| rows.iter().map(|v| v.as_str().map(String::from).unwrap_or_else(|| v.to_string())).collect::<Vec<_>>();
    if let Some(path) = args["path"].as_array() {
        return join(path).join("/");
    }
    if let (Some(parent), Some(name)) = (args["parent"].as_array(), args["name"].as_str()) {
        let mut parts = join(parent);
        parts.push(name.to_string());
        return parts.join("/");
    }
    if let Some(path) = args["path"].as_str() {
        return path.to_string();
    }
    if let Some(doc) = args["docName"].as_str() {
        return format!("docs/{doc}");
    }
    String::new()
}

fn payload(project: &str, event: &str, ctx: &Ctx) -> Value {
    let args = ctx.args.cloned().unwrap_or(json!({}));
    let path = target_path(&args);
    let text = args.to_string();
    // Kode Luau besar tidak perlu sampai utuh ke setiap hook.
    let args = if text.len() > 20_000 { json!({ "truncated": true, "preview": text.chars().take(20_000).collect::<String>() }) } else { args };
    let mut out = json!({ "event": event, "place": project, "tool": ctx.tool, "path": path, "args": args });
    if event == "answer_done" {
        out["answer"] = json!(cap(ctx.answer, 8000));
        out["chatId"] = json!(ctx.chat);
    }
    out
}

/// String panjang Luau yang aman untuk teks apa pun: [==[ ... ]==] dengan level yang tidak ada di teks.
pub fn luau_long_string(value: &str) -> String {
    let mut level = 0;
    while value.contains(&format!("]{}]", "=".repeat(level))) {
        level += 1;
    }
    let eq = "=".repeat(level);
    format!("[{eq}[{value}]{eq}]")
}

/// Jalankan hook yang cocok, berurutan. Hook `before_tool` pertama yang memblokir menghentikan sisanya.
pub async fn run(app: &App, project: &str, event: &str, ctx: &Ctx<'_>) -> Outcome {
    let mut outcome = Outcome::default();
    let hooks = list(app, project).unwrap_or_default();
    for hook in hooks.iter().filter(|h| {
        h["enabled"] == true && h["event"] == event && (event == "answer_done" || tool_matches(h["tools"].as_str().unwrap_or(""), ctx.tool, ctx.changing))
    }) {
        let started = Instant::now();
        let ran = run_one(app, project, hook, event, ctx).await;
        remember(project, hook, ran.ok, if ran.block { &ran.reason } else { &ran.text }, started.elapsed().as_millis());
        outcome.notes.push(Note { hook: hook["name"].as_str().unwrap_or("").to_string(), ok: ran.ok, text: cap(&ran.text, OUTPUT_LIMIT) });
        if event == "before_tool" && ran.block {
            outcome.blocked = true;
            outcome.reason = ran.reason;
            break;
        }
    }
    outcome
}

async fn run_one(app: &App, project: &str, hook: &Value, event: &str, ctx: &Ctx<'_>) -> Ran {
    let result = if hook["action"] == "luau" { run_luau(app, project, hook, event, ctx).await } else { run_command(app, project, hook, event, ctx).await };
    result.unwrap_or_else(|error| Ran { ok: false, block: false, reason: String::new(), text: format!("Hook error: {}", error.message) })
}

/// Tombol Uji di jendela: jalankan satu hook (tersimpan atau masih diubah) dengan data contoh. Tidak memblokir apa pun.
pub async fn test(app: &App, project: &str, raw: &Value) -> R<Value> {
    let hook = clean(raw, 0)?;
    let tools = hook["tools"].as_str().unwrap_or("");
    let tool = tools.split(|c: char| c == ',' || c.is_whitespace()).find(|p| !p.is_empty() && !p.contains('*')).unwrap_or("run_luau").to_string();
    let args = json!({ "code": "print(\"ProNesiaCLI hook test\")" });
    let ctx = Ctx { tool: &tool, args: Some(&args), changing: true, answer: "Hook test answer.", chat: "test" };
    let event = hook["event"].as_str().unwrap_or("").to_string();
    let started = Instant::now();
    let ran = run_one(app, project, &hook, &event, &ctx).await;
    Ok(json!({ "ok": ran.ok, "blocks": ran.block && event == "before_tool", "reason": ran.reason, "output": cap(&ran.text, OUTPUT_LIMIT),
               "tool": tool, "ms": started.elapsed().as_millis() as u64 }))
}

async fn run_luau(app: &App, project: &str, hook: &Value, event: &str, ctx: &Ctx<'_>) -> R<Ran> {
    check(app.hub.is_connected(project), "Studio is not connected, so the Luau hook could not run")?;
    let data = payload(project, event, ctx).to_string();
    let code = format!(
        "local hook = game:GetService(\"HttpService\"):JSONDecode({})\nreturn (function(hook)\n{}\nend)(hook)",
        luau_long_string(&data),
        hook["code"].as_str().unwrap_or("")
    );
    let timeout = Duration::from_secs(hook["timeout"].as_u64().unwrap_or(DEFAULT_TIMEOUT));
    let value =
        match tokio::time::timeout(timeout, app.hub.command_with_timeout(project, "execute_luau", json!({ "code": code, "noUndo": true }), timeout)).await {
            Ok(result) => result?,
            Err(_) => return Err(ApiError::bad(format!("timed out after {} s", timeout.as_secs()))),
        };
    let output = value["output"].as_str().unwrap_or("").trim().to_string();
    let returned = value["returned"].as_str().unwrap_or("").trim().to_string();
    // `return false, "alasan"` memblokir (hanya before_tool); nilai lain hanya catatan.
    if returned == "false" || returned.starts_with("false,") {
        let reason = returned.trim_start_matches("false").trim_start_matches(',').trim().to_string();
        let name = hook["name"].as_str().unwrap_or("");
        let text = [reason.as_str(), output.as_str()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("\n");
        return Ok(Ran { ok: true, block: true, reason: if reason.is_empty() { format!("Blocked by hook \"{name}\"") } else { reason }, text });
    }
    let shown = if returned.is_empty() || returned == "nil" || returned == "true" { "" } else { returned.as_str() };
    Ok(Ran {
        ok: true,
        block: false,
        reason: String::new(),
        text: [output.as_str(), shown].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("\n"),
    })
}

fn shell(command: &str) -> tokio::process::Command {
    #[cfg(windows)]
    {
        // Sama dengan shell: true di Node: cmd.exe /d /s /c "perintah", tanpa jendela konsol.
        let mut cmd = tokio::process::Command::new("cmd.exe");
        cmd.args(["/d", "/s", "/c"]).raw_arg(format!("\"{command}\""));
        cmd.creation_flags(0x0800_0000);
        cmd
    }
    #[cfg(not(windows))]
    {
        let mut cmd = tokio::process::Command::new("sh");
        cmd.arg("-c").arg(command);
        cmd
    }
}

type Buffer = std::sync::Arc<Mutex<Vec<u8>>>;

/// Terus dibaca sampai habis supaya proses tidak macet, tetapi yang disimpan dibatasi.
async fn read_limited<T: tokio::io::AsyncRead + Unpin>(mut stream: T, out: Buffer) {
    let mut buffer = [0u8; 8192];
    while let Ok(n) = stream.read(&mut buffer).await {
        if n == 0 {
            break;
        }
        let mut out = out.lock().unwrap();
        if out.len() < 100_000 {
            out.extend_from_slice(&buffer[..n]);
        }
    }
}

async fn futures_join(readers: [tokio::task::JoinHandle<()>; 2]) {
    for reader in readers {
        let _ = reader.await;
    }
}

fn text_of(buffer: &Buffer) -> String {
    String::from_utf8_lossy(&buffer.lock().unwrap()).into_owned()
}

async fn run_command(app: &App, project: &str, hook: &Value, event: &str, ctx: &Ctx<'_>) -> R<Ran> {
    let data = payload(project, event, ctx);
    let name = hook["name"].as_str().unwrap_or("").to_string();
    let mut cmd = shell(hook["command"].as_str().unwrap_or(""));
    cmd.current_dir(cwd(app, project)?)
        .env("PRONESIA_HOOK_EVENT", event)
        .env("PRONESIA_HOOK_TOOL", data["tool"].as_str().unwrap_or(""))
        .env("PRONESIA_HOOK_PATH", data["path"].as_str().unwrap_or(""))
        .env("PRONESIA_PLACE", project)
        .env("PRONESIA_HOOK_NAME", &name)
        // Token terminal tidak diteruskan ke perintah hook.
        .env_remove("PRONESIA_RUN_TOKEN")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(error) => return Ok(Ran { ok: false, block: false, reason: String::new(), text: format!("Could not start: {error}") }),
    };
    if let Some(mut stdin) = child.stdin.take() {
        let input = data.to_string();
        tokio::spawn(async move {
            let _ = stdin.write_all(input.as_bytes()).await;
        });
    }
    let (out, err): (Buffer, Buffer) = Default::default();
    let readers =
        [tokio::spawn(read_limited(child.stdout.take().unwrap(), out.clone())), tokio::spawn(read_limited(child.stderr.take().unwrap(), err.clone()))];
    let timeout = Duration::from_secs(hook["timeout"].as_u64().unwrap_or(DEFAULT_TIMEOUT));
    let status = match tokio::time::timeout(timeout, child.wait()).await {
        Ok(status) => status.ok(),
        Err(_) => {
            kill_tree(&mut child).await;
            None
        }
    };
    // Proses anak yang masih memegang keluaran tidak boleh menahan hook: tunggu sebentar saja.
    let aborts: Vec<_> = readers.iter().map(|r| r.abort_handle()).collect();
    let _ = tokio::time::timeout(Duration::from_secs(2), futures_join(readers)).await;
    aborts.iter().for_each(|a| a.abort());
    let (out, err) = (text_of(&out), text_of(&err));
    let both = [out.trim(), err.trim()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("\n");
    let Some(status) = status else {
        let tail = if both.is_empty() { String::new() } else { format!("\n{}", cap(&both, OUTPUT_LIMIT)) };
        return Ok(Ran { ok: false, block: false, reason: String::new(), text: format!("Timed out after {} s{tail}", timeout.as_secs()) });
    };
    // Sama dengan hook Claude Code: 0 = lanjut, 2 = blokir (alasan dari stderr), selain itu hanya peringatan.
    Ok(match status.code() {
        Some(0) => Ran { ok: true, block: false, reason: String::new(), text: both },
        Some(2) => {
            let reason =
                [err.trim(), out.trim()].into_iter().find(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| format!("Blocked by hook \"{name}\""));
            Ran { ok: true, block: true, reason: cap(&reason, 1000), text: both }
        }
        code => {
            let code = code.map(|c| c.to_string()).unwrap_or_else(|| "?".into());
            Ran {
                ok: false,
                block: false,
                reason: String::new(),
                text: if both.is_empty() { format!("Exit code {code}") } else { format!("Exit code {code}\n{both}") },
            }
        }
    })
}

async fn kill_tree(child: &mut tokio::process::Child) {
    #[cfg(windows)]
    if let Some(pid) = child.id() {
        let mut killer = tokio::process::Command::new("taskkill.exe");
        killer.args(["/PID", &pid.to_string(), "/T", "/F"]).creation_flags(0x0800_0000).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        if killer.status().await.map(|s| s.success()).unwrap_or(false) {
            let _ = child.wait().await;
            return;
        }
    }
    let _ = child.kill().await;
}

/// Catatan hook sebagai teks, untuk hasil tool atau catatan di chat.
pub fn notes_text(notes: &[Note]) -> String {
    notes
        .iter()
        .filter(|n| !n.text.is_empty() || !n.ok)
        .map(|n| format!("[hook {}{}] {}", n.hook, if n.ok { "" } else { ", failed" }, if n.text.is_empty() { "(no output)" } else { &n.text }))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_and_long_strings_match_v1() {
        assert!(tool_matches("", "run_luau", true));
        assert!(!tool_matches("", "read_script", false));
        assert!(tool_matches("*", "read_script", false));
        assert!(tool_matches("propose_change, roblox_*", "Roblox_insert_model", false));
        assert!(tool_matches("propose_change", "edit_script", true), "edit_script also proposes script changes");
        assert!(!tool_matches("edit_script", "propose_change", true));
        assert!(!tool_matches("roblox_*", "run_luau", true));
        assert!(tool_matches("a*b*c", "axxbyyc", false));
        assert!(!tool_matches("a*b*c", "ac", false));
        assert!(!tool_matches("run.luau", "run_luau", false));
        assert_eq!(luau_long_string("x"), "[[x]]");
        assert_eq!(luau_long_string("a]]b"), "[=[a]]b]=]");
        assert_eq!(luau_long_string("]]]=]"), "[==[]]]=]]==]");
        assert_eq!(target_path(&json!({ "path": ["Workspace", "Map"] })), "Workspace/Map");
        assert_eq!(target_path(&json!({ "parent": ["ServerScriptService"], "name": "Main" })), "ServerScriptService/Main");
        assert_eq!(target_path(&json!({ "docName": "gdd.md" })), "docs/gdd.md");
    }

    #[test]
    fn clean_checks_like_v1() {
        let hook = clean(&json!({ "name": "  Selene\n  check ", "event": "after_change", "action": "command", "command": " selene src ", "timeout": "10" }), 0)
            .unwrap();
        assert_eq!(hook["name"], "Selene check");
        assert_eq!(hook["command"], "selene src");
        assert_eq!(hook["timeout"], 10);
        assert_eq!(hook["enabled"], true);
        assert_eq!(clean(&json!({ "event": "answer_done", "action": "luau", "code": "print(1)" }), 2).unwrap()["name"], "Hook 3");
        let error = |raw: Value| clean(&raw, 0).unwrap_err().message;
        assert_eq!(
            error(json!({ "name": "x", "event": "later", "action": "luau", "code": "1" })),
            "Hook \"x\": event must be before_tool, after_change, answer_done"
        );
        assert_eq!(
            error(json!({ "name": "x", "event": "before_tool", "action": "luau", "code": " " })),
            "Hook \"x\": Luau code required (up to 50,000 characters)"
        );
        assert!(error(json!({ "name": "x", "event": "before_tool", "action": "command", "command": "a\nb" })).contains("one command line"));
        assert!(error(json!({ "name": "x", "event": "before_tool", "action": "command", "command": "a", "tools": "a;b" })).contains("tools may only"));
        assert!(error(json!({ "name": "x", "event": "before_tool", "action": "command", "command": "a", "timeout": 500 })).contains("1-120"));
    }
}
