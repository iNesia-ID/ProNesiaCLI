//! Bot Telegram: memakai ProNesia CLI 2 dari HP tanpa membuka port. Aplikasi yang menelepon Telegram (long poll
//! getUpdates), bukan sebaliknya. Mati sampai dinyalakan. Hanya satu chat pribadi yang dipasangkan lewat kode sekali
//! pakai dari PC yang bisa memberi perintah; chat lain diabaikan tanpa balasan.
//!
//! Aturannya satu: satu pesan dari HP dibalas satu pesan.
//! - Selama dikerjakan hanya ada tanda "sedang mengetik"; kalau lama, satu pesan status tanpa bunyi yang diedit di
//!   tempat dan dihapus begitu jawabannya datang (api::Status).
//! - HP hanya berbunyi untuk jawaban, dan untuk izin atau pertanyaan yang menunggu jawaban pengguna.
//! - Yang dikerjakan langsung di PC tidak dikirim ke HP, kecuali permintaan izinnya kalau /notif menyala.
//!
//! Pesan biasa masuk ke satu tujuan yang dipilih di /menu: AI ProNesia (agent.rs) atau terminal (term.rs), termasuk
//! CLI AI yang terbuka di sana. Jawaban CLI diambil dari CLI-nya sendiri (cliwatch.rs), bukan dari layarnya.
//!
//! Token bot dan HP yang dipasangkan ada di telegram.json (dipakai bersama v1). Nyala/mati v2 disimpan terpisah
//! (telegram-v2.json) supaya v1 dan v2 tidak menyalakan bot yang sama tanpa sengaja. Kunci API provider sengaja
//! tidak bisa diisi lewat Telegram.
mod agent;
mod api;
mod format;
mod studio;
mod term;

use crate::app::App;
use crate::cliwatch;
use crate::util::*;
use api::{button, call, call_wait, edit_or_send, send, Buttons, Out};
use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json as AxJson, Router};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// Dipakai bersama v1: token, chatId, userName (dan `enabled` milik v1, tidak disentuh v2).
pub const SHARED_FILE: &str = "telegram.json";
/// Milik v2 saja: enabled, notify, dan pilihan terakhir di HP (phone).
pub const OWN_FILE: &str = "telegram-v2.json";
const PAIR_TTL: Duration = Duration::from_secs(10 * 60);
const PAIR_MAX_TRIES: u32 = 5;
/// Pesan yang menunggu selama aplikasi mati tidak dijalankan saat aplikasi hidup lagi.
const STALE_SECONDS: i64 = 120;
const POLL_SECONDS: u64 = 25;

pub const CONFLICT_HINT: &str = "Bot yang sama sedang dipakai program lain, kemungkinan bot Telegram ProNesiaCLI v1. \
Satu bot hanya bisa dipakai satu program. Matikan bot di v1 (jalankan: pronesia telegram off), atau pakai bot lain untuk v2.";

/// Perintah yang tampil di tombol Menu Telegram.
const COMMANDS: &[(&str, &str)] = &[
    ("menu", "Pilih place, AI atau terminal"),
    ("terminal", "Pakai terminal yang terbuka di PC"),
    ("terminalbaru", "Buka terminal baru"),
    ("ai", "Kembali ke AI ProNesia"),
    ("baru", "Mulai percakapan baru"),
    ("stop", "Hentikan yang sedang berjalan"),
    ("foto", "Lihat Roblox Studio"),
    ("perubahan", "Periksa usulan perubahan"),
    ("bantuan", "Cara pakai"),
];

const HELP: &str = "Tulis pesan biasa, jawabannya datang di sini.

/menu  pilih place, AI atau terminal
/terminal  pakai terminal yang terbuka di PC
/terminalbaru  buka terminal baru
/ai  kembali ke AI ProNesia
/baru  percakapan baru
/stop  hentikan yang sedang berjalan
/foto  lihat Roblox Studio
/perubahan  periksa usulan perubahan

Perintah lainnya: /bantuan semua";

const HELP_ALL: &str = "Terminal
/layar  lihat layar terminal apa adanya, dengan tombol panah, Enter dan Esc
/tutup  tutup terminal
/terminalbaru pwsh  buka dengan shell tertentu (powershell, pwsh, cmd)

Studio
/foto auto 5  foto diperbarui sendiri tiap 5 detik selama 10 menit, /foto stop
/output 25  baris terakhir Output
/play  mulai Play, /play stop
/tes 6  Play 6 detik, lalu hasil Output-nya

AI ProNesia
/mode  review, direct atau plan
/model  lihat atau ganti model
/izin  izin tool di percakapan ini
/docs  dokumen place, /doc nama untuk membaca

Lainnya
/place nama  ganti place
/notif on  izin yang diminta AI di PC juga dikirim ke sini";

// ---------- teks ----------

