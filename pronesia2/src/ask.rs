//! `pronesia2 ask` dan `pronesia2 places`: agen AI tab AI dari terminal Windows (atau skrip), tanpa jendela.
//! Rute servernya (/places, /ai/ask, /ai/ask/poll, /ai/ask/cancel, token koneksi) sama dengan bridge v1, jadi
//! `pronesia ask` v1 juga bisa diarahkan ke sini dengan PRONESIA_BRIDGE_URL=http://127.0.0.1:38475.
use crate::ai::{self, Headless, SendOptions};
use crate::app::App;
use crate::util::*;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

pub const USAGE: &str = "Pemakaian: pronesia2 ask \"<tugas>\" [--place <nama>] [--json] [--allow <tool,...>] [--allow-writes]
                 [--mode direct|review|plan] [--provider <id>] [--model <nama>]
           pronesia2 places [--json]

ask memakai agen AI tab AI tanpa jendela. Studio harus terbuka dengan place tersambung.
Tool yang mengubah place ditolak kecuali diizinkan dengan --allow run_luau,propose_change atau --allow-writes.
Tugas juga bisa lewat stdin, misalnya: Get-Content tugas.txt | pronesia2 ask";

// ---------- server ----------

/// Place yang tersambung, dipilih dengan namanya (kosong = satu-satunya place yang tersambung). Sama dengan v1.
pub fn find_place(app: &App, wanted: &str) -> R<Value> {
    let places = app.hub.places();
    let mut names: Vec<String> = places.iter().map(|p| format!("\"{}\"", p["name"].as_str().unwrap_or(""))).collect();
    names.sort();
    let list = names.join(", ");
    check(!places.is_empty(), "No place is connected. Open the place in Roblox Studio with the ProNesia connector plugin, then try again.")?;
    let name = wanted.trim().to_lowercase();
    if name.is_empty() {
        check(places.len() == 1, &format!("More than one place is connected ({list}). Pick one with --place <name>."))?;
        return Ok(places[0].clone());
    }
    let field = |p: &Value, k: &str| p[k].as_str().unwrap_or("").to_lowercase();
    let exact: Vec<&Value> =
        places.iter().filter(|p| field(p, "name") == name || field(p, "project") == name || field(p, "project") == format!("place_{name}")).collect();
    let found = if exact.is_empty() { places.iter().filter(|p| field(p, "name").contains(&name)).collect() } else { exact };
    match found.len() {
        1 => Ok(found[0].clone()),
        0 => Err(ApiError::bad(format!("No connected place is named \"{}\". Connected: {list}.", wanted.trim()))),
        _ => Err(ApiError::bad(format!(
            "\"{}\" matches more than one place ({}). Use the full name.",
            wanted.trim(),
            found.iter().map(|p| format!("\"{}\"", p["name"].as_str().unwrap_or(""))).collect::<Vec<_>>().join(", ")
        ))),
    }
}

