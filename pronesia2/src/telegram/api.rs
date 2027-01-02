//! Panggilan ke Bot API Telegram: kirim, edit, hapus, dan satu pesan status yang diperbarui di tempat.
//! Semua teks dikirim sebagai HTML; kalau Telegram menolak HTML-nya, teks yang sama dikirim polos. Batas kecepatan
//! (429) dan sambungan yang putus dicoba lagi, supaya jawaban yang sudah selesai tidak hilang di jalan.
use super::{config, format};
use crate::app::App;
use crate::util::*;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

#[derive(Debug)]
pub struct TgError {
    pub code: i64,
    pub message: String,
    pub retry_after: u64,
    /// Permintaannya pasti belum sampai ke Telegram, jadi aman dikirim ulang.
    unsent: bool,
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
        unsent: true,
    })
}

fn request(app: &App, method: &str) -> Result<(reqwest::RequestBuilder, String), TgError> {
    let token = config(app).token;
    if token.is_empty() {
        return Err(TgError { code: 0, message: "Token bot belum diisi.".into(), retry_after: 0, unsent: false });
    }
    let url = format!("{}/bot{}/{}", app.telegram.api_base.lock().unwrap(), token, method);
    Ok((app.telegram.http.post(url), token))
}

fn offline(error: reqwest::Error, token: &str) -> TgError {
    TgError { code: 0, message: clean(&format!("Tidak bisa menghubungi Telegram: {error}"), token), retry_after: 0, unsent: error.is_connect() }
}

pub async fn call_wait(app: &App, method: &str, body: Value, seconds: u64) -> Result<Value, TgError> {
    let (builder, token) = request(app, method)?;
    let response = builder.timeout(Duration::from_secs(seconds)).json(&body).send().await.map_err(|e| offline(e, &token))?;
    parse(response, &token).await
}

pub async fn call(app: &App, method: &str, body: Value) -> Result<Value, TgError> {
    call_wait(app, method, body, 30).await
}

/// Seperti `call`, tapi dicoba lagi saat Telegram meminta pelan-pelan (429), sedang bermasalah (5xx), atau
/// sambungannya belum terbentuk. Batas waktu habis tidak diulang: pesannya bisa saja sudah sampai.
async fn call_sure(app: &App, method: &str, body: &Value) -> Result<Value, TgError> {
    let mut wait = 1;
    let started = Instant::now();
    loop {
        let error = match call(app, method, body.clone()).await {
            Ok(value) => return Ok(value),
            Err(error) => error,
        };
        let pause = match error.code {
            429 => error.retry_after.max(1),
            code if code >= 500 || (code == 0 && error.unsent) => wait,
            _ => return Err(error),
        };
        if started.elapsed() + Duration::from_secs(pause) > Duration::from_secs(120) {
            return Err(error);
        }
        tokio::time::sleep(Duration::from_secs(pause)).await;
        wait = (wait * 2).min(20);
    }
}

pub struct File<'a> {
    pub name: &'a str,
    pub mime: &'a str,
    pub bytes: &'a [u8],
}

/// Kirim file (foto Studio, jawaban panjang) sebagai multipart/form-data.
pub async fn call_file(app: &App, method: &str, fields: &[(&str, String)], field: &str, file: &File<'_>) -> Result<Value, TgError> {
    let (builder, token) = request(app, method)?;
    let boundary = format!("pn2-{}", random_hex(12));
    let mut body: Vec<u8> = Vec::with_capacity(file.bytes.len() + 1024);
    for (name, value) in fields {
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
    }
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{}\"\r\nContent-Type: {}\r\n\r\n", file.name, file.mime)
            .as_bytes(),
    );
    body.extend_from_slice(file.bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let response = builder
        .timeout(Duration::from_secs(60))
        .header(reqwest::header::CONTENT_TYPE, format!("multipart/form-data; boundary={boundary}"))
        .body(body)
        .send()
        .await
        .map_err(|e| offline(e, &token))?;
    parse(response, &token).await
}

/// Baris tombol: (tulisan, data).
pub type Buttons = Vec<Vec<(String, String)>>;

pub fn button(text: impl Into<String>, data: impl Into<String>) -> (String, String) {
    (text.into(), data.into())
}

pub fn markup(buttons: &Buttons) -> Value {
    let rows: Vec<Vec<Value>> = buttons.iter().map(|r| r.iter().map(|(text, data)| json!({ "text": text, "callback_data": data })).collect()).collect();
    json!({ "inline_keyboard": rows })
}

/// Satu pesan keluar. Bawaannya berbunyi; yang hanya kabar sampingan memakai `silent`.
#[derive(Clone, Default)]
pub struct Out {
    pub html: String,
    pub silent: bool,
    pub reply_to: Option<i64>,
    pub buttons: Buttons,
}

