//! Klien server MCP bawaan Roblox Studio (Assistant > Manage MCP Servers > "Enable Studio as MCP server").
//! Dari sini agen mendapat Play/Stop playtest, Output Studio (console) dan screenshot viewport, sama seperti v1,
//! tanpa menambah beban ke plugin penghubung. Server Studio berjalan sebagai proses terpisah (mcp.bat).
use crate::util::*;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::oneshot;

/// Pesan galat bila server MCP Studio belum aktif. Model meneruskannya ke pengguna.
pub const NOT_SET_UP: &str = "Roblox Studio's built-in MCP server is not available. In Roblox Studio open the Assistant, then ... > Manage MCP Servers > turn on \"Enable Studio as MCP server\", keep the place open, and try again.";

/// Tool Studio yang hanya membaca (boleh di mode Plan, tanpa persetujuan).
pub const READ_ONLY: &[&str] = &["script_read", "search_game_tree", "screen_capture", "get_console_output", "skill", "list_roblox_studios", "get_studio_mode"];
/// Tool Studio yang sudah punya tool ProNesia sendiri (playtest, studio_output, studio_screenshot), jadi tidak diteruskan dua kali.
pub const WRAPPED: &[&str] = &["start_stop_play", "get_console_output", "screen_capture", "list_roblox_studios"];

pub struct Image {
    pub mime: String,
    pub data: String,
}

pub struct RichResult {
    pub text: String,
    pub images: Vec<Image>,
}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

struct Conn {
    stdin: tokio::sync::Mutex<tokio::process::ChildStdin>,
    pending: Pending,
    alive: Arc<std::sync::atomic::AtomicBool>,
    _child: tokio::process::Child,
}

#[derive(Default)]
pub struct StudioMcp {
    conn: tokio::sync::Mutex<Option<Arc<Conn>>>,
    next_id: AtomicU64,
    tools: Mutex<Option<Vec<Value>>>,
    failed_at: Mutex<Option<Instant>>,
    studio: Mutex<Option<(String, String, Instant)>>,
}

/// Perintah untuk menjalankan server MCP Studio. PRONESIA_ROBLOX_MCP_COMMAND (+ _ARGS berupa array JSON) untuk tes.
pub fn command_spec() -> Option<(String, Vec<String>)> {
    if let Ok(command) = std::env::var("PRONESIA_ROBLOX_MCP_COMMAND") {
        if !command.is_empty() {
            let args = std::env::var("PRONESIA_ROBLOX_MCP_ARGS").ok().and_then(|a| serde_json::from_str::<Vec<String>>(&a).ok()).unwrap_or_default();
            return Some((command, args));
        }
    }
    if !cfg!(windows) {
        return None;
    }
    let local = std::env::var("LOCALAPPDATA").ok()?;
    let bat = std::path::Path::new(&local).join("Roblox").join("mcp.bat");
    if !bat.is_file() {
        return None;
    }
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let cmd = std::path::Path::new(&system).join("System32").join("cmd.exe");
    Some((cmd.to_string_lossy().into_owned(), vec!["/c".into(), bat.to_string_lossy().into_owned()]))
}

/// Sama dengan normalizeStudioToolArgs v1: script_read dengan nomor baris harus membaca sebagian, bukan seluruh berkas.
pub fn normalize_args(name: &str, args: &Value) -> Option<Value> {
    let ranged = !args["start_line_one_indexed"].is_null() || !args["end_line_one_indexed_inclusive"].is_null();
    if (name == "script_read" || name == "roblox_script_read") && args["should_read_entire_file"] != json!(false) && ranged {
        let mut fixed = args.clone();
        fixed["should_read_entire_file"] = json!(false);
        return Some(fixed);
    }
    None
}