/// Mulai jawaban tanpa jendela di chat baru "[ask] …" (terlihat di tab AI seperti chat lain).
pub fn start(app: &Arc<App>, body: &Value) -> R<Value> {
    let place = find_place(app, body["place"].as_str().unwrap_or(""))?;
    let project = place["project"].as_str().unwrap_or("").to_string();
    let message = body["message"].as_str().unwrap_or("").trim().to_string();
    check(!message.is_empty(), "Give the question or task, for example: pronesia2 ask \"list the RemoteEvents\"")?;
    let config = app.store.ai_config();
    let defaults = &config["defaults"];
    let pick = |key: &str| body[key].as_str().filter(|v| !v.trim().is_empty()).or_else(|| defaults[key].as_str()).unwrap_or("").trim().to_string();
    let (provider, model) = (pick("provider"), pick("model"));
    check(!provider.is_empty() && !model.is_empty(), "No AI provider/model chosen yet. Pick one in the AI tab of the window, or pass --provider and --model.")?;
    let mode = body["mode"].as_str().filter(|m| !m.is_empty()).map(String::from).unwrap_or_else(|| defaults["mode"].as_str().unwrap_or("review").to_string());
    check(["direct", "review", "plan"].contains(&mode.as_str()), "Mode must be direct, review or plan")?;
    let allow: Vec<String> = match &body["allow"] {
        Value::Null => Vec::new(),
        Value::Array(list) => list.iter().map(|v| v.as_str().unwrap_or("").to_string()).collect(),
        _ => return Err(ApiError::bad("allow must be a list of tool names")),
    };
    let valid = |n: &String| !n.is_empty() && n.len() <= 80 && n.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c));
    check(allow.len() <= 50 && allow.iter().all(valid), "allow must be a list of tool names")?;
    let headless = Headless { allow, allow_writes: body["allowWrites"] == true };
    let chat = ai::create_chat(app, &project)?;
    let chat_id = chat["id"].as_str().unwrap_or("").to_string();
    let effort = defaults["effort"].as_str().unwrap_or("").to_string();
    let options = SendOptions {
        text: message.clone(),
        provider: provider.clone(),
        model: model.clone(),
        mode: mode.clone(),
        effort,
        headless: Some(headless),
        attachments: Vec::new(),
    };
    // Jawaban dari terminal tidak mengubah pilihan bawaan jendela (provider, model, mode).
    let saved = app.store.ai_config();
    let run = match ai::send(app, &project, &chat_id, options) {
        Ok(run) => run,
        Err(error) => {
            let _ = ai::delete_chat(app, &project, &chat_id);
            return Err(error);
        }
    };
    let _ = app.store.save_ai_config(&saved);
    app.ai.run(&run)?.ask.store(true, Ordering::Relaxed);
    let _ = ai::rename_chat(app, &project, &chat_id, &format!("[ask] {}", clip(&message.split_whitespace().collect::<Vec<_>>().join(" "), 54)));
    Ok(json!({ "chatId": chat_id, "runId": run, "project": project, "place": place["name"], "provider": provider, "model": model, "mode": mode }))
}

fn ask_run(app: &App, id: &str) -> R<Arc<ai::Run>> {
    let run = app.ai.run(id).map_err(|_| ApiError::bad("This ask is not running here any more (the app may have restarted)."))?;
    check(run.ask.load(Ordering::Relaxed), "This ask is not running here any more (the app may have restarted).")?;
    Ok(run)
}

/// Status run dengan nama v1 (completed, cancelled, failed).
fn v1_status(status: &str) -> &str {
    match status {
        "done" => "completed",
        "stopped" => "cancelled",
        "error" => "failed",
        other => other,
    }
}

/// Event v2 dengan kolom tambahan yang dibaca `pronesia ask` v1 (tool: status/error; done: cancelled/usage).
fn v1_event(app: &App, run: &ai::Run, event: &Value) -> Value {
    let mut out = event.clone();
    match event["kind"].as_str().unwrap_or("") {
        "tool" if event["phase"] == "start" => out["status"] = json!("running"),
        "tool" => {
            let ok = event["ok"] == true;
            out["status"] = json!(if ok { "done" } else { "error" });
            if !ok {
                out["error"] = event["result"].clone();
            }
        }
        "done" => {
            out["cancelled"] = json!(event["status"] == "stopped");
            out["usage"] = run_usage(app, run);
        }
        _ => {}
    }
    out
}

/// Jumlah token semua langkah sebuah run (dari pesan asisten yang tersimpan).
fn run_usage(app: &App, run: &ai::Run) -> Value {
    let Ok(chat) = ai::load_chat(app, &run.project, &run.chat) else { return Value::Null };
    let (mut input, mut output, mut steps) = (0u64, 0u64, 0u64);
    for m in chat["messages"].as_array().into_iter().flatten().filter(|m| m["role"] == "assistant" && m["run"] == run.id.as_str()) {
        input += m["usage"]["input"].as_u64().unwrap_or(0);
        output += m["usage"]["output"].as_u64().unwrap_or(0);
        steps += 1;
    }
    if steps == 0 {
        return Value::Null;
    }
    json!({ "input": input, "output": output, "steps": steps })
}

