//! Kunci terminal: terminal yang dikunci dibuka lagi setiap kali ProNesia CLI 2 dinyalakan (setelah aplikasi
//! ditutup, diperbarui, atau PC dinyalakan ulang), lengkap dengan isi layar terakhirnya, dan sesi CLI AI yang
//! terakhir berjalan di sana bisa dilanjutkan dengan satu klik.
//!
//! Proses yang sedang berjalan tidak bisa bertahan melewati restart PC. Yang bertahan adalah percakapan yang
//! disimpan CLI-nya sendiri di disk, jadi "melanjutkan" berarti menjalankan perintah resume resmi CLI itu dengan
//! sesi yang tepat:
//! - Claude Code: aplikasi memberi tiap peluncuran `--session-id <uuid>` sendiri, lalu `claude --resume <uuid>`.
//! - Codex CLI: sesinya dicari di `~/.codex/sessions` (atau `CODEX_HOME`) berdasarkan folder dan waktu mulai,
//!   lalu `codex resume <id>`; kalau tidak pasti, `codex resume` yang menampilkan pilihan untuk folder ini.
//! - Gemini CLI: sesinya dicari di `~/.gemini/tmp/<hash folder>/chats`, lalu `gemini --resume <id>`; kalau tidak
//!   pasti, `gemini --list-sessions` supaya pengguna memilih sendiri.
//! - OpenCode: `opencode --continue` membuka sesi terakhir di folder place ini.
//! - CLI lain dan shell biasa tidak bisa dilanjutkan; aplikasi mengatakannya, tidak berpura-pura.
//!
//! Tidak ada perintah yang dijalankan sendiri setelah terminal dibuka lagi: melanjutkan sesi hanya terjadi saat
//! pengguna menekan tombolnya. Satu sesi hanya diakui oleh satu terminal.
use crate::util::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const LOCKS: &str = "terminal-locks.json";
/// Peluncuran CLI yang dicatat skrip terminal (satu berkas per terminal).
pub fn session_file(cwd: &Path, id: &str) -> PathBuf {
    cwd.join(".pronesia").join("sessions").join(format!("{id}.json"))
}
/// Isi layar terakhir terminal yang dikunci, ditampilkan lagi saat terminal dibuka kembali.
pub fn screen_file(cwd: &Path, id: &str) -> PathBuf {
    cwd.join(".pronesia").join("screens").join(format!("{id}.txt"))
}

pub fn terminal_dir(store: &crate::store::Store, project: &str) -> R<PathBuf> {
    Ok(store.project_dir(project)?.join("terminal"))
}

/// Terminal yang dikunci di satu place: [{ id, shell, cols, rows, lockedAt }].
pub fn locks(store: &crate::store::Store, project: &str) -> Vec<Value> {
    let Ok(dir) = store.project_dir(project) else { return Vec::new() };
    read_json(&dir.join(LOCKS), json!([])).as_array().cloned().unwrap_or_default()
}

pub fn is_locked(store: &crate::store::Store, project: &str, id: &str) -> bool {
    locks(store, project).iter().any(|l| l["id"] == id)
}

/// Kunci atau lepas kunci satu terminal.
pub fn set_lock(store: &crate::store::Store, project: &str, id: &str, shell: &str, size: (u16, u16), locked: bool) -> R<()> {
    safe_id(id)?;
    let mut list = locks(store, project);
    list.retain(|l| l["id"] != id);
    if locked {
        check(list.len() < 8, "At most 8 locked terminals per place")?;
        list.push(json!({ "id": id, "shell": shell, "cols": size.0, "rows": size.1, "lockedAt": now_iso() }));
    }
    write_json(&store.project_dir(project)?.join(LOCKS), &json!(list))?;
    Ok(())
}

pub fn home() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var(var).ok().filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Folder yang sama ditulis berbeda di Windows (huruf besar/kecil, garis miring).
fn same_dir(a: &str, b: &Path) -> bool {
    let norm = |s: &str| {
        let s = s.replace('\\', "/");
        let s = s.trim_end_matches('/').to_string();
        if cfg!(windows) {
            s.to_lowercase()
        } else {
            s
        }
    };
    norm(a) == norm(&b.to_string_lossy())
}

fn modified_ms(path: &Path) -> i64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Sesi yang sudah diakui terminal lain di folder yang sama, supaya tidak dipakai dua kali.
fn claimed_elsewhere(cwd: &Path, id: &str) -> Vec<String> {
    let dir = cwd.join(".pronesia").join("sessions");
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name == format!("{id}.json") {
            continue;
        }
        if let Some(session) = read_json(&entry.path(), json!({}))["session"].as_str() {
            out.push(session.to_string());
        }
    }
    out
}

