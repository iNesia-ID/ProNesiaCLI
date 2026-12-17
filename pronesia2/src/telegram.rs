//! Bot Telegram: memerintah ProNesia CLI 2 dari HP tanpa membuka port. Aplikasi yang menelepon Telegram
//! (long poll getUpdates), bukan sebaliknya. Mati sampai dinyalakan. Hanya satu chat pribadi yang dipasangkan
//! lewat kode sekali pakai dari PC yang bisa memberi perintah; chat lain diabaikan tanpa balasan.
//!
//! Sama dengan bot v1: agen AI (mode dan izin tool sama dengan di PC), terminal dengan layar langsung, tab
//! Perubahan, mode/model/izin, dokumen, gambar Studio (/foto, termasuk otomatis). Tambahan di v2: progres agen
//! terlihat langsung (pesan diedit saat tool berjalan, dengan tombol Hentikan), screenshot dari agen ikut terkirim,
//! Output Studio (/output), Play/Stop dan tes singkat (/play, /tes), dan permintaan izin dari agen di PC bisa
//! dijawab dari HP (/notif on).
//!
//! Data dipakai bersama v1: token bot dan HP yang dipasangkan ada di telegram.json, jadi HP yang sudah
//! dipasangkan di v1 langsung terpakai. Nyala/mati v2 disimpan terpisah (telegram-v2.json) supaya v1 dan v2
//! tidak menyalakan bot yang sama tanpa sengaja. Kunci API provider sengaja tidak bisa diisi lewat Telegram.
use crate::ai::{self, SendOptions};
use crate::app::App;
use crate::tools::{self, ToolCtx};
use crate::util::*;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json as AxJson, Router};
use base64::Engine;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// Dipakai bersama v1: token, chatId, userName (dan `enabled` milik v1, tidak disentuh v2).
pub const SHARED_FILE: &str = "telegram.json";
/// Milik v2 saja: enabled, notify.
pub const OWN_FILE: &str = "telegram-v2.json";
pub const MESSAGE_LIMIT: usize = 4000; // Telegram menolak pesan di atas 4096 karakter.
const PAIR_TTL: Duration = Duration::from_secs(10 * 60);
const PAIR_MAX_TRIES: u32 = 5;
/// Pesan yang menunggu selama aplikasi mati tidak dijalankan saat aplikasi hidup lagi.
const STALE_SECONDS: i64 = 120;
const POLL_SECONDS: u64 = 25;
const SCREEN_LINES: usize = 45;
/// Layar terminal langsung: pesan yang sama diedit paling cepat tiap 1,5 detik (batas Telegram sekitar 1 pesan
/// per detik per chat). Output baru setelah layar diam 15 detik dikirim sebagai pesan baru supaya HP berbunyi.
const LIVE_TICK: Duration = Duration::from_millis(500);
const LIVE_EDIT: Duration = Duration::from_millis(1500);
const LIVE_NEW_MESSAGE: Duration = Duration::from_secs(15);
const PROGRESS_EDIT: Duration = Duration::from_millis(1500);
/// Tanda "sedang mengetik" di Telegram hilang sendiri setelah sekitar 5 detik.
const TYPING: Duration = Duration::from_secs(4);
const SHOT_DEFAULT_S: u64 = 5;
const SHOT_MIN_S: u64 = 3;
const SHOT_MAX_S: u64 = 60;
const SHOT_AUTO: Duration = Duration::from_secs(10 * 60);

pub const CONFLICT_HINT: &str = "Bot yang sama sedang dipakai program lain, kemungkinan bot Telegram ProNesiaCLI v1. \
Satu bot hanya bisa dipakai satu program. Matikan bot di v1 (jalankan: pronesia telegram off), atau pakai bot lain untuk v2.";

pub const HELP: &str = "ProNesia CLI 2 di HP

Tulis perintah biasa untuk agen AI. Mode dan izin tool sama dengan di PC.

Place
/places  daftar place
/place <nama>  pilih place

Agen AI
/baru  percakapan baru
/batal  hentikan jawaban
/mode [review|direct|plan]  lihat atau ganti mode
/model [provider model]  lihat atau ganti model
/izin [tool allow|hapus]  izin tool di percakapan ini
/perubahan  perubahan yang menunggu, dengan tombol Terapkan/Tolak

Terminal
/terminal  sambung ke terminal place ini yang sudah terbuka (di PC atau dari sini)
/terminalbaru [powershell|pwsh|cmd]  buka terminal baru
   pesan biasa lalu masuk ke terminal, dan balasannya dikirim ke sini sebagai teks chat
/layar  lihat layar terminal apa adanya
/ai  kembali mengirim pesan ke agen AI
/tutup  tutup terminal

Studio
/foto  gambar Studio
/foto auto [detik]  perbarui gambar otomatis (berhenti sendiri setelah 10 menit)
/foto stop  hentikan pembaruan otomatis
/output [jumlah]  baris terakhir Output Studio
/play  mulai Play, /play stop  hentikan
/tes [detik]  Play sebentar, kirim Output, lalu berhenti

Lainnya
/docs  daftar dokumen, /doc <nama> baca dokumen
/notif [on|off]  permintaan izin dari agen di PC juga dikirim ke sini
/status  ringkasan keadaan";

/// Tombol keyboard terminal (sama dengan v1).
const TERMINAL_KEYS: &[(&str, &str)] = &[
    ("enter", "\r"),
    ("ctrlc", "\x03"),
    ("esc", "\x1b"),
    ("tab", "\t"),
    ("up", "\x1b[A"),
    ("down", "\x1b[B"),
    ("left", "\x1b[D"),
    ("right", "\x1b[C"),
    ("y", "y"),
    ("n", "n"),
];

fn terminal_keyboard() -> Value {
    let b = |text: &str, data: &str| json!({ "text": text, "callback_data": data });
    json!({ "inline_keyboard": [
        [b("Enter", "tk:enter"), b("Ctrl+C", "tk:ctrlc"), b("Esc", "tk:esc"), b("Tab", "tk:tab")],
        [b("↑", "tk:up"), b("↓", "tk:down"), b("←", "tk:left"), b("→", "tk:right")],
        [b("y", "tk:y"), b("n", "tk:n"), b("Lihat layar", "tk:screen")],
    ] })
}

fn shot_keyboard(auto: bool) -> Value {
    let second = if auto { json!({ "text": "Berhenti", "callback_data": "fs:stop" }) } else { json!({ "text": "Otomatis", "callback_data": "fs:auto" }) };
    json!({ "inline_keyboard": [[{ "text": "Perbarui", "callback_data": "fs:now" }, second]] })
}

fn approval_keyboard(id: &str) -> Value {
    json!({ "inline_keyboard": [
        [{ "text": "Izinkan sekali", "callback_data": format!("ap:{id}:once") }, { "text": "Selalu di chat ini", "callback_data": format!("ap:{id}:chat") }],
        [{ "text": "Tolak", "callback_data": format!("ap:{id}:deny") }],
    ] })
}

fn no_keyboard() -> Value {
    json!({ "inline_keyboard": [] })
}

// ---------- teks ----------