/// Satu baris JSON-RPC dari CLI AI ke server MCP Studio, dengan argumen script_read yang dirapikan.
pub fn proxy_line(line: &str) -> String {
    if let Ok(mut message) = serde_json::from_str::<Value>(line) {
        if message["method"] == "tools/call" {
            let name = message["params"]["name"].as_str().unwrap_or("").to_string();
            if let Some(fixed) = normalize_args(&name, &message["params"]["arguments"]) {
                message["params"]["arguments"] = fixed;
                return message.to_string();
            }
        }
    }
    line.to_string()
}

/// `pronesia2 studio-mcp`: server MCP Studio untuk CLI AI di terminal (Claude Code, Codex, Gemini, Devin), sama dengan
/// robloxmcp-stdio.mjs v1. Keluaran Studio diteruskan langsung; masukan dirapikan per baris.
pub fn run_stdio_proxy() -> anyhow::Result<()> {
    use std::io::{BufRead, Write};
    let (command, args) = command_spec().ok_or_else(|| anyhow::anyhow!(NOT_SET_UP))?;
    let mut cmd = std::process::Command::new(&command);
    cmd.args(&args).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::inherit()).stderr(std::process::Stdio::inherit());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| anyhow::anyhow!("{NOT_SET_UP} ({e})"))?;
    let mut input = child.stdin.take().ok_or_else(|| anyhow::anyhow!("Studio MCP has no input"))?;
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if writeln!(input, "{}", proxy_line(&line)).and_then(|_| input.flush()).is_err() {
                break;
            }
        }
        // stdin ditutup: tutup juga masukan Studio supaya ia selesai.
    });
    let status = child.wait()?;
    std::process::exit(status.code().unwrap_or(0));
}

impl StudioMcp {
    pub fn available(&self) -> bool {
        command_spec().is_some()
    }

    /// Setelah gagal, jangan coba lagi selama satu menit supaya daftar tool tetap cepat.
    pub fn cooling_down(&self) -> bool {
        self.failed_at.lock().unwrap().map(|t| t.elapsed() < Duration::from_secs(60)).unwrap_or(false)
    }

    fn mark_failed(&self) {
        *self.failed_at.lock().unwrap() = Some(Instant::now());
    }

