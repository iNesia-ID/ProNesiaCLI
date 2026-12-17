//! Snapshot script dan "Batalkan jawaban ini", dengan format file yang sama persis dengan v1 (bridge/snapshots.mjs):
//! `projects/<place>/snapshots/<id>.json`, isi script di `objects/<sha256>.luau`, catatan per jawaban AI di `answers/`.
//! Jadi snapshot yang dibuat di v1 bisa dipulihkan dari v2 dan sebaliknya.
//!
//! Studio yang mengumpulkan dan memulihkan script (modul Snapshot dan AnswerUndo dari plugin v1 di dalam
//! ProNesia Connector); di sini hanya penyimpanannya. Plugin mengunggah dalam potongan lewat /snapshots/chunk.
use crate::store::Store;
use crate::util::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const CHUNK: usize = 400_000;
const MAX_UPLOAD: usize = 60 * 1024 * 1024;
const MAX_SOURCE: usize = 4_000_000;
const KEEP_AUTO: usize = 20;
const KEEP_MANUAL: usize = 50;
const KEEP_ANSWERS: usize = 50;
const SCRIPT_CLASSES: [&str; 3] = ["Script", "LocalScript", "ModuleScript"];

struct Upload {
    project: String,
    parts: Vec<Option<String>>,
    size: usize,
    at: Instant,
}

fn uploads() -> &'static Mutex<HashMap<String, Upload>> {
    static UPLOADS: OnceLock<Mutex<HashMap<String, Upload>>> = OnceLock::new();
    UPLOADS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn dir(store: &Store, project: &str) -> R<PathBuf> {
    let dir = store.project_dir(project)?.join("snapshots");
    std::fs::create_dir_all(dir.join("objects"))?;
    Ok(dir)
}