/// Long poll: tunggu sampai `wait` ms (maks. 25 detik) untuk event baru satu jawaban.
pub async fn poll(app: &Arc<App>, body: &Value) -> R<Value> {
    let run = ask_run(app, body["runId"].as_str().unwrap_or(""))?;
    let after = body["after"].as_u64().unwrap_or(0);
    let wait = Duration::from_millis(body["wait"].as_u64().unwrap_or(0).min(25_000));
    let deadline = tokio::time::Instant::now() + wait;
    let mut changes = app.hub.subscribe();
    loop {
        let (events, finished, seq) = {
            let all = run.events.lock().unwrap();
            let events: Vec<Value> = all.iter().filter(|e| e["seq"].as_u64().unwrap_or(0) > after).cloned().collect();
            let finished = all.iter().rev().any(|e| e["kind"] == "done");
            (events, finished, all.last().and_then(|e| e["seq"].as_u64()).unwrap_or(0))
        };
        let timed_out = tokio::time::Instant::now() >= deadline;
        if !events.is_empty() || finished || timed_out {
            // "running" sampai event done tercatat (status run berubah sedikit lebih dulu), supaya klien membacanya.
            let status = run.status.lock().unwrap().clone();
            let shown = if finished || (timed_out && status != "running") { v1_status(&status) } else { "running" };
            let events: Vec<Value> = events.iter().map(|e| v1_event(app, &run, e)).collect();
            return Ok(json!({ "runId": run.id, "chatId": run.chat, "project": run.project, "status": shown, "seq": seq, "events": events }));
        }
        let _ = tokio::time::timeout_at(deadline, changes.changed()).await;
    }
}

pub fn cancel(app: &App, body: &Value) -> R<Value> {
    let run = ask_run(app, body["runId"].as_str().unwrap_or(""))?;
    if *run.status.lock().unwrap() == "running" {
        app.ai.stop(&run.id)?;
    }
    Ok(json!({ "cancelled": true }))
}

// ---------- perintah terminal ----------

#[derive(Debug, Default, PartialEq)]
pub struct AskArgs {
    pub message: String,
    pub place: Option<String>,
    pub json: bool,
    pub allow: Vec<String>,
    pub allow_writes: bool,
    pub mode: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
}

/// Argumen `pronesia2 ask` (sama dengan parseAskArgs v1).
pub fn parse_args(args: &[String]) -> Result<AskArgs, String> {
    let mut out = AskArgs::default();
    let mut words: Vec<String> = Vec::new();
    let mut i = 0;
    let value = |i: usize, flag: &str| -> Result<String, String> {
        match args.get(i + 1) {
            Some(next) if !next.starts_with("--") => Ok(next.clone()),
            _ => Err(format!("{flag} butuh nilai\n\n{USAGE}")),
        }
    };
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--json" => out.json = true,
            "--allow-writes" => out.allow_writes = true,
            "--place" => {
                out.place = Some(value(i, arg)?);
                i += 1;
            }
            "--allow" => {
                out.allow.extend(value(i, arg)?.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()));
                i += 1;
            }
            "--mode" => {
                let mode = value(i, arg)?;
                if !["direct", "review", "plan"].contains(&mode.as_str()) {
                    return Err(format!("--mode harus direct, review atau plan\n\n{USAGE}"));
                }
                out.mode = Some(mode);
                i += 1;
            }
            "--provider" => {
                out.provider = Some(value(i, arg)?);
                i += 1;
            }
            "--model" => {
                out.model = Some(value(i, arg)?);
                i += 1;
            }
            "--" => {
                words.extend(args[i + 1..].iter().cloned());
                break;
            }
            _ if arg.starts_with("--") => return Err(format!("Opsi tidak dikenal: {arg}\n\n{USAGE}")),
            _ => words.push(arg.to_string()),
        }
        i += 1;
    }
    for name in &out.allow {
        if name.len() > 80 || !name.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)) {
            return Err(format!("Nama tool tidak sah untuk --allow: {name}"));
        }
    }
    out.message = words.join(" ").trim().to_string();
    Ok(out)
}

fn read_stdin() -> String {
    use std::io::{IsTerminal, Read};
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return String::new();
    }
    let mut data = String::new();
    let _ = stdin.lock().take(60_000).read_to_string(&mut data);
    data.trim().to_string()
}

struct Client {
    http: reqwest::Client,
    base: String,
    token: String,
}