impl Out {
    pub fn html(html: impl Into<String>) -> Self {
        Self { html: html.into(), ..Default::default() }
    }
    pub fn text(text: &str) -> Self {
        Self::html(format::escape(text))
    }
    pub fn silent(mut self) -> Self {
        self.silent = true;
        self
    }
    pub fn reply(mut self, message: Option<i64>) -> Self {
        self.reply_to = message;
        self
    }
    pub fn buttons(mut self, buttons: Buttons) -> Self {
        self.buttons = buttons;
        self
    }
    fn body(&self, chat: i64) -> Value {
        json!({ "chat_id": chat, "text": self.html, "parse_mode": "HTML", "link_preview_options": { "is_disabled": true }, "reply_markup": markup(&self.buttons) })
    }
}

fn plain(body: &Value) -> Value {
    let mut body = body.clone();
    body["text"] = json!(clip(&format::strip_tags(body["text"].as_str().unwrap_or("")), 4000));
    if let Some(map) = body.as_object_mut() {
        map.remove("parse_mode");
    }
    body
}

fn bad_html(error: &TgError) -> bool {
    error.code == 400 && error.message.contains("parse entities")
}

/// Kirim satu pesan. Mengembalikan message_id.
pub async fn send(app: &App, chat: i64, out: Out) -> Result<i64, TgError> {
    let mut body = out.body(chat);
    body["disable_notification"] = json!(out.silent);
    if let Some(message) = out.reply_to {
        body["reply_parameters"] = json!({ "message_id": message, "allow_sending_without_reply": true });
    }
    if out.buttons.is_empty() {
        body.as_object_mut().unwrap().remove("reply_markup");
    }
    let sent = match call_sure(app, "sendMessage", &body).await {
        Err(e) if bad_html(&e) => call_sure(app, "sendMessage", &plain(&body)).await,
        other => other,
    }?;
    Ok(sent["message_id"].as_i64().unwrap_or(0))
}

/// Ganti isi pesan di tempat (tidak berbunyi). Ok(false) kalau pesannya sudah tidak ada atau tidak bisa diedit lagi.
pub async fn edit(app: &App, chat: i64, message: i64, out: Out) -> Result<bool, TgError> {
    let mut body = out.body(chat);
    body["message_id"] = json!(message);
    let done = match call(app, "editMessageText", body.clone()).await {
        Err(e) if bad_html(&e) => call(app, "editMessageText", plain(&body)).await,
        other => other,
    };
    match done {
        Ok(_) => Ok(true),
        Err(e) if e.message.contains("not modified") => Ok(true),
        Err(e) if e.code == 400 => Ok(false),
        Err(e) => Err(e),
    }
}

/// Edit yang harus sampai (hasil sebuah tombol): tunggu kalau Telegram sedang membatasi, kirim baru kalau pesannya hilang.
pub async fn edit_or_send(app: &App, chat: i64, message: Option<i64>, out: Out) -> Result<i64, TgError> {
    if let Some(message) = message {
        for _ in 0..3 {
            match edit(app, chat, message, out.clone()).await {
                Ok(true) => return Ok(message),
                Ok(false) => break,
                Err(e) if e.code == 429 => tokio::time::sleep(Duration::from_secs(e.retry_after.clamp(1, 30))).await,
                Err(e) => return Err(e),
            }
        }
    }
    send(app, chat, out).await
}

pub async fn delete(app: &App, chat: i64, message: i64) -> bool {
    call_sure(app, "deleteMessage", &json!({ "chat_id": chat, "message_id": message })).await.is_ok()
}

pub async fn typing(app: &App, chat: i64) {
    let _ = call(app, "sendChatAction", json!({ "chat_id": chat, "action": "typing" })).await;
}

pub async fn photo(app: &App, chat: i64, bytes: &[u8], mime: &str, caption: &Out) -> Result<i64, TgError> {
    let mut fields = vec![
        ("chat_id", chat.to_string()),
        ("caption", caption.html.clone()),
        ("parse_mode", "HTML".to_string()),
        ("disable_notification", caption.silent.to_string()),
        ("reply_markup", markup(&caption.buttons).to_string()),
    ];
    if let Some(message) = caption.reply_to {
        fields.push(("reply_parameters", json!({ "message_id": message, "allow_sending_without_reply": true }).to_string()));
    }
    let name = if mime == "image/jpeg" { "studio.jpg" } else { "studio.png" };
    let sent = call_file(app, "sendPhoto", &fields, "photo", &File { name, mime, bytes }).await?;
    Ok(sent["message_id"].as_i64().unwrap_or(0))
}

/// Teks panjang sebagai berkas, tanpa bunyi (pesan utamanya sudah berbunyi).
pub async fn document(app: &App, chat: i64, name: &str, text: &str) -> Result<i64, TgError> {
    let fields = [("chat_id", chat.to_string()), ("disable_notification", "true".to_string())];
    let sent = call_file(app, "sendDocument", &fields, "document", &File { name, mime: "text/plain; charset=utf-8", bytes: text.as_bytes() }).await?;
    Ok(sent["message_id"].as_i64().unwrap_or(0))
}

