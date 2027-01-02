//! Kabar langsung dari CLI AI di terminal: pesan mulai dikerjakan, langkah yang sedang berjalan, jawaban akhir,
//! dan izin yang ditunggu. Dipakai bot Telegram supaya jawaban di HP diambil dari CLI-nya sendiri, bukan disalin
//! dari layar terminal (yang penuh animasi, penghitung waktu dan baris yang digambar ulang).
//!
//! Caranya memakai jalur resmi tiap CLI, dipasang hanya untuk CLI yang dijalankan di terminal ProNesia:
//! - Claude Code: hook HTTP lewat `--settings` (UserPromptSubmit, PreToolUse, PermissionRequest, Stop, …). Izin
//!   dan pertanyaan berpilihan bisa dijawab dari HP selama dialognya juga terbuka di PC; yang duluan berlaku.
//! - Codex: `notify` (agent-turn-complete) menjalankan `pronesia2 cli-event codex`. Notify milik pengguna sendiri di
//!   config.toml tetap dijalankan.
//! - Gemini CLI: hook BeforeAgent/AfterAgent/Notification di `.gemini/settings.json` folder terminal.
//! - OpenCode 1.x: dijalankan dengan `--port` lokal dan kata sandi sesi terminal, lalu kejadiannya dibaca dari /event.
//! - CLI lain: tidak ada kabar langsung; bot memakai isi layar sekali, saat layarnya sudah tenang.
//!
//! Semua kejadian masuk lewat /cli/<nama> dengan token sesi terminal, jadi hanya program di terminal itu yang bisa
//! mengirimnya. Kalau tidak ada yang mendengarkan (bot mati), CLI dijawab langsung dan tidak pernah tertahan.
use crate::app::App;
use crate::terminal::Terminal;
use crate::util::*;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, oneshot};

#[derive(Clone, Debug)]
pub struct Event {
    pub terminal: String,
    pub cli: String,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// CLI baru dijalankan di terminal.
    Started,
    /// CLI ditutup, terminal kembali ke shell.
    Ended,
    /// Pesan pengguna diterima CLI (dari PC atau HP).
    Prompt(String),
    /// Langkah yang sedang dikerjakan, misalnya "Membaca Toko.lua".
    Step(String),
    /// Satu jawaban selesai. `prompts`: pesan yang dijawab. `waiting`: masih ada pekerjaan latar yang bisa
    /// membangunkan CLI lagi.
    Done {
        prompts: Vec<String>,
        text: String,
        waiting: bool,
    },
    Failed {
        prompts: Vec<String>,
        text: String,
    },
    /// Jawaban dihentikan (Esc di PC atau dari HP).
    Interrupted,
    /// Izin atau pertanyaan yang bisa dijawab lewat `answer`.
    Ask(Ask),
    /// Izin atau pertanyaan itu sudah dijawab di tempat lain (di PC).
    AskClosed(String),
    /// Ada dialog di layar terminal yang tidak bisa dijawab lewat `answer`.
    Attention,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub id: String,
    /// Apa yang mau dilakukan, misalnya "menjalankan perintah".
    pub title: String,
    pub detail: String,
    /// Kosong = izin (izinkan/tolak); terisi = pertanyaan dengan pilihan ini.
    pub options: Vec<String>,
    /// Ada pilihan "Selalu".
    pub always: bool,
    /// `detail` adalah tulisan (rencana, penjelasan pilihan), bukan perintah atau isi berkas.
    pub prose: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Once,
    Always,
    Deny,
    /// Jawaban pertanyaan: teks pilihan atau tulisan sendiri.
    Text(String),
}

/// Hasil `answer`.
#[derive(Debug, PartialEq)]
pub enum Answered {
    Done,
    /// Pertanyaan berikutnya dari rangkaian yang sama (id-nya tetap).
    Next(Ask),
    /// Sudah tidak ditunggu.
    Gone,
}

enum Pending {
    Claude {
        terminal: String,
        cli: String,
        reply: oneshot::Sender<Value>,
        input: Value,
        /// Aturan "Selalu" yang disarankan Claude Code sendiri.
        rules: Vec<Value>,
        answers: Map<String, Value>,
    },
    OpenCode {
        terminal: String,
        cli: String,
        base: String,
        password: String,
        /// Id permintaan di OpenCode.
        request: String,
        questions: Vec<Value>,
        answers: Vec<Value>,
    },
}

#[derive(Default)]
struct Agent {
    cli: String,
    /// CLI ini sudah pernah mengirim kabar di terminal ini.
    live: bool,
    busy: bool,
    /// Pesan yang sedang dijawab, dan yang dikirim selagi sibuk (Claude Code menjawabnya bersama setelahnya).
    current: Vec<String>,
    queued: Vec<String>,
    /// Waktu mulai di berkas sesi, supaya peluncuran yang sama tidak diumumkan dua kali.
    started: i64,
}

pub struct CliWatch {
    tx: broadcast::Sender<Event>,
    agents: Mutex<HashMap<String, Agent>>,
    /// Waktu mulai peluncuran yang sudah ditutup, selama catatannya di berkas sesi belum menyusul.
    closed: Mutex<HashMap<String, i64>>,
    pending: Mutex<HashMap<String, Pending>>,
    next: AtomicU64,
}

impl Default for CliWatch {
    fn default() -> Self {
        Self { tx: broadcast::channel(1024).0, agents: Default::default(), closed: Default::default(), pending: Default::default(), next: AtomicU64::new(1) }
    }
}

/// CLI yang sedang terbuka di sebuah terminal.
#[derive(Clone, Debug)]
pub struct Running {
    pub cli: String,
    pub label: &'static str,
    /// Mengirim kabar langsung (jawabannya tidak perlu dibaca dari layar).
    pub live: bool,
    pub busy: bool,
}

pub fn label(cli: &str) -> &'static str {
    match cli {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "gemini" => "Gemini CLI",
        "opencode" => "OpenCode",
        "devin" => "Devin CLI",
        _ => "CLI",
    }
}