impl Client {
    async fn post(&self, route: &str, body: &Value) -> anyhow::Result<Value> {
        let response = self
            .http
            .post(format!("{}{route}", self.base))
            .bearer_auth(&self.token)
            .json(body)
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("ProNesia CLI 2 belum berjalan di {}. Buka pronesia2.exe dulu, lalu ulangi.", self.base))?;
        let ok = response.status().is_success();
        let value: Value = response.json().await.unwrap_or_default();
        anyhow::ensure!(ok, "{}", value["error"].as_str().unwrap_or("ProNesia CLI 2 menolak permintaan ini."));
        Ok(value)
    }
}

/// Jalankan `ask` ke server di `base` (dipakai perintah dan tes). Hasilnya berbentuk `--json` v1.
pub async fn ask_at(base: &str, token: &str, options: &AskArgs) -> Value {
    let http = reqwest::Client::builder().timeout(Duration::from_secs(40)).no_proxy().build().unwrap_or_default();
    run_ask(&Client { http, base: base.trim_end_matches('/').to_string(), token: token.to_string() }, options).await
}

fn client() -> anyhow::Result<Client> {
    let store = crate::store::Store::open(crate::store::default_root())?;
    let port: u16 = std::env::var("PRONESIA2_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(crate::app::DEFAULT_PORT);
    let token = std::env::var("PRONESIA_TOKEN").ok().filter(|t| !t.trim().is_empty()).map(|t| t.trim().to_string()).unwrap_or(store.token.clone());
    let http = reqwest::Client::builder().timeout(Duration::from_secs(40)).no_proxy().build()?;
    Ok(Client { http, base: format!("http://127.0.0.1:{port}"), token })
}

/// `pronesia2 places`
pub fn places_cli(args: &[String]) -> anyhow::Result<i32> {
    let json_out = args.iter().any(|a| a == "--json");
    if args.iter().any(|a| a != "--json") {
        eprintln!("Pemakaian: pronesia2 places [--json]");
        return Ok(1);
    }
    let client = client()?;
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let reply = runtime.block_on(client.post("/places", &json!({})))?;
    let places = reply["places"].as_array().cloned().unwrap_or_default();
    if json_out {
        println!("{}", Value::Array(places));
    } else if places.is_empty() {
        println!("Belum ada place yang tersambung. Buka place di Roblox Studio dengan plugin penghubung ProNesia.");
    } else {
        for p in places {
            println!("{}  ({})", p["name"].as_str().unwrap_or(""), p["project"].as_str().unwrap_or(""));
        }
    }
    Ok(0)
}

/// `pronesia2 ask`: kembalikan kode keluar (0 = selesai, 1 = gagal atau dihentikan).
pub fn ask_cli(args: &[String]) -> anyhow::Result<i32> {
    let mut options = match parse_args(args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            return Ok(1);
        }
    };
    if options.message.is_empty() {
        options.message = read_stdin();
    }
    if options.message.is_empty() {
        eprintln!("Tulis tugasnya dalam tanda kutip.\n\n{USAGE}");
        return Ok(1);
    }
    let client = client()?;
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let result = runtime.block_on(run_ask(&client, &options));
    if options.json {
        println!("{result}");
    }
    Ok(if result["ok"] == true { 0 } else { 1 })
}