fn answers_dir(store: &Store, project: &str) -> R<PathBuf> {
    let dir = dir(store, project)?.join("answers");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Semua file .json di folder, terbaru dulu (yang rusak dilewati, seperti v1).
fn read_all(folder: &PathBuf) -> Vec<Value> {
    let mut rows: Vec<Value> = std::fs::read_dir(folder)
        .map(|d| d.filter_map(|e| e.ok()).map(|e| e.path()).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .filter_map(|t| serde_json::from_str::<Value>(&t).ok())
        .filter(|v| v["id"].is_string())
        .collect();
    rows.sort_by(|a, b| b["at"].as_str().unwrap_or("").cmp(a["at"].as_str().unwrap_or("")));
    rows
}

fn manifests(store: &Store, project: &str) -> R<Vec<Value>> {
    Ok(read_all(&dir(store, project)?))
}

fn answer_manifests(store: &Store, project: &str) -> R<Vec<Value>> {
    Ok(read_all(&answers_dir(store, project)?))
}

fn meta(manifest: &Value) -> Value {
    let mut meta = manifest.clone();
    let count = meta["scripts"].as_array().map(|a| a.len()).unwrap_or(0);
    if let Some(object) = meta.as_object_mut() {
        object.remove("scripts");
    }
    meta["count"] = json!(count);
    meta
}

pub fn list(store: &Store, project: &str) -> R<Value> {
    Ok(json!({ "snapshots": manifests(store, project)?.iter().map(meta).collect::<Vec<_>>() }))
}

/// Satu potongan unggahan dari plugin. Potongan yang dikirim ulang menggantikan salinan sebelumnya.
pub fn chunk(project: &str, body: &Value) -> R<Value> {
    let upload = body["upload"].as_str().unwrap_or("");
    check((8..=64).contains(&upload.len()) && upload.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'), "Invalid upload id")?;
    let index = body["index"].as_u64().filter(|i| *i < 400).ok_or_else(|| ApiError::bad("Invalid chunk index"))? as usize;
    let data = body["data"].as_str().ok_or_else(|| ApiError::bad("Expected text"))?;
    check(data.len() <= CHUNK * 4 + 1000, "Chunk too large")?;
    let mut all = uploads().lock().unwrap();
    all.retain(|_, row| row.at.elapsed() < Duration::from_secs(600));
    let row = all.entry(upload.to_string()).or_insert_with(|| Upload { project: project.to_string(), parts: Vec::new(), size: 0, at: Instant::now() });
    check(row.project == project, "Upload belongs to another project")?;
    if row.parts.len() <= index {
        row.parts.resize(index + 1, None);
    }
    let old = row.parts[index].as_ref().map(|p| p.len()).unwrap_or(0);
    row.size = row.size + data.len() - old;
    row.parts[index] = Some(data.to_string());
    if row.size > MAX_UPLOAD {
        all.remove(upload);
        return Err(ApiError::bad("Snapshot too large"));
    }
    Ok(json!({ "received": index }))
}

/// Gabungkan semua potongan dan baca JSON-nya.
fn take(project: &str, body: &Value) -> R<Value> {
    let upload = body["upload"].as_str().unwrap_or("");
    let mut all = uploads().lock().unwrap();
    let ok = all.get(upload).map(|r| r.project == project).unwrap_or(false);
    check(ok, "Upload not found")?;
    let row = all.get(upload).unwrap();
    let total = body["total"].as_u64().unwrap_or(u64::MAX) as usize;
    check(total == row.parts.len() && row.parts.iter().all(|p| p.is_some()), "Snapshot upload incomplete")?;
    let row = all.remove(upload).unwrap();
    let text: String = row.parts.into_iter().flatten().collect();
    Ok(serde_json::from_str(&text)?)
}

fn hash_of(source: &str) -> String {
    hex::encode(Sha256::digest(source.as_bytes()))
}

/// Simpan satu isi script di objects/ (berdasarkan isinya) dan kembalikan hash-nya; null tetap null.
fn object(folder: &std::path::Path, source: Option<&str>) -> R<Value> {
    let Some(source) = source else { return Ok(Value::Null) };
    check(source.chars().count() <= MAX_SOURCE, "Script too large")?;
    let hash = hash_of(source);
    let file = folder.join("objects").join(format!("{hash}.luau"));
    if !file.exists() {
        atomic_write(&file, source.as_bytes())?;
    }
    Ok(json!(hash))
}

fn valid_path(path: &Value, min: usize) -> bool {
    path.as_array().map(|a| a.len() >= min && a.len() <= 40 && a.iter().all(|p| p.as_str().map(|s| s.len() <= 200).unwrap_or(false))).unwrap_or(false)
}

fn valid_script(s: &Value) -> R<()> {
    check(valid_path(&s["path"], 1), "Invalid script path")?;
    check(SCRIPT_CLASSES.contains(&s["className"].as_str().unwrap_or("")), "Invalid script class")
}

fn nth(s: &Value) -> i64 {
    s["nth"].as_i64().unwrap_or(1)
}

fn label_of(value: &Value, fallback: &str) -> R<String> {
    let label = value.as_str().unwrap_or("");
    check(label.chars().count() <= 120, "label: max 120 characters")?;
    let label = label.trim();
    Ok(if label.is_empty() { fallback.to_string() } else { label.to_string() })
}

pub fn commit(store: &Store, project: &str, body: &Value) -> R<Value> {
    let upload = take(project, body)?;
    let scripts = upload["scripts"].as_array().filter(|a| a.len() <= 20_000).ok_or_else(|| ApiError::bad("Invalid snapshot"))?;
    let folder = dir(store, project)?;
    let mut bytes = 0usize;
    let mut rows = Vec::new();
    for s in scripts {
        valid_script(s)?;
        let source = s["source"].as_str().unwrap_or("");
        bytes += source.len();
        rows.push(json!({
            "path": s["path"], "className": s["className"], "nth": nth(s), "hash": object(&folder, Some(source))?,
            "lines": source.split('\n').count(),
        }));
    }
    let auto = body["auto"] == true;
    let label = label_of(&body["label"], if auto { "Before AI task" } else { "Snapshot" })?;
    let manifest = json!({ "id": new_id(), "at": now_iso(), "label": label, "auto": auto, "bytes": bytes, "scripts": rows });
    atomic_write(&folder.join(format!("{}.json", manifest["id"].as_str().unwrap())), manifest.to_string().as_bytes())?;
    prune(store, project)?;
    store.journal(project, json!({ "kind": "snapshot", "summary": format!("Snapshot: {label} ({} scripts)", scripts.len()) }))?;
    Ok(json!({ "snapshot": meta(&manifest) }))
}

fn read_object(folder: &std::path::Path, hash: &Value) -> R<Value> {
    match hash.as_str() {
        None => Ok(Value::Null),
        Some(hash) => {
            check(hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()), "Invalid object")?;
            Ok(json!(std::fs::read_to_string(folder.join("objects").join(format!("{hash}.luau")))?))
        }
    }
}

/// Potong teks JSON lengkap untuk dikirim bertahap (offset = posisi byte, selalu di batas karakter).
fn slice(full: &str, offset: &Value) -> Value {
    let start = (offset.as_u64().unwrap_or(0) as usize).min(full.len());
    let mut start = start;
    while !full.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = (start + CHUNK).min(full.len());
    while !full.is_char_boundary(end) {
        end -= 1;
    }
    json!({ "data": &full[start..end], "next": if end < full.len() { json!(end) } else { Value::Null }, "total": full.len() })
}

fn snapshot_file(store: &Store, project: &str, id: &str) -> R<PathBuf> {
    Ok(dir(store, project)?.join(format!("{}.json", safe_id(id)?)))
}

/// Snapshot lengkap (dengan isi script), dikirim per potongan ke plugin.
pub fn get(store: &Store, project: &str, body: &Value) -> R<Value> {
    let file = snapshot_file(store, project, body["id"].as_str().unwrap_or(""))?;
    check(file.exists(), "Snapshot not found")?;
    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(&file)?)?;
    let folder = dir(store, project)?;
    let mut scripts = Vec::new();
    for s in manifest["scripts"].as_array().cloned().unwrap_or_default() {
        scripts.push(json!({ "path": s["path"], "className": s["className"], "nth": s["nth"], "source": read_object(&folder, &s["hash"])? }));
    }
    let full = json!({ "id": manifest["id"], "label": manifest["label"], "at": manifest["at"], "scripts": scripts }).to_string();
    Ok(slice(&full, &body["offset"]))
}

pub fn remove(store: &Store, project: &str, id: &str) -> R<Value> {
    let file = snapshot_file(store, project, id)?;
    if file.exists() {
        std::fs::remove_file(file)?;
    }
    collect(store, project)?;
    list(store, project)
}

pub fn rename(store: &Store, project: &str, id: &str, label: &Value) -> R<Value> {
    let file = snapshot_file(store, project, id)?;
    check(file.exists(), "Snapshot not found")?;
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(&file)?)?;
    manifest["label"] = json!(label_of(label, manifest["label"].as_str().unwrap_or("Snapshot"))?);
    manifest["auto"] = json!(false);
    atomic_write(&file, manifest.to_string().as_bytes())?;
    list(store, project)
}