/// Jawaban AI (Markdown) sebagai pesan chat. Sampai tiga pesan dikirim utuh (hanya yang pertama berbunyi); yang
/// lebih panjang dikirim bagian awalnya, lalu lengkapnya sebagai berkas.
pub async fn answer(app: &App, chat: i64, text: &str, reply_to: Option<i64>, buttons: Buttons) -> Result<(), TgError> {
    let mut parts = format::to_html(text, format::PART_LIMIT);
    let long = parts.len() > 3;
    if long {
        parts.truncate(1);
        parts[0].push_str("\n\n<i>Jawabannya panjang, lengkapnya di berkas.</i>");
    }
    let last = parts.len().saturating_sub(1);
    for (i, part) in parts.into_iter().enumerate() {
        let mut out = Out::html(part).reply(reply_to.filter(|_| i == 0)).buttons(if i == last { buttons.clone() } else { Vec::new() });
        out.silent = i > 0;
        send(app, chat, out).await?;
    }
    if long {
        document(app, chat, "jawaban.md", text).await?;
    }
    Ok(())
}

/// "12 dtk", "3 mnt", "1 jam 5 mnt".
pub fn elapsed(time: Duration) -> String {
    let seconds = time.as_secs();
    match seconds {
        0..=59 => format!("{seconds} dtk"),
        60..=3599 => format!("{} mnt", seconds / 60),
        _ => format!("{} jam {} mnt", seconds / 3600, seconds / 60 % 60),
    }
}

/// Selama sesuatu dikerjakan: mula-mula hanya tanda "sedang mengetik". Kalau lebih dari beberapa detik, satu pesan
/// tanpa bunyi berisi langkah sekarang, diedit di tempat, dan dihapus begitu jawabannya terkirim.
pub struct Status {
    chat: i64,
    message: Option<i64>,
    /// Pesannya dihapus di HP: jangan dikirim lagi.
    gone: bool,
    started: Instant,
    typed: Option<Instant>,
    edited: Instant,
    pause: Duration,
    step: String,
    buttons: Buttons,
}

const STATUS_AFTER: Duration = Duration::from_secs(6);
const STATUS_EDIT: Duration = Duration::from_secs(3);
/// Tanda "sedang mengetik" hilang sendiri setelah sekitar 5 detik.
const TYPING: Duration = Duration::from_secs(4);

impl Status {
    pub fn new(chat: i64, buttons: Buttons) -> Self {
        let now = Instant::now();
        Self { chat, message: None, gone: false, started: now, typed: None, edited: now, pause: Duration::ZERO, step: String::new(), buttons }
    }

    pub async fn tick(&mut self, app: &App, step: &str) {
        let since = self.started.elapsed();
        if self.message.is_none() && since < STATUS_AFTER {
            if self.typed.is_none_or(|t| t.elapsed() >= TYPING) {
                typing(app, self.chat).await;
                self.typed = Some(Instant::now());
            }
            return;
        }
        if self.gone || self.edited.elapsed() < self.pause {
            return;
        }
        // Makin lama berjalan, makin jarang diedit kalau langkahnya masih sama.
        let pace = Duration::from_secs((since.as_secs() / 6).clamp(5, 60));
        let due = self.message.is_none() || (step != self.step && self.edited.elapsed() >= STATUS_EDIT) || self.edited.elapsed() >= pace;
        if !due {
            return;
        }
        let out = Out::html(format!("⏳ {} · {}", format::escape(step), elapsed(since))).silent().buttons(self.buttons.clone());
        self.edited = Instant::now();
        self.step = step.to_string();
        self.pause = Duration::ZERO;
        let result = match self.message {
            None => send(app, self.chat, out).await.map(|id| {
                self.message = Some(id);
                true
            }),
            Some(message) => edit(app, self.chat, message, out).await,
        };
        match result {
            Ok(there) => self.gone = !there,
            Err(e) => self.pause = Duration::from_secs(e.retry_after.clamp(5, 120)),
        }
    }

    /// Jawabannya sudah terkirim (atau tidak jadi): pesan status dihapus dari chat.
    pub async fn clear(&mut self, app: &App) {
        if let Some(message) = self.message.take().filter(|_| !self.gone) {
            if !delete(app, self.chat, message).await {
                let _ = edit(app, self.chat, message, Out::text("Selesai.")).await;
            }
        }
        self.gone = false;
        self.started = Instant::now();
        self.typed = None;
        self.step.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_naturally() {
        assert_eq!(elapsed(Duration::from_secs(12)), "12 dtk");
        assert_eq!(elapsed(Duration::from_secs(185)), "3 mnt");
        assert_eq!(elapsed(Duration::from_secs(3900)), "1 jam 5 mnt");
    }
}