async fn run_ask(client: &Client, options: &AskArgs) -> Value {
    use std::io::Write;
    let mut result = json!({ "ok": false, "place": null, "chatId": null, "runId": null, "status": "failed", "answer": "", "tools": [], "notices": [], "usage": null, "error": null });
    let quiet = options.json;
    let body = json!({ "place": options.place, "message": options.message, "allow": options.allow, "allowWrites": options.allow_writes,
        "mode": options.mode, "provider": options.provider, "model": options.model });
    let started = match client.post("/ai/ask", &body).await {
        Ok(started) => started,
        Err(error) => {
            if !quiet {
                eprintln!("{error}");
            }
            result["error"] = json!(error.to_string());
            return result;
        }
    };
    for key in ["place", "chatId", "runId"] {
        result[key] = started[key].clone();
    }
    result["status"] = json!("running");
    if !quiet {
        eprintln!(
            "[{} · {}/{} · {}]",
            started["place"].as_str().unwrap_or(""),
            started["provider"].as_str().unwrap_or(""),
            started["model"].as_str().unwrap_or(""),
            started["mode"].as_str().unwrap_or("")
        );
    }
    let run_id = started["runId"].as_str().unwrap_or("").to_string();
    let (mut after, mut answer, mut last_text) = (0u64, String::new(), String::new());
    let mut tools: Vec<(Value, Value)> = Vec::new();
    let mut notices: Vec<Value> = Vec::new();
    let mut interrupted = false;
    let mut ended = false;
    let mut stdout = std::io::stdout();
    while !ended {
        let request = json!({ "runId": run_id, "after": after, "wait": 20000 });
        let poll = client.post("/ai/ask/poll", &request);
        let poll = tokio::select! {
            poll = poll => poll,
            _ = tokio::signal::ctrl_c(), if !interrupted => {
                // Ctrl+C menghentikan jawabannya di aplikasi juga; tunggu event done-nya.
                interrupted = true;
                let _ = client.post("/ai/ask/cancel", &json!({ "runId": run_id })).await;
                continue;
            }
        };
        let poll = match poll {
            Ok(poll) => poll,
            Err(error) => {
                result["error"] = json!(error.to_string());
                result["status"] = json!("failed");
                break;
            }
        };
        for event in poll["events"].as_array().cloned().unwrap_or_default() {
            after = after.max(event["seq"].as_u64().unwrap_or(0));
            match event["kind"].as_str().unwrap_or("") {
                "text" => {
                    let text = event["text"].as_str().unwrap_or("");
                    answer.push_str(text);
                    last_text.push_str(text);
                    if !quiet {
                        let _ = write!(stdout, "{text}");
                        let _ = stdout.flush();
                    }
                }
                "tool" => {
                    // Langkah baru sesudah tool: jawaban di akhir adalah teks langkah terakhir.
                    if event["status"] == "running" && !last_text.is_empty() {
                        last_text.clear();
                        if !quiet {
                            let _ = writeln!(stdout);
                        }
                    }
                    let id = event["id"].clone();
                    let index = match tools.iter().position(|(key, _)| *key == id) {
                        Some(index) => index,
                        None => {
                            tools.push((id.clone(), json!({ "name": event["name"], "status": "running", "summary": "" })));
                            tools.len() - 1
                        }
                    };
                    let row = &mut tools[index].1;
                    row["status"] = event["status"].clone();
                    if event["summary"].as_str().is_some_and(|s| !s.is_empty()) {
                        row["summary"] = event["summary"].clone();
                    }
                    if let Some(error) = event["error"].as_str() {
                        row["error"] = json!(clip(error, 500));
                    }
                    if !quiet && (event["status"] == "done" || event["status"] == "error") {
                        let mark = if event["status"] == "error" { "✗" } else { "✓" };
                        let summary = row["summary"].as_str().filter(|s| !s.is_empty()).map(|s| format!(": {s}")).unwrap_or_default();
                        eprintln!("  {mark} {}{summary}", row["name"].as_str().unwrap_or(""));
                    }
                }
                "notice" => {
                    notices.push(event["text"].clone());
                    if !quiet {
                        eprintln!("  ! {}", event["text"].as_str().unwrap_or(""));
                    }
                }
                "error" => {
                    result["error"] = event["text"].clone();
                }
                "done" => {
                    ended = true;
                    result["usage"] = event["usage"].clone();
                    result["status"] = json!(match event["status"].as_str().unwrap_or("") {
                        "done" => "completed",
                        "stopped" => "cancelled",
                        _ => "failed",
                    });
                }
                _ => {}
            }
        }
        if !ended && poll["status"] != "running" && poll["events"].as_array().is_none_or(|e| e.is_empty()) {
            ended = true;
            result["status"] = poll["status"].clone();
        }
    }
    result["tools"] = json!(tools.into_iter().map(|(_, row)| row).collect::<Vec<_>>());
    result["notices"] = json!(notices);
    let shown = if last_text.trim().is_empty() { answer } else { last_text };
    result["answer"] = json!(shown.trim());
    result["ok"] = json!(result["status"] == "completed");
    if !quiet {
        println!();
        if let Some(error) = result["error"].as_str() {
            eprintln!("Galat: {error}");
        } else if interrupted || result["status"] == "cancelled" {
            eprintln!("Dihentikan.");
        }
    }
    result
}