fn same_start(record: &Value, terminal: &Terminal) -> Option<i64> {
    let started = record["startedAt"].as_i64()?;
    // Catatan dari sebelum terminal ini dibuka (terminal terkunci yang dibuka lagi) bukan CLI yang sedang jalan.
    let opened = chrono::DateTime::parse_from_rfc3339(&terminal.created_at).map(|t| t.timestamp_millis()).unwrap_or(0);
    (started + 2000 >= opened && record["endedAt"].is_null()).then_some(started)
}

impl CliWatch {
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.tx.subscribe()
    }

    fn emit(&self, terminal: &str, cli: &str, kind: Kind) {
        let _ = self.tx.send(Event { terminal: terminal.to_string(), cli: cli.to_string(), kind });
    }

    fn id(&self) -> String {
        format!("{}{}", self.next.fetch_add(1, Ordering::Relaxed), random_hex(4))
    }

    /// CLI AI yang sedang terbuka di terminal ini: dari catatan peluncurannya, atau dari kabar yang pernah datang.
    pub fn running(&self, terminal: &Terminal) -> Option<Running> {
        if !terminal.alive.load(Ordering::Relaxed) {
            return None;
        }
        let record = read_json(&crate::termlock::session_file(&terminal.cwd, &terminal.id), json!({}));
        let closed = self.closed.lock().unwrap().get(&terminal.id).copied();
        let agents = self.agents.lock().unwrap();
        let agent = agents.get(&terminal.id);
        let recorded = same_start(&record, terminal).filter(|started| Some(*started) != closed).and_then(|_| record["cli"].as_str());
        let cli = match (agent.filter(|a| a.live), recorded) {
            (Some(a), _) => a.cli.clone(),
            (None, Some(cli)) => cli.to_string(),
            (None, None) => return None,
        };
        let live = agent.is_some_and(|a| a.live && a.cli == cli);
        Some(Running { label: label(&cli), live, busy: agent.is_some_and(|a| a.busy), cli })
    }

    /// Ada izin atau pertanyaan yang masih ditunggu di terminal ini.
    pub fn waiting(&self, terminal: &str) -> bool {
        self.pending.lock().unwrap().values().any(|p| match p {
            Pending::Claude { terminal: t, .. } | Pending::OpenCode { terminal: t, .. } => t == terminal,
        })
    }

    fn agent<T>(&self, terminal: &str, cli: &str, f: impl FnOnce(&mut Agent) -> T) -> T {
        let mut agents = self.agents.lock().unwrap();
        let agent = agents.entry(terminal.to_string()).or_default();
        if agent.cli != cli {
            *agent = Agent { cli: cli.to_string(), started: agent.started, ..Default::default() };
        }
        agent.live = true;
        f(agent)
    }

    fn prompt(&self, terminal: &str, cli: &str, text: &str) {
        self.agent(terminal, cli, |a| {
            if a.busy {
                a.queued.push(text.to_string());
            } else {
                a.busy = true;
                a.current = vec![text.to_string()];
            }
        });
        self.emit(terminal, cli, Kind::Prompt(text.to_string()));
    }

    /// Satu giliran selesai: pesan yang dijawabnya, lalu antrean menjadi giliran berikutnya.
    fn finish(&self, terminal: &str, cli: &str) -> Vec<String> {
        self.agent(terminal, cli, |a| {
            let done = std::mem::take(&mut a.current);
            a.current = std::mem::take(&mut a.queued);
            a.busy = !a.current.is_empty();
            done
        })
    }

    fn ended(&self, terminal: &str) {
        let gone = self.agents.lock().unwrap().remove(terminal);
        self.close_asks(terminal);
        if let Some(agent) = gone {
            self.closed.lock().unwrap().insert(terminal.to_string(), agent.started);
            self.emit(terminal, &agent.cli, Kind::Ended);
        }
    }

    fn close_asks(&self, terminal: &str) {
        let ids: Vec<(String, String)> = {
            let pending = self.pending.lock().unwrap();
            pending
                .iter()
                .filter_map(|(id, p)| match p {
                    Pending::Claude { terminal: t, cli, .. } | Pending::OpenCode { terminal: t, cli, .. } => (t == terminal).then(|| (id.clone(), cli.clone())),
                })
                .collect()
        };
        for (id, cli) in ids {
            self.close_ask(terminal, &cli, &id);
        }
    }

    fn close_ask(&self, terminal: &str, cli: &str, id: &str) {
        if self.pending.lock().unwrap().remove(id).is_some() {
            self.emit(terminal, cli, Kind::AskClosed(id.to_string()));
        }
    }
}

// ---------- kalimat untuk langkah dan izin ----------

fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
}

fn first<'a>(input: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| input[*k].as_str()).map(str::trim).filter(|v| !v.is_empty())
}

/// Nama tool tanpa awalan server MCP (mcp__pronesia__run_luau, pronesia_run_luau).
fn short_tool(tool: &str) -> &str {
    let tool = tool.rsplit("__").next().unwrap_or(tool);
    tool.strip_prefix("pronesia_").or_else(|| tool.strip_prefix("Roblox_Studio_")).unwrap_or(tool)
}

/// Satu langkah kerja dalam satu baris pendek, untuk pesan "sedang mengerjakan".
pub fn step_text(tool: &str, input: &Value) -> String {
    let name = short_tool(tool);
    let target = || first(input, &["file_path", "filePath", "path", "notebook_path"]).map(file_name);
    let script = || match &input["path"] {
        Value::Array(parts) => parts.last().and_then(|p| p.as_str()).map(String::from),
        Value::String(path) => Some(file_name(&path.replace('.', "/"))),
        _ => None,
    };
    let with = |verb: &str, what: Option<String>| what.map(|w| format!("{verb} {w}")).unwrap_or_else(|| verb.to_string());
    let text = match name {
        "Bash" | "bash" | "PowerShell" | "shell" | "exec_command" | "run_shell_command" => match first(input, &["description"]) {
            Some(what) => what.to_string(),
            None => with("Menjalankan", first(input, &["command", "cmd"]).map(String::from)),
        },
        "Read" | "read" | "read_file" => with("Membaca", target()),
        "Edit" | "MultiEdit" | "Write" | "edit" | "write" | "patch" | "apply_patch" | "write_file" | "replace" | "NotebookEdit" => with("Mengubah", target()),
        "Grep" | "Glob" | "grep" | "glob" | "list" | "LS" => with("Mencari", first(input, &["pattern", "query"]).map(String::from)),
        "WebSearch" | "WebFetch" | "websearch" | "webfetch" => "Mencari di web".into(),
        "Task" | "Agent" | "task" | "delegate" => with("Sub-agen:", first(input, &["description", "task"]).map(String::from)),
        "TodoWrite" | "todowrite" | "TaskCreate" | "TaskUpdate" => "Menyusun langkah".into(),
        "run_luau" | "roblox_execute_luau" | "execute_luau" => "Menjalankan Luau di Studio".into(),
        "read_script" => with("Membaca script", script()),
        "edit_script" | "propose_change" => with("Mengubah script", script()),
        "playtest" | "run_scenario" => "Mencoba di Play".into(),
        "studio_screenshot" | "screen_capture" => "Mengambil gambar Studio".into(),
        "studio_output" => "Membaca Output Studio".into(),
        "project_tree" | "project_map" | "get_context" | "search_scripts" => "Membaca proyek".into(),
        "inspect_build" => "Memeriksa model".into(),
        "read_skill" | "Skill" | "skill" => "Membaca panduan".into(),
        "search_roblox_docs" | "read_roblox_doc" => "Membaca dokumentasi Roblox".into(),
        other => other.replace('_', " "),
    };
    clip(text.lines().next().unwrap_or("").trim(), 90)
}