pub fn valid_token(token: &str) -> bool {
    let token = token.trim();
    let Some((id, secret)) = token.split_once(':') else { return false };
    (5..=15).contains(&id.len())
        && id.chars().all(|c| c.is_ascii_digit())
        && (30..=60).contains(&secret.len())
        && secret.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Potong teks panjang jadi beberapa pesan, sebisa mungkin di batas baris.
pub fn split_message(text: &str, limit: usize) -> Vec<String> {
    let mut parts = Vec::new();
    let mut rest: Vec<char> = text.trim().chars().collect();
    while rest.len() > limit {
        let window: String = rest[..limit].iter().collect();
        let cut = match window.rfind('\n') {
            Some(byte) if window[..byte].chars().count() >= limit / 2 => window[..byte].chars().count(),
            _ => limit,
        };
        parts.push(rest[..cut].iter().collect::<String>());
        rest.drain(..cut);
        if rest.first() == Some(&'\n') {
            rest.remove(0);
        }
    }
    if !rest.is_empty() {
        parts.push(rest.into_iter().collect());
    }
    parts
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Akhir layar terminal: baris kosong di ujung dibuang, lalu baris terakhir sebanyak muat di satu pesan.
pub fn screen_tail(text: &str) -> String {
    let mut rows: Vec<&str> = text.split('\n').map(|l| l.trim_end()).collect();
    while rows.last().map(|l| l.is_empty()).unwrap_or(false) {
        rows.pop();
    }
    let start = rows.len().saturating_sub(SCREEN_LINES);
    let out = rows[start..].join("\n");
    let chars: Vec<char> = out.chars().collect();
    let limit = MESSAGE_LIMIT - 100;
    let out = if chars.len() > limit { chars[chars.len() - limit..].iter().collect() } else { out };
    if out.is_empty() {
        "(layar kosong)".into()
    } else {
        out
    }
}

/// Layar dalam <pre>, tetap di bawah batas panjang Telegram setelah karakter HTML di-escape.
pub fn screen_html(text: &str) -> String {
    let mut body = escape_html(&screen_tail(text));
    while body.chars().count() > MESSAGE_LIMIT - 20 {
        match body.find('\n') {
            Some(cut) => body = body[cut + 1..].to_string(),
            None => body = body.chars().skip(body.chars().count() - (MESSAGE_LIMIT - 20)).collect(),
        }
    }
    format!("<pre>{body}</pre>")
}

/// Karakter hiasan layar TUI: garis kotak, blok, dan spinner braille.
fn decoration(c: char) -> bool {
    matches!(c as u32, 0x2500..=0x259F | 0x2800..=0x28FF | 0xE000..=0xF8FF)
}

/// Baris petunjuk tombol di kaki CLI AI (esc interrupt, ctrl+p commands, ? for shortcuts, dan sejenisnya).
fn hint_line(line: &str) -> bool {
    let lower = line.to_lowercase();
    const SURE: &[&str] = &[
        "esc to interrupt",
        "esc interrupt",
        "esc to cancel",
        "ctrl+p commands",
        "ctrl+c to",
        "? for shortcuts",
        "for shortcuts",
        "shift+tab",
        "to interrupt",
        "ctrl+t to",
        "ctrl+r to",
        "ctrl+o to",
        "enter to send",
        "esc to go back",
    ];
    if SURE.iter().any(|p| lower.contains(p)) {
        return true;
    }
    (lower.contains("ctrl+") || lower.contains("esc ") || lower.contains("ctrl-")) && line.contains("   ")
}

/// Baris layar yang berisi teks: hiasan dan petunjuk tombol dibuang, spasi di ujung dipangkas.
pub fn clean_lines(text: &str) -> Vec<String> {
    text.split('\n')
        .map(|l| l.chars().map(|c| if decoration(c) { ' ' } else { c }).collect::<String>().trim().to_string())
        .filter(|l| l.chars().any(|c| c.is_alphanumeric()) && !hint_line(l))
        .collect()
}

/// Baris yang baru muncul dibanding `before` (urutan layar tetap), tanpa gema perintah yang baru dikirim.
pub fn new_lines(before: &[String], after: &[String], prompt: &str) -> Vec<String> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for line in before {
        *seen.entry(line.as_str()).or_default() += 1;
    }
    let prompt = prompt.trim();
    let mut out = Vec::new();
    for line in after {
        if let Some(n) = seen.get_mut(line.as_str()).filter(|n| **n > 0) {
            *n -= 1;
            continue;
        }
        if !prompt.is_empty() {
            let bare = line.trim_start_matches(['>', '›', '❯', '$', '#', '*', '•', ' ']).trim();
            let echo = bare == prompt || line.ends_with(prompt) || (bare.chars().count() >= prompt.chars().count().min(12) && prompt.contains(bare));
            if echo {
                continue;
            }
        }
        out.push(line.clone());
    }
    out
}

/// Teks pesan chat dari baris baru: bagian akhir yang muat di satu pesan Telegram.
pub fn chat_text(lines: &[String]) -> String {
    let out = lines.join("\n");
    let chars: Vec<char> = out.chars().collect();
    let limit = MESSAGE_LIMIT - 100;
    if chars.len() > limit {
        let tail: String = chars[chars.len() - limit..].iter().collect();
        format!("…{}", tail.split_once('\n').map(|(_, rest)| rest).unwrap_or(&tail))
    } else {
        out
    }
}

const WAITING: &str = "Terkirim ke terminal. Menunggu balasan…";

/// Diff baris sederhana untuk tab Perubahan di HP: bagian awal dan akhir yang sama dilewati.
pub fn short_diff(old: &str, new: &str, max: usize) -> String {
    if old == new {
        return "(isi sama)".into();
    }
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let mut start = 0;
    while start < a.len() && start < b.len() && a[start] == b[start] {
        start += 1;
    }
    let mut end = 0;
    while end < a.len() - start && end < b.len() - start && a[a.len() - 1 - end] == b[b.len() - 1 - end] {
        end += 1;
    }
    let mut out = Vec::new();
    if start > 0 {
        out.push(format!("@@ baris {}", start + 1));
    }
    out.extend(a[start..a.len() - end].iter().map(|l| format!("- {l}")));
    out.extend(b[start..b.len() - end].iter().map(|l| format!("+ {l}")));
    if out.is_empty() {
        return "(isi sama)".into();
    }
    clip(&out.join("\n"), max)
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

fn time_now() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

// ---------- pengaturan ----------

#[derive(Clone, Default, Debug)]
pub struct Config {
    pub token: String,
    pub chat_id: Option<i64>,
    pub user_name: String,
    pub enabled: bool,
    pub notify: bool,
    /// Bot juga dinyalakan di v1 (keduanya memakai bot yang sama akan saling berebut).
    pub v1_enabled: bool,
}

pub fn config(app: &App) -> Config {
    let shared = read_json(&app.store.root.join(SHARED_FILE), json!({}));
    let own = read_json(&app.store.root.join(OWN_FILE), json!({}));
    Config {
        token: shared["token"].as_str().unwrap_or("").trim().to_string(),
        chat_id: shared["chatId"].as_i64(),
        user_name: shared["userName"].as_str().unwrap_or("").to_string(),
        enabled: own["enabled"] == true,
        notify: own["notify"] == true,
        v1_enabled: shared["enabled"] == true,
    }
}

fn edit_file(app: &App, name: &str, f: impl FnOnce(&mut Value)) -> R<()> {
    let path = app.store.root.join(name);
    let mut value = read_json(&path, json!({}));
    if !value.is_object() {
        value = json!({});
    }
    f(&mut value);
    Ok(write_json(&path, &value)?)
}

// ---------- keadaan ----------

struct Pairing {
    code: String,
    expires: Instant,
    tries: u32,
}

struct Live {
    terminal: String,
    chat: i64,
    message: Option<i64>,
    /// Teks chat yang terakhir dikirim atau diedit.
    text: String,
    /// Baris layar (sudah dibersihkan) sebelum pesan terakhir dikirim: yang sama tidak diulang di chat.
    baseline: Vec<String>,
    /// Baris layar saat teks terakhir dibuat; jadi baseline untuk pesan baru berikutnya.
    shown: Vec<String>,
    /// Teks yang baru dikirim ke terminal, supaya gema perintahnya tidak ikut dibalas.
    prompt: String,
    version: u64,
    changed: Instant,
    edited: Instant,
    paused_until: Instant,
    pending: bool,
    fresh: bool,
}

struct Shot {
    chat: i64,
    message: Option<i64>,
    hash: u64,
    /// (jeda, berhenti pada) kalau pembaruan otomatis menyala.
    auto: Option<(Duration, Instant)>,
    task: u64,
}

#[derive(Default)]
struct BotState {
    pairing: Option<Pairing>,
    place: Option<String>,
    chat: Option<String>,
    terminal: Option<String>,
    to_terminal: bool,
    active: Option<String>,
    last_error: Option<String>,
    bot: Option<String>,
    running: bool,
    offset: i64,
    live: Option<Live>,
    shot: Option<Shot>,
    /// Permintaan izin dari agen di PC yang sudah dikirim ke HP: id -> (chat, pesan).
    notified: HashMap<String, (i64, i64)>,
    /// Pesan HP yang sedang diproses (untuk reaksi saat pesan masuk antrean).
    incoming: Option<i64>,
    /// Run yang sudah diberi tahu soal antrean, supaya pemberitahuannya hanya sekali per jawaban.
    queue_notice: Option<String>,
}

pub struct Telegram {
    api_base: Mutex<String>,
    http: reqwest::Client,
    generation: watch::Sender<u64>,
    state: Mutex<BotState>,
    wanted: AtomicBool,
    tasks: AtomicU64,
}

impl Default for Telegram {
    fn default() -> Self {
        Self {
            api_base: Mutex::new("https://api.telegram.org".into()),
            http: reqwest::Client::builder().connect_timeout(Duration::from_secs(15)).build().unwrap_or_default(),
            generation: watch::channel(0).0,
            state: Mutex::new(BotState::default()),
            wanted: AtomicBool::new(false),
            tasks: AtomicU64::new(0),
        }
    }
}

impl Telegram {
    /// Untuk tes: server Telegram tiruan.
    pub fn set_api_base(&self, url: &str) {
        *self.api_base.lock().unwrap() = url.trim_end_matches('/').to_string();
    }

    fn state(&self) -> std::sync::MutexGuard<'_, BotState> {
        self.state.lock().unwrap()
    }

    fn generation(&self) -> u64 {
        *self.generation.borrow()
    }

    fn set_error(&self, message: impl Into<String>) {
        self.state().last_error = Some(message.into());
    }
}

/// Tunggu sampai bot dihentikan atau dimulai ulang (generasi berganti).
async fn until_stopped(app: &App, generation: u64) {
    let mut rx = app.telegram.generation.subscribe();
    loop {
        if *rx.borrow_and_update() != generation {
            return;
        }
        if rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

fn alive(app: &App, generation: u64) -> bool {
    app.telegram.generation() == generation
}

// ---------- API Telegram ----------

#[derive(Debug)]
pub struct TgError {
    pub code: i64,
    pub message: String,
    pub retry_after: u64,
}

fn clean(text: &str, token: &str) -> String {
    if token.is_empty() {
        text.to_string()
    } else {
        text.replace(token, "<token>")
    }
}

async fn parse(response: reqwest::Response, token: &str) -> Result<Value, TgError> {
    let status = response.status().as_u16();
    let data: Value = response.json().await.unwrap_or(json!({}));
    if data["ok"] == true {
        return Ok(data["result"].clone());
    }
    let fallback = format!("Telegram menjawab {status}");
    Err(TgError {
        code: data["error_code"].as_i64().unwrap_or(status as i64),
        message: clean(data["description"].as_str().unwrap_or(&fallback), token),
        retry_after: data["parameters"]["retry_after"].as_u64().unwrap_or(0),
    })
}

fn request(app: &App, method: &str) -> Result<(reqwest::RequestBuilder, String), TgError> {
    let token = config(app).token;
    if token.is_empty() {
        return Err(TgError { code: 0, message: "Token bot belum diisi.".into(), retry_after: 0 });
    }
    let url = format!("{}/bot{}/{}", app.telegram.api_base.lock().unwrap(), token, method);
    Ok((app.telegram.http.post(url), token))
}

async fn api_wait(app: &App, method: &str, body: Value, seconds: u64) -> Result<Value, TgError> {
    let (builder, token) = request(app, method)?;
    let response = builder.timeout(Duration::from_secs(seconds)).json(&body).send().await.map_err(|e| TgError {
        code: 0,
        message: clean(&format!("Tidak bisa menghubungi Telegram: {e}"), &token),
        retry_after: 0,
    })?;
    parse(response, &token).await
}

async fn api(app: &App, method: &str, body: Value) -> Result<Value, TgError> {
    api_wait(app, method, body, 30).await
}

/// Kirim file (foto Studio) sebagai multipart/form-data.
async fn api_file(app: &App, method: &str, fields: &[(&str, String)], field: &str, bytes: &[u8], mime: &str) -> Result<Value, TgError> {
    let (builder, token) = request(app, method)?;
    let boundary = format!("pn2-{}", random_hex(12));
    let mut body: Vec<u8> = Vec::with_capacity(bytes.len() + 1024);
    for (name, value) in fields {
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
    }
    let file_name = if mime == "image/jpeg" { "studio.jpg" } else { "studio.png" };
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{file_name}\"\r\nContent-Type: {mime}\r\n\r\n").as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let response = builder
        .timeout(Duration::from_secs(60))
        .header(reqwest::header::CONTENT_TYPE, format!("multipart/form-data; boundary={boundary}"))
        .body(body)
        .send()
        .await
        .map_err(|e| TgError { code: 0, message: clean(&format!("Tidak bisa menghubungi Telegram: {e}"), &token), retry_after: 0 })?;
    parse(response, &token).await
}

async fn send(app: &App, chat: i64, text: &str) -> Result<(), TgError> {
    for part in split_message(text, MESSAGE_LIMIT) {
        api(app, "sendMessage", json!({ "chat_id": chat, "text": part })).await?;
    }
    Ok(())
}

/// Satu pesan dengan tombol. Mengembalikan message_id.
async fn send_with(app: &App, chat: i64, text: &str, markup: Value) -> Result<Option<i64>, TgError> {
    let sent = api(app, "sendMessage", json!({ "chat_id": chat, "text": clip(text, MESSAGE_LIMIT), "reply_markup": markup })).await?;
    Ok(sent["message_id"].as_i64())
}

async fn edit_text(app: &App, chat: i64, message: i64, text: &str, markup: Value) -> Result<(), TgError> {
    match api(app, "editMessageText", json!({ "chat_id": chat, "message_id": message, "text": clip(text, MESSAGE_LIMIT), "reply_markup": markup })).await {
        Err(e) if e.message.contains("not modified") => Ok(()),
        other => other.map(|_| ()),
    }
}

async fn send_photo(app: &App, chat: i64, bytes: &[u8], mime: &str, caption: &str, markup: Option<Value>) -> Result<Option<i64>, TgError> {
    let mut fields = vec![("chat_id", chat.to_string()), ("caption", clip(caption, 1000))];
    if let Some(markup) = markup {
        fields.push(("reply_markup", markup.to_string()));
    }
    let sent = api_file(app, "sendPhoto", &fields, "photo", bytes, mime).await?;
    Ok(sent["message_id"].as_i64())
}

// ---------- hidup/mati ----------

/// Dipanggil saat server mulai: bot jalan kalau sudah dinyalakan dan token sudah diisi.
pub fn start(app: &Arc<App>) {
    app.telegram.wanted.store(true, Ordering::Relaxed);
    launch(app);
}

pub fn stop(app: &App) {
    app.telegram.wanted.store(false, Ordering::Relaxed);
    halt(app);
}

fn halt(app: &App) {
    app.telegram.generation.send_modify(|g| *g += 1);
    let mut state = app.telegram.state();
    state.live = None;
    state.shot = None;
    state.running = false;
}

fn restart(app: &Arc<App>) {
    halt(app);
    if app.telegram.wanted.load(Ordering::Relaxed) {
        launch(app);
    }
}

fn launch(app: &Arc<App>) {
    let c = config(app);
    if !c.enabled || c.token.is_empty() {
        return;
    }
    app.telegram.generation.send_modify(|g| *g += 1);
    let generation = app.telegram.generation();
    app.telegram.state().running = true;
    tokio::spawn(poll_loop(app.clone(), generation));
    tokio::spawn(notify_loop(app.clone(), generation));
}

async fn poll_loop(app: Arc<App>, generation: u64) {
    let me = tokio::select! {
        r = api(&app, "getMe", json!({})) => r,
        _ = until_stopped(&app, generation) => return,
    };
    match me {
        Ok(me) => {
            let name = me["username"].as_str().map(|u| format!("@{u}")).or_else(|| me["first_name"].as_str().map(String::from));
            app.telegram.state().bot = name;
        }
        Err(e) if e.code == 401 || e.code == 404 => {
            let mut state = app.telegram.state();
            state.last_error = Some(format!("Token bot ditolak Telegram ({}). Salin ulang token dari BotFather.", e.message));
            state.running = false;
            return;
        }
        Err(e) => app.telegram.set_error(e.message),
    }
    loop {
        if !alive(&app, generation) {
            return;
        }
        let offset = app.telegram.state().offset;
        let body = json!({ "offset": offset, "timeout": POLL_SECONDS, "allowed_updates": ["message", "callback_query"] });
        let result = tokio::select! {
            r = api_wait(&app, "getUpdates", body, POLL_SECONDS + 15) => r,
            _ = until_stopped(&app, generation) => return,
        };
        match result {
            Ok(updates) => {
                app.telegram.state().last_error = None;
                for update in updates.as_array().cloned().unwrap_or_default() {
                    let id = update["update_id"].as_i64().unwrap_or(0);
                    {
                        let mut state = app.telegram.state();
                        state.offset = state.offset.max(id + 1);
                    }
                    if !alive(&app, generation) {
                        return;
                    }
                    handle(&app, &update).await;
                }
            }
            Err(e) => {
                if !alive(&app, generation) {
                    return;
                }
                let wait = if e.code == 401 || e.code == 404 {
                    let mut state = app.telegram.state();
                    state.last_error = Some(format!("Token bot ditolak Telegram ({}). Salin ulang token dari BotFather.", e.message));
                    state.running = false;
                    return;
                } else if e.code == 409 {
                    app.telegram.set_error(CONFLICT_HINT);
                    Duration::from_secs(10)
                } else {
                    app.telegram.set_error(e.message);
                    Duration::from_secs(e.retry_after.clamp(5, 60))
                };
                tokio::select! {
                    _ = tokio::time::sleep(wait) => {}
                    _ = until_stopped(&app, generation) => return,
                }
            }
        }
    }
}

// ---------- pesan masuk ----------

async fn handle(app: &Arc<App>, update: &Value) {
    if update["callback_query"].is_object() {
        handle_callback(app, &update["callback_query"]).await;
        return;
    }
    let message = &update["message"];
    if message["chat"]["type"] != "private" {
        return;
    }
    if let Some(date) = message["date"].as_i64() {
        if now_ms() / 1000 - date > STALE_SECONDS {
            return;
        }
    }
    let c = config(app);
    let chat = message["chat"]["id"].as_i64().unwrap_or(0);
    let Some(text) = message["text"].as_str().map(|t| t.trim().to_string()) else {
        if c.chat_id == Some(chat) && message["from"]["id"].as_i64() == Some(chat) {
            let _ = send(app, chat, "Untuk sekarang bot hanya menerima teks. Tulis perintahnya, atau kirim /bantuan.").await;
        }
        return;
    };
    let Some(paired) = c.chat_id else {
        pairing(app, message, &text).await;
        return;
    };
    // Hanya chat yang dipasangkan; yang lain tidak dibalas sama sekali.
    if chat != paired || message["from"]["id"].as_i64() != Some(paired) {
        return;
    }
    app.telegram.state().incoming = message["message_id"].as_i64();
    if let Err(error) = command(app, paired, &text).await {
        if let Err(e) = send(app, paired, &error).await {
            app.telegram.set_error(e.message);
        }
    }
}

async fn pairing(app: &App, message: &Value, text: &str) {
    let chat = message["chat"]["id"].as_i64().unwrap_or(0);
    let mut words = text.split_whitespace();
    let first = words.next().unwrap_or("").to_lowercase();
    let first = first.split('@').next().unwrap_or("").to_string();
    let asked = first == "/start" || first == "/pair";
    let code: Option<String> = match (first.as_str(), words.next(), words.next()) {
        ("/pair", Some(code), None) if code.len() == 6 && code.chars().all(|c| c.is_ascii_digit()) => Some(code.to_string()),
        _ => None,
    };
    // Ok(()) = kode cocok; Err(Some(teks)) = balas; Err(None) = diam saja.
    let outcome: Result<(), Option<&str>> = {
        let mut state = app.telegram.state();
        let valid = state.pairing.as_ref().map(|p| p.expires > Instant::now()).unwrap_or(false);
        if !valid {
            Err(asked.then_some(
                "Bot ini belum dipasangkan. Di ProNesia CLI 2 buka Pengaturan > Telegram, tekan Buat kode pasangan, lalu kirim /pair <kode> ke sini.",
            ))
        } else if let Some(code) = code {
            let pairing = state.pairing.as_mut().unwrap();
            if token_eq(&code, &pairing.code) {
                state.pairing = None;
                Ok(())
            } else {
                pairing.tries += 1;
                if pairing.tries >= PAIR_MAX_TRIES {
                    state.pairing = None;
                    Err(Some("Kode salah terlalu sering. Buat kode baru di PC."))
                } else {
                    Err(Some("Kode salah."))
                }
            }
        } else {
            Err(asked.then_some("Kirim /pair diikuti 6 angka kode dari PC."))
        }
    };
    match outcome {
        Err(Some(reply)) => {
            let _ = send(app, chat, reply).await;
        }
        Err(None) => {}
        Ok(()) => {
            let user = message["from"]["username"]
                .as_str()
                .map(|u| format!("@{u}"))
                .or_else(|| message["from"]["first_name"].as_str().map(String::from))
                .unwrap_or_default();
            let saved = edit_file(app, SHARED_FILE, |v| {
                v["chatId"] = json!(chat);
                v["userName"] = json!(user);
            });
            let text = match saved {
                Ok(()) => format!("Terpasang. Mulai sekarang bot hanya menerima perintah dari chat ini.\n\n{HELP}"),
                Err(e) => format!("Gagal menyimpan pasangan: {}", e.message),
            };
            let _ = send(app, chat, &text).await;
            app.hub.wake();
        }
    }
}

/// Jalankan satu perintah. Err(teks) dikirim balik ke HP.
async fn command(app: &Arc<App>, chat: i64, text: &str) -> Result<(), String> {
    let mut words = text.split_whitespace();
    let name = words.next().unwrap_or("").to_lowercase();
    let name = name.split('@').next().unwrap_or("").to_string();
    let args: Vec<String> = words.map(String::from).collect();
    let arg = args.join(" ");
    let fail = |e: TgError| e.message;
    match name.as_str() {
        "/start" | "/help" | "/bantuan" => send(app, chat, HELP).await.map_err(fail),
        "/pair" => send(app, chat, "Chat ini sudah terpasang dengan ProNesia CLI 2 di PC.").await.map_err(fail),
        "/places" => send(app, chat, &places_text(app)).await.map_err(fail),
        "/place" => choose_place(app, chat, &arg).await,
        "/baru" => {
            app.telegram.state().chat = None;
            send(app, chat, "Percakapan baru dimulai. Perintah berikutnya tidak membawa riwayat sebelumnya.").await.map_err(fail)
        }
        "/batal" | "/stop" => cancel(app, chat).await,
        "/status" => send(app, chat, &status_text(app)).await.map_err(fail),
        "/mode" => mode_command(app, chat, &arg).await,
        "/model" => model_command(app, chat, &args).await,
        "/izin" => permission_command(app, chat, &args).await,
        "/perubahan" => changes_command(app, chat).await,
        "/terminal" => open_terminal(app, chat, &arg, false).await,
        "/terminalbaru" => open_terminal(app, chat, &arg, true).await,
        "/layar" => send_screen(app, chat, false).await,
        "/ai" => {
            {
                let mut state = app.telegram.state();
                state.to_terminal = false;
                state.live = None;
            }
            send(app, chat, "Pesan biasa sekarang dikirim ke agen AI. Kembali ke terminal dengan /terminal.").await.map_err(fail)
        }
        "/tutup" => close_terminal(app, chat).await,
        "/foto" | "/screenshot" | "/ss" => shot_command(app, chat, &args).await,
        "/output" | "/log" => output_command(app, chat, &arg).await,
        "/play" => play_command(app, chat, &arg).await,
        "/tes" | "/test" => test_command(app, chat, &arg).await,
        "/docs" => docs_command(app, chat).await,
        "/doc" => doc_command(app, chat, &arg).await,
        "/notif" => notify_command(app, chat, &arg).await,
        _ => {
            // Di mode terminal, perintah garis miring yang bukan milik bot (misalnya /compact milik CLI) diteruskan.
            if app.telegram.state().to_terminal {
                return terminal_submit(app, chat, text).await;
            }
            if name.starts_with('/') {
                return send(app, chat, &format!("Perintah tidak dikenal.\n\n{HELP}")).await.map_err(fail);
            }
            ask(app, chat, text).await
        }
    }
}

// ---------- place ----------

/// (project, nama, terhubung) untuk place yang Studio-nya terhubung lalu place lain yang pernah dipakai.
fn places(app: &App) -> Vec<(String, String, bool)> {
    let mut rows: Vec<(String, String, bool)> = app
        .hub
        .places()
        .iter()
        .filter_map(|p| {
            let project = p["project"].as_str()?.to_string();
            let name = p["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(&project).to_string();
            Some((project, name, true))
        })
        .collect();
    for project in app.store.projects() {
        if !rows.iter().any(|(p, _, _)| *p == project) {
            rows.push((project.clone(), project, false));
        }
    }
    rows
}

fn find_place(app: &App, wanted: &str) -> Result<(String, String), String> {
    let rows = places(app);
    let wanted = wanted.trim().to_lowercase();
    if wanted.is_empty() {
        let connected: Vec<&(String, String, bool)> = rows.iter().filter(|r| r.2).collect();
        return match connected.as_slice() {
            [one] => Ok((one.0.clone(), one.1.clone())),
            [] => Err("Belum ada place terhubung. Buka place di Roblox Studio dengan plugin ProNesia Connector, atau pilih place lama dengan /place <nama> (lihat /places).".into()),
            _ => Err("Ada beberapa place terhubung. Pilih dulu dengan /place <nama> (lihat /places).".into()),
        };
    }
    let exact = rows.iter().find(|r| r.1.to_lowercase() == wanted || r.0.to_lowercase() == wanted);
    let partial = || rows.iter().find(|r| r.2 && r.1.to_lowercase().contains(&wanted)).or_else(|| rows.iter().find(|r| r.1.to_lowercase().contains(&wanted)));
    exact.or_else(partial).map(|r| (r.0.clone(), r.1.clone())).ok_or_else(|| format!("Place \"{wanted}\" tidak ditemukan. Lihat daftarnya dengan /places."))
}

/// Place yang dipakai: pilihan /place, atau satu-satunya place yang terhubung.
fn current_place(app: &App) -> Result<(String, String), String> {
    let chosen = app.telegram.state().place.clone();
    if let Some(project) = chosen {
        let name = places(app).into_iter().find(|r| r.0 == project).map(|r| r.1).unwrap_or_else(|| project.clone());
        return Ok((project, name));
    }
    let found = find_place(app, "")?;
    let mut state = app.telegram.state();
    state.place = Some(found.0.clone());
    state.chat = None;
    Ok(found)
}

fn places_text(app: &App) -> String {
    let rows = places(app);
    if rows.is_empty() {
        return "Belum ada place. Buka place di Roblox Studio dengan plugin ProNesia Connector tersambung.".into();
    }
    let chosen = app.telegram.state().place.clone();
    let mut lines = vec!["Place:".to_string()];
    for (project, name, connected) in rows.iter().take(40) {
        let mark = if Some(project) == chosen.as_ref() { "• " } else { "  " };
        lines.push(format!("{mark}{name}{}", if *connected { " (Studio terhubung)" } else { "" }));
    }
    lines.push(String::new());
    lines.push("Pilih dengan /place <nama>.".into());
    lines.join("\n")
}

async fn choose_place(app: &App, chat: i64, wanted: &str) -> Result<(), String> {
    if wanted.trim().is_empty() {
        return send(app, chat, "Tulis nama place-nya, misalnya /place Kampung Nelayan").await.map_err(|e| e.message);
    }
    let (project, name) = find_place(app, wanted)?;
    {
        let mut state = app.telegram.state();
        state.place = Some(project);
        state.chat = None;
        state.terminal = None;
        state.to_terminal = false;
        state.live = None;
    }
    send(app, chat, &format!("Place dipilih: {name}. Percakapan baru dimulai, pesan biasa dikirim ke agen AI.")).await.map_err(|e| e.message)
}

fn defaults(app: &App) -> (String, String, String, String) {
    let config = app.store.ai_config();
    let d = &config["defaults"];
    let s = |k: &str| d[k].as_str().unwrap_or("").to_string();
    let mode = s("mode");
    let mode = if ["direct", "review", "plan"].contains(&mode.as_str()) { mode } else { "review".into() };
    (s("provider"), s("model"), mode, s("effort"))
}

fn status_text(app: &App) -> String {
    let (provider, model, mode, _) = defaults(app);
    let place = match current_place(app) {
        Ok((_, name)) => name,
        Err(_) => "belum dipilih".into(),
    };
    let (to_terminal, active, notify) = {
        let state = app.telegram.state();
        (state.to_terminal, state.active.clone(), config(app).notify)
    };
    let mut lines = vec![
        format!("Place: {place}"),
        format!("Mode: {mode}"),
        format!("Model: {}", if provider.is_empty() || model.is_empty() { "belum dipilih".into() } else { format!("{provider} {model}") }),
        format!("Pesan biasa ke: {}", if to_terminal { "terminal" } else { "agen AI" }),
        format!("Izin dari PC ke HP: {}", if notify { "menyala" } else { "mati (/notif on)" }),
    ];
    let running = active.and_then(|id| app.ai.run(&id).ok()).filter(|r| *r.status.lock().unwrap() == "running");
    lines.push(match running {
        Some(_) => "Sedang menjawab.".into(),
        None => "Tidak ada jawaban yang berjalan.".into(),
    });
    lines.join("\n")
}

// ---------- agen AI ----------

async fn cancel(app: &App, chat: i64) -> Result<(), String> {
    let active = app.telegram.state().active.clone();
    let running = active.and_then(|id| app.ai.run(&id).ok()).filter(|r| *r.status.lock().unwrap() == "running");
    match running {
        Some(run) => {
            app.ai.stop(&run.id).map_err(|e| e.message)?;
            send(app, chat, "Dihentikan.").await.map_err(|e| e.message)
        }
        None => send(app, chat, "Tidak ada jawaban yang berjalan.").await.map_err(|e| e.message),
    }
}

async fn ask(app: &Arc<App>, chat: i64, text: &str) -> Result<(), String> {
    let (project, name) = current_place(app)?;
    let (provider, model, mode, effort) = defaults(app);
    if provider.is_empty() || model.is_empty() {
        return Err("Belum ada provider/model AI. Pilih dulu di tab AI ProNesia CLI 2 di PC, atau kirim /model <provider> <model>.".into());
    }
    let existing = app.telegram.state().chat.clone().filter(|id| ai::load_chat(app, &project, id).is_ok());
    let (chat_id, fresh) = match existing {
        Some(id) => (id, false),
        None => (ai::create_chat(app, &project).map_err(|e| e.message)?["id"].as_str().unwrap_or("").to_string(), true),
    };
    let options = SendOptions { text: text.to_string(), provider, model: model.clone(), mode: mode.clone(), effort, headless: None, attachments: Vec::new() };
    let sent = ai::send_or_queue(app, &project, &chat_id, options).map_err(|e| e.message)?;
    let Some(run) = sent["run"].as_str().map(String::from) else {
        // Masih menjawab: pesan menunggu di antrean (sama dengan panel di PC) dan dikirim otomatis setelahnya.
        app.telegram.state().chat = Some(chat_id.clone());
        return queued(app, chat, &chat_id).await;
    };
    if fresh {
        let _ = ai::rename_chat(app, &project, &chat_id, &format!("[HP] {}", clip(text.lines().next().unwrap_or("Chat").trim(), 56)));
    }
    {
        let mut state = app.telegram.state();
        state.chat = Some(chat_id);
        state.active = Some(run.clone());
    }
    let header = format!("[{name} · {model} · {mode}]");
    let stop = json!({ "inline_keyboard": [[{ "text": "Hentikan", "callback_data": format!("rs:{run}") }]] });
    let progress = send_with(app, chat, &format!("{header} Mengerjakan…"), stop).await.map_err(|e| e.message)?;
    tokio::spawn(follow(app.clone(), chat, run, project, header, progress));
    Ok(())
}

/// Pesan yang masuk antrean: reaksi di pesannya, dan satu pemberitahuan per jawaban (bukan satu per pesan).
async fn queued(app: &Arc<App>, chat: i64, chat_id: &str) -> Result<(), String> {
    let running = app.ai.active_run(chat_id).map(|r| r.id.clone()).unwrap_or_default();
    let (incoming, first) = {
        let mut state = app.telegram.state();
        let first = state.queue_notice.as_deref() != Some(running.as_str());
        state.queue_notice = Some(running);
        (state.incoming, first)
    };
    if let Some(message) = incoming {
        let _ = api(app, "setMessageReaction", json!({ "chat_id": chat, "message_id": message, "reaction": [{ "type": "emoji", "emoji": "👍" }] })).await;
    }
    if first {
        send(
            app,
            chat,
            "Masih menjawab pesan sebelumnya. Pesan berikutnya aku antrekan dan kirim otomatis setelah jawaban ini selesai. /batal untuk berhenti.",
        )
        .await
        .map_err(|e| e.message)?;
    }
    Ok(())
}

struct ToolRow {
    id: String,
    name: String,
    summary: String,
    ok: Option<bool>,
}

fn progress_text(header: &str, tools: &[ToolRow], status: &str) -> String {
    let mut lines = vec![format!("{header} {status}")];
    let start = tools.len().saturating_sub(15);
    if start > 0 {
        lines.push(format!("… {start} langkah sebelumnya"));
    }
    for t in &tools[start..] {
        let mark = match t.ok {
            None => "…",
            Some(true) => "✓",
            Some(false) => "✗",
        };
        let summary = if t.summary.is_empty() { String::new() } else { format!(": {}", clip(&t.summary, 80)) };
        lines.push(format!("{mark} {}{summary}", t.name));
    }
    lines.join("\n")
}

/// Ikuti jawaban: progres diedit di satu pesan, permintaan izin jadi tombol, screenshot dikirim sebagai foto,
/// jawaban akhir dikirim sebagai pesan baru supaya HP berbunyi.
async fn follow(app: Arc<App>, chat: i64, run_id: String, project: String, header: String, progress: Option<i64>) {
    let mut next = Some((run_id, header, progress));
    while let Some((run_id, header, progress)) = next {
        next = follow_one(&app, chat, run_id, &project, header, progress).await;
    }
}

/// Satu jawaban. Mengembalikan jawaban berikutnya dari antrean, kalau ada, supaya diikuti juga.
async fn follow_one(app: &Arc<App>, chat: i64, run_id: String, project: &str, header: String, progress: Option<i64>) -> Option<(String, String, Option<i64>)> {
    let app = app.clone();
    let Ok(run) = app.ai.run(&run_id) else { return None };
    let mut after = 0u64;
    let mut answer = String::new();
    let mut last_text = String::new();
    let mut notices: Vec<String> = Vec::new();
    let mut tools: Vec<ToolRow> = Vec::new();
    let mut approvals: HashMap<String, (i64, String)> = HashMap::new();
    let mut dirty = false;
    let mut edited = Instant::now() - PROGRESS_EDIT;
    let mut typing = Instant::now() - TYPING;
    loop {
        if typing.elapsed() >= TYPING {
            let _ = api(&app, "sendChatAction", json!({ "chat_id": chat, "action": "typing" })).await;
            typing = Instant::now();
        }
        let revision = app.hub.revision();
        let events: Vec<Value> = run.events.lock().unwrap().iter().filter(|e| e["seq"].as_u64().unwrap_or(0) > after).cloned().collect();
        for event in events {
            after = after.max(event["seq"].as_u64().unwrap_or(0));
            match event["kind"].as_str().unwrap_or("") {
                "text" => {
                    let delta = event["text"].as_str().unwrap_or("");
                    answer.push_str(delta);
                    last_text.push_str(delta);
                }
                "tool" => {
                    let id = event["id"].to_string();
                    if event["phase"] == "start" {
                        last_text.clear();
                        tools.push(ToolRow {
                            id,
                            name: event["name"].as_str().unwrap_or("").into(),
                            summary: event["summary"].as_str().unwrap_or("").into(),
                            ok: None,
                        });
                    } else {
                        if let Some(row) = tools.iter_mut().rev().find(|t| t.id == id) {
                            row.ok = Some(event["ok"] == true);
                        }
                        for image in event["images"].as_array().cloned().unwrap_or_default() {
                            let Some(image) = image.as_str() else { continue };
                            if let Ok(bytes) = crate::screens::read(&app.store, project, image) {
                                let caption = format!("{} · {}", event["name"].as_str().unwrap_or("screenshot"), time_now());
                                let _ = send_photo(&app, chat, &bytes, crate::screens::mime_of(image), &caption, None).await;
                            }
                        }
                    }
                    dirty = true;
                }
                "approval" => {
                    let id = event["id"].as_str().unwrap_or("").to_string();
                    let tool = event["tool"].as_str().unwrap_or("").to_string();
                    let preview = event["preview"].as_str().unwrap_or("");
                    let text = format!("Izinkan {tool}?\n\n{}", clip(preview, 2500));
                    app.telegram.state().notified.remove(&id);
                    if let Ok(Some(message)) = send_with(&app, chat, &text, approval_keyboard(&id)).await {
                        approvals.insert(id, (message, tool));
                    }
                }
                "approval_done" => {
                    let id = event["id"].as_str().unwrap_or("");
                    if let Some((message, tool)) = approvals.remove(id) {
                        let decision = match event["decision"].as_str().unwrap_or("") {
                            "once" => "diizinkan sekali",
                            "chat" => "diizinkan untuk chat ini",
                            _ => "ditolak",
                        };
                        let _ = edit_text(&app, chat, message, &format!("{tool}: {decision}."), no_keyboard()).await;
                    }
                }
                "notice" => notices.push(event["text"].as_str().unwrap_or("").to_string()),
                "error" => notices.push(format!("Gagal: {}", event["text"].as_str().unwrap_or(""))),
                "done" => {
                    let status = match event["status"].as_str().unwrap_or("") {
                        "error" => "gagal.",
                        "stopped" => "dihentikan.",
                        _ => "selesai.",
                    };
                    if let Some(message) = progress {
                        let _ = edit_text(&app, chat, message, &progress_text(&header, &tools, status), no_keyboard()).await;
                    }
                    let final_text = if last_text.trim().is_empty() { answer.trim() } else { last_text.trim() };
                    let mut parts: Vec<String> = notices.iter().filter(|n| !n.is_empty()).cloned().collect();
                    if !final_text.is_empty() {
                        parts.push(final_text.to_string());
                    }
                    if progress.is_none() && !tools.is_empty() {
                        parts.push(progress_text(&header, &tools, status));
                    }
                    let returned: Vec<String> =
                        event["returned"].as_array().into_iter().flatten().filter_map(|q| q["text"].as_str()).map(|t| format!("- {}", clip(t, 80))).collect();
                    if !returned.is_empty() {
                        parts.push(format!("Pesan di antrean tidak dikirim:\n{}", returned.join("\n")));
                    }
                    let body = if parts.is_empty() { "Selesai tanpa jawaban teks.".to_string() } else { parts.join("\n\n") };
                    let _ = send(&app, chat, &body).await;
                    let next = event["next"].as_str().map(String::from);
                    {
                        let mut state = app.telegram.state();
                        if state.active.as_deref() == Some(run_id.as_str()) {
                            state.active = next.clone();
                        }
                    }
                    // Pesan berikutnya dari antrean langsung dijawab: ikuti juga, dengan pesan progres sendiri.
                    if let Some(next) = next {
                        let sent = clip(event["sent"].as_str().unwrap_or("").lines().next().unwrap_or(""), 60);
                        let header = format!("{} «{sent}»", header.split(" «").next().unwrap_or(&header));
                        let stop = json!({ "inline_keyboard": [[{ "text": "Hentikan", "callback_data": format!("rs:{next}") }]] });
                        let progress = send_with(&app, chat, &format!("{header} Mengerjakan…"), stop).await.ok().flatten();
                        return Some((next, header, progress));
                    }
                    return None;
                }
                _ => {}
            }
        }
        if dirty && edited.elapsed() >= PROGRESS_EDIT {
            if let Some(message) = progress {
                let stop = json!({ "inline_keyboard": [[{ "text": "Hentikan", "callback_data": format!("rs:{run_id}") }]] });
                let _ = edit_text(&app, chat, message, &progress_text(&header, &tools, "Mengerjakan…"), stop).await;
            }
            dirty = false;
            edited = Instant::now();
        }
        let wait = if dirty { PROGRESS_EDIT.saturating_sub(edited.elapsed()).max(Duration::from_millis(100)) } else { TYPING };
        app.hub.wait_change(revision, wait).await;
    }
}

async fn mode_command(app: &App, chat: i64, wanted: &str) -> Result<(), String> {
    let wanted = wanted.trim().to_lowercase();
    if wanted.is_empty() {
        let (_, _, mode, _) = defaults(app);
        return send(app, chat, &format!("Mode sekarang: {mode}. Ganti dengan /mode review, /mode direct, atau /mode plan.")).await.map_err(|e| e.message);
    }
    let mode = match wanted.as_str() {
        "review" | "tinjau" => "review",
        "direct" | "langsung" => "direct",
        "plan" | "rencana" => "plan",
        _ => return Err("Pilih review, direct, atau plan.".into()),
    };
    let mut config = app.store.ai_config();
    config["defaults"]["mode"] = json!(mode);
    app.store.save_ai_config(&config).map_err(|e| e.message)?;
    send(app, chat, &format!("Mode diganti ke {mode}.")).await.map_err(|e| e.message)
}

async fn model_command(app: &App, chat: i64, args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        let (provider, model, _, _) = defaults(app);
        let config = app.store.ai_config();
        let ready: Vec<String> = crate::providers::catalog_json(&config)
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter(|p| p["hasKey"] == true || p["needsKey"] == false)
            .filter_map(|p| p["id"].as_str().map(String::from))
            .collect();
        let text = [
            format!("Model sekarang: {}", if provider.is_empty() || model.is_empty() { "belum dipilih".into() } else { format!("{provider} {model}") }),
            format!("Provider yang siap: {}", if ready.is_empty() { "belum ada".into() } else { ready.join(", ") }),
            "Ganti dengan /model <provider> <nama-model>.".into(),
            "Kunci API diisi di tab AI di PC, tidak lewat Telegram.".into(),
        ]
        .join("\n");
        return send(app, chat, &text).await.map_err(|e| e.message);
    }
    if args.len() != 2 {
        return Err("Tulis /model <provider> <nama-model>, misalnya /model openrouter anthropic/claude-sonnet-4".into());
    }
    let provider = crate::providers::find(&args[0]).map_err(|e| e.message)?.id;
    let mut config = app.store.ai_config();
    config["defaults"]["provider"] = json!(provider);
    config["defaults"]["model"] = json!(args[1]);
    app.store.save_ai_config(&config).map_err(|e| e.message)?;
    send(app, chat, &format!("Model diganti ke {provider} {}.", args[1])).await.map_err(|e| e.message)
}

/// Izin tool tersimpan per percakapan (sama dengan "Selalu di chat ini" di PC).
async fn permission_command(app: &App, chat: i64, args: &[String]) -> Result<(), String> {
    let (project, _) = current_place(app)?;
    let chat_id = app.telegram.state().chat.clone();
    let Some(chat_id) = chat_id.filter(|id| ai::load_chat(app, &project, id).is_ok()) else {
        return send(
            app,
            chat,
            "Belum ada percakapan. Izin tool berlaku per percakapan: kirim perintah dulu, lalu pilih \"Selalu di chat ini\" saat diminta izin.",
        )
        .await
        .map_err(|e| e.message);
    };
    let mut saved = ai::load_chat(app, &project, &chat_id).map_err(|e| e.message)?;
    if args.is_empty() {
        let rows: Vec<String> =
            saved["permissions"].as_object().map(|m| m.iter().map(|(k, v)| format!("{k}: {}", v.as_str().unwrap_or(""))).collect()).unwrap_or_default();
        let mut lines = vec!["Izin tool di percakapan ini:".to_string()];
        lines.extend(if rows.is_empty() { vec!["belum ada, semua tool yang mengubah place minta izin dulu".to_string()] } else { rows });
        lines.push(String::new());
        lines.push("Ubah dengan /izin <tool> allow, hapus dengan /izin <tool> hapus.".into());
        return send(app, chat, &lines.join("\n")).await.map_err(|e| e.message);
    }
    if args.len() != 2 || !["allow", "hapus"].contains(&args[1].as_str()) {
        return Err("Tulis /izin <tool> allow atau /izin <tool> hapus".into());
    }
    let tool = &args[0];
    check(tool.len() <= 80 && tool.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'), "Nama tool tidak valid").map_err(|e| e.message)?;
    if !saved["permissions"].is_object() {
        saved["permissions"] = json!({});
    }
    let map = saved["permissions"].as_object_mut().unwrap();
    if args[1] == "hapus" {
        map.remove(tool);
    } else {
        map.insert(tool.clone(), json!("allow"));
    }
    ai::save_chat(app, &project, &saved).map_err(|e| e.message)?;
    let text = if args[1] == "hapus" { format!("Izin {tool} dihapus.") } else { format!("{tool} sekarang diizinkan di percakapan ini.") };
    send(app, chat, &text).await.map_err(|e| e.message)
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

async fn changes_command(app: &App, chat: i64) -> Result<(), String> {
    let (project, name) = current_place(app)?;
    let pending: Vec<Value> = app.list_proposals(&project).map_err(|e| e.message)?.into_iter().filter(|p| p["status"] == "pending").collect();
    if pending.is_empty() {
        return send(app, chat, &format!("Tidak ada perubahan yang menunggu di {name}.")).await.map_err(|e| e.message);
    }
    for p in pending.iter().take(10) {
        let id = p["id"].as_str().unwrap_or("");
        let detail = match (p["source"].as_str(), p["expectedSource"].as_str()) {
            (Some(new), Some(old)) => format!("\n\n{}", short_diff(old, new, 2500)),
            (Some(new), None) => format!("\n\n{}", short_diff("", new, 2500)),
            _ => String::new(),
        };
        let text = format!("{}: {}\n{}{detail}", p["kind"].as_str().unwrap_or("change"), proposal_target(p), p["reason"].as_str().unwrap_or(""));
        let buttons = json!({ "inline_keyboard": [[{ "text": "Terapkan", "callback_data": format!("ch:{id}:apply") }, { "text": "Tolak", "callback_data": format!("ch:{id}:reject") }]] });
        send_with(app, chat, &text, buttons).await.map_err(|e| e.message)?;
    }
    if pending.len() > 10 {
        send(app, chat, &format!("Masih ada {} perubahan lagi. Selesaikan ini dulu, lalu kirim /perubahan lagi.", pending.len() - 10))
            .await
            .map_err(|e| e.message)?;
    }
    Ok(())
}

// ---------- terminal ----------

fn terminal(app: &App) -> Result<Arc<crate::terminal::Terminal>, String> {
    let id = app.telegram.state().terminal.clone().ok_or("Terminal belum tersambung. Kirim /terminal dulu.")?;
    let terminal = app.terminals.get(&id).map_err(|_| "Terminal sudah ditutup. Kirim /terminal untuk menyambung lagi.".to_string())?;
    Ok(terminal)
}

/// /terminal menyambung ke terminal place ini yang sudah terbuka (yang tadi dipakai HP, lalu yang terbaru di tab
/// Terminal PC), seperti v1. /terminalbaru, atau belum ada terminal sama sekali, membuka terminal baru.
async fn open_terminal(app: &Arc<App>, chat: i64, shell: &str, fresh: bool) -> Result<(), String> {
    let (project, name) = current_place(app)?;
    let shell = shell.trim().to_lowercase();
    let current = app.telegram.state().terminal.clone();
    let existing = if fresh { None } else { app.terminals.attach_target(&project, &shell, current.as_deref()) };
    let (terminal, opened) = match existing {
        Some(t) => (t, false),
        None => (crate::terminal::open(app, &project, &shell, 100, 30).map_err(|e| e.message)?, true),
    };
    {
        let mut state = app.telegram.state();
        if state.terminal.as_deref() != Some(terminal.id.as_str()) {
            state.live = None;
        }
        state.terminal = Some(terminal.id.clone());
        state.to_terminal = true;
    }
    app.hub.wake();
    let shown = if terminal.shell.is_empty() { "bawaan".to_string() } else { terminal.shell.clone() };
    let text = if opened {
        format!("Terminal {shown} baru terbuka di {name} (juga tampil di tab Terminal di PC). Pesan biasa sekarang masuk ke terminal, dan balasannya dikirim ke sini sebagai teks. /ai untuk kembali ke agen AI.")
    } else {
        format!("Tersambung ke terminal {shown} yang sudah terbuka di {name}. Pesan biasa sekarang masuk ke terminal itu, dan balasannya dikirim ke sini sebagai teks. /terminalbaru untuk membuka terminal lain, /ai untuk kembali ke agen AI.")
    };
    send(app, chat, &text).await.map_err(|e| e.message)?;
    if opened {
        settle(&terminal).await;
    }
    // Isi terminal sekarang sebagai teks (tanpa garis kotak dan petunjuk tombol). /layar untuk layar apa adanya.
    let version = terminal.version.load(Ordering::Relaxed);
    let lines = clean_lines(&terminal.text());
    let recent = &lines[lines.len().saturating_sub(20)..];
    let body = if recent.is_empty() { "Terminal siap. Tulis perintahnya.".to_string() } else { chat_text(recent) };
    api(app, "sendMessage", json!({ "chat_id": chat, "text": body, "reply_markup": terminal_keyboard() })).await.map_err(|e| e.message)?;
    let live = LiveStart { message: None, text: String::new(), baseline: lines.clone(), shown: lines, prompt: String::new(), version };
    watch_terminal(app, &terminal.id, chat, live);
    Ok(())
}

async fn terminal_submit(app: &Arc<App>, chat: i64, text: &str) -> Result<(), String> {
    let terminal = terminal(app)?;
    let baseline = clean_lines(&terminal.text());
    terminal.write(text).map_err(|e| e.message)?;
    tokio::time::sleep(Duration::from_millis(30)).await;
    terminal.write("\r").map_err(|e| e.message)?;
    exchange(app, chat, &terminal, baseline, text).await
}

/// Setelah masukan dari HP: tunggu layar tenang, lalu kirim yang baru muncul sebagai satu pesan chat. Pesan itu
/// diedit selama balasan masih bertambah (lihat live_loop).
async fn exchange(app: &Arc<App>, chat: i64, terminal: &Arc<crate::terminal::Terminal>, baseline: Vec<String>, prompt: &str) -> Result<(), String> {
    let _ = api(app, "sendChatAction", json!({ "chat_id": chat, "action": "typing" })).await;
    settle(terminal).await;
    let version = terminal.version.load(Ordering::Relaxed);
    let after = clean_lines(&terminal.text());
    let text = chat_text(&new_lines(&baseline, &after, prompt));
    let body = if text.is_empty() { WAITING.to_string() } else { text.clone() };
    let previous = app.telegram.state().live.as_ref().and_then(|l| l.message);
    let sent = api(app, "sendMessage", json!({ "chat_id": chat, "text": body, "reply_markup": terminal_keyboard() })).await.map_err(|e| e.message)?;
    if let Some(old) = previous {
        let _ = api(app, "editMessageReplyMarkup", json!({ "chat_id": chat, "message_id": old, "reply_markup": no_keyboard() })).await;
    }
    let live = LiveStart { message: sent["message_id"].as_i64(), text: body, baseline, shown: after, prompt: prompt.to_string(), version };
    watch_terminal(app, &terminal.id, chat, live);
    Ok(())
}

/// Tunggu layar tenang (tidak berubah 700 ms, paling lama 4 detik) supaya hasil perintah ikut terkirim.
async fn settle(terminal: &crate::terminal::Terminal) {
    let end = Instant::now() + Duration::from_secs(4);
    let mut version = terminal.version.load(Ordering::Relaxed);
    let mut since = Instant::now();
    while Instant::now() < end && terminal.alive.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let now = terminal.version.load(Ordering::Relaxed);
        if now != version {
            version = now;
            since = Instant::now();
        } else if since.elapsed() >= Duration::from_millis(700) {
            break;
        }
    }
}

/// /layar: layar terminal apa adanya. Keluaran berikutnya tetap dikirim sebagai teks chat.
async fn send_screen(app: &Arc<App>, chat: i64, wait: bool) -> Result<(), String> {
    let terminal = terminal(app)?;
    if wait {
        settle(&terminal).await;
    }
    let version = terminal.version.load(Ordering::Relaxed);
    let screen = terminal.text();
    api(app, "sendMessage", json!({ "chat_id": chat, "text": screen_html(&screen), "parse_mode": "HTML", "reply_markup": terminal_keyboard() }))
        .await
        .map_err(|e| e.message)?;
    let watching = app.telegram.state().live.as_ref().is_some_and(|l| l.terminal == terminal.id);
    if !watching {
        let lines = clean_lines(&screen);
        let live = LiveStart { message: None, text: String::new(), baseline: lines.clone(), shown: lines, prompt: String::new(), version };
        watch_terminal(app, &terminal.id, chat, live);
    }
    Ok(())
}

struct LiveStart {
    message: Option<i64>,
    text: String,
    baseline: Vec<String>,
    shown: Vec<String>,
    prompt: String,
    version: u64,
}

/// Layar langsung: selama terminal tersambung, keluaran yang datang (dari HP maupun dari PC) diteruskan ke chat
/// sebagai teks. Keluaran beruntun mengedit pesan yang sama; keluaran baru setelah lama diam jadi pesan baru.
fn watch_terminal(app: &Arc<App>, terminal: &str, chat: i64, start: LiveStart) {
    let start_task = {
        let mut state = app.telegram.state();
        let paused = state.live.as_ref().filter(|l| l.terminal == terminal).map(|l| l.paused_until).unwrap_or_else(Instant::now);
        let had = state.live.is_some();
        let now = Instant::now();
        state.live = Some(Live {
            terminal: terminal.to_string(),
            chat,
            message: start.message,
            text: start.text,
            baseline: start.baseline,
            shown: start.shown,
            prompt: start.prompt,
            version: start.version,
            changed: now,
            edited: now,
            paused_until: paused,
            pending: false,
            fresh: false,
        });
        !had
    };
    if start_task {
        tokio::spawn(live_loop(app.clone(), app.telegram.generation()));
    }
}

async fn live_loop(app: Arc<App>, generation: u64) {
    loop {
        tokio::time::sleep(LIVE_TICK).await;
        if !alive(&app, generation) {
            return;
        }
        let Some((terminal_id, chat)) = app.telegram.state().live.as_ref().map(|l| (l.terminal.clone(), l.chat)) else { return };
        let terminal = app.terminals.get(&terminal_id).ok().filter(|t| t.alive.load(Ordering::Relaxed));
        let Some(terminal) = terminal else {
            let last = {
                let mut state = app.telegram.state();
                let last = state.live.take();
                if state.terminal.as_deref() == Some(terminal_id.as_str()) {
                    state.terminal = None;
                    state.to_terminal = false;
                }
                last
            };
            if let (Some(live), Ok(t)) = (last, app.terminals.get(&terminal_id)) {
                let text = chat_text(&new_lines(&live.baseline, &clean_lines(&t.text()), &live.prompt));
                if let (Some(message), false) = (live.message, text.is_empty() || text == live.text) {
                    let _ = api(&app, "editMessageText", json!({ "chat_id": chat, "message_id": message, "text": text })).await;
                }
            }
            let _ = send(&app, chat, "Terminal ditutup. Pesan biasa kembali ke agen AI.").await;
            return;
        };
        let version = terminal.version.load(Ordering::Relaxed);
        let job = {
            let mut state = app.telegram.state();
            let Some(live) = state.live.as_mut() else { return };
            let now = Instant::now();
            if now < live.paused_until {
                None
            } else {
                if version != live.version {
                    // Diam lama lalu berubah lagi (jawaban CLI AI, perintah lama selesai): pesan baru supaya ada notifikasi.
                    if now.duration_since(live.changed) >= LIVE_NEW_MESSAGE {
                        live.fresh = true;
                    }
                    live.version = version;
                    live.changed = now;
                    live.pending = true;
                }
                if live.pending && now.duration_since(live.edited) >= LIVE_EDIT {
                    live.pending = false;
                    let fresh = live.fresh || live.message.is_none();
                    let (baseline, prompt) = if fresh { (live.shown.clone(), String::new()) } else { (live.baseline.clone(), live.prompt.clone()) };
                    Some((live.message, live.text.clone(), fresh, baseline, prompt))
                } else {
                    None
                }
            }
        };
        let Some((message, old_text, fresh, baseline, prompt)) = job else { continue };
        let after = clean_lines(&terminal.text());
        let text = chat_text(&new_lines(&baseline, &after, &prompt));
        if text.is_empty() || (!fresh && text == old_text) {
            if fresh {
                // Hanya hiasan atau baris yang sudah terkirim yang berubah: tidak ada pesan baru.
                if let Some(live) = app.telegram.state().live.as_mut().filter(|l| l.terminal == terminal_id) {
                    live.fresh = false;
                }
            }
            continue;
        }
        let mut new_message = message;
        let mut outcome: Result<(), TgError> = Ok(());
        let mut send_new = fresh;
        if !fresh {
            let edit = api(&app, "editMessageText", json!({ "chat_id": chat, "message_id": message, "text": text, "reply_markup": terminal_keyboard() })).await;
            match edit {
                Ok(_) => {}
                Err(e) if e.message.contains("not modified") => {}
                Err(e) if e.code == 429 => outcome = Err(e),
                Err(_) => send_new = true, // pesan dihapus di HP atau terlalu lama: kirim pesan baru
            }
        }
        if send_new && outcome.is_ok() {
            match api(&app, "sendMessage", json!({ "chat_id": chat, "text": text, "reply_markup": terminal_keyboard() })).await {
                Ok(sent) => {
                    new_message = sent["message_id"].as_i64();
                    if let Some(old) = message {
                        let _ = api(&app, "editMessageReplyMarkup", json!({ "chat_id": chat, "message_id": old, "reply_markup": no_keyboard() })).await;
                    }
                }
                Err(e) => outcome = Err(e),
            }
        }
        let mut state = app.telegram.state();
        let Some(live) = state.live.as_mut().filter(|l| l.terminal == terminal_id) else { continue };
        match outcome {
            Ok(()) => {
                live.message = new_message;
                live.text = text;
                if send_new {
                    live.baseline = baseline;
                    live.prompt = prompt;
                }
                live.shown = after;
                live.edited = Instant::now();
                live.fresh = false;
            }
            Err(e) => {
                live.pending = true;
                live.paused_until = Instant::now() + Duration::from_secs(e.retry_after.max(1));
            }
        }
    }
}

async fn close_terminal(app: &App, chat: i64) -> Result<(), String> {
    let terminal = terminal(app)?;
    {
        let mut state = app.telegram.state();
        state.live = None;
        state.terminal = None;
        state.to_terminal = false;
    }
    let _ = app.terminals.close(&terminal.id);
    app.hub.wake();
    send(app, chat, "Terminal ditutup. Pesan biasa kembali ke agen AI.").await.map_err(|e| e.message)
}

async fn terminal_key(app: &Arc<App>, chat: i64, key: &str) -> Result<(), String> {
    if key == "screen" {
        return send_screen(app, chat, false).await;
    }
    let data = TERMINAL_KEYS.iter().find(|(k, _)| *k == key).map(|(_, v)| *v).ok_or("Tombol tidak dikenal")?;
    let terminal = terminal(app)?;
    let baseline = clean_lines(&terminal.text());
    terminal.write(data).map_err(|e| e.message)?;
    exchange(app, chat, &terminal, baseline, "").await
}

// ---------- Studio: gambar, Output, Play ----------

fn tool_ctx(app: &Arc<App>, project: &str) -> ToolCtx {
    ToolCtx { app: app.clone(), project: project.to_string(), mode: "review".into(), chat: None }
}

struct Picture {
    bytes: Vec<u8>,
    mime: String,
    hash: u64,
    name: String,
}

async fn take_shot(app: &Arc<App>) -> Result<Picture, String> {
    let (project, name) = current_place(app)?;
    let mut value = tool_ctx(app, &project).execute("studio_screenshot", &json!({})).await.map_err(|e| format!("Gambar Studio gagal: {}", e.message))?;
    let image = tools::take_images(&mut value).into_iter().next().ok_or_else(|| format!("Gambar Studio gagal: {}", tools::result_text(&value)))?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(image.data.trim()).map_err(|_| "Gambar Studio rusak.".to_string())?;
    Ok(Picture { hash: hash_bytes(&bytes), bytes, mime: image.mime, name })
}

fn shot_caption(name: &str, auto: Option<(Duration, Instant)>) -> String {
    let head = format!("{name} · {}", time_now());
    match auto {
        None => head,
        Some((interval, until)) => {
            let minutes = (until.saturating_duration_since(Instant::now()).as_secs() as f64 / 60.0).round().max(1.0);
            format!("{head}\nDiperbarui otomatis tiap {} detik, berhenti sendiri dalam {minutes} menit.", interval.as_secs())
        }
    }
}

/// Ganti foto yang sudah ada. Ok(false) kalau pesannya sudah tidak ada (dihapus di HP).
async fn edit_shot(app: &App, chat: i64, message: i64, picture: &Picture, auto: Option<(Duration, Instant)>) -> Result<bool, TgError> {
    let media = json!({ "type": "photo", "media": "attach://shot", "caption": shot_caption(&picture.name, auto) });
    let fields = [
        ("chat_id", chat.to_string()),
        ("message_id", message.to_string()),
        ("media", media.to_string()),
        ("reply_markup", shot_keyboard(auto.is_some()).to_string()),
    ];
    match api_file(app, "editMessageMedia", &fields, "shot", &picture.bytes, &picture.mime).await {
        Ok(_) => Ok(true),
        Err(e) if e.message.contains("not modified") => Ok(true),
        Err(e) if e.code == 429 => Err(e),
        Err(e) if e.message.contains("not found") || e.message.contains("can't be edited") => Ok(false),
        Err(e) => Err(e),
    }
}

async fn shot_command(app: &Arc<App>, chat: i64, args: &[String]) -> Result<(), String> {
    let word = args.first().map(|w| w.to_lowercase()).unwrap_or_default();
    if ["stop", "berhenti", "off"].contains(&word.as_str()) {
        let running = app.telegram.state().shot.as_ref().map(|s| s.auto.is_some()).unwrap_or(false);
        let message = app.telegram.state().shot.as_ref().and_then(|s| s.message);
        stop_shot_auto(app, chat, message).await;
        let text = if running { "Pembaruan otomatis dihentikan." } else { "Tidak ada pembaruan otomatis yang berjalan." };
        return send(app, chat, text).await.map_err(|e| e.message);
    }
    if ["auto", "otomatis", "live"].contains(&word.as_str()) {
        return start_shot_auto(app, chat, args.get(1).map(|s| s.as_str()), None).await;
    }
    send_shot(app, chat, None).await
}

async fn send_shot(app: &Arc<App>, chat: i64, auto: Option<(Duration, Instant)>) -> Result<(), String> {
    let picture = take_shot(app).await?;
    let message = send_photo(app, chat, &picture.bytes, &picture.mime, &shot_caption(&picture.name, auto), Some(shot_keyboard(auto.is_some())))
        .await
        .map_err(|e| e.message)?;
    let task = app.telegram.tasks.fetch_add(1, Ordering::Relaxed) + 1;
    app.telegram.state().shot = Some(Shot { chat, message, hash: picture.hash, auto, task });
    if auto.is_some() {
        tokio::spawn(shot_loop(app.clone(), app.telegram.generation(), task));
    }
    Ok(())
}

async fn refresh_shot(app: &Arc<App>, chat: i64, message: Option<i64>) -> Result<(), String> {
    let auto = app.telegram.state().shot.as_ref().filter(|s| s.message == message).and_then(|s| s.auto);
    let picture = take_shot(app).await?;
    if let Some(message) = message {
        if edit_shot(app, chat, message, &picture, auto).await.map_err(|e| e.message)? {
            let mut state = app.telegram.state();
            match state.shot.as_mut().filter(|s| s.message == Some(message)) {
                Some(shot) => shot.hash = picture.hash,
                None => state.shot = Some(Shot { chat, message: Some(message), hash: picture.hash, auto: None, task: 0 }),
            }
            return Ok(());
        }
    }
    send_shot(app, chat, auto).await
}

async fn start_shot_auto(app: &Arc<App>, chat: i64, seconds: Option<&str>, message: Option<i64>) -> Result<(), String> {
    let wanted = match seconds {
        None | Some("") => SHOT_DEFAULT_S,
        Some(s) => s.parse::<u64>().map_err(|_| format!("Tulis jedanya dalam detik, misalnya /foto auto {SHOT_DEFAULT_S}"))?,
    };
    let interval = Duration::from_secs(wanted.clamp(SHOT_MIN_S, SHOT_MAX_S));
    let auto = Some((interval, Instant::now() + SHOT_AUTO));
    if let Some(message) = message {
        let picture = take_shot(app).await?;
        if edit_shot(app, chat, message, &picture, auto).await.map_err(|e| e.message)? {
            let task = app.telegram.tasks.fetch_add(1, Ordering::Relaxed) + 1;
            app.telegram.state().shot = Some(Shot { chat, message: Some(message), hash: picture.hash, auto, task });
            tokio::spawn(shot_loop(app.clone(), app.telegram.generation(), task));
            return Ok(());
        }
    }
    send_shot(app, chat, auto).await
}

async fn stop_shot_auto(app: &App, chat: i64, message: Option<i64>) {
    if let Some(shot) = app.telegram.state().shot.as_mut() {
        shot.auto = None;
        shot.task = 0;
    }
    if let Some(message) = message {
        let _ = api(app, "editMessageReplyMarkup", json!({ "chat_id": chat, "message_id": message, "reply_markup": shot_keyboard(false) })).await;
    }
}

/// Pembaruan otomatis: mengedit foto yang sama, hanya kalau gambarnya berubah, dan berhenti sendiri.
async fn shot_loop(app: Arc<App>, generation: u64, task: u64) {
    loop {
        let interval = match app.telegram.state().shot.as_ref().filter(|s| s.task == task).and_then(|s| s.auto) {
            Some((interval, _)) => interval,
            None => return,
        };
        tokio::select! {
            _ = tokio::time::sleep(interval) => {}
            _ = until_stopped(&app, generation) => return,
        }
        let Some((chat, message, hash, auto)) = app.telegram.state().shot.as_ref().filter(|s| s.task == task).map(|s| (s.chat, s.message, s.hash, s.auto))
        else {
            return;
        };
        let Some((_, until)) = auto else { return };
        let Some(message) = message else { return };
        if Instant::now() >= until {
            stop_shot_auto(&app, chat, None).await;
            let _ = api(
                &app,
                "editMessageCaption",
                json!({ "chat_id": chat, "message_id": message,
                "caption": "Pembaruan otomatis berhenti setelah 10 menit. Tekan Otomatis untuk lanjut.", "reply_markup": shot_keyboard(false) }),
            )
            .await;
            return;
        }
        let Ok(picture) = take_shot(&app).await else { continue };
        if picture.hash == hash {
            continue;
        }
        match edit_shot(&app, chat, message, &picture, auto).await {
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

fn log_line(row: &Value) -> String {
    let mark = match row["type"].as_str().unwrap_or("") {
        "MessageError" => "✗ ",
        "MessageWarning" => "! ",
        _ => "",
    };
    format!("{mark}{}", row["message"].as_str().unwrap_or(""))
}

async fn output_command(app: &App, chat: i64, arg: &str) -> Result<(), String> {
    let (project, name) = current_place(app)?;
    let limit: usize = arg.trim().parse().unwrap_or(25).clamp(1, 100);
    let rows = app.hub.logs(&project, 0, 3000);
    if rows.is_empty() {
        return send(app, chat, &format!("Belum ada Output dari {name}. Output terkirim selama Studio terhubung lewat plugin ProNesia Connector."))
            .await
            .map_err(|e| e.message);
    }
    let start = rows.len().saturating_sub(limit);
    let lines: Vec<String> = rows[start..].iter().map(log_line).collect();
    send(app, chat, &format!("Output {name} ({} baris terakhir):\n\n{}", lines.len(), lines.join("\n"))).await.map_err(|e| e.message)
}

async fn play_command(app: &Arc<App>, chat: i64, arg: &str) -> Result<(), String> {
    let (project, _) = current_place(app)?;
    let action = if ["stop", "berhenti", "off"].contains(&arg.trim().to_lowercase().as_str()) { "stop" } else { "start" };
    let value = tool_ctx(app, &project).execute("playtest", &json!({ "action": action })).await.map_err(|e| format!("Play gagal: {}", e.message))?;
    let head = if action == "start" { "Play dimulai. Lihat dengan /foto, baca Output dengan /output, hentikan dengan /play stop." } else { "Play dihentikan." };
    let detail = value["result"].as_str().map(|s| clip(s, 500)).unwrap_or_default();
    send(app, chat, format!("{head}\n{detail}").trim_end()).await.map_err(|e| e.message)
}

/// Tes singkat berjalan di latar supaya bot tetap menjawab perintah lain.
async fn test_command(app: &Arc<App>, chat: i64, arg: &str) -> Result<(), String> {
    let (project, name) = current_place(app)?;
    let seconds: u64 = arg.trim().parse().unwrap_or(6).clamp(1, 60);
    send(app, chat, &format!("Play {seconds} detik di {name}, lalu kirim Output…")).await.map_err(|e| e.message)?;
    let app = app.clone();
    tokio::spawn(async move {
        let text = match tool_ctx(&app, &project).execute("playtest", &json!({ "action": "test", "seconds": seconds })).await {
            Ok(value) => {
                let entries = value["entries"].as_array().cloned().unwrap_or_default();
                let errors = entries.iter().filter(|r| r["type"] == "MessageError").count();
                let warnings = entries.iter().filter(|r| r["type"] == "MessageWarning").count();
                let start = entries.len().saturating_sub(40);
                let lines: Vec<String> = entries[start..].iter().map(log_line).collect();
                let console = value["studioConsole"].as_str().filter(|_| lines.is_empty()).map(|c| clip(c, 3000)).unwrap_or_default();
                let body = if !lines.is_empty() {
                    lines.join("\n")
                } else if !console.is_empty() {
                    console
                } else {
                    "(tidak ada Output)".into()
                };
                let stopped = value["stopped"].as_str().map(|s| format!("\n\n{}", clip(s, 300))).unwrap_or_default();
                format!("Tes selesai: {errors} galat, {warnings} peringatan.\n\n{body}{stopped}")
            }
            Err(e) => format!("Tes gagal: {}", e.message),
        };
        let _ = send(&app, chat, &text).await;
    });
    Ok(())
}

// ---------- dokumen, notifikasi ----------

async fn docs_command(app: &App, chat: i64) -> Result<(), String> {
    let (project, name) = current_place(app)?;
    let docs = app.store.list_docs(&project).map_err(|e| e.message)?;
    let mut lines = vec![format!("Dokumen di {name}:")];
    lines.extend(docs.iter().map(|d| format!("{}{}", if d["pinned"] == true { "📌 " } else { "" }, d["name"].as_str().unwrap_or(""))));
    lines.push(String::new());
    lines.push("Baca dengan /doc <nama>.".into());
    send(app, chat, &lines.join("\n")).await.map_err(|e| e.message)
}

async fn doc_command(app: &App, chat: i64, wanted: &str) -> Result<(), String> {
    let wanted = wanted.trim().to_lowercase();
    if wanted.is_empty() {
        return Err("Tulis nama dokumennya, misalnya /doc document.md".into());
    }
    let (project, _) = current_place(app)?;
    let docs = app.store.list_docs(&project).map_err(|e| e.message)?;
    let names: Vec<String> = docs.iter().filter_map(|d| d["name"].as_str().map(String::from)).collect();
    let found = names
        .iter()
        .find(|n| n.to_lowercase() == wanted || n.to_lowercase().trim_end_matches(".md") == wanted)
        .or_else(|| names.iter().find(|n| n.to_lowercase().contains(&wanted)))
        .ok_or_else(|| format!("Dokumen \"{wanted}\" tidak ada. Lihat daftarnya dengan /docs."))?;
    let content = app.store.read_doc(&project, found).map_err(|e| e.message)?;
    send(app, chat, &format!("{found}\n\n{}", if content.trim().is_empty() { "(kosong)" } else { &content })).await.map_err(|e| e.message)
}

async fn notify_command(app: &App, chat: i64, arg: &str) -> Result<(), String> {
    let wanted = arg.trim().to_lowercase();
    if wanted.is_empty() {
        let on = config(app).notify;
        let text = if on {
            "Permintaan izin dari agen AI di PC juga dikirim ke sini. Matikan dengan /notif off."
        } else {
            "Permintaan izin dari agen AI di PC hanya tampil di PC. Nyalakan dengan /notif on supaya bisa dijawab dari sini."
        };
        return send(app, chat, text).await.map_err(|e| e.message);
    }
    let on = match wanted.as_str() {
        "on" | "nyala" | "ya" => true,
        "off" | "mati" | "tidak" => false,
        _ => return Err("Tulis /notif on atau /notif off".into()),
    };
    set_notify(app, on).map_err(|e| e.message)?;
    send(app, chat, if on { "Notifikasi izin dinyalakan." } else { "Notifikasi izin dimatikan." }).await.map_err(|e| e.message)
}

/// Permintaan izin dari agen yang berjalan di PC dikirim ke HP (kalau /notif on), dan pesannya dirapikan saat sudah
/// dijawab di salah satu tempat.
async fn notify_loop(app: Arc<App>, generation: u64) {
    loop {
        if !alive(&app, generation) {
            return;
        }
        let revision = app.hub.revision();
        scan_approvals(&app).await;
        tokio::select! {
            _ = app.hub.wait_change(revision, Duration::from_secs(30)) => {}
            _ = until_stopped(&app, generation) => return,
        }
    }
}

async fn scan_approvals(app: &Arc<App>) {
    let c = config(app);
    let active = app.telegram.state().active.clone();
    let mut pending: Vec<(String, String, String, String)> = Vec::new(); // id, tool, preview, project
    for run in app.ai.runs() {
        if Some(&run.id) == active.as_ref() || *run.status.lock().unwrap() != "running" {
            continue;
        }
        let events = run.events.lock().unwrap();
        for event in events.iter().filter(|e| e["kind"] == "approval") {
            let id = event["id"].as_str().unwrap_or("").to_string();
            if !events.iter().any(|e| e["kind"] == "approval_done" && e["id"] == id.as_str()) {
                pending.push((id, event["tool"].as_str().unwrap_or("").into(), event["preview"].as_str().unwrap_or("").into(), run.project.clone()));
            }
        }
    }
    // Sudah dijawab (di PC atau HP): tombol dihapus.
    let resolved: Vec<(String, (i64, i64))> = {
        let state = app.telegram.state();
        state.notified.iter().filter(|(id, _)| !pending.iter().any(|p| &p.0 == *id)).map(|(id, v)| (id.clone(), *v)).collect()
    };
    for (id, (chat, message)) in resolved {
        app.telegram.state().notified.remove(&id);
        let _ = api(app, "editMessageReplyMarkup", json!({ "chat_id": chat, "message_id": message, "reply_markup": no_keyboard() })).await;
    }
    let (Some(chat), true) = (c.chat_id, c.notify) else { return };
    for (id, tool, preview, project) in pending {
        if app.telegram.state().notified.contains_key(&id) {
            continue;
        }
        let name = places(app).into_iter().find(|r| r.0 == project).map(|r| r.1).unwrap_or(project);
        let text = format!("Agen AI di PC ({name}) minta izin: {tool}\n\n{}", clip(&preview, 2500));
        match send_with(app, chat, &text, approval_keyboard(&id)).await {
            Ok(Some(message)) => {
                app.telegram.state().notified.insert(id, (chat, message));
            }
            Ok(None) => {}
            Err(e) => {
                app.telegram.set_error(e.message);
                return;
            }
        }
    }
}

// ---------- tombol ----------

async fn handle_callback(app: &Arc<App>, query: &Value) {
    let c = config(app);
    let id = query["id"].as_str().unwrap_or("").to_string();
    let answer = |text: Option<String>| {
        let mut body = json!({ "callback_query_id": id });
        if let Some(text) = text {
            body["text"] = json!(clip(&text, 190));
        }
        let app = app.clone();
        async move {
            let _ = api(&app, "answerCallbackQuery", body).await;
        }
    };
    let Some(chat) = c.chat_id else { return answer(None).await };
    if query["from"]["id"].as_i64() != Some(chat) || query["message"]["chat"]["id"].as_i64() != Some(chat) {
        return answer(None).await;
    }
    let message = query["message"]["message_id"].as_i64();
    let data = query["data"].as_str().unwrap_or("");
    let clear_buttons = || async {
        if let Some(message) = message {
            let _ = api(app, "editMessageReplyMarkup", json!({ "chat_id": chat, "message_id": message, "reply_markup": no_keyboard() })).await;
        }
    };
    let parts: Vec<&str> = data.split(':').collect();
    match parts.as_slice() {
        ["tk", key] => {
            answer(None).await;
            if let Err(e) = terminal_key(app, chat, key).await {
                let _ = send(app, chat, &e).await;
            }
        }
        ["fs", action] => {
            answer(Some(if *action == "stop" { "Dihentikan".into() } else { "Mengambil gambar…".into() })).await;
            let result = match *action {
                "stop" => {
                    stop_shot_auto(app, chat, message).await;
                    Ok(())
                }
                "auto" => start_shot_auto(app, chat, None, message).await,
                _ => refresh_shot(app, chat, message).await,
            };
            if let Err(e) = result {
                let _ = send(app, chat, &e).await;
            }
        }
        ["ch", proposal, decision] if ["apply", "reject"].contains(decision) => {
            let project = match current_place(app) {
                Ok((project, _)) => project,
                Err(e) => return answer(Some(e)).await,
            };
            let pending = app.proposal(&project, proposal).map(|p| p["status"] == "pending").unwrap_or(false);
            if !pending {
                return answer(Some("Perubahan ini sudah tidak menunggu.".into())).await;
            }
            if *decision == "reject" {
                let ok = app.reject_proposal(&project, proposal).is_ok();
                answer(Some(if ok { "Ditolak".into() } else { "Perubahan ini sudah tidak menunggu.".into() })).await;
                clear_buttons().await;
                let _ = send(app, chat, "Perubahan ditolak.").await;
                return;
            }
            answer(Some("Menerapkan…".into())).await;
            clear_buttons().await;
            let (app, proposal, project) = (app.clone(), proposal.to_string(), project);
            tokio::spawn(async move {
                let doc = app.proposal(&project, &proposal).map(|p| p["kind"] == "update_document").unwrap_or(false);
                let text = if !doc && !app.hub.is_connected(&project) {
                    "Roblox Studio belum terhubung untuk place ini, jadi perubahan belum bisa diterapkan.".to_string()
                } else {
                    match app.apply_proposal(&project, &proposal).await {
                        Ok(result) if result["status"] == "applied" => "Perubahan diterapkan di Studio.".to_string(),
                        Ok(result) => format!("Perubahan {}: {}", result["status"].as_str().unwrap_or("gagal"), tools::result_text(&result["result"])),
                        Err(e) => format!("Gagal menerapkan: {}", e.message),
                    }
                };
                let _ = send(&app, chat, &text).await;
            });
        }
        ["ap", approval, decision] if ["once", "chat", "deny"].contains(decision) => {
            if app.ai.answer_approval(approval, decision).is_err() {
                return answer(Some("Permintaan ini sudah tidak berlaku.".into())).await;
            }
            answer(Some(if *decision == "deny" { "Ditolak".into() } else { "Diizinkan".into() })).await;
            app.telegram.state().notified.remove(*approval);
            clear_buttons().await;
        }
        ["rs", run] => {
            let running = app.ai.run(run).map(|r| *r.status.lock().unwrap() == "running").unwrap_or(false);
            if !running {
                return answer(Some("Jawaban ini sudah selesai.".into())).await;
            }
            let _ = app.ai.stop(run);
            answer(Some("Dihentikan".into())).await;
        }
        _ => answer(Some("Tombol ini sudah tidak berlaku.".into())).await,
    }
}

// ---------- pengaturan dari PC ----------

/// Yang ditampilkan di PC; token bot tidak pernah dikirim balik, hanya apakah sudah diisi.
pub fn status(app: &App) -> Value {
    let c = config(app);
    let state = app.telegram.state();
    let pairing = state
        .pairing
        .as_ref()
        .filter(|p| p.expires > Instant::now())
        .map(|p| json!({ "expiresIn": p.expires.saturating_duration_since(Instant::now()).as_secs() }));
    json!({
        "enabled": c.enabled, "hasToken": !c.token.is_empty(), "paired": c.chat_id.is_some(), "userName": if c.user_name.is_empty() { Value::Null } else { json!(c.user_name) },
        "running": state.running, "bot": state.bot, "pairing": pairing, "lastError": state.last_error, "notify": c.notify, "v1Enabled": c.v1_enabled,
    })
}

pub fn set_token(app: &Arc<App>, token: &str) -> R<Value> {
    let token = token.trim().to_string();
    check(valid_token(&token), "Token bot tidak valid. Salin token dari pesan BotFather, bentuknya 123456789:ABC…")?;
    let old = config(app).token;
    edit_file(app, SHARED_FILE, |v| {
        // Bot baru: pasangan lama tidak berlaku lagi.
        if old != token {
            v["chatId"] = Value::Null;
            v["userName"] = json!("");
        }
        v["token"] = json!(token);
    })?;
    {
        let mut state = app.telegram.state();
        state.bot = None;
        state.offset = 0;
        state.last_error = None;
    }
    restart(app);
    Ok(status(app))
}

pub fn set_enabled(app: &Arc<App>, enabled: bool) -> R<Value> {
    check(!enabled || !config(app).token.is_empty(), "Isi token bot dulu.")?;
    edit_file(app, OWN_FILE, |v| v["enabled"] = json!(enabled))?;
    app.telegram.state().last_error = None;
    restart(app);
    Ok(status(app))
}

pub fn set_notify(app: &App, on: bool) -> R<Value> {
    edit_file(app, OWN_FILE, |v| v["notify"] = json!(on))?;
    app.hub.wake();
    Ok(status(app))
}

/// Kode 6 angka, berlaku 10 menit dan 5 kali salah. Kirim "/pair <kode>" ke bot dari HP.
pub fn pair(app: &App) -> R<Value> {
    let c = config(app);
    check(!c.token.is_empty(), "Isi token bot dulu.")?;
    check(c.enabled, "Nyalakan bot dulu.")?;
    let number = u32::from_str_radix(&random_hex(4), 16).unwrap_or(0) % 1_000_000;
    let code = format!("{number:06}");
    app.telegram.state().pairing = Some(Pairing { code: code.clone(), expires: Instant::now() + PAIR_TTL, tries: 0 });
    Ok(json!({ "code": code, "expiresIn": PAIR_TTL.as_secs() }))
}

pub fn unpair(app: &App) -> R<Value> {
    edit_file(app, SHARED_FILE, |v| {
        v["chatId"] = Value::Null;
        v["userName"] = json!("");
    })?;
    {
        let mut state = app.telegram.state();
        state.pairing = None;
        state.place = None;
        state.chat = None;
        state.live = None;
        state.shot = None;
        state.to_terminal = false;
        state.terminal = None;
    }
    Ok(status(app))
}

type S = State<Arc<App>>;

async fn ui_status(State(app): S) -> R<AxJson<Value>> {
    Ok(AxJson(status(&app)))
}
async fn ui_token(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    Ok(AxJson(set_token(&app, body["token"].as_str().unwrap_or(""))?))
}
async fn ui_enable(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    Ok(AxJson(set_enabled(&app, body["enabled"] == true)?))
}
async fn ui_notify(State(app): S, AxJson(body): AxJson<Value>) -> R<AxJson<Value>> {
    Ok(AxJson(set_notify(&app, body["enabled"] == true)?))
}
async fn ui_pair(State(app): S) -> R<AxJson<Value>> {
    Ok(AxJson(pair(&app)?))
}
async fn ui_unpair(State(app): S) -> R<AxJson<Value>> {
    Ok(AxJson(unpair(&app)?))
}

/// Rute untuk jendela UI (dijaga cookie, Host dan Origin oleh server).
pub fn ui_routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/telegram", get(ui_status))
        .route("/api/telegram/token", post(ui_token))
        .route("/api/telegram/enable", post(ui_enable))
        .route("/api/telegram/notify", post(ui_notify))
        .route("/api/telegram/pair", post(ui_pair))
        .route("/api/telegram/unpair", post(ui_unpair))
}

fn connector_auth(app: &App, headers: &HeaderMap) -> R<()> {
    let bearer = headers.get(axum::http::header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).unwrap_or("");
    if token_eq(bearer, &app.store.token) {
        Ok(())
    } else {
        Err(ApiError::unauthorized("Invalid connection token"))
    }
}

/// `pronesia2 telegram ...` dari terminal PC ini (token koneksi di folder data).
async fn cli_route(
    State(app): S,
    headers: HeaderMap,
    axum::extract::Path(action): axum::extract::Path<String>,
    body: Option<AxJson<Value>>,
) -> R<AxJson<Value>> {
    connector_auth(&app, &headers)?;
    let body = body.map(|b| b.0).unwrap_or(json!({}));
    Ok(AxJson(match action.as_str() {
        "status" => status(&app),
        "token" => set_token(&app, body["token"].as_str().unwrap_or(""))?,
        "enable" => set_enabled(&app, body["enabled"] == true)?,
        "notify" => set_notify(&app, body["enabled"] == true)?,
        "pair" => pair(&app)?,
        "unpair" => unpair(&app)?,
        _ => return Err(ApiError::bad("Unknown telegram action")),
    }))
}

pub fn cli_routes() -> Router<Arc<App>> {
    Router::new().route("/telegram/:action", post(cli_route))
}

// ---------- perintah PC ----------

pub const CLI_USAGE: &str = "Pemakaian:
  pronesia2 telegram            status bot
  pronesia2 telegram token      isi token bot dari BotFather (ditanya, atau lewat stdin)
  pronesia2 telegram on | off   nyalakan atau matikan bot
  pronesia2 telegram pair       buat kode 6 angka, lalu kirim /pair <kode> ke bot dari HP
  pronesia2 telegram unpair     lepaskan HP yang terpasang
  pronesia2 telegram notif on | off   kirim permintaan izin dari agen di PC ke HP

Bisa juga dari jendela: Pengaturan > Telegram. ProNesia CLI 2 harus sedang berjalan.";

pub fn describe(status: &Value) -> String {
    let enabled = status["enabled"] == true;
    let bot = status["bot"].as_str().map(|b| format!(" ({b})")).unwrap_or_default();
    let mut lines = vec![
        format!(
            "Bot: {}{bot}",
            if enabled {
                if status["running"] == true {
                    "menyala"
                } else {
                    "menyala, belum tersambung ke Telegram"
                }
            } else {
                "mati"
            }
        ),
        format!("Token: {}", if status["hasToken"] == true { "sudah diisi" } else { "belum diisi" }),
        format!(
            "HP: {}",
            if status["paired"] == true {
                format!("terpasang{}", status["userName"].as_str().map(|u| format!(" ({u})")).unwrap_or_default())
            } else {
                "belum dipasangkan".into()
            }
        ),
        format!("Izin dari PC ke HP: {}", if status["notify"] == true { "menyala" } else { "mati" }),
    ];
    if let Some(error) = status["lastError"].as_str() {
        lines.push(format!("Galat terakhir: {error}"));
    }
    lines.join("\n")
}

fn read_token() -> String {
    use std::io::{BufRead, IsTerminal, Read, Write};
    let stdin = std::io::stdin();
    if !stdin.is_terminal() {
        let mut data = String::new();
        let _ = stdin.lock().take(600).read_to_string(&mut data);
        return data.trim().to_string();
    }
    print!("Tempel token bot dari BotFather: ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = stdin.lock().read_line(&mut line);
    line.trim().to_string()
}

/// Token dibaca dari prompt atau stdin, bukan dari argumen, supaya tidak tersimpan di riwayat terminal.
pub fn cli(args: &[String]) -> anyhow::Result<()> {
    let words: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let (action, body) = match words.as_slice() {
        [] | ["status"] => ("status", json!({})),
        ["token"] => {
            let token = read_token();
            anyhow::ensure!(
                !token.is_empty(),
                "Token kosong, tidak ada yang diubah. Isi token di jendela (Pengaturan > Telegram), atau kirim lewat pipa, misalnya: Get-Clipboard | pronesia2 telegram token"
            );
            ("token", json!({ "token": token }))
        }
        ["on"] => ("enable", json!({ "enabled": true })),
        ["off"] => ("enable", json!({ "enabled": false })),
        ["pair"] => ("pair", json!({})),
        ["unpair"] => ("unpair", json!({})),
        ["notif", "on"] => ("notify", json!({ "enabled": true })),
        ["notif", "off"] => ("notify", json!({ "enabled": false })),
        _ => {
            eprintln!("{CLI_USAGE}");
            std::process::exit(2);
        }
    };
    let store = crate::store::Store::open(crate::store::default_root())?;
    let port: u16 = std::env::var("PRONESIA2_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(crate::app::DEFAULT_PORT);
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let reply: Value = runtime.block_on(async {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(15)).no_proxy().build()?;
        let response = http
            .post(format!("http://127.0.0.1:{port}/telegram/{action}"))
            .bearer_auth(&store.token)
            .json(&body)
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("ProNesia CLI 2 belum berjalan. Buka pronesia2.exe dulu, lalu ulangi."))?;
        let ok = response.status().is_success();
        let value: Value = response.json().await.unwrap_or_default();
        anyhow::ensure!(ok, "{}", value["error"].as_str().unwrap_or("ProNesia CLI 2 menolak permintaan ini."));
        Ok::<Value, anyhow::Error>(value)
    })?;
    match action {
        "pair" => println!(
            "Kirim pesan ini ke bot dari HP dalam 10 menit:\n\n  /pair {}\n\nKode hanya berlaku sekali. Jangan bagikan ke orang lain.",
            reply["code"].as_str().unwrap_or("")
        ),
        "unpair" => println!("HP dilepas. Bot tidak menerima perintah sampai dipasangkan lagi.\n{}", describe(&reply)),
        "token" => println!(
            "Token disimpan di PC ini.\n{}{}",
            describe(&reply),
            if reply["enabled"] == true { "" } else { "\nNyalakan dengan: pronesia2 telegram on" }
        ),
        _ => println!("{}", describe(&reply)),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_and_split() {
        assert!(valid_token("123456789:AAEhBOweik6ad9r_QXMENQjcrGbqCr4K-ab"));
        assert!(!valid_token("123:abc"));
        assert!(!valid_token("abc:AAEhBOweik6ad9r_QXMENQjcrGbqCr4K-ab"));
        let long = format!("{}\n{}", "a".repeat(3000), "b".repeat(3000));
        let parts = split_message(&long, 4000);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0], "a".repeat(3000));
        assert_eq!(split_message(&"x".repeat(9000), 4000).len(), 3);
        assert_eq!(split_message("  halo  ", 4000), vec!["halo".to_string()]);
    }

    #[test]
    fn screen_and_diff() {
        let html = screen_html("PS> echo <hai> & 1\n\n\n");
        assert_eq!(html, "<pre>PS&gt; echo &lt;hai&gt; &amp; 1</pre>");
        assert_eq!(screen_html("\n\n"), "<pre>(layar kosong)</pre>");
        let big = (0..200).map(|i| format!("baris {i}")).collect::<Vec<_>>().join("\n");
        assert!(screen_tail(&big).starts_with("baris 155"));
        let diff = short_diff("a\nb\nc", "a\nB\nc", 500);
        assert_eq!(diff, "@@ baris 2\n- b\n+ B");
        assert_eq!(short_diff("x", "x", 100), "(isi sama)");
    }

    #[test]
    fn terminal_replies_read_like_chat() {
        // Layar CLI AI seperti di HP Nesia: kotak masukan, petunjuk tombol, dan jalur folder di kaki.
        let before = "┃ Build · RobloxGG 9router\n▀▀▀▀▀▀▀▀▀▀▀▀\n⠋⠋⠋ esc interrupt\n31.6K (16%)   ctrl+p commands    …/place_9/terminal";
        let after = "> buat part merah\n● Part merah sudah dibuat di Workspace.\n  Ukurannya 4x1x2.\n┃ Build · RobloxGG 9router\n▀▀▀▀▀▀▀▀▀▀▀▀\n\
                     32.0K (16%)   ctrl+p commands    …/place_9/terminal";
        let lines = new_lines(&clean_lines(before), &clean_lines(after), "buat part merah");
        assert_eq!(chat_text(&lines), "● Part merah sudah dibuat di Workspace.\nUkurannya 4x1x2.");
        // Shell biasa: baris perintah yang digemakan dibuang, keluarannya tetap.
        let lines = new_lines(&clean_lines("PS C:\\p> "), &clean_lines("PS C:\\p> echo hai\nhai\nPS C:\\p> "), "echo hai");
        assert_eq!(lines, vec!["hai".to_string()]);
        // Kalimat jawaban yang menyebut ctrl+c tetap ada.
        assert_eq!(clean_lines("Tekan ctrl+c untuk berhenti."), vec!["Tekan ctrl+c untuk berhenti.".to_string()]);
        let long: Vec<String> = (0..2000).map(|i| format!("baris {i}")).collect();
        let text = chat_text(&long);
        assert!(text.starts_with('…') && text.ends_with("baris 1999") && text.chars().count() <= MESSAGE_LIMIT);
    }
}