fn prune(store: &Store, project: &str) -> R<()> {
    let folder = dir(store, project)?;
    let (mut autos, mut manual) = (0, 0);
    for row in manifests(store, project)? {
        let keep = if row["auto"] == true {
            autos += 1;
            autos <= KEEP_AUTO
        } else {
            manual += 1;
            manual <= KEEP_MANUAL
        };
        if !keep {
            let _ = std::fs::remove_file(folder.join(format!("{}.json", safe_id(row["id"].as_str().unwrap_or(""))?)));
        }
    }
    collect(store, project)
}

/// Hapus isi script yang tidak dipakai snapshot atau catatan jawaban mana pun lagi.
fn collect(store: &Store, project: &str) -> R<()> {
    let mut used = std::collections::HashSet::new();
    for m in manifests(store, project)? {
        for s in m["scripts"].as_array().cloned().unwrap_or_default() {
            if let Some(h) = s["hash"].as_str() {
                used.insert(h.to_string());
            }
        }
    }
    for record in answer_manifests(store, project)? {
        for s in record["scripts"].as_array().cloned().unwrap_or_default() {
            for key in ["before", "after"] {
                if let Some(h) = s[key].as_str() {
                    used.insert(h.to_string());
                }
            }
        }
    }
    let objects = dir(store, project)?.join("objects");
    for entry in std::fs::read_dir(&objects)?.filter_map(|e| e.ok()) {
        let name = entry.file_name().to_string_lossy().to_string();
        if !used.contains(name.trim_end_matches(".luau")) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(())
}

// ---------- Batalkan jawaban AI ----------

/// Catatan satu jawaban AI dari plugin: script yang diubahnya (isi sebelum dan sesudah) dan instance yang dibuatnya.
pub fn commit_answer(store: &Store, project: &str, body: &Value) -> R<Value> {
    let upload = take(project, body)?;
    let scripts = upload["scripts"].as_array().filter(|a| a.len() <= 5000).ok_or_else(|| ApiError::bad("Invalid answer record"))?;
    let created = match &upload["created"] {
        Value::Null => Vec::new(),
        Value::Array(a) if a.len() <= 5000 => a.clone(),
        _ => return Err(ApiError::bad("Invalid answer record")),
    };
    let folder = dir(store, project)?;
    let mut rows = Vec::new();
    for s in scripts {
        valid_script(s)?;
        check(!s["before"].is_null() || !s["after"].is_null(), "Script needs a before or after source")?;
        rows.push(json!({
            "path": s["path"], "className": s["className"], "nth": nth(s),
            "before": object(&folder, s["before"].as_str())?, "after": object(&folder, s["after"].as_str())?,
        }));
    }
    let mut made = Vec::new();
    for c in &created {
        check(valid_path(&c["path"], 2), "Invalid instance path")?;
        let class = c["className"].as_str().unwrap_or("");
        check(!class.is_empty() && class.len() <= 80 && class.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_'), "Invalid class name")?;
        made.push(json!({ "path": c["path"], "className": class, "nth": nth(c) }));
    }
    let chat = body["chatId"].as_str().and_then(|c| safe_id(c).ok());
    let record = json!({
        "id": new_id(), "at": now_iso(), "chatId": chat, "label": label_of(&body["label"], "AI answer")?, "undone": false,
        "scripts": rows, "created": made,
    });
    let answers = answers_dir(store, project)?;
    atomic_write(&answers.join(format!("{}.json", record["id"].as_str().unwrap())), record.to_string().as_bytes())?;
    let all = answer_manifests(store, project)?;
    if all.len() > KEEP_ANSWERS {
        for row in &all[KEEP_ANSWERS..] {
            let _ = std::fs::remove_file(answers.join(format!("{}.json", safe_id(row["id"].as_str().unwrap_or(""))?)));
        }
        collect(store, project)?;
    }
    Ok(json!({ "answer": { "id": record["id"], "scripts": rows.len(), "created": made.len() } }))
}

pub fn answer(store: &Store, project: &str, id: &str) -> R<Value> {
    let file = answers_dir(store, project)?.join(format!("{}.json", safe_id(id)?));
    check(file.exists(), "This answer can no longer be undone (its record was removed)")?;
    Ok(serde_json::from_str(&std::fs::read_to_string(file)?)?)
}

/// Catatan lengkap (dengan isi script), dikirim per potongan seperti get().
pub fn get_answer(store: &Store, project: &str, body: &Value) -> R<Value> {
    let mut record = answer(store, project, body["id"].as_str().unwrap_or(""))?;
    let folder = dir(store, project)?;
    let mut scripts = Vec::new();
    for mut s in record["scripts"].as_array().cloned().unwrap_or_default() {
        s["before"] = read_object(&folder, &s["before"])?;
        s["after"] = read_object(&folder, &s["after"])?;
        scripts.push(s);
    }
    record["scripts"] = json!(scripts);
    Ok(slice(&record.to_string(), &body["offset"]))
}

pub fn mark_answer(store: &Store, project: &str, id: &str, undone: bool) -> R<Value> {
    let mut record = answer(store, project, id)?;
    record["undone"] = json!(undone);
    record["undoneAt"] = if undone { json!(now_iso()) } else { Value::Null };
    atomic_write(&answers_dir(store, project)?.join(format!("{}.json", safe_id(id)?)), record.to_string().as_bytes())?;
    Ok(json!({ "id": record["id"], "undone": undone }))
}

/// Ringkasan seperti AnswerUndo.describe di plugin: "2 script diubah, 1 instance baru".
pub fn describe(record: &Value) -> String {
    let (mut changed, mut added, mut removed) = (0, 0, 0);
    for s in record["scripts"].as_array().cloned().unwrap_or_default() {
        if s["before"].is_null() {
            added += 1;
        } else if s["after"].is_null() {
            removed += 1;
        } else {
            changed += 1;
        }
    }
    let mut parts = Vec::new();
    if changed > 0 {
        parts.push(format!("{changed} script diubah"));
    }
    if removed > 0 {
        parts.push(format!("{removed} script dihapus"));
    }
    let instances = record["created"].as_array().map(|a| a.len()).unwrap_or(0);
    if instances > 0 {
        parts.push(format!("{instances} instance baru"));
    } else if added > 0 {
        parts.push(format!("{added} script baru"));
    }
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upload(project: &str, id: &str, text: &str) -> usize {
        let parts: Vec<&str> = text.as_bytes().chunks(7).map(|c| std::str::from_utf8(c).unwrap()).collect();
        for (index, part) in parts.iter().enumerate() {
            chunk(project, &json!({ "upload": id, "index": index, "data": part })).unwrap();
        }
        parts.len()
    }

    #[test]
    fn snapshots_are_stored_like_v1() {
        let root = std::env::temp_dir().join(format!("pn2-snap-{}", new_id()));
        let store = Store::open(&root).unwrap();
        let body = json!({ "scripts": [
            { "path": ["ServerScriptService", "Main"], "className": "Script", "nth": 1, "source": "print(1)\nprint(2)" },
            { "path": ["ReplicatedStorage", "Lib"], "className": "ModuleScript", "source": "return {}" },
        ] })
        .to_string();
        let total = upload("p1", "upload-aaaa", &body);
        let made = commit(&store, "p1", &json!({ "upload": "upload-aaaa", "total": total, "label": "Sebelum rapikan" })).unwrap();
        assert_eq!(made["snapshot"]["count"], 2);
        assert_eq!(made["snapshot"]["label"], "Sebelum rapikan");
        let id = made["snapshot"]["id"].as_str().unwrap().to_string();
        // Hash sama dengan v1: sha256 hex dari isi script.
        let hash = hash_of("print(1)\nprint(2)");
        assert_eq!(hash, "22a5a25d40baed887195ee64cc4829af234b62db7abe498a4d663bf02e5a0190");
        assert!(root.join("projects/p1/snapshots/objects").join(format!("{hash}.luau")).exists());
        // Upload yang belum lengkap atau milik place lain ditolak.
        chunk("p1", &json!({ "upload": "upload-bbbb", "index": 1, "data": "x" })).unwrap();
        assert!(commit(&store, "p1", &json!({ "upload": "upload-bbbb", "total": 2 })).is_err());
        assert!(commit(&store, "p2", &json!({ "upload": "upload-bbbb", "total": 2 })).is_err());

        let mut text = String::new();
        let mut offset = json!(0);
        loop {
            let part = get(&store, "p1", &json!({ "id": id, "offset": offset })).unwrap();
            text.push_str(part["data"].as_str().unwrap());
            if part["next"].is_null() {
                break;
            }
            offset = part["next"].clone();
        }
        let full: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(full["scripts"][0]["source"], "print(1)\nprint(2)");
        assert_eq!(full["scripts"][1]["nth"], 1);

        rename(&store, "p1", &id, &json!("Nama baru")).unwrap();
        assert_eq!(list(&store, "p1").unwrap()["snapshots"][0]["label"], "Nama baru");
        remove(&store, "p1", &id).unwrap();
        assert_eq!(list(&store, "p1").unwrap()["snapshots"].as_array().unwrap().len(), 0);
        assert_eq!(std::fs::read_dir(root.join("projects/p1/snapshots/objects")).unwrap().count(), 0, "isi yang tak dipakai dihapus");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn answers_keep_before_and_after() {
        let root = std::env::temp_dir().join(format!("pn2-ans-{}", new_id()));
        let store = Store::open(&root).unwrap();
        let body = json!({
            "scripts": [
                { "path": ["ServerScriptService", "Main"], "className": "Script", "before": "old", "after": "new ✓" },
                { "path": ["ServerScriptService", "Baru"], "className": "Script", "after": "print('hai')" },
            ],
            "created": [{ "path": ["Workspace", "Jembatan"], "className": "Model" }],
        })
        .to_string();
        let total = upload("p1", "answer-aaaa", &body);
        let saved = commit_answer(&store, "p1", &json!({ "upload": "answer-aaaa", "total": total, "chatId": "chat1", "label": "Buat jembatan" })).unwrap();
        let id = saved["answer"]["id"].as_str().unwrap().to_string();
        assert_eq!(saved["answer"]["scripts"], 2);
        let part = get_answer(&store, "p1", &json!({ "id": id })).unwrap();
        let full: Value = serde_json::from_str(part["data"].as_str().unwrap()).unwrap();
        assert_eq!(full["scripts"][0]["after"], "new ✓");
        assert!(full["scripts"][1]["before"].is_null());
        assert_eq!(full["chatId"], "chat1");
        assert_eq!(describe(&answer(&store, "p1", &id).unwrap()), "1 script diubah, 1 instance baru");
        mark_answer(&store, "p1", &id, true).unwrap();
        assert_eq!(answer(&store, "p1", &id).unwrap()["undone"], true);
        let _ = std::fs::remove_dir_all(root);
    }
}