/// (judul, isi) permintaan izin: apa yang mau dilakukan, dan persisnya apa.
pub fn ask_text(tool: &str, input: &Value) -> (String, String) {
    let name = short_tool(tool);
    let show = |keys: &[&str]| first(input, keys).map(String::from);
    let pretty = || match input.as_object() {
        Some(map) if map.is_empty() => String::new(),
        Some(map) => map
            .iter()
            .map(|(k, v)| match v.as_str() {
                Some(text) => format!("{k}: {text}"),
                None => format!("{k}: {v}"),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        None => String::new(),
    };
    let (title, detail) = match name {
        "Bash" | "bash" | "PowerShell" | "shell" => ("menjalankan perintah".to_string(), show(&["command"]).unwrap_or_else(pretty)),
        "Write" | "write" => ("menulis berkas".into(), {
            let body = show(&["content"]).unwrap_or_default();
            format!("{}\n\n{body}", show(&["file_path", "filePath"]).unwrap_or_default()).trim().to_string()
        }),
        "Edit" | "MultiEdit" | "edit" | "patch" | "apply_patch" => ("mengubah berkas".into(), {
            let path = show(&["file_path", "filePath", "path"]).unwrap_or_default();
            match (input["old_string"].as_str(), input["new_string"].as_str()) {
                (Some(old), Some(new)) => format!("{path}\n\n{}", crate::telegram::short_diff(old, new, 2000)),
                _ => show(&["diff"]).map(|d| format!("{path}\n\n{d}")).unwrap_or_else(pretty),
            }
        }),
        "WebFetch" | "webfetch" => ("membuka alamat web".into(), show(&["url"]).unwrap_or_else(pretty)),
        "run_luau" | "execute_luau" | "roblox_execute_luau" => ("menjalankan Luau di Studio".into(), show(&["code", "luau"]).unwrap_or_else(pretty)),
        "ExitPlanMode" => ("mulai mengerjakan rencana ini".into(), show(&["plan"]).unwrap_or_default()),
        "external_directory" => ("membuka folder di luar proyek".into(), pretty()),
        other => (format!("memakai {}", other.replace('_', " ")), pretty()),
    };
    (title, clip(detail.trim(), 2500))
}

fn question_ask(id: &str, question: &Value, multiple: &str) -> Ask {
    let options: Vec<String> = question["options"].as_array().into_iter().flatten().filter_map(|o| o["label"].as_str().map(String::from)).collect();
    let mut detail: Vec<String> = question["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|o| Some((o["label"].as_str()?, o["description"].as_str().filter(|d| !d.trim().is_empty())?)))
        .map(|(l, d)| format!("{l}: {d}"))
        .collect();
    if question[multiple] == true {
        detail.push("Boleh lebih dari satu: balas dengan koma, misalnya Merah, Biru.".into());
    }
    Ask { id: id.into(), title: question["question"].as_str().unwrap_or("").trim().into(), detail: detail.join("\n"), options, always: false, prose: true }
}

// ---------- kejadian masuk ----------

/// Satu kejadian dari hook atau notify CLI. Nilai baliknya dikirim ke CLI sebagai jawaban hook.
pub async fn receive(app: &Arc<App>, terminal: &Arc<Terminal>, cli: &str, body: Value) -> Value {
    match cli {
        "claude" => claude(app, terminal, body).await,
        "codex" => {
            codex(app, terminal, &body);
            json!({})
        }
        "gemini" => {
            gemini(app, terminal, &body);
            json!({})
        }
        _ => json!({}),
    }
}

/// Membersihkan permintaan izin kalau Claude Code menutup sambungannya: berarti sudah dijawab di PC.
struct AskGuard {
    app: Arc<App>,
    terminal: String,
    id: String,
}

impl Drop for AskGuard {
    fn drop(&mut self) {
        self.app.cli.close_ask(&self.terminal, "claude", &self.id);
    }
}

async fn claude(app: &Arc<App>, terminal: &Arc<Terminal>, body: Value) -> Value {
    let watch = &app.cli;
    let id = terminal.id.as_str();
    let text = |key: &str| body[key].as_str().unwrap_or("").trim().to_string();
    match body["hook_event_name"].as_str().unwrap_or("") {
        "UserPromptSubmit" => watch.prompt(id, "claude", &text("prompt")),
        "PreToolUse" => {
            watch.agent(id, "claude", |a| a.busy = true);
            let tool = body["tool_name"].as_str().unwrap_or("");
            if !["AskUserQuestion", "ExitPlanMode"].contains(&tool) {
                watch.emit(id, "claude", Kind::Step(step_text(tool, &body["tool_input"])));
            }
        }
        "PermissionRequest" => return claude_permission(app, terminal, &body).await,
        "Notification" => {
            let kind = body["notification_type"].as_str().unwrap_or("");
            if ["permission_prompt", "elicitation_dialog", "elicitation_url_dialog", "agent_needs_input"].contains(&kind) && !watch.waiting(id) {
                watch.agent(id, "claude", |_| ());
                watch.emit(id, "claude", Kind::Attention);
            }
        }
        "Stop" => {
            let prompts = watch.finish(id, "claude");
            let waiting = body["background_tasks"].as_array().is_some_and(|t| !t.is_empty());
            watch.emit(id, "claude", Kind::Done { prompts, text: text("last_assistant_message"), waiting });
        }
        "StopFailure" => {
            let prompts = watch.finish(id, "claude");
            let message = [text("last_assistant_message"), text("error_details"), text("error")].into_iter().find(|t| !t.is_empty()).unwrap_or_default();
            watch.emit(id, "claude", Kind::Failed { prompts, text: message });
        }
        "Interrupt" => {
            watch.agent(id, "claude", |a| {
                a.busy = false;
                a.current.clear();
                a.queued.clear();
            });
            watch.emit(id, "claude", Kind::Interrupted);
        }
        // /clear dan /resume juga menutup sesi, tapi Claude Code-nya tetap terbuka.
        "SessionEnd" if !["clear", "resume"].contains(&body["reason"].as_str().unwrap_or("")) => watch.ended(id),
        _ => {}
    }
    json!({})
}

/// Izin dan pertanyaan Claude Code: sambungan ditahan sampai dijawab dari HP. Dialog yang sama tetap terbuka di PC;
/// kalau dijawab di sana, Claude Code menutup sambungan ini. Tanpa HP yang menunggu, langsung dikembalikan kosong.
async fn claude_permission(app: &Arc<App>, terminal: &Arc<Terminal>, body: &Value) -> Value {
    let watch = &app.cli;
    watch.agent(&terminal.id, "claude", |a| a.busy = true);
    if !crate::telegram::wants(app, &terminal.id) {
        return json!({});
    }
    let tool = body["tool_name"].as_str().unwrap_or("");
    let input = body["tool_input"].clone();
    let id = watch.id();
    // "Selalu" hanya kalau semua saran Claude Code adalah aturan izin untuk tool ini (bukan ganti mode atau folder).
    let suggestions = body["permission_suggestions"].as_array().cloned().unwrap_or_default();
    let simple = !suggestions.is_empty() && suggestions.iter().all(|s| s["type"] == "addRules" && s["behavior"] == "allow");
    let rules = if simple { suggestions } else { Vec::new() };
    let question = input["questions"].as_array().and_then(|q| q.first()).filter(|_| tool == "AskUserQuestion").cloned();
    let ask = match question {
        Some(question) => question_ask(&id, &question, "multiSelect"),
        None => {
            let (title, detail) = ask_text(tool, &input);
            Ask { id: id.clone(), title, detail, options: Vec::new(), always: !rules.is_empty(), prose: tool == "ExitPlanMode" }
        }
    };
    let (reply, answer) = oneshot::channel();
    watch
        .pending
        .lock()
        .unwrap()
        .insert(id.clone(), Pending::Claude { terminal: terminal.id.clone(), cli: "claude".into(), reply, input, rules, answers: Map::new() });
    let _guard = AskGuard { app: app.clone(), terminal: terminal.id.clone(), id: id.clone() };
    watch.emit(&terminal.id, "claude", Kind::Ask(ask));
    match answer.await {
        Ok(decision) => json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": decision } }),
        Err(_) => json!({}),
    }
}

fn codex(app: &App, terminal: &Terminal, body: &Value) {
    if body["type"] != "agent-turn-complete" {
        return;
    }
    let prompts = body["input-messages"].as_array().into_iter().flatten().filter_map(|m| m.as_str().map(|m| m.trim().to_string())).collect();
    let text = body["last-assistant-message"].as_str().unwrap_or("").trim().to_string();
    // Codex hanya mengabari saat selesai, jadi `live` berarti jawabannya akan datang lewat sini juga lain kali.
    app.cli.agent(&terminal.id, "codex", |_| ());
    app.cli.emit(&terminal.id, "codex", Kind::Done { prompts, text, waiting: false });
}

fn gemini(app: &App, terminal: &Terminal, body: &Value) {
    let id = terminal.id.as_str();
    let text = |key: &str| body[key].as_str().unwrap_or("").trim().to_string();
    match body["hook_event_name"].as_str().unwrap_or("") {
        "SessionStart" => app.cli.agent(id, "gemini", |_| ()),
        "BeforeAgent" => app.cli.prompt(id, "gemini", &text("prompt")),
        "AfterAgent" => {
            app.cli.finish(id, "gemini");
            app.cli.emit(id, "gemini", Kind::Done { prompts: vec![text("prompt")], text: text("prompt_response"), waiting: false });
        }
        "Notification" => app.cli.emit(id, "gemini", Kind::Attention),
        "SessionEnd" if body["reason"] != "clear" => app.cli.ended(id),
        _ => {}
    }
}

/// Jawab izin atau pertanyaan dari HP.
pub async fn answer(app: &App, id: &str, answer: Answer) -> Answered {
    let Some(pending) = app.cli.pending.lock().unwrap().remove(id) else { return Answered::Gone };
    match pending {
        Pending::Claude { terminal, cli, reply, input, rules, mut answers } => {
            let decision = match &answer {
                Answer::Deny => json!({ "behavior": "deny", "message": "Ditolak pengguna dari HP." }),
                Answer::Text(text) => {
                    let questions = input["questions"].as_array().cloned().unwrap_or_default();
                    let asked = questions.get(answers.len()).and_then(|q| q["question"].as_str()).unwrap_or("").to_string();
                    answers.insert(asked, json!(text));
                    if let Some(next) = questions.get(answers.len()) {
                        let ask = question_ask(id, next, "multiSelect");
                        app.cli.pending.lock().unwrap().insert(id.to_string(), Pending::Claude { terminal, cli, reply, input, rules, answers });
                        return Answered::Next(ask);
                    }
                    let mut updated = input.clone();
                    updated["answers"] = Value::Object(answers);
                    json!({ "behavior": "allow", "updatedInput": updated })
                }
                // updatedInput wajib untuk ExitPlanMode, dan isinya sama persis dengan yang ditampilkan di HP.
                Answer::Once => json!({ "behavior": "allow", "updatedInput": input }),
                Answer::Always => json!({ "behavior": "allow", "updatedInput": input, "updatedPermissions": rules }),
            };
            if reply.send(decision).is_ok() {
                Answered::Done
            } else {
                Answered::Gone
            }
        }
        Pending::OpenCode { terminal, cli, base, password, request, questions, mut answers } => {
            let (path, body) = match &answer {
                Answer::Text(text) => {
                    let many = questions.get(answers.len()).is_some_and(|q| q["multiple"] == true);
                    let picked: Vec<&str> = if many { text.split(',').map(str::trim).filter(|t| !t.is_empty()).collect() } else { vec![text.as_str()] };
                    answers.push(json!(picked));
                    if let Some(next) = questions.get(answers.len()) {
                        let ask = question_ask(id, next, "multiple");
                        let again = Pending::OpenCode { terminal, cli, base, password, request, questions, answers };
                        app.cli.pending.lock().unwrap().insert(id.to_string(), again);
                        return Answered::Next(ask);
                    }
                    (format!("/question/{request}/reply"), json!({ "answers": answers }))
                }
                Answer::Deny if !questions.is_empty() => (format!("/question/{request}/reject"), json!({})),
                Answer::Deny => (format!("/permission/{request}/reply"), json!({ "reply": "reject" })),
                Answer::Once => (format!("/permission/{request}/reply"), json!({ "reply": "once" })),
                Answer::Always => (format!("/permission/{request}/reply"), json!({ "reply": "always" })),
            };
            let sent =
                local_http().post(format!("{base}{path}")).basic_auth("opencode", Some(&password)).timeout(Duration::from_secs(10)).json(&body).send().await;
            match sent {
                Ok(r) if r.status().is_success() => Answered::Done,
                _ => Answered::Gone,
            }
        }
    }
}

// ---------- OpenCode ----------

fn local_http() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().connect_timeout(Duration::from_secs(3)).build().unwrap_or_default()
}

/// Yang sudah diketahui dari aliran kejadian OpenCode.
#[derive(Default)]
struct OpenCodeState {
    children: HashSet<String>,
    roles: HashMap<String, String>,
    parents: HashMap<String, String>,
    /// Teks tiap pesan, per bagian, sesuai urutan datangnya.
    texts: HashMap<String, Vec<(String, String)>>,
    prompted: HashSet<String>,
    done: HashSet<String>,
    tools: HashSet<String>,
    /// Id permintaan di OpenCode -> id di sini.
    asks: HashMap<String, String>,
}

impl OpenCodeState {
    fn text(&self, message: &str) -> String {
        self.texts.get(message).map(|p| p.iter().map(|(_, t)| t.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n")).unwrap_or_default()
    }

    /// Terjemahkan satu kejadian. Permintaan izin dikembalikan sebagai `Request` karena butuh jalur jawabannya.
    fn read(&mut self, event: &Value) -> Vec<OpenCodeOut> {
        let p = &event["properties"];
        let session = p["sessionID"].as_str().or(p["info"]["sessionID"].as_str()).unwrap_or("");
        let child = self.children.contains(session);
        let mut out = Vec::new();
        match event["type"].as_str().unwrap_or("") {
            "session.created" | "session.updated" if p["info"]["parentID"].is_string() => {
                if let Some(id) = p["info"]["id"].as_str() {
                    self.children.insert(id.to_string());
                }
            }
            "message.updated" if !child => {
                let info = &p["info"];
                let (Some(id), Some(role)) = (info["id"].as_str(), info["role"].as_str()) else { return out };
                self.roles.insert(id.to_string(), role.to_string());
                if role == "user" {
                    self.prompt(id, &mut out);
                    return out;
                }
                if let Some(parent) = info["parentID"].as_str() {
                    self.parents.insert(id.to_string(), parent.to_string());
                }
                let asked = || info["parentID"].as_str().map(|p| self.text(p)).filter(|t| !t.is_empty()).into_iter().collect::<Vec<_>>();
                if info["error"].is_object() {
                    let prompts = asked();
                    if self.done.insert(id.to_string()) {
                        out.push(OpenCodeOut::Event(if info["error"]["name"] == "MessageAbortedError" {
                            Kind::Interrupted
                        } else {
                            let text = info["error"]["data"]["message"].as_str().or(info["error"]["name"].as_str()).unwrap_or("galat tidak dikenal");
                            Kind::Failed { prompts, text: text.to_string() }
                        }));
                    }
                    return out;
                }
                // Pesan yang berhenti untuk memakai tool belum jawaban akhir.
                let finish = info["finish"].as_str().unwrap_or("");
                if info["time"]["completed"].is_number() && !finish.is_empty() && !["tool-calls", "unknown"].contains(&finish) {
                    let prompts = asked();
                    if self.done.insert(id.to_string()) {
                        out.push(OpenCodeOut::Event(Kind::Done { prompts, text: self.text(id), waiting: false }));
                    }
                }
            }
            "message.part.updated" if !child && !self.children.contains(p["part"]["sessionID"].as_str().unwrap_or("")) => {
                let part = &p["part"];
                let (Some(id), Some(message)) = (part["id"].as_str(), part["messageID"].as_str()) else { return out };
                match part["type"].as_str().unwrap_or("") {
                    "text" if part["synthetic"] != true && part["ignored"] != true => {
                        let text = part["text"].as_str().unwrap_or("").to_string();
                        let parts = self.texts.entry(message.to_string()).or_default();
                        match parts.iter_mut().find(|(k, _)| k == id) {
                            Some(slot) => slot.1 = text,
                            None => parts.push((id.to_string(), text)),
                        }
                        self.prompt(message, &mut out);
                    }
                    "tool" if part["state"]["status"] == "running" && self.tools.insert(id.to_string()) => {
                        let tool = part["tool"].as_str().unwrap_or("");
                        if tool != "question" {
                            out.push(OpenCodeOut::Event(Kind::Step(step_text(tool, &part["state"]["input"]))));
                        }
                    }
                    _ => {}
                }
            }
            "permission.asked" | "question.asked" => out.push(OpenCodeOut::Request(p.clone())),
            "permission.replied" | "question.replied" | "question.rejected" => {
                if let Some(id) = p["requestID"].as_str().and_then(|r| self.asks.remove(r)) {
                    out.push(OpenCodeOut::Event(Kind::AskClosed(id)));
                }
            }
            _ => {}
        }
        out
    }

    /// Pesan pengguna diumumkan sekali, saat peran dan teksnya sudah sama-sama diketahui.
    fn prompt(&mut self, message: &str, out: &mut Vec<OpenCodeOut>) {
        let text = self.text(message);
        if self.roles.get(message).is_some_and(|r| r == "user") && !text.is_empty() && self.prompted.insert(message.to_string()) {
            out.push(OpenCodeOut::Event(Kind::Prompt(text)));
        }
    }
}

#[derive(Debug, PartialEq)]
enum OpenCodeOut {
    Event(Kind),
    Request(Value),
}

async fn opencode_stream(app: &Arc<App>, terminal: &Arc<Terminal>, base: &str, password: &str) -> anyhow::Result<()> {
    use futures_util::StreamExt;
    let request = local_http().get(format!("{base}/event")).basic_auth("opencode", Some(password)).send();
    // Permintaan yang masuk saat OpenCode masih menyala bisa menggantung selamanya: batasi, lalu coba lagi.
    let response = tokio::time::timeout(Duration::from_secs(4), request).await??.error_for_status()?;
    let watch = &app.cli;
    let id = terminal.id.clone();
    watch.agent(&id, "opencode", |a| a.busy = false);
    let mut state = OpenCodeState::default();
    let mut stream = response.bytes_stream();
    let mut buffer: Vec<u8> = Vec::new();
    while let Some(chunk) = stream.next().await {
        buffer.extend_from_slice(&chunk?);
        while let Some(end) = buffer.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buffer.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            let Some(event) = line.trim().strip_prefix("data:").and_then(|d| serde_json::from_str::<Value>(d.trim()).ok()) else { continue };
            for out in state.read(&event) {
                match out {
                    OpenCodeOut::Event(kind) => {
                        watch.agent(&id, "opencode", |a| match &kind {
                            Kind::Prompt(_) | Kind::Step(_) => a.busy = true,
                            Kind::Done { .. } | Kind::Failed { .. } | Kind::Interrupted => a.busy = false,
                            _ => {}
                        });
                        if let Kind::AskClosed(ask) = &kind {
                            watch.close_ask(&id, "opencode", ask);
                        } else {
                            watch.emit(&id, "opencode", kind);
                        }
                    }
                    OpenCodeOut::Request(request) => {
                        let Some(key) = request["id"].as_str().filter(|_| crate::telegram::wants(app, &id)) else { continue };
                        let ask_id = watch.id();
                        let questions = request["questions"].as_array().cloned().unwrap_or_default();
                        let ask = match questions.first() {
                            Some(question) => question_ask(&ask_id, question, "multiple"),
                            None => {
                                let (title, detail) = ask_text(request["permission"].as_str().unwrap_or(""), &opencode_detail(&request));
                                let always = request["always"].as_array().is_some_and(|a| !a.is_empty());
                                Ask { id: ask_id.clone(), title, detail, options: Vec::new(), always, prose: false }
                            }
                        };
                        state.asks.insert(key.to_string(), ask_id.clone());
                        watch.pending.lock().unwrap().insert(
                            ask_id,
                            Pending::OpenCode {
                                terminal: id.clone(),
                                cli: "opencode".into(),
                                base: base.to_string(),
                                password: password.to_string(),
                                request: key.to_string(),
                                questions,
                                answers: Vec::new(),
                            },
                        );
                        watch.emit(&id, "opencode", Kind::Ask(ask));
                    }
                }
            }
        }
    }
    Ok(())
}

/// Isi izin OpenCode: metadata yang berguna (perintah, berkas, diff), atau pola yang diminta.
fn opencode_detail(request: &Value) -> Value {
    let meta = &request["metadata"];
    let patterns = || request["patterns"].as_array().into_iter().flatten().filter_map(|p| p.as_str()).collect::<Vec<_>>().join("\n");
    match request["permission"].as_str().unwrap_or("") {
        "bash" => json!({ "command": meta["command"].as_str().map(String::from).unwrap_or_else(patterns) }),
        "edit" => json!({ "filePath": meta["filepath"].as_str().map(String::from).unwrap_or_else(patterns), "diff": meta["diff"].as_str().unwrap_or("") }),
        "webfetch" => json!({ "url": meta["url"].as_str().map(String::from).unwrap_or_else(patterns) }),
        "external_directory" => match meta["command"].as_str() {
            Some(command) => json!({ "folder": patterns(), "perintah": command }),
            None => json!({ "folder": patterns() }),
        },
        _ => json!({ "izin": patterns() }),
    }
}

/// Pantau terminal selama bot menyala: umumkan CLI yang baru dijalankan atau ditutup, dan sambungkan OpenCode.
pub async fn watch(app: Arc<App>, stopped: impl Fn() -> bool) {
    let mut seen: HashMap<String, i64> = HashMap::new();
    let mut streams: HashMap<String, tokio::task::JoinHandle<()>> = HashMap::new();
    loop {
        for terminal in app.terminals.alive() {
            let record = read_json(&crate::termlock::session_file(&terminal.cwd, &terminal.id), json!({}));
            let cli = record["cli"].as_str().unwrap_or("").to_string();
            let last = seen.get(&terminal.id).copied().unwrap_or(0);
            match same_start(&record, &terminal) {
                Some(started) if started != last && !cli.is_empty() => {
                    seen.insert(terminal.id.clone(), started);
                    {
                        let mut agents = app.cli.agents.lock().unwrap();
                        let agent = agents.entry(terminal.id.clone()).or_default();
                        if agent.started != started {
                            // Kabar dari peluncuran ini bisa sudah datang lebih dulu; yang dari peluncuran lama dilupakan.
                            let keep = agent.cli == cli && agent.started == 0 && agent.live;
                            if !keep {
                                *agent = Agent { cli: cli.clone(), ..Default::default() };
                            }
                            agent.started = started;
                        }
                    }
                    app.cli.emit(&terminal.id, &cli, Kind::Started);
                    if let Some(old) = streams.remove(&terminal.id) {
                        old.abort();
                    }
                    if let (true, Some(port)) = (cli == "opencode", record["port"].as_u64()) {
                        let (app, terminal) = (app.clone(), terminal.clone());
                        streams.insert(
                            terminal.id.clone(),
                            tokio::spawn(async move {
                                let base = format!("http://127.0.0.1:{port}");
                                let since = Instant::now();
                                // OpenCode butuh beberapa detik untuk menyala. Setelah tersambung, aliran yang putus
                                // disambung lagi; kalau OpenCode-nya ditutup, tugas ini dihentikan oleh `watch`.
                                let mut joined = false;
                                while terminal.alive.load(Ordering::Relaxed) && (joined || since.elapsed() < Duration::from_secs(120)) {
                                    joined |= opencode_stream(&app, &terminal, &base, &terminal.run_token).await.is_ok();
                                    tokio::time::sleep(Duration::from_millis(500)).await;
                                }
                            }),
                        );
                    }
                }
                None if last != 0 => {
                    seen.insert(terminal.id.clone(), 0);
                    if let Some(old) = streams.remove(&terminal.id) {
                        old.abort();
                    }
                    app.cli.ended(&terminal.id);
                }
                _ => {}
            }
        }
        if stopped() {
            for (_, stream) in streams {
                stream.abort();
            }
            return;
        }
        tokio::time::sleep(Duration::from_millis(700)).await;
    }
}

// ---------- pemasangan per CLI ----------

/// Pengaturan Claude Code untuk `--settings`: hook HTTP ke aplikasi ini. Tokennya dibaca dari environment terminal,
/// jadi tidak tertulis di berkas.
pub fn claude_settings(url: &str) -> Value {
    let hook = |seconds: u64| {
        json!([{ "hooks": [{ "type": "http", "url": format!("{url}/cli/claude"), "timeout": seconds,
            "headers": { "Authorization": "Bearer $PRONESIA_RUN_TOKEN" }, "allowedEnvVars": ["PRONESIA_RUN_TOKEN"] }] }])
    };
    let mut hooks = Map::new();
    for event in ["UserPromptSubmit", "PreToolUse", "Notification", "Stop", "StopFailure", "Interrupt", "SessionEnd"] {
        hooks.insert(event.into(), hook(5));
    }
    // Menunggu jawaban dari HP. Dialog di PC tetap terbuka selama itu, jadi tidak ada yang tertahan.
    hooks.insert("PermissionRequest".into(), hook(24 * 3600));
    json!({ "hooks": hooks })
}

/// Hook Gemini CLI di .gemini/settings.json: menjalankan `pronesia2 cli-event gemini` dengan kejadian di stdin.
pub fn gemini_hooks(exe: &Path) -> Value {
    let exe = exe.to_string_lossy();
    // Gemini CLI menjalankan hook lewat PowerShell di Windows dan sh di tempat lain.
    let command =
        if cfg!(windows) { format!("& '{}' cli-event gemini", exe.replace('\'', "''")) } else { format!("'{}' cli-event gemini", exe.replace('\'', "'\\''")) };
    let mut hooks = Map::new();
    for event in ["SessionStart", "BeforeAgent", "AfterAgent", "Notification", "SessionEnd"] {
        hooks.insert(event.into(), json!([{ "hooks": [{ "type": "command", "name": "ProNesia", "command": command, "timeout": 8000 }] }]));
    }
    Value::Object(hooks)
}

/// Nilai `notify` untuk `codex -c`, ditulis sebagai larik TOML.
pub fn codex_notify(exe: &Path) -> String {
    format!("notify=['{}','cli-event','codex']", exe.to_string_lossy().replace('\'', ""))
}

/// `pronesia2 cli-event <cli>`: teruskan satu kejadian ke aplikasi. Tidak pernah menggagalkan CLI-nya.
pub fn run_event(args: &[String]) {
    let cli = args.first().map(String::as_str).unwrap_or("");
    // Codex menaruh JSON di argumen terakhir; Gemini CLI mengirimnya lewat stdin.
    let raw = match args.get(1) {
        Some(json) => json.clone(),
        None => {
            let mut text = String::new();
            let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut text);
            text
        }
    };
    let url = std::env::var("PRONESIA_BRIDGE_URL").unwrap_or_default();
    let token = std::env::var("PRONESIA_RUN_TOKEN").unwrap_or_default();
    if let (Ok(body), false) = (serde_json::from_str::<Value>(raw.trim_start_matches('\u{feff}').trim()), url.is_empty() || token.is_empty()) {
        if let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() {
            let _ = runtime
                .block_on(async { local_http().post(format!("{url}/cli/{cli}")).bearer_auth(&token).timeout(Duration::from_secs(5)).json(&body).send().await });
        }
    }
    if cli == "gemini" {
        // Hook Gemini CLI mengharapkan JSON di stdout.
        println!("{{}}");
    }
    if cli == "codex" {
        // `-c notify` mengganti notify milik pengguna, jadi programnya tetap dijalankan dari sini.
        let home = std::env::var("CODEX_HOME").ok().filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| crate::termlock::home().map(|h| h.join(".codex")));
        let config = home.and_then(|h| std::fs::read_to_string(h.join("config.toml")).ok()).unwrap_or_default();
        if let Some((program, rest)) = user_notify(&config).as_deref().and_then(|n| n.split_first()) {
            let _ = std::process::Command::new(program).args(rest).arg(&raw).spawn();
        }
    }
}

/// `notify = ["program", "arg"]` di config.toml Codex (sebelum tabel pertama). Hanya larik teks yang dibaca.
pub fn user_notify(toml: &str) -> Option<Vec<String>> {
    let mut rest = None;
    let mut offset = 0;
    for line in toml.split_inclusive('\n') {
        let bare = line.trim_start();
        if bare.starts_with('[') {
            break;
        }
        if let Some(value) = bare.strip_prefix("notify").map(str::trim_start).and_then(|v| v.strip_prefix('=')) {
            rest = Some(&toml[offset + line.len() - value.len()..]);
            break;
        }
        offset += line.len();
    }
    let mut chars = rest?.trim_start().strip_prefix('[')?.chars().peekable();
    let mut out = Vec::new();
    loop {
        match chars.next()? {
            ']' => break,
            '\'' => out.push(chars.by_ref().take_while(|c| *c != '\'').collect()),
            '"' => {
                let mut text = String::new();
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => match chars.next()? {
                            'n' => text.push('\n'),
                            't' => text.push('\t'),
                            other => text.push(other),
                        },
                        c => text.push(c),
                    }
                }
                out.push(text);
            }
            '#' => while chars.next_if(|c| *c != '\n').is_some() {},
            _ => {}
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_and_permissions_read_plainly() {
        assert_eq!(step_text("Bash", &json!({ "command": "npm test", "description": "Jalankan tes" })), "Jalankan tes");
        assert_eq!(step_text("bash", &json!({ "command": "npm test\nls" })), "Menjalankan npm test");
        assert_eq!(step_text("Read", &json!({ "file_path": "C:\\game\\src\\Toko.lua" })), "Membaca Toko.lua");
        assert_eq!(step_text("mcp__pronesia__read_script", &json!({ "path": ["ServerScriptService", "Toko"] })), "Membaca script Toko");
        assert_eq!(step_text("pronesia_run_luau", &json!({ "code": "print(1)" })), "Menjalankan Luau di Studio");
        assert_eq!(step_text("alat_baru", &json!({})), "alat baru");
        assert_eq!(ask_text("Bash", &json!({ "command": "rm -rf x", "description": "Hapus" })), ("menjalankan perintah".into(), "rm -rf x".into()));
        let (title, detail) = ask_text("mcp__lain__kirim_surat", &json!({ "ke": "a@b.c" }));
        assert_eq!((title.as_str(), detail.as_str()), ("memakai kirim surat", "ke: a@b.c"));
        assert!(ask_text("Edit", &json!({ "file_path": "a.lua", "old_string": "x = 1", "new_string": "x = 2" })).1.contains("- x = 1\n+ x = 2"));
    }

    #[test]
    fn user_notify_is_read_from_codex_config() {
        assert_eq!(
            user_notify("model = \"x\"\nnotify = [\"python3\", \"C:\\\\a b\\\\n.py\"] # bunyi\n[tui]\n"),
            Some(vec!["python3".into(), "C:\\a b\\n.py".into()])
        );
        assert_eq!(user_notify("notify = [\n  'say',\n  # komentar\n  'selesai',\n]"), Some(vec!["say".into(), "selesai".into()]));
        assert_eq!(user_notify("[tui]\nnotify = [\"x\"]"), None);
        assert_eq!(user_notify("notify = []"), None);
        assert_eq!(user_notify(""), None);
    }

    #[test]
    fn opencode_events_become_one_answer() {
        let mut state = OpenCodeState::default();
        let mut all = Vec::new();
        let events = [
            json!({ "type": "session.created", "properties": { "sessionID": "s1", "info": { "id": "s1" } } }),
            json!({ "type": "session.created", "properties": { "sessionID": "s2", "info": { "id": "s2", "parentID": "s1" } } }),
            json!({ "type": "message.updated", "properties": { "sessionID": "s1", "info": { "id": "u1", "role": "user", "sessionID": "s1" } } }),
            json!({ "type": "message.part.updated", "properties": { "sessionID": "s1", "part": { "id": "p1", "type": "text", "text": "Perbaiki toko", "messageID": "u1", "sessionID": "s1" } } }),
            json!({ "type": "message.updated", "properties": { "sessionID": "s1", "info": { "id": "a1", "role": "assistant", "parentID": "u1", "sessionID": "s1" } } }),
            json!({ "type": "message.part.updated", "properties": { "sessionID": "s1", "part": { "id": "t1", "type": "tool", "tool": "read", "messageID": "a1", "state": { "status": "running", "input": { "filePath": "/x/Toko.lua" } } } } }),
            json!({ "type": "message.updated", "properties": { "sessionID": "s1", "info": { "id": "a1", "role": "assistant", "parentID": "u1", "finish": "tool-calls", "time": { "completed": 1 } } } }),
            // Jawaban sub-agen tidak dikirim.
            json!({ "type": "message.updated", "properties": { "sessionID": "s2", "info": { "id": "b1", "role": "assistant", "finish": "stop", "time": { "completed": 1 } } } }),
            json!({ "type": "message.part.updated", "properties": { "sessionID": "s1", "part": { "id": "p2", "type": "text", "text": "", "messageID": "a2" } } }),
            json!({ "type": "message.part.updated", "properties": { "sessionID": "s1", "part": { "id": "p2", "type": "text", "text": "Selesai.", "messageID": "a2" } } }),
            json!({ "type": "message.updated", "properties": { "sessionID": "s1", "info": { "id": "a2", "role": "assistant", "parentID": "u1", "finish": "stop", "time": { "completed": 2 } } } }),
            json!({ "type": "message.updated", "properties": { "sessionID": "s1", "info": { "id": "a2", "role": "assistant", "parentID": "u1", "finish": "stop", "time": { "completed": 2 } } } }),
            json!({ "type": "message.updated", "properties": { "sessionID": "s1", "info": { "id": "a3", "role": "assistant", "parentID": "u1", "error": { "name": "MessageAbortedError", "data": {} } } } }),
        ];
        for event in &events {
            all.extend(state.read(event));
        }
        assert_eq!(
            all,
            vec![
                OpenCodeOut::Event(Kind::Prompt("Perbaiki toko".into())),
                OpenCodeOut::Event(Kind::Step("Membaca Toko.lua".into())),
                OpenCodeOut::Event(Kind::Done { prompts: vec!["Perbaiki toko".into()], text: "Selesai.".into(), waiting: false }),
                OpenCodeOut::Event(Kind::Interrupted),
            ]
        );
    }

    #[test]
    fn claude_hooks_keep_the_token_out_of_the_file() {
        let settings = claude_settings("http://127.0.0.1:38475");
        let stop = &settings["hooks"]["Stop"][0]["hooks"][0];
        assert_eq!(stop["url"], "http://127.0.0.1:38475/cli/claude");
        assert_eq!(stop["headers"]["Authorization"], "Bearer $PRONESIA_RUN_TOKEN");
        assert!(settings["hooks"]["PermissionRequest"][0]["hooks"][0]["timeout"].as_u64().unwrap() > 3600);
        assert_eq!(codex_notify(Path::new("C:\\Apps dir\\pronesia2.exe")), "notify=['C:\\Apps dir\\pronesia2.exe','cli-event','codex']");
    }
}