    async fn connection(&self) -> R<Arc<Conn>> {
        let mut slot = self.conn.lock().await;
        if let Some(conn) = slot.as_ref() {
            if conn.alive.load(Ordering::Relaxed) {
                return Ok(conn.clone());
            }
        }
        *self.tools.lock().unwrap() = None;
        let (command, args) = command_spec().ok_or_else(|| ApiError::bad(NOT_SET_UP))?;
        let mut cmd = tokio::process::Command::new(&command);
        cmd.args(&args).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).kill_on_drop(true);
        #[cfg(windows)]
        {
            // Tanpa jendela konsol: aplikasi ini berjalan tanpa konsol, jadi cmd.exe akan membuka jendela hitam.
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd.spawn().map_err(|e| {
            self.mark_failed();
            ApiError::bad(format!("{NOT_SET_UP} ({e})"))
        })?;
        let stdin = child.stdin.take().ok_or_else(|| ApiError::bad("Studio MCP has no input"))?;
        let stdout = child.stdout.take().ok_or_else(|| ApiError::bad("Studio MCP has no output"))?;
        let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
        let alive = Arc::new(std::sync::atomic::AtomicBool::new(true));
        {
            let pending = pending.clone();
            let alive = alive.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
                    let Some(id) = message["id"].as_u64() else { continue };
                    let Some(waiter) = pending.lock().unwrap().remove(&id) else { continue };
                    let outcome = if message["error"].is_object() {
                        Err(message["error"]["message"].as_str().unwrap_or("Roblox Studio MCP error").to_string())
                    } else {
                        Ok(message["result"].clone())
                    };
                    let _ = waiter.send(outcome);
                }
                alive.store(false, Ordering::Relaxed);
                for (_, waiter) in pending.lock().unwrap().drain() {
                    let _ = waiter.send(Err("Roblox Studio MCP stopped".into()));
                }
            });
        }
        let conn = Arc::new(Conn { stdin: tokio::sync::Mutex::new(stdin), pending, alive, _child: child });
        let init = json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "ProNesiaCLI2", "version": crate::VERSION } });
        if let Err(error) = self.rpc_on(&conn, "initialize", init, Duration::from_secs(30)).await {
            conn.alive.store(false, Ordering::Relaxed);
            self.mark_failed();
            return Err(ApiError::bad(format!("{NOT_SET_UP} ({})", error.message)));
        }
        self.write(&conn, &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await?;
        *slot = Some(conn.clone());
        Ok(conn)
    }

    async fn write(&self, conn: &Conn, message: &Value) -> R<()> {
        let mut line = serde_json::to_string(message).unwrap_or_default();
        line.push('\n');
        let mut stdin = conn.stdin.lock().await;
        let written = async {
            stdin.write_all(line.as_bytes()).await?;
            stdin.flush().await
        }
        .await;
        written.map_err(|e| {
            conn.alive.store(false, Ordering::Relaxed);
            ApiError::bad(format!("Roblox Studio MCP stopped: {e}"))
        })
    }

    async fn rpc_on(&self, conn: &Conn, method: &str, params: Value, timeout: Duration) -> R<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = oneshot::channel();
        conn.pending.lock().unwrap().insert(id, tx);
        self.write(conn, &json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).await?;
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(Ok(value))) => Ok(value),
            Ok(Ok(Err(message))) => Err(ApiError::bad(message)),
            Ok(Err(_)) => Err(ApiError::bad("Roblox Studio MCP stopped")),
            Err(_) => {
                conn.pending.lock().unwrap().remove(&id);
                Err(ApiError::bad(format!("Roblox Studio MCP timed out on {method}")))
            }
        }
    }

    async fn rpc(&self, method: &str, params: Value, timeout: Duration) -> R<Value> {
        let conn = self.connection().await?;
        self.rpc_on(&conn, method, params, timeout).await
    }

    /// Daftar tool server MCP Studio (disimpan sampai prosesnya berhenti).
    pub async fn list_tools(&self) -> R<Vec<Value>> {
        if let Some(tools) = self.tools.lock().unwrap().clone() {
            if self.conn.try_lock().map(|c| c.as_ref().map(|c| c.alive.load(Ordering::Relaxed)).unwrap_or(false)).unwrap_or(true) {
                return Ok(tools);
            }
        }
        match self.rpc("tools/list", json!({}), Duration::from_secs(30)).await {
            Ok(result) => {
                let tools = result["tools"].as_array().cloned().unwrap_or_default();
                *self.tools.lock().unwrap() = Some(tools.clone());
                Ok(tools)
            }
            Err(error) => {
                self.mark_failed();
                Err(error)
            }
        }
    }

    /// Panggil tool Studio. Teks dan gambar (screen_capture) dipisah.
    pub async fn call(&self, name: &str, args: Value, timeout: Duration) -> R<RichResult> {
        let result = self.rpc("tools/call", json!({ "name": name, "arguments": args }), timeout).await?;
        let mut parts = Vec::new();
        let mut images = Vec::new();
        for c in result["content"].as_array().cloned().unwrap_or_default() {
            match c["type"].as_str().unwrap_or("") {
                "text" => parts.push(c["text"].as_str().unwrap_or("").to_string()),
                "image" => {
                    if let Some(data) = c["data"].as_str() {
                        images.push(Image { mime: c["mimeType"].as_str().unwrap_or("image/png").to_string(), data: data.to_string() });
                        parts.push("[screenshot attached]".into());
                    }
                }
                other => parts.push(format!("[{other}]")),
            }
        }
        let mut text = parts.join("\n");
        if text.is_empty() && !result["structuredContent"].is_null() {
            text = serde_json::to_string(&result["structuredContent"]).unwrap_or_default();
        }
        if result["isError"] == true {
            return Err(ApiError::bad(if text.is_empty() { "Roblox Studio tool failed".to_string() } else { text }));
        }
        Ok(RichResult { text, images })
    }

    /// studio_id dari Studio yang membuka place ini (nama berisi id atau nama place), atau Studio pertama.
    async fn studio_id(&self, hints: &[String]) -> R<String> {
        let key = hints.join("|");
        if let Some((id, k, at)) = self.studio.lock().unwrap().clone() {
            if k == key && at.elapsed() < Duration::from_secs(60) {
                return Ok(id);
            }
        }
        let raw = self.call("list_roblox_studios", json!({}), Duration::from_secs(30)).await?.text;
        let studios = serde_json::from_str::<Value>(&raw).ok().and_then(|v| v["studios"].as_array().cloned()).unwrap_or_default();
        check(
            !studios.is_empty(),
            "No Roblox Studio is connected to the Studio MCP server. Open the place in Studio and turn on \"Enable Studio as MCP server\" in the Assistant's Manage MCP Servers.",
        )?;
        let pick = studios
            .iter()
            .find(|s| {
                let name = s["name"].as_str().unwrap_or("");
                hints.iter().any(|h| !h.is_empty() && name.contains(h.as_str()))
            })
            .unwrap_or(&studios[0]);
        let id = match &pick["id"] {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        *self.studio.lock().unwrap() = Some((id.clone(), key, Instant::now()));
        Ok(id)
    }

    /// Panggil tool Studio untuk place tertentu: studio_id diisi otomatis dan dicari ulang sekali kalau Studio dibuka ulang.
    pub async fn call_for(&self, hints: &[String], name: &str, args: Value, timeout: Duration) -> R<RichResult> {
        let needs_id = self.needs_studio_id(name).await;
        let with_id = |id: Option<String>| {
            let mut a = if args.is_object() { args.clone() } else { json!({}) };
            if let Some(id) = id {
                a["studio_id"] = json!(id);
            }
            a
        };
        let id = if needs_id { Some(self.studio_id(hints).await?) } else { None };
        match self.call(name, with_id(id), timeout).await {
            Err(error) if needs_id && is_stale_studio(&error.message) => {
                *self.studio.lock().unwrap() = None;
                let id = self.studio_id(hints).await?;
                self.call(name, with_id(Some(id)), timeout).await
            }
            other => other,
        }
    }

    async fn needs_studio_id(&self, name: &str) -> bool {
        let tools = self.list_tools().await.unwrap_or_default();
        match tools.iter().find(|t| t["name"] == name) {
            Some(tool) => tool["inputSchema"]["properties"].get("studio_id").is_some(),
            None => true,
        }
    }

    /// Skema satu tool Studio (untuk membangun argumen start_stop_play).
    pub async fn schema(&self, name: &str) -> Option<Value> {
        self.list_tools().await.ok()?.into_iter().find(|t| t["name"] == name).map(|t| t["inputSchema"].clone())
    }
}

