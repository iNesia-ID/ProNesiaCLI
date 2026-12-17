//! Bantuan kecil: error API, id, waktu, tulis file atomik.
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{json, Value};
use std::path::Path;

pub type Json = Value;

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
}

impl ApiError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self { status, message: message.into() }
    }
    pub fn bad(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }
    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, message)
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, axum::Json(json!({ "error": self.message }))).into_response()
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(error: anyhow::Error) -> Self {
        ApiError::bad(error.to_string())
    }
}
impl From<std::io::Error> for ApiError {
    fn from(error: std::io::Error) -> Self {
        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
    }
}
impl From<serde_json::Error> for ApiError {
    fn from(error: serde_json::Error) -> Self {
        ApiError::bad(error.to_string())
    }
}

pub type R<T> = Result<T, ApiError>;

/// `check(cond, "pesan")?` seperti check() di bridge v1.
pub fn check(condition: bool, message: &str) -> R<()> {
    if condition {
        Ok(())
    } else {
        Err(ApiError::bad(message))
    }
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub fn random_hex(bytes: usize) -> String {
    use rand::RngCore;
    let mut buf = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buf);
    hex::encode(buf)
}

pub fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Tulis ke file sementara lalu rename, sama seperti atomic() di v1.
pub fn atomic_write(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("{}.tmp", &new_id()[..8]));
    std::fs::write(&tmp, data)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&tmp);
            Err(error)
        }
    }
}

pub fn read_json(path: &Path, fallback: Json) -> Json {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or(fallback),
        Err(_) => fallback,
    }
}

pub fn write_json(path: &Path, value: &Json) -> std::io::Result<()> {
    atomic_write(path, serde_json::to_string_pretty(value).unwrap_or_default().as_bytes())
}

pub fn safe_id(value: &str) -> R<String> {
    let ok = !value.is_empty() && value.len() <= 100 && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    check(ok, "Invalid identifier")?;
    Ok(value.to_string())
}

/// Ambil string dari JSON dengan batas panjang.
pub fn text_arg(value: &Json, key: &str, max: usize) -> R<String> {
    match value.get(key).and_then(|v| v.as_str()) {
        Some(text) if text.chars().count() <= max => Ok(text.to_string()),
        Some(_) => Err(ApiError::bad(format!("{key}: max {max} characters"))),
        None => Err(ApiError::bad(format!("{key} required"))),
    }
}

pub fn opt_str<'a>(value: &'a Json, key: &str) -> Option<&'a str> {
    value.get(key).and_then(|v| v.as_str())
}

/// Potong teks pada batas karakter (aman untuk UTF-8).
pub fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}

/// Bandingkan token tanpa bocor waktu.
pub fn token_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ids_and_clip() {
        assert!(safe_id("place_123-a").is_ok());
        assert!(safe_id("../x").is_err());
        assert_eq!(clip("abcdef", 3), "abc…");
        assert!(token_eq("abc", "abc"));
        assert!(!token_eq("abc", "abd"));
    }
}