/// Sesi Codex CLI yang dimulai di folder ini sejak `since`: id dari nama berkas rollout-…-<uuid>.jsonl, folder
/// dari baris awalnya. Yang paling awal setelah `since` dan belum diakui terminal lain.
pub fn find_codex(codex_home: &Path, cwd: &Path, since: i64, taken: &[String]) -> Option<String> {
    let mut found: Vec<(i64, String)> = Vec::new();
    let sessions = codex_home.join("sessions");
    let mut stack = vec![sessions];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if !(name.starts_with("rollout-") && name.ends_with(".jsonl")) {
                continue;
            }
            let modified = modified_ms(&path);
            if modified + 5000 < since {
                continue;
            }
            let stem = name.trim_end_matches(".jsonl");
            if stem.len() < 36 {
                continue;
            }
            let id = stem[stem.len() - 36..].to_string();
            if taken.contains(&id) || !looks_like_uuid(&id) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let in_folder = text
                .lines()
                .take(40)
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .any(|v| [&v["payload"]["cwd"], &v["cwd"], &v["payload"]["meta"]["cwd"]].iter().any(|c| c.as_str().is_some_and(|c| same_dir(c, cwd))));
            if in_folder {
                found.push((modified, id));
            }
        }
    }
    found.sort();
    found.into_iter().next().map(|(_, id)| id)
}

/// Sesi Gemini CLI di folder ini sejak `since`: berkas session-*.json di ~/.gemini/tmp/<sha256 folder>/chats.
pub fn find_gemini(gemini_home: &Path, cwd: &Path, since: i64, taken: &[String]) -> Option<String> {
    let hash = hex::encode(Sha256::digest(cwd.to_string_lossy().as_bytes()));
    let chats = gemini_home.join("tmp").join(hash).join("chats");
    let mut found: Vec<(i64, String)> = Vec::new();
    for entry in std::fs::read_dir(chats).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if !(name.starts_with("session-") && name.ends_with(".json")) {
            continue;
        }
        let modified = modified_ms(&path);
        if modified + 5000 < since {
            continue;
        }
        let value = read_json(&path, json!({}));
        let Some(id) = value["sessionId"].as_str().filter(|id| looks_like_uuid(id)).map(String::from) else { continue };
        if !taken.contains(&id) {
            found.push((modified, id));
        }
    }
    found.sort();
    found.into_iter().next().map(|(_, id)| id)
}

fn looks_like_uuid(id: &str) -> bool {
    id.len() == 36 && id.chars().enumerate().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == '-' } else { c.is_ascii_hexdigit() })
}

/// Cara melanjutkan CLI terakhir di terminal ini: { cli, label, session, command, exact, note }.
/// Null kalau belum pernah ada CLI AI yang dijalankan di terminal ini.
pub fn resume_info(cwd: &Path, id: &str) -> Value {
    let record_path = session_file(cwd, id);
    let mut record = read_json(&record_path, json!(null));
    let Some(cli) = record["cli"].as_str().map(String::from) else { return Value::Null };
    let since = record["startedAt"].as_i64().unwrap_or(0);
    // Claude Code juga menerima nama sesi (claude --resume <nama>); CLI lain hanya id.
    let valid = |s: &&str| {
        if cli == "claude" {
            !s.is_empty() && s.len() <= 100 && s.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        } else {
            looks_like_uuid(s)
        }
    };
    let mut session = record["session"].as_str().filter(valid).map(String::from);
    if session.is_none() && record["mode"] != "continue" && cli != "claude" {
        let taken = claimed_elsewhere(cwd, id);
        let codex_home = std::env::var("CODEX_HOME").ok().filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| home().map(|h| h.join(".codex")));
        let gemini_home = home().map(|h| h.join(".gemini"));
        session = match cli.as_str() {
            "codex" => codex_home.and_then(|h| find_codex(&h, cwd, since, &taken)),
            "gemini" => gemini_home.and_then(|h| find_gemini(&h, cwd, since, &taken)),
            _ => None,
        };
        // Sesi yang ditemukan dicatat untuk terminal ini, supaya terminal lain tidak mengakuinya.
        if let Some(found) = &session {
            record["session"] = json!(found);
            let _ = write_json(&record_path, &record);
        }
    }
    let (label, command, note) = match (cli.as_str(), &session) {
        ("claude", Some(s)) => ("Claude Code", format!("claude --resume {s}"), String::new()),
        ("claude", None) => {
            ("Claude Code", "claude --resume".into(), "Sesi persisnya tidak tercatat, jadi Claude Code menampilkan daftar sesi untuk dipilih.".into())
        }
        ("codex", Some(s)) => ("Codex", format!("codex resume {s}"), String::new()),
        ("codex", None) => {
            ("Codex", "codex resume".into(), "Sesi persisnya tidak ditemukan, jadi Codex menampilkan daftar sesi folder ini untuk dipilih.".into())
        }
        ("gemini", Some(s)) => ("Gemini", format!("gemini --resume {s}"), String::new()),
        ("gemini", None) => (
            "Gemini",
            "gemini --list-sessions".into(),
            "Sesi persisnya tidak ditemukan. Daftar sesi place ini ditampilkan; lanjutkan dengan gemini --resume <nomor>.".into(),
        ),
        ("opencode", _) => ("OpenCode", "opencode --continue".into(), "OpenCode membuka lagi sesi terakhir di folder place ini.".into()),
        ("devin", _) => ("Devin", String::new(), "Devin CLI tidak punya cara resmi untuk melanjutkan sesi dari terminal ini.".into()),
        _ => return Value::Null,
    };
    json!({ "cli": cli, "label": label, "session": session, "command": command, "exact": session.is_some(), "note": note })
}