pub fn valid_token(token: &str) -> bool {
    let token = token.trim();
    let Some((id, secret)) = token.split_once(':') else { return false };
    (5..=15).contains(&id.len())
        && id.chars().all(|c| c.is_ascii_digit())
        && (30..=60).contains(&secret.len())
        && secret.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Kunci pendek untuk data tombol (Telegram membatasinya 64 byte).
fn key(text: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(&Sha256::digest(text.as_bytes())[..6])
}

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

/// Tujuan pesan biasa dari HP.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
enum Target {
    #[default]
    Ai,
    Terminal,
}

/// Izin atau pertanyaan yang sudah tampil di HP dan masih menunggu jawaban.
#[derive(Clone)]
struct Open {
    message: i64,
    /// Terminal asalnya; None berarti AI ProNesia.
    terminal: Option<String>,
    ask: cliwatch::Ask,
    who: String,
}

#[derive(Default)]
struct BotState {
    pairing: Option<Pairing>,
    bot: Option<String>,
    running: bool,
    offset: i64,
    last_error: Option<String>,
    loaded: bool,
    place: Option<String>,
    /// Percakapan AI ProNesia yang dipakai HP.
    chat: Option<String>,
    terminal: Option<String>,
    target: Target,
    /// Jawaban AI ProNesia yang sedang berjalan untuk HP.
    active: Option<String>,
    /// Pesan HP yang menunggu di antrean AI ProNesia: (pesan, teks).
    queue: VecDeque<(i64, String)>,
    /// Terminal yang sedang mengerjakan pesan HP.
    turns: HashMap<String, tokio::sync::mpsc::UnboundedSender<term::Input>>,
    open: HashMap<String, Open>,
    /// Daftar pilihan di layar terminal yang tombolnya tampil di HP, per terminal.
    choices: HashMap<String, term::Shown>,
    /// Prompt shell terakhir per terminal, untuk mengenali saat sebuah program selesai.
    prompts: HashMap<String, String>,
    /// Pesan yang ditahan sampai tujuannya, atau pilihan yang sedang tampil di terminal, dijawab: (pesan, teks).
    held: Vec<(i64, String)>,
    /// Pesan HP terbaru: jawaban untuk pesan yang lebih lama dikirim sebagai balasan (kutipan).
    latest: i64,
    /// Album (beberapa foto sekaligus) yang sudah dijawab.
    album: Option<String>,
    /// Pesan berisi layar terminal dengan tombolnya.
    screen: Option<i64>,
    /// Keluaran terminal yang dipotong, untuk tombol Kirim lengkap.
    outputs: VecDeque<(String, String)>,
    shot: Option<studio::Shot>,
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

/// Pilihan terakhir di HP diingat, supaya tidak perlu memilih ulang setelah aplikasi atau PC dinyalakan lagi.
fn remember(app: &App) {
    let phone = {
        let s = app.telegram.state();
        json!({ "place": s.place, "chat": s.chat, "terminal": s.terminal, "target": if s.target == Target::Terminal { "terminal" } else { "ai" } })
    };
    let _ = edit_file(app, OWN_FILE, |v| v["phone"] = phone);
}

fn recall(app: &App) {
    let phone = read_json(&app.store.root.join(OWN_FILE), json!({}))["phone"].clone();
    let mut state = app.telegram.state();
    if std::mem::replace(&mut state.loaded, true) || !phone.is_object() {
        return;
    }
    let text = |k: &str| phone[k].as_str().map(String::from);
    state.place = text("place").filter(|p| safe_id(p).is_ok());
    state.chat = text("chat");
    state.terminal = text("terminal");
    state.target = if phone["target"] == "terminal" { Target::Terminal } else { Target::Ai };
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

/// Ada HP yang menunggu izin dari terminal ini: pesannya sedang dikerjakan di sana, atau /notif menyala.
pub fn wants(app: &App, terminal: &str) -> bool {
    let c = config(app);
    let state = app.telegram.state();
    state.running && c.chat_id.is_some() && (c.notify || state.turns.contains_key(terminal))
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
    state.turns.clear();
    state.open.clear();
    state.choices.clear();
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
    recall(app);
    app.telegram.generation.send_modify(|g| *g += 1);
    let generation = app.telegram.generation();
    app.telegram.state().running = true;
    tokio::spawn(poll_loop(app.clone(), generation));
    tokio::spawn(ask_loop(app.clone(), generation, app.cli.subscribe()));
    tokio::spawn(agent::notify_loop(app.clone(), generation));
    let stopped = app.clone();
    tokio::spawn(cliwatch::watch(app.clone(), move || !alive(&stopped, generation)));
}

/// Isi tombol Menu di aplikasi Telegram, hanya untuk chat yang dipasangkan.
async fn set_menu(app: &App, chat: i64) {
    let commands: Vec<Value> = COMMANDS.iter().map(|(c, d)| json!({ "command": c, "description": d })).collect();
    let _ = call(app, "setMyCommands", json!({ "commands": commands, "scope": { "type": "chat", "chat_id": chat } })).await;
}

async fn poll_loop(app: Arc<App>, generation: u64) {
    let rejected = |e: &api::TgError| format!("Token bot ditolak Telegram ({}). Salin ulang token dari BotFather.", e.message);
    let me = tokio::select! {
        r = call(&app, "getMe", json!({})) => r,
        _ = until_stopped(&app, generation) => return,
    };
    match me {
        Ok(me) => {
            let name = me["username"].as_str().map(|u| format!("@{u}")).or_else(|| me["first_name"].as_str().map(String::from));
            app.telegram.state().bot = name;
        }
        Err(e) if e.code == 401 || e.code == 404 => {
            let mut state = app.telegram.state();
            state.last_error = Some(rejected(&e));
            state.running = false;
            return;
        }
        Err(e) => app.telegram.set_error(e.message),
    }
    if let Some(chat) = config(&app).chat_id {
        set_menu(&app, chat).await;
    }
    loop {
        if !alive(&app, generation) {
            return;
        }
        let offset = app.telegram.state().offset;
        let body = json!({ "offset": offset, "timeout": POLL_SECONDS, "allowed_updates": ["message", "callback_query"] });
        let result = tokio::select! {
            r = call_wait(&app, "getUpdates", body, POLL_SECONDS + 15) => r,
            _ = until_stopped(&app, generation) => return,
        };
        match result {
            Ok(updates) => {
                app.telegram.state().last_error = None;
                let mut missed = 0;
                for update in updates.as_array().cloned().unwrap_or_default() {
                    let id = update["update_id"].as_i64().unwrap_or(0);
                    {
                        let mut state = app.telegram.state();
                        state.offset = state.offset.max(id + 1);
                    }
                    if !alive(&app, generation) {
                        return;
                    }
                    if stale(&app, &update) {
                        missed += 1;
                        continue;
                    }
                    handle(&app, &update).await;
                }
                if let (Some(chat), true) = (config(&app).chat_id, missed > 0) {
                    let what = if missed == 1 { "Pesanmu tadi datang".to_string() } else { format!("{missed} pesanmu datang") };
                    let text = format!("{what} saat ProNesia di PC sedang mati, jadi tidak dijalankan. Kirim lagi kalau masih perlu.");
                    let _ = send(&app, chat, Out::text(&text).silent()).await;
                }
            }
            Err(e) => {
                if !alive(&app, generation) {
                    return;
                }
                let wait = if e.code == 401 || e.code == 404 {
                    let mut state = app.telegram.state();
                    state.last_error = Some(rejected(&e));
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

fn from_phone(c: &Config, message: &Value, from: &Value) -> Option<i64> {
    c.chat_id.filter(|paired| message["chat"]["id"].as_i64() == Some(*paired) && from["id"].as_i64() == Some(*paired))
}

/// Pesan dari HP yang dipasangkan, tapi dikirim saat aplikasi ini mati.
fn stale(app: &App, update: &Value) -> bool {
    let message = &update["message"];
    let old = message["date"].as_i64().is_some_and(|date| now_ms() / 1000 - date > STALE_SECONDS);
    old && from_phone(&config(app), message, &message["from"]).is_some()
}

async fn handle(app: &Arc<App>, update: &Value) {
    if update["callback_query"].is_object() {
        handle_button(app, &update["callback_query"]).await;
        return;
    }
    let message = &update["message"];
    let old = message["date"].as_i64().is_some_and(|date| now_ms() / 1000 - date > STALE_SECONDS);
    if message["chat"]["type"] != "private" || old {
        return;
    }
    let c = config(app);
    let text = message["text"].as_str().map(str::trim).unwrap_or("");
    if c.chat_id.is_none() {
        pairing(app, message, text).await;
        return;
    }
    // Hanya chat yang dipasangkan; yang lain tidak dibalas sama sekali.
    let Some(chat) = from_phone(&c, message, &message["from"]) else { return };
    let id = message["message_id"].as_i64().unwrap_or(0);
    app.telegram.state().latest = id;
    let result = if text.is_empty() {
        // Satu album datang sebagai beberapa pesan; dijawab sekali.
        let album = message["media_group_id"].as_str().map(String::from);
        let again = album.is_some() && app.telegram.state().album == album;
        app.telegram.state().album = album;
        if again {
            return;
        }
        Err("Aku baru bisa membaca teks. Tulis pesannya, ya.".to_string())
    } else {
        command(app, chat, id, text).await
    };
    // Teks kosong: sudah dijawab sendiri (misalnya dengan tombol pilihan place).
    if let Err(error) = result {
        if !error.is_empty() {
            say(app, chat, Out::text(&error)).await;
        }
    }
}

/// Kirim pesan; kalau gagal, galatnya dicatat untuk kartu Telegram di Pengaturan.
async fn say(app: &App, chat: i64, out: Out) {
    if let Err(e) = send(app, chat, out).await {
        app.telegram.set_error(e.message);
    }
}

async fn pairing(app: &App, message: &Value, text: &str) {
    let chat = message["chat"]["id"].as_i64().unwrap_or(0);
    let words: Vec<String> = text.split_whitespace().map(|w| w.to_lowercase()).collect();
    let asked = words.first().is_some_and(|w| w.starts_with("/start") || w.starts_with("/pair"));
    // Kodenya saja sudah cukup; "/pair 123456" dan "/start 123456" juga diterima.
    let code = match words.as_slice() {
        [code] => Some(code),
        [_, code] if asked => Some(code),
        _ => None,
    }
    .filter(|c| c.len() == 6 && c.chars().all(|c| c.is_ascii_digit()));
    // Ok(()) = kode cocok; Err(Some(teks)) = balas; Err(None) = diam saja.
    let outcome: Result<(), Option<&str>> = {
        let mut state = app.telegram.state();
        let valid = state.pairing.as_ref().is_some_and(|p| p.expires > Instant::now());
        match (code, state.pairing.as_mut().filter(|_| valid)) {
            (_, None) => Err(asked.then_some(
                "Bot ini belum dipasangkan. Di PC buka ProNesia CLI 2 > Pengaturan > Telegram, tekan Buat kode pasangan, lalu kirim kodenya ke sini.",
            )),
            (None, Some(_)) => Err(asked.then_some("Kirim 6 angka kode yang tampil di PC.")),
            (Some(code), Some(pairing)) => {
                if token_eq(code, &pairing.code) {
                    state.pairing = None;
                    Ok(())
                } else {
                    pairing.tries += 1;
                    if pairing.tries >= PAIR_MAX_TRIES {
                        state.pairing = None;
                        Err(Some("Kode salah terlalu sering. Buat kode baru di PC."))
                    } else {
                        Err(Some("Kodenya salah. Coba lihat lagi di PC."))
                    }
                }
            }
        }
    };
    match outcome {
        Err(Some(reply)) => say(app, chat, Out::text(reply)).await,
        Err(None) => {}
        Ok(()) => {
            let from = &message["from"];
            let user = from["username"].as_str().map(|u| format!("@{u}")).or_else(|| from["first_name"].as_str().map(String::from)).unwrap_or_default();
            let saved = edit_file(app, SHARED_FILE, |v| {
                v["chatId"] = json!(chat);
                v["userName"] = json!(user);
            });
            if let Err(e) = saved {
                return say(app, chat, Out::text(&format!("Gagal menyimpan pasangan: {}", e.message))).await;
            }
            set_menu(app, chat).await;
            let mut out = menu(app);
            out.html = format!("HP ini sudah terpasang.\n\n{}", out.html);
            say(app, chat, out).await;
            app.hub.wake();
        }
    }
}

/// Jalankan satu pesan. Err(teks) dikirim balik ke HP.
async fn command(app: &Arc<App>, chat: i64, id: i64, text: &str) -> Result<(), String> {
    let (first, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    let name = first.to_lowercase();
    let name = name.split('@').next().unwrap_or("").to_string();
    let arg = rest.trim();
    let args: Vec<String> = arg.split_whitespace().map(String::from).collect();
    let terminal = app.telegram.state().target == Target::Terminal;
    let cli = terminal && term::connected(app).is_some_and(|t| term::in_program(app, &t));
    match name.as_str() {
        "/menu" | "/start" | "/status" | "/pair" => say(app, chat, menu(app)).await,
        "/help" | "/bantuan" => say(app, chat, Out::text(if arg.is_empty() { HELP } else { HELP_ALL })).await,
        "/place" | "/places" => return place_command(app, chat, arg).await,
        "/baru" if terminal => return term::fresh(app, chat).await,
        "/baru" => {
            app.telegram.state().chat = None;
            remember(app);
            say(app, chat, Out::text("Percakapan baru dengan AI ProNesia. Silakan tulis.")).await
        }
        "/stop" | "/batal" => return stop_command(app, chat).await,
        "/terminal" => return term::attach(app, chat, arg).await,
        "/terminalbaru" => return term::open(app, chat, None, arg).await,
        "/layar" => return term::show_screen(app, chat, None).await,
        "/tutup" => return term::close(app, chat, None, false).await,
        "/ai" => {
            use_ai(app);
            say(app, chat, Out::text("Pesanmu sekarang dijawab AI ProNesia.")).await
        }
        "/foto" | "/screenshot" | "/ss" => studio::shot_command(app, chat, &args),
        "/output" | "/log" => return studio::output_command(app, chat, arg).await,
        "/play" => studio::play_command(app, chat, arg)?,
        "/tes" | "/test" => studio::test_command(app, chat, arg)?,
        "/perubahan" => return studio::changes_command(app, chat).await,
        "/docs" => return studio::docs_command(app, chat).await,
        "/doc" => return studio::doc_command(app, chat, arg).await,
        "/notif" => return notify_command(app, chat, arg).await,
        // Di CLI AI, /model dan /mode adalah perintah CLI itu sendiri.
        "/mode" if !cli => return agent::mode_command(app, chat, arg).await,
        "/model" if !cli => return agent::model_command(app, chat, &args).await,
        "/izin" if !cli => return agent::permission_command(app, chat, &args).await,
        _ if name.starts_with('/') && !terminal => return Err("Perintah itu tidak ada. Daftarnya di /bantuan.".into()),
        _ => return route(app, chat, id, text).await,
    }
    Ok(())
}

/// Pesan biasa: jawaban untuk izin yang sedang ditunggu, atau diteruskan ke tujuan yang dipilih.
async fn route(app: &Arc<App>, chat: i64, id: i64, text: &str) -> Result<(), String> {
    let (target, terminal) = {
        let state = app.telegram.state();
        (state.target, state.terminal.clone())
    };
    let waiting = {
        let state = app.telegram.state();
        let mine = |o: &&Open| if target == Target::Terminal { o.terminal.is_some() && o.terminal == terminal } else { o.terminal.is_none() };
        state.open.values().filter(mine).max_by_key(|o| o.message).cloned()
    };
    if let Some(open) = waiting {
        return match read_answer(&open.ask, text) {
            Some(answer) => {
                resolve(app, chat, &open.ask.id, answer).await;
                Ok(())
            }
            None => {
                say(app, chat, Out::text(&format!("{} masih menunggu izin ini. Jawab ya atau tidak dulu, ya.", open.who)).reply(Some(open.message))).await;
                Ok(())
            }
        };
    }
    match target {
        Target::Ai => agent::ask(app, chat, id, text).await,
        Target::Terminal => term::submit(app, chat, id, text).await,
    }
}

fn use_ai(app: &App) {
    app.telegram.state().target = Target::Ai;
    remember(app);
}

async fn stop_command(app: &Arc<App>, chat: i64) -> Result<(), String> {
    if app.telegram.state().target == Target::Terminal && term::connected(app).is_some() {
        return term::stop(app, chat).await;
    }
    stop_ai(app)
}

/// Hentikan jawaban AI ProNesia. Kabar "Dihentikan." datang dari jawabannya sendiri, jadi tidak dua kali.
fn stop_ai(app: &App) -> Result<(), String> {
    let active = app.telegram.state().active.clone();
    match active.and_then(|id| app.ai.run(&id).ok()).filter(|r| *r.status.lock().unwrap() == "running") {
        Some(run) => app.ai.stop(&run.id).map_err(|e| e.message),
        None => Err("Tidak ada yang sedang berjalan.".into()),
    }
}

/// Kirim pesan yang tadi ditahan karena tujuannya belum jelas, atau karena terminal sedang menunggu pilihan.
/// (Dikembalikan sebagai kotak: pengirimannya bisa kembali ke sini.)
fn run_held(app: &Arc<App>, chat: i64) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
    let app = app.clone();
    Box::pin(async move {
        let held = std::mem::take(&mut app.telegram.state().held);
        for (id, text) in held {
            if let Err(error) = route(&app, chat, id, &text).await {
                if !error.is_empty() {
                    say(&app, chat, Out::text(&error)).await;
                }
            }
        }
    })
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

fn place_name(app: &App, project: &str) -> String {
    places(app).into_iter().find(|r| r.0 == project).map(|r| r.1).unwrap_or_else(|| project.to_string())
}

/// Place yang dipakai: yang dipilih, atau satu-satunya yang masuk akal (satu Studio terhubung, atau satu terminal
/// terbuka). None kalau harus memilih.
fn current_place(app: &App) -> Option<(String, String)> {
    let chosen = app.telegram.state().place.clone();
    if let Some(project) = chosen {
        let name = place_name(app, &project);
        return Some((project, name));
    }
    let rows = places(app);
    let connected: Vec<&(String, String, bool)> = rows.iter().filter(|r| r.2).collect();
    let only = match (connected.as_slice(), rows.as_slice()) {
        ([one], _) => Some((one.0.clone(), one.1.clone())),
        ([], [one]) => Some((one.0.clone(), one.1.clone())),
        _ => None,
    };
    if let Some((project, _)) = &only {
        set_place(app, project);
    }
    only
}

fn set_place(app: &App, project: &str) {
    {
        let mut state = app.telegram.state();
        if state.place.as_deref() != Some(project) {
            state.place = Some(project.to_string());
            state.chat = None;
        }
    }
    remember(app);
}

/// Pilihan place sebagai tombol; yang Studio-nya terhubung di atas.
fn place_picker(app: &App, title: &str) -> Out {
    let rows = places(app);
    if rows.is_empty() {
        return Out::text("Belum ada place. Buka place-nya di Roblox Studio dengan plugin ProNesia Connector dulu.");
    }
    let buttons = rows
        .iter()
        .take(12)
        .map(|(project, name, on)| vec![button(format!("{}{}", clip(name, 40), if *on { " · terhubung" } else { "" }), format!("pl:{}", key(project)))]);
    Out::text(title).buttons(buttons.collect())
}

/// Place harus dipilih dulu: pertanyaannya dikirim sebagai tombol.
async fn need_place(app: &App, chat: i64) -> Result<(String, String), String> {
    if let Some(place) = current_place(app) {
        return Ok(place);
    }
    Err(match places(app).len() {
        0 => "Belum ada place. Buka place-nya di Roblox Studio dengan plugin ProNesia Connector dulu.".into(),
        _ => {
            say(app, chat, place_picker(app, "Untuk place yang mana?")).await;
            String::new()
        }
    })
}

async fn place_command(app: &Arc<App>, chat: i64, wanted: &str) -> Result<(), String> {
    let wanted = wanted.to_lowercase();
    if wanted.is_empty() {
        say(app, chat, place_picker(app, "Mau pakai place yang mana?")).await;
        return Ok(());
    }
    let rows = places(app);
    let exact = rows.iter().find(|r| r.1.to_lowercase() == wanted || r.0.to_lowercase() == wanted);
    let partial = || rows.iter().find(|r| r.2 && r.1.to_lowercase().contains(&wanted)).or_else(|| rows.iter().find(|r| r.1.to_lowercase().contains(&wanted)));
    let Some((project, _, _)) = exact.or_else(partial).cloned() else {
        say(app, chat, place_picker(app, &format!("Tidak ada place bernama \"{wanted}\". Yang ada:"))).await;
        return Ok(());
    };
    switch_place(app, &project);
    say(app, chat, menu(app)).await;
    Ok(())
}

/// Pindah place: kalau terminal yang dipakai ada di place lain, pesan berikutnya kembali ke AI ProNesia.
fn switch_place(app: &App, project: &str) {
    set_place(app, project);
    if term::connected(app).is_some_and(|t| t.project != project) {
        let mut state = app.telegram.state();
        state.terminal = None;
        state.target = Target::Ai;
    }
    remember(app);
}

// ---------- menu ----------

/// Satu pesan berisi keadaan sekarang dan tombol untuk mengubahnya. Diedit di tempat saat tombolnya ditekan.
fn menu(app: &App) -> Out {
    let place = current_place(app);
    let on = place.as_ref().is_some_and(|(p, _)| app.hub.is_connected(p));
    let first = match &place {
        Some((_, name)) => format!("Place: <b>{}</b>{}", format::escape(name), if on { "" } else { " (Studio belum terhubung)" }),
        None => "Place: belum dipilih".into(),
    };
    let target = app.telegram.state().target;
    let terminal = term::connected(app).filter(|_| target == Target::Terminal);
    let second = match &terminal {
        Some(t) => format!("Pesanmu masuk ke: <b>{}</b>", format::escape(&term::describe(app, t))),
        None if target == Target::Terminal => "Terminal yang tadi sudah ditutup.".into(),
        None => format!("Pesanmu dijawab: <b>AI ProNesia</b> ({})", format::escape(&agent::model_name(app))),
    };
    let mark = |on: bool, text: &str| if on { format!("✓ {text}") } else { text.to_string() };
    let pending = place.as_ref().map(|(p, _)| studio::pending(app, p).len()).unwrap_or(0);
    let changes = if pending > 0 { format!("Perubahan ({pending})") } else { "Perubahan".into() };
    let mut rows: Buttons = vec![
        vec![button(mark(terminal.is_none() && target == Target::Ai, "AI ProNesia"), "m:ai"), button(mark(terminal.is_some(), "Terminal"), "m:term")],
        vec![button("Foto Studio", "m:foto"), button(changes, "m:ch")],
        vec![button("Ganti place", "m:place"), button("Bantuan", "m:help")],
    ];
    if terminal.is_some() {
        rows[1].insert(0, button("Lihat layar", "m:layar"));
    }
    Out::html(format!("{first}\n{second}")).buttons(rows)
}

async fn notify_command(app: &App, chat: i64, arg: &str) -> Result<(), String> {
    let on = match arg.to_lowercase().as_str() {
        "" => {
            let text = if config(app).notify {
                "Izin yang diminta AI di PC juga dikirim ke sini. Matikan dengan /notif off."
            } else {
                "Izin yang diminta AI di PC hanya tampil di PC. Kirim /notif on supaya bisa dijawab dari sini."
            };
            say(app, chat, Out::text(text)).await;
            return Ok(());
        }
        "on" | "nyala" | "ya" => true,
        "off" | "mati" | "tidak" => false,
        _ => return Err("Tulis /notif on atau /notif off.".into()),
    };
    set_notify(app, on).map_err(|e| e.message)?;
    let text = if on { "Izin yang diminta AI di PC sekarang juga dikirim ke sini." } else { "Izin dari pekerjaan di PC tidak lagi dikirim ke sini." };
    say(app, chat, Out::text(text)).await;
    Ok(())
}

// ---------- izin dan pertanyaan ----------

fn ask_out(who: &str, ask: &cliwatch::Ask) -> Out {
    let detail = if ask.detail.is_empty() {
        String::new()
    } else if !ask.prose {
        format!("\n<pre>{}</pre>", format::escape(&clip(&ask.detail, 2500)))
    } else {
        format!("\n\n{}", format::to_html(&clip(&ask.detail, 3000), 3500).join("\n"))
    };
    if !ask.options.is_empty() {
        let rows = ask.options.iter().take(10).enumerate().map(|(i, o)| vec![button(clip(o, 40), format!("q:{}:{i}", ask.id))]).collect();
        return Out::html(format!(
            "{} bertanya: <b>{}</b>{detail}\n\nTekan pilihan, atau tulis jawabanmu sendiri.",
            format::escape(who),
            format::escape(&ask.title)
        ))
        .buttons(rows);
    }
    let mut row = vec![button("Izinkan", format!("a:{}:y", ask.id))];
    if ask.always {
        row.push(button("Selalu", format!("a:{}:s", ask.id)));
    }
    row.push(button("Tolak", format!("a:{}:n", ask.id)));
    Out::html(format!("Izinkan {} {}?{detail}", format::escape(who), format::escape(&ask.title))).buttons(vec![row])
}

/// Kirim izin atau pertanyaan ke HP (berbunyi: memang menunggu jawaban pengguna).
async fn show_ask(app: &App, chat: i64, who: &str, terminal: Option<String>, ask: cliwatch::Ask) {
    match send(app, chat, ask_out(who, &ask)).await {
        Ok(message) => {
            app.telegram.state().open.insert(ask.id.clone(), Open { message, terminal, ask, who: who.to_string() });
        }
        Err(e) => app.telegram.set_error(e.message),
    }
}

/// Izin yang sudah terjawab diringkas jadi satu baris, tanpa tombol.
async fn settle_ask(app: &App, chat: i64, id: &str, outcome: &str) {
    let Some(open) = app.telegram.state().open.remove(id) else { return };
    let what = clip(if open.ask.options.is_empty() { open.ask.detail.lines().next().unwrap_or("") } else { &open.ask.title }, 120);
    let what = if what.trim().is_empty() { open.ask.title.clone() } else { what };
    let _ = edit_or_send(app, chat, Some(open.message), Out::text(&format!("{outcome}: {what}")).silent()).await;
}

/// /stop: izin dan pertanyaan dari terminal ini ikut batal.
async fn cancel_asks(app: &App, chat: i64, terminal: &str) {
    let mine: Vec<String> = app.telegram.state().open.iter().filter(|(_, o)| o.terminal.as_deref() == Some(terminal)).map(|(id, _)| id.clone()).collect();
    for id in mine {
        settle_ask(app, chat, &id, "Dibatalkan").await;
    }
}

enum Word {
    Yes,
    Always,
    No,
}

/// "ya", "tidak", atau "selalu" seperti orang mengetik di chat.
fn yes_or_no(text: &str) -> Option<Word> {
    match text.trim().trim_end_matches(['.', '!']).to_lowercase().as_str() {
        "ya" | "y" | "iya" | "yes" | "ok" | "oke" | "boleh" | "izinkan" | "lanjut" | "gas" => Some(Word::Yes),
        "selalu" => Some(Word::Always),
        "tidak" | "tdk" | "gak" | "ga" | "nggak" | "enggak" | "no" | "n" | "jangan" | "tolak" | "batal" => Some(Word::No),
        _ => None,
    }
}

/// Jawaban tertulis untuk izin atau pertanyaan yang sedang ditunggu.
fn read_answer(ask: &cliwatch::Ask, text: &str) -> Option<cliwatch::Answer> {
    use cliwatch::Answer;
    let word = text.trim().trim_end_matches(['.', '!']).to_lowercase();
    if !ask.options.is_empty() {
        let picked = word.parse::<usize>().ok().and_then(|n| ask.options.get(n.wrapping_sub(1)));
        let named = ask.options.iter().find(|o| o.to_lowercase() == word);
        return Some(Answer::Text(picked.or(named).cloned().unwrap_or_else(|| text.trim().to_string())));
    }
    match yes_or_no(text) {
        _ if word == "1" => Some(Answer::Once),
        Some(Word::Yes) => Some(Answer::Once),
        Some(Word::Always) if ask.always => Some(Answer::Always),
        Some(Word::No) => Some(Answer::Deny),
        _ => None,
    }
}

/// Teruskan jawaban pengguna. Mengembalikan kalimat pendek untuk tombol yang ditekan.
async fn resolve(app: &App, chat: i64, id: &str, answer: cliwatch::Answer) -> String {
    use cliwatch::{Answer, Answered};
    let Some(open) = app.telegram.state().open.get(id).cloned() else { return "Ini sudah tidak menunggu jawaban.".into() };
    let outcome = match &answer {
        Answer::Once => "✓ Diizinkan".to_string(),
        Answer::Always => "✓ Selalu diizinkan".into(),
        Answer::Deny => "✗ Ditolak".into(),
        Answer::Text(text) => format!("✓ {}", clip(text, 200)),
    };
    let done = if open.terminal.is_none() {
        let decision = match answer {
            Answer::Once => "once",
            Answer::Always => "chat",
            _ => "deny",
        };
        if app.ai.answer_approval(id, decision).is_ok() {
            Answered::Done
        } else {
            Answered::Gone
        }
    } else {
        cliwatch::answer(app, id, answer).await
    };
    match done {
        Answered::Done => {
            settle_ask(app, chat, id, &outcome).await;
            outcome
        }
        Answered::Next(ask) => {
            settle_ask(app, chat, id, &outcome).await;
            show_ask(app, chat, &open.who, open.terminal, ask).await;
            outcome
        }
        Answered::Gone => {
            settle_ask(app, chat, id, "Sudah tidak ditunggu").await;
            "Ini sudah tidak menunggu jawaban.".into()
        }
    }
}

/// Izin dan pertanyaan dari CLI AI di terminal: untuk pesan dari HP, dan untuk pekerjaan di PC kalau /notif menyala
/// (disaring di `wants`).
async fn ask_loop(app: Arc<App>, generation: u64, mut events: tokio::sync::broadcast::Receiver<cliwatch::Event>) {
    use tokio::sync::broadcast::error::RecvError;
    loop {
        let event = tokio::select! {
            event = events.recv() => event,
            _ = until_stopped(&app, generation) => return,
        };
        let event = match event {
            Ok(event) => event,
            Err(RecvError::Lagged(_)) => continue,
            Err(RecvError::Closed) => return,
        };
        let Some(chat) = config(&app).chat_id else { continue };
        match event.kind {
            cliwatch::Kind::Ask(ask) => {
                let mine = app.telegram.state().turns.contains_key(&event.terminal);
                let place = app.terminals.get(&event.terminal).map(|t| place_name(&app, &t.project)).unwrap_or_default();
                let who = if mine { cliwatch::label(&event.cli).to_string() } else { format!("{} di PC ({place})", cliwatch::label(&event.cli)) };
                show_ask(&app, chat, &who, Some(event.terminal), ask).await;
            }
            cliwatch::Kind::AskClosed(id) => settle_ask(&app, chat, &id, "Sudah dijawab di PC").await,
            _ => {}
        }
    }
}

// ---------- tombol ----------

async fn handle_button(app: &Arc<App>, query: &Value) {
    let id = query["id"].as_str().unwrap_or("").to_string();
    let toast = |text: String| {
        let (app, id) = (app.clone(), id.clone());
        async move {
            let mut body = json!({ "callback_query_id": id });
            if !text.is_empty() {
                body["text"] = json!(clip(&text, 190));
            }
            let _ = call(&app, "answerCallbackQuery", body).await;
        }
    };
    let Some(chat) = from_phone(&config(app), &query["message"], &query["from"]) else { return toast(String::new()).await };
    let message = query["message"]["message_id"].as_i64();
    let data = query["data"].as_str().unwrap_or("").to_string();
    let parts: Vec<&str> = data.splitn(3, ':').collect();
    // Isi pesan yang tombolnya ditekan diganti di tempat, jadi menekan tombol tidak menambah pesan.
    let show = |out: Out| async move {
        let _ = edit_or_send(app, chat, message, out).await;
    };
    let result: Result<String, String> = match parts.as_slice() {
        ["m", "ai"] => {
            use_ai(app);
            show(menu(app)).await;
            run_held(app, chat).await;
            Ok(String::new())
        }
        ["m", "menu"] => {
            show(menu(app)).await;
            Ok(String::new())
        }
        ["m", "term"] => term::attach_from_menu(app, chat, message).await.map(|_| String::new()),
        ["m", "new"] => term::open(app, chat, message, "").await.map(|_| String::new()),
        ["m", "place"] => {
            show(place_picker(app, "Mau pakai place yang mana?")).await;
            Ok(String::new())
        }
        ["m", "help"] => {
            show(Out::text(HELP).buttons(vec![vec![button("Kembali", "m:menu")]])).await;
            Ok(String::new())
        }
        ["m", "foto"] => {
            studio::shot_command(app, chat, &[]);
            Ok("Mengambil gambar…".into())
        }
        ["m", "ch"] => studio::changes_command(app, chat).await.map(|_| String::new()),
        ["m", "layar"] => term::show_screen(app, chat, None).await.map(|_| String::new()),
        ["pl", wanted] => match places(app).into_iter().find(|r| key(&r.0) == *wanted) {
            Some((project, _, _)) => {
                switch_place(app, &project);
                show(menu(app)).await;
                run_held(app, chat).await;
                Ok(String::new())
            }
            None => Err("Place itu sudah tidak ada.".into()),
        },
        ["t", terminal] => term::choose(app, chat, message, terminal).await.map(|_| String::new()),
        ["x", terminal] => term::close(app, chat, Some((terminal, message)), true).await.map(|_| String::new()),
        ["k", name] => term::press(app, chat, message, name).await.map(|_| String::new()),
        ["c", choice, index] => term::choice_button(app, chat, message, choice, index).await,
        ["o", output] => term::full_output(app, chat, output).await.map(|_| String::new()),
        ["a", ask, decision] => {
            let answer = match *decision {
                "y" => cliwatch::Answer::Once,
                "s" => cliwatch::Answer::Always,
                _ => cliwatch::Answer::Deny,
            };
            Ok(resolve(app, chat, ask, answer).await)
        }
        ["q", ask, index] => {
            let option = app.telegram.state().open.get(*ask).and_then(|o| o.ask.options.get(index.parse::<usize>().ok()?).cloned());
            match option {
                Some(option) => Ok(resolve(app, chat, ask, cliwatch::Answer::Text(option)).await),
                None => Err("Pertanyaan ini sudah tidak menunggu jawaban.".into()),
            }
        }
        ["s", "ai"] => stop_ai(app).map(|_| "Menghentikan…".to_string()),
        ["s", "term"] => term::stop(app, chat).await.map(|_| "Menghentikan…".to_string()),
        ["f", action] => studio::shot_button(app, chat, message, action),
        ["ch", change, action] => studio::change_button(app, chat, message, change, action).await,
        ["d", doc] => studio::doc_button(app, chat, doc).await.map(|_| String::new()),
        ["md", mode] => match agent::set_mode(app, mode) {
            Ok(()) => {
                show(agent::mode_out(app)).await;
                Ok(String::new())
            }
            Err(e) => Err(e),
        },
        _ => Err("Tombol ini sudah tidak berlaku.".into()),
    };
    toast(match result {
        Ok(text) | Err(text) => text,
    })
    .await;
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
    if old != token {
        forget_phone(app)?;
    }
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

/// Kode 6 angka, berlaku 10 menit dan 5 kali salah. Cukup kirim kodenya ke bot dari HP.
pub fn pair(app: &App) -> R<Value> {
    let c = config(app);
    check(!c.token.is_empty(), "Isi token bot dulu.")?;
    check(c.enabled, "Nyalakan bot dulu.")?;
    let number = u32::from_str_radix(&random_hex(4), 16).unwrap_or(0) % 1_000_000;
    let code = format!("{number:06}");
    app.telegram.state().pairing = Some(Pairing { code: code.clone(), expires: Instant::now() + PAIR_TTL, tries: 0 });
    Ok(json!({ "code": code, "expiresIn": PAIR_TTL.as_secs() }))
}

pub fn unpair(app: &Arc<App>) -> R<Value> {
    // Menu perintah di HP yang dilepas ikut dihapus.
    if let (Some(chat), Ok(runtime)) = (config(app).chat_id, tokio::runtime::Handle::try_current()) {
        let app = app.clone();
        runtime.spawn(async move { call(&app, "deleteMyCommands", json!({ "scope": { "type": "chat", "chat_id": chat } })).await });
    }
    edit_file(app, SHARED_FILE, |v| {
        v["chatId"] = Value::Null;
        v["userName"] = json!("");
    })?;
    forget_phone(app)?;
    app.telegram.state().pairing = None;
    Ok(status(app))
}

/// Lupakan pilihan HP yang lama: place, percakapan dan terminalnya.
fn forget_phone(app: &App) -> R<()> {
    {
        let mut state = app.telegram.state();
        let (running, offset, last_error, bot, pairing) = (state.running, state.offset, state.last_error.take(), state.bot.take(), state.pairing.take());
        *state = BotState { running, offset, last_error, bot, pairing, ..Default::default() };
    }
    edit_file(app, OWN_FILE, |v| {
        if let Some(map) = v.as_object_mut() {
            map.remove("phone");
        }
    })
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
  pronesia2 telegram pair       buat kode 6 angka, lalu kirim kodenya ke bot dari HP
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
            "Kirim angka ini ke bot dari HP dalam 10 menit:\n\n  {}\n\nKode hanya berlaku sekali. Jangan bagikan ke orang lain.",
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
    fn tokens_are_checked() {
        assert!(valid_token("123456789:AAEhBOweik6ad9r_QXMENQjcrGbqCr4K-ab"));
        assert!(!valid_token("123:abc"));
        assert!(!valid_token("abc:AAEhBOweik6ad9r_QXMENQjcrGbqCr4K-ab"));
    }

    #[test]
    fn diffs_are_short() {
        assert_eq!(short_diff("a\nb\nc", "a\nB\nc", 500), "@@ baris 2\n- b\n+ B");
        assert_eq!(short_diff("x", "x", 100), "(isi sama)");
    }

    #[test]
    fn written_answers_are_understood() {
        use cliwatch::{Answer, Ask};
        let permission = Ask { id: "1".into(), title: "menjalankan perintah".into(), detail: "npm test".into(), options: vec![], always: false, prose: false };
        assert_eq!(read_answer(&permission, "Ya."), Some(Answer::Once));
        assert_eq!(read_answer(&permission, "gak"), Some(Answer::Deny));
        assert_eq!(read_answer(&permission, "selalu"), None, "pilihan yang tidak ditawarkan tidak dianggap jawaban");
        assert_eq!(read_answer(&permission, "ya tapi ganti warnanya"), None, "kalimat lain bukan izin");
        let question = Ask { options: vec!["Merah".into(), "Biru".into()], ..permission };
        assert_eq!(read_answer(&question, "2"), Some(Answer::Text("Biru".into())));
        assert_eq!(read_answer(&question, "merah"), Some(Answer::Text("Merah".into())));
        assert_eq!(read_answer(&question, "hijau saja"), Some(Answer::Text("hijau saja".into())));
    }

    #[test]
    fn button_data_fits_telegram() {
        let ask = cliwatch::Ask {
            id: format!("{}{}", u64::MAX, random_hex(4)),
            title: "t".into(),
            detail: "d".into(),
            options: vec!["a".into(); 12],
            always: true,
            prose: false,
        };
        for out in [ask_out("X", &ask), ask_out("X", &cliwatch::Ask { options: vec![], ..ask.clone() })] {
            assert!(out.buttons.iter().flatten().all(|(text, data)| data.len() <= 64 && !text.is_empty()));
        }
        assert_eq!(key("place_panjang").len(), 12);
    }
}