fn is_stale_studio(message: &str) -> bool {
    let lower = message.to_lowercase();
    ["studio_id", "not connected", "list_roblox_studios", "closed or its place"].iter().any(|w| lower.contains(w))
}

/// Tool Studio sebagai tool ProNesia `roblox_<nama>`, tanpa studio_id (diisi otomatis).
/// Kapan memakai alat pembuat aset Studio (mesh, material, model prosedural, avatar, animasi, Creator Store) dan kapan
/// Build kit. Nama alat sesuai dokumentasi Studio MCP (create.roblox.com/docs/studio/mcp); `prefix` = awalan nama
/// alat di klien itu ("roblox_" di tab AI, "" di CLI terminal yang memakai server Roblox_Studio langsung).
pub fn asset_rule(prefix: &str, luau: &str) -> String {
    format!(
        "Making 3D content, pick the right tool: buildings, rooms, furniture, obstacles, maps and anything boxy or with exact sizes: the Build kit through {luau} (exact studs, editable parts, checked by inspect_build). \
Organic or detailed props (rocks, trees, food, creatures, statues, curved vehicles): {p}generate_mesh, then scale and place the MeshPart to your planned size with {luau} and check it with inspect_build expect. \
An object made of simple parts from a description or a reference image: {p}generate_procedural_model, then {p}wait_job_finished. \
A surface look (mossy brick, sci-fi panels): {p}generate_material and apply the returned variant. \
A character or NPC body: {p}generate_avatar. An animation from a description: {p}generate_animation (R15, up to 10 s); exact keyframes: anim_build. \
Ready-made items: {p}search_asset then {p}insert_asset, then look inside what was inserted (free models can contain scripts: search_scripts in it and remove anything you did not ask for). \
These generators need Studio's MCP server and can take a while; if they are not available or fail, build it with the Build kit instead and say so.",
        p = prefix
    )
}