/// Buka lagi semua terminal yang dikunci (saat aplikasi dinyalakan), dengan isi layar terakhirnya. Tidak ada
/// perintah yang dijalankan: shell dibuka di folder place-nya, lalu pengguna memilih melanjutkan sesi atau tidak.
/// Terminal yang gagal dibuka tetap terkunci dan dicoba lagi lain kali, jadi tidak pernah hilang diam-diam.
pub fn restore_all(app: &crate::app::App) -> Vec<String> {
    let mut opened = Vec::new();
    for project in app.store.projects() {
        for lock in locks(&app.store, &project) {
            let Some(id) = lock["id"].as_str().map(String::from) else { continue };
            if app.terminals.get(&id).is_ok() {
                continue;
            }
            let cwd = match terminal_dir(&app.store, &project) {
                Ok(cwd) => cwd,
                Err(_) => continue,
            };
            let saved = read_json(&screen_file(&cwd, &id), json!({}));
            let closed = saved["savedAt"].as_str().unwrap_or(lock["lockedAt"].as_str().unwrap_or("")).to_string();
            let mut prelude = saved["text"].as_str().unwrap_or("").to_string();
            if !prelude.is_empty() {
                prelude.push('\n');
            }
            prelude.push_str("\x1b[2m──── Terminal terkunci dibuka lagi. Isi di atas adalah layar sebelum ProNesia ditutup. ────\x1b[0m\n");
            let shell = lock["shell"].as_str().unwrap_or("");
            let cols = lock["cols"].as_u64().unwrap_or(100) as u16;
            let rows = lock["rows"].as_u64().unwrap_or(30) as u16;
            match crate::terminal::open_with(app, &project, shell, cols, rows, Some(id.clone()), Some(prelude)) {
                Ok(terminal) => {
                    *terminal.restored.lock().unwrap() = Some(json!({ "closedAt": closed }));
                    opened.push(id);
                }
                Err(error) => eprintln!("Terminal terkunci {id} ({project}) tidak bisa dibuka lagi: {}", error.message),
            }
        }
    }
    if !opened.is_empty() {
        app.hub.wake();
    }
    opened
}