pub fn as_pronesia_tool(tool: &Value) -> Option<Value> {
    let original = tool["name"].as_str()?;
    if WRAPPED.contains(&original) {
        return None;
    }
    let mut schema = if tool["inputSchema"].is_object() { tool["inputSchema"].clone() } else { json!({ "type": "object", "properties": {} }) };
    if let Some(map) = schema.as_object_mut() {
        map.remove("$schema");
        if let Some(props) = map.get_mut("properties").and_then(|p| p.as_object_mut()) {
            props.remove("studio_id");
        }
        if let Some(required) = map.get_mut("required").and_then(|r| r.as_array_mut()) {
            required.retain(|r| r != "studio_id");
        }
        map.entry("type").or_insert(json!("object"));
        map.entry("properties").or_insert(json!({}));
    }
    let name: String = format!("roblox_{original}").chars().take(64).collect();
    let description = clip(tool["description"].as_str().unwrap_or(""), 1500);
    let mut out = json!({ "name": name, "description": format!("[Roblox Studio] {description}"), "inputSchema": schema, "original": original });
    if READ_ONLY.contains(&original) || tool["annotations"]["readOnlyHint"] == true {
        out["readOnly"] = json!(true);
    }
    Some(out)
}

#[cfg(test)]
mod asset_rule_tests {
    #[test]
    fn names_follow_the_client() {
        let ai = super::asset_rule("roblox_", "run_luau");
        assert!(ai.contains("roblox_generate_mesh") && ai.contains("roblox_wait_job_finished") && ai.contains("Build kit through run_luau"));
        let terminal = super::asset_rule("", "pronesia run_luau");
        assert!(terminal.contains(" generate_mesh,") && !terminal.contains("roblox_"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_tools_drop_studio_id() {
        let tool = json!({ "name": "execute_luau", "description": "Run code", "inputSchema": { "$schema": "x", "type": "object",
            "properties": { "code": { "type": "string" }, "studio_id": { "type": "string" } }, "required": ["code", "studio_id"] } });
        let t = as_pronesia_tool(&tool).unwrap();
        assert_eq!(t["name"], "roblox_execute_luau");
        assert!(t["inputSchema"]["properties"].get("studio_id").is_none());
        assert_eq!(t["inputSchema"]["required"], json!(["code"]));
        assert!(t["inputSchema"].get("$schema").is_none());
        assert!(t.get("readOnly").is_none());
        assert!(as_pronesia_tool(&json!({ "name": "screen_capture" })).is_none());
        assert_eq!(as_pronesia_tool(&json!({ "name": "script_read" })).unwrap()["readOnly"], true);
    }

    #[test]
    fn script_read_ranges_read_part_of_the_file() {
        let call =
            |args: Value| json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "script_read", "arguments": args } }).to_string();
        let fixed: Value = serde_json::from_str(&proxy_line(&call(json!({ "target_file": "a", "start_line_one_indexed": 5 })))).unwrap();
        assert_eq!(fixed["params"]["arguments"]["should_read_entire_file"], false);
        assert_eq!(fixed["id"], 3);
        let whole = call(json!({ "target_file": "a" }));
        assert_eq!(proxy_line(&whole), whole, "tanpa nomor baris tidak diubah");
        assert_eq!(proxy_line("not json"), "not json");
        assert!(normalize_args("other_tool", &json!({ "start_line_one_indexed": 1 })).is_none());
    }
}