/// Lupakan sesi CLI terminal ini (tombol "Mulai baru").
pub fn forget_session(cwd: &Path, id: &str) {
    let _ = std::fs::remove_file(session_file(cwd, id));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pn2-lock-{name}-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn locks_are_saved_per_place() {
        let dir = temp("store");
        let store = crate::store::Store::open(dir.join("data")).unwrap();
        set_lock(&store, "place_1", "t1", "powershell", (100, 30), true).unwrap();
        set_lock(&store, "place_1", "t2", "cmd", (80, 24), true).unwrap();
        assert!(is_locked(&store, "place_1", "t1") && !is_locked(&store, "place_2", "t1"));
        set_lock(&store, "place_1", "t1", "powershell", (100, 30), false).unwrap();
        let list = locks(&store, "place_1");
        assert_eq!(list.len(), 1);
        assert_eq!((list[0]["id"].as_str(), list[0]["shell"].as_str(), list[0]["cols"].as_u64()), (Some("t2"), Some("cmd"), Some(80)));
        assert!(set_lock(&store, "place_1", "../x", "cmd", (80, 24), true).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn claude_sessions_are_exact_and_others_say_what_they_can() {
        let cwd = temp("claude");
        assert!(resume_info(&cwd, "t1").is_null(), "belum ada CLI");
        let uuid = "550e8400-e29b-41d4-a716-446655440000";
        write_json(&session_file(&cwd, "t1"), &json!({ "cli": "claude", "session": uuid, "startedAt": 1 })).unwrap();
        let info = resume_info(&cwd, "t1");
        assert_eq!((info["command"].as_str(), info["exact"].as_bool()), (Some(format!("claude --resume {uuid}").as_str()), Some(true)));
        write_json(&session_file(&cwd, "t2"), &json!({ "cli": "claude", "mode": "continue", "startedAt": 1 })).unwrap();
        let info = resume_info(&cwd, "t2");
        assert_eq!((info["command"].as_str(), info["exact"].as_bool()), (Some("claude --resume"), Some(false)));
        write_json(&session_file(&cwd, "t3"), &json!({ "cli": "devin", "startedAt": 1 })).unwrap();
        assert_eq!(resume_info(&cwd, "t3")["command"], "");
        forget_session(&cwd, "t1");
        assert!(resume_info(&cwd, "t1").is_null());
        let _ = std::fs::remove_dir_all(cwd);
    }

    #[test]
    fn codex_sessions_are_found_by_folder_and_claimed_once() {
        let root = temp("codex");
        let cwd = root.join("place").join("terminal");
        let other = root.join("other").join("terminal");
        let day = root.join("codex").join("sessions").join("2026").join("12").join("26");
        std::fs::create_dir_all(&day).unwrap();
        let write = |stamp: &str, id: &str, folder: &Path| {
            let meta = json!({ "timestamp": "x", "type": "session_meta", "payload": { "id": id, "cwd": folder.to_string_lossy() } });
            std::fs::write(day.join(format!("rollout-2026-12-26T10-{stamp}-{id}.jsonl")), format!("{meta}\n{{\"type\":\"event\"}}\n")).unwrap();
        };
        let a = "019add38-07f3-7e93-ae71-3e0095eb0315";
        let b = "019add38-07f3-7e93-ae71-3e0095eb0316";
        let elsewhere = "019add38-07f3-7e93-ae71-3e0095eb0317";
        write("00-00", elsewhere, &other);
        write("00-01", a, &cwd);
        write("00-02", b, &cwd);
        let since = now_ms() - 60_000;
        let home = root.join("codex");
        let first = find_codex(&home, &cwd, since, &[]).unwrap();
        assert!(first == a || first == b, "sesi di folder ini, bukan folder lain");
        let second = find_codex(&home, &cwd, since, std::slice::from_ref(&first)).unwrap();
        assert_ne!(first, second, "sesi yang sudah diakui tidak dipakai lagi");
        assert!(find_codex(&home, &cwd, since, &[a.to_string(), b.to_string()]).is_none());
        assert!(find_codex(&home, &cwd, now_ms() + 3_600_000, &[]).is_none(), "sesi yang lebih lama dari peluncuran diabaikan");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn gemini_sessions_are_found_in_the_folder_hash() {
        let root = temp("gemini");
        let cwd = root.join("place").join("terminal");
        let hash = hex::encode(Sha256::digest(cwd.to_string_lossy().as_bytes()));
        let chats = root.join("gemini").join("tmp").join(&hash).join("chats");
        std::fs::create_dir_all(&chats).unwrap();
        let id = "a1b2c3d4-e5f6-7890-abcd-ef1234567890";
        write_json(&chats.join("session-2026-12-26T10-00-a1b2c3d4.json"), &json!({ "sessionId": id, "messages": [] })).unwrap();
        assert_eq!(find_gemini(&root.join("gemini"), &cwd, now_ms() - 60_000, &[]).as_deref(), Some(id));
        assert!(find_gemini(&root.join("gemini"), &cwd, now_ms() - 60_000, &[id.to_string()]).is_none());
        assert!(find_gemini(&root.join("gemini"), &root.join("lain"), now_ms() - 60_000, &[]).is_none());
        let _ = std::fs::remove_dir_all(root);
    }
}
