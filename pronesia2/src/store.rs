//! Penyimpanan data. Formatnya sama dengan bridge v1 (folder .pronesia), jadi kunci API, chat, docs,
//! skill dan riwayat perubahan dari ProNesiaCLI v1 langsung terbaca di v2.
use crate::util::*;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const MAIN_DOC: &str = "document.md";
pub const DOC_MAX: usize = 500_000;
const RECENT_START: &str = "<!-- PRONESIA_RECENT_START -->";
const RECENT_END: &str = "<!-- PRONESIA_RECENT_END -->";
const DEFAULT_DOCUMENT: &str = "# ProNesiaCLI Project\n\n## Architecture\nDescribe the systems in this project.\n\n## Rules\n- Read relevant scripts before proposing changes.\n- Keep client and server responsibilities separate.\n\n## Decisions\n";

pub struct Store {
    pub root: PathBuf,
    pub token: String,
    lock: Mutex<()>,
}

/// Folder data default: sama dengan v1 di Windows (%LOCALAPPDATA%\ProNesiaCLI\.pronesia).
pub fn default_root() -> PathBuf {
    if let Ok(dir) = std::env::var("PRONESIA_DATA") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    if cfg!(windows) {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            return Path::new(&local).join("ProNesiaCLI").join(".pronesia");
        }
    }
    let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap_or_else(|_| ".".into());
    Path::new(&home).join(".pronesia")
}

fn doc_ext_ok(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown") || lower.ends_with(".txt")
}

/// Validasi nama dokumen persis seperti docName() v1.
pub fn doc_name(value: &str) -> R<String> {
    let mut name = value.trim().to_string();
    if !name.is_empty() && !doc_ext_ok(&name) {
        name.push_str(".md");
    }
    let first_ok = name.chars().next().map(|c| c.is_ascii_alphanumeric()).unwrap_or(false);
    let chars_ok = name.chars().all(|c| c.is_ascii_alphanumeric() || " _.-".contains(c));
    check(
        first_ok && chars_ok && name.len() <= 80 && !name.contains("..") && doc_ext_ok(&name),
        "Document name: letters, numbers, space, _ - . (max 80) ending in .md",
    )?;
    Ok(name)
}

impl Store {
    pub fn open(root: impl Into<PathBuf>) -> anyhow::Result<Self> {
        let root: PathBuf = root.into();
        std::fs::create_dir_all(&root)?;
        let token_file = root.join("connection-token.txt");
        if !token_file.exists() {
            atomic_write(&token_file, random_hex(32).as_bytes())?;
        }
        let token = std::fs::read_to_string(&token_file)?.trim().to_string();
        anyhow::ensure!(token.len() >= 32, "connection-token.txt is empty or too short");
        Ok(Self { root, token, lock: Mutex::new(()) })
    }

    pub fn config(&self) -> Json {
        read_json(&self.root.join("settings.json"), json!({ "cliPaths": {}, "custom": null }))
    }
    pub fn save_config(&self, value: &Json) -> R<()> {
        Ok(write_json(&self.root.join("settings.json"), value)?)
    }

    /// ai.json: provider, kunci API dan default AI. Dipakai bersama dengan v1.
    pub fn ai_config(&self) -> Json {
        let mut config = read_json(&self.root.join("ai.json"), json!({}));
        if !config.get("providers").map(|p| p.is_object()).unwrap_or(false) {
            config["providers"] = json!({});
        }
        if !config.get("defaults").map(|p| p.is_object()).unwrap_or(false) {
            config["defaults"] = json!({});
        }
        config
    }
    pub fn save_ai_config(&self, value: &Json) -> R<()> {
        let _guard = self.lock.lock().unwrap();
        Ok(write_json(&self.root.join("ai.json"), value)?)
    }

    pub fn project_dir(&self, project: &str) -> R<PathBuf> {
        let dir = self.root.join("projects").join(safe_id(project)?);
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    pub fn projects(&self) -> Vec<String> {
        let mut rows: Vec<String> = std::fs::read_dir(self.root.join("projects"))
            .map(|dir| dir.filter_map(|e| e.ok()).filter(|e| e.path().is_dir()).filter_map(|e| e.file_name().into_string().ok()).collect())
            .unwrap_or_default();
        rows.sort();
        rows
    }

    pub fn state(&self, project: &str) -> R<Json> {
        let mut state = read_json(&self.project_dir(project)?.join("state.json"), json!({}));
        if !state.is_object() {
            state = json!({});
        }
        let defaults = [("checkpoint", json!("")), ("flow", json!({ "version": 1, "nodes": [], "edges": [] })), ("skills", json!([])), ("runs", json!([]))];
        for (key, value) in defaults {
            if state.get(key).is_none() {
                state[key] = value;
            }
        }
        Ok(state)
    }

    pub fn update<T>(&self, project: &str, f: impl FnOnce(&mut Json) -> T) -> R<T> {
        let _guard = self.lock.lock().unwrap();
        let mut state = self.state(project)?;
        let out = f(&mut state);
        write_json(&self.project_dir(project)?.join("state.json"), &state)?;
        Ok(out)
    }

    pub fn document(&self, project: &str) -> R<String> {
        let file = self.project_dir(project)?.join(MAIN_DOC);
        if !file.exists() {
            atomic_write(&file, DEFAULT_DOCUMENT.as_bytes())?;
        }
        Ok(std::fs::read_to_string(file)?)
    }

    pub fn journal(&self, project: &str, event: Json) -> R<Json> {
        let mut entry = json!({ "id": new_id(), "at": now_iso() });
        if let Some(map) = event.as_object() {
            for (k, v) in map {
                entry[k] = v.clone();
            }
        }
        let file = self.project_dir(project)?.join("changes.jsonl");
        {
            let _guard = self.lock.lock().unwrap();
            let mut handle = std::fs::OpenOptions::new().create(true).append(true).open(&file)?;
            writeln!(handle, "{}", serde_json::to_string(&entry)?)?;
        }
        if entry["kind"] == "change" && entry["status"] == "applied" {
            self.refresh_recent_section(project)?;
        }
        Ok(entry)
    }

    /// Entri jurnal terbaru dulu.
    pub fn history(&self, project: &str, limit: usize) -> R<Vec<Json>> {
        let file = self.project_dir(project)?.join("changes.jsonl");
        let text = std::fs::read_to_string(file).unwrap_or_default();
        let mut rows: Vec<Json> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
        rows.reverse();
        rows.truncate(limit);
        Ok(rows)
    }

    fn refresh_recent_section(&self, project: &str) -> R<()> {
        let recent: Vec<Json> = self.history(project, 500)?.into_iter().filter(|e| e["kind"] == "change" && e["status"] == "applied").take(12).collect();
        let mut lines = vec![RECENT_START.to_string(), "## Recent applied changes".into(), String::new()];
        for e in &recent {
            let summary: String = e["summary"].as_str().unwrap_or("").chars().map(|c| if "\r\n<>".contains(c) { ' ' } else { c }).take(180).collect();
            lines.push(format!("- {}: {}", e["at"].as_str().unwrap_or(""), summary));
        }
        lines.push(String::new());
        lines.push("Full history: `changes.jsonl`. Source backups: `backups/`.".into());
        lines.push(RECENT_END.into());
        let section = lines.join("\n");
        let mut document = self.document(project)?;
        match (document.find(RECENT_START), document.find(RECENT_END)) {
            (Some(first), Some(last)) if last >= first => {
                document = format!("{}{}{}", &document[..first], section, &document[last + RECENT_END.len()..]);
            }
            _ => document = format!("{}\n\n{}\n", document.trim_end(), section),
        }
        atomic_write(&self.project_dir(project)?.join(MAIN_DOC), document.as_bytes())?;
        Ok(())
    }

    fn docs_dir(&self, project: &str) -> R<PathBuf> {
        let dir = self.project_dir(project)?.join("docs");
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    /// Aturan global untuk semua place di PC ini (berkas yang sama dengan v1: global-rules.md di folder data).
    pub fn global_rules(&self) -> String {
        let text = std::fs::read_to_string(self.root.join("global-rules.md")).unwrap_or_default();
        crate::util::clip(text.trim_start_matches('\u{feff}').trim(), 20_000)
    }

    pub fn pinned_docs(&self, project: &str) -> R<Vec<String>> {
        let state = self.state(project)?;
        Ok(match state.get("pinnedDocs").and_then(|v| v.as_array()) {
            Some(list) => list.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
            None => vec![MAIN_DOC.to_string()],
        })
    }

    pub fn list_docs(&self, project: &str) -> R<Vec<Json>> {
        self.document(project)?;
        let pinned = self.pinned_docs(project)?;
        let mut rows = Vec::new();
        let row = |name: &str, path: &Path, main: bool| -> Json {
            let meta = std::fs::metadata(path).ok();
            let modified = meta.as_ref().and_then(|m| m.modified().ok()).map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339()).unwrap_or_default();
            json!({ "name": name, "main": main, "pinned": pinned.iter().any(|p| p == name),
                    "size": meta.map(|m| m.len()).unwrap_or(0), "modified": modified })
        };
        rows.push(row(MAIN_DOC, &self.project_dir(project)?.join(MAIN_DOC), true));
        let mut names: Vec<String> = std::fs::read_dir(self.docs_dir(project)?)?
            .filter_map(|e| e.ok())
            .filter(|e| e.path().is_file())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| doc_ext_ok(n))
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        for name in names {
            let path = self.docs_dir(project)?.join(&name);
            rows.push(row(&name, &path, false));
        }
        Ok(rows)
    }

    pub fn read_doc(&self, project: &str, name: &str) -> R<String> {
        let name = doc_name(name)?;
        if name == MAIN_DOC {
            return self.document(project);
        }
        let file = self.docs_dir(project)?.join(&name);
        check(file.exists(), "Document not found")?;
        Ok(std::fs::read_to_string(file)?)
    }

    pub fn save_doc(&self, project: &str, name: &str, content: &str) -> R<String> {
        let name = doc_name(name)?;
        check(content.chars().count() <= DOC_MAX, "Document is too large (max 500000 characters)")?;
        if name == MAIN_DOC {
            atomic_write(&self.project_dir(project)?.join(MAIN_DOC), content.as_bytes())?;
            self.journal(project, json!({ "kind": "document", "summary": "Updated document.md" }))?;
            return Ok(name);
        }
        let file = self.docs_dir(project)?.join(&name);
        let exists = file.exists();
        check(exists || self.list_docs(project)?.len() < 200, "Too many documents (max 200)")?;
        atomic_write(&file, content.as_bytes())?;
        let verb = if exists { "Updated" } else { "Created" };
        self.journal(project, json!({ "kind": "document", "summary": format!("{verb} docs/{name}") }))?;
        Ok(name)
    }

    pub fn delete_doc(&self, project: &str, name: &str) -> R<()> {
        let name = doc_name(name)?;
        check(name != MAIN_DOC, "The main document cannot be deleted")?;
        let file = self.docs_dir(project)?.join(&name);
        check(file.exists(), "Document not found")?;
        // Dokumen yang dihapus disimpan sebagai cadangan, sama seperti v1.
        let target = self.project_dir(project)?.join("backups").join("deleted-docs").join(format!("{}-{}", now_ms(), name));
        std::fs::create_dir_all(target.parent().unwrap())?;
        std::fs::rename(&file, &target)?;
        self.update(project, |s| {
            if let Some(list) = s.get_mut("pinnedDocs").and_then(|v| v.as_array_mut()) {
                list.retain(|v| v.as_str() != Some(name.as_str()));
            }
        })?;
        self.journal(project, json!({ "kind": "document", "summary": format!("Deleted docs/{name}") }))?;
        Ok(())
    }

    pub fn pin_doc(&self, project: &str, name: &str, pinned: bool) -> R<()> {
        let name = doc_name(name)?;
        check(self.list_docs(project)?.iter().any(|d| d["name"] == name.as_str()), "Document not found")?;
        let current = self.pinned_docs(project)?;
        self.update(project, |s| {
            let mut list: Vec<String> = current.into_iter().filter(|n| n != &name).collect();
            if pinned {
                list.push(name.clone());
            }
            s["pinnedDocs"] = json!(list);
            s["pinnedAt"] = json!(now_iso());
        })
    }

    pub fn backup(&self, project: &str, id: &str, value: &Json) -> R<()> {
        let file = self.project_dir(project)?.join("backups").join(format!("{}.json", safe_id(id)?));
        Ok(write_json(&file, value)?)
    }

    pub fn chats_dir(&self, project: &str) -> R<PathBuf> {
        let dir = self.project_dir(project)?.join("chats");
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    pub fn proposals_file(&self, project: &str) -> R<PathBuf> {
        Ok(self.project_dir(project)?.join("proposals.json"))
    }
}

/// Penanda waktu: dipakai untuk Value yang mungkin hilang.
pub fn str_or<'a>(value: &'a Value, default: &'a str) -> &'a str {
    value.as_str().unwrap_or(default)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> (Store, PathBuf) {
        let dir = std::env::temp_dir().join(format!("pn2-store-{}", new_id()));
        (Store::open(&dir).unwrap(), dir)
    }

    #[test]
    fn token_and_docs() {
        let (store, dir) = temp();
        assert_eq!(store.token.len(), 64);
        let again = Store::open(&dir).unwrap();
        assert_eq!(again.token, store.token, "token tetap sama setelah dibuka ulang");
        assert!(store.document("place_1").unwrap().contains("ProNesiaCLI Project"));
        assert_eq!(store.save_doc("place_1", "Notes", "hai").unwrap(), "Notes.md");
        assert_eq!(store.read_doc("place_1", "Notes.md").unwrap(), "hai");
        assert!(doc_name("../x.md").is_err());
        assert!(doc_name(".hidden").is_err());
        let docs = store.list_docs("place_1").unwrap();
        assert_eq!(docs.len(), 2);
        assert_eq!(docs[0]["main"], true);
        store.pin_doc("place_1", "Notes.md", true).unwrap();
        assert!(store.pinned_docs("place_1").unwrap().contains(&"Notes.md".to_string()));
        store.delete_doc("place_1", "Notes.md").unwrap();
        assert!(store.read_doc("place_1", "Notes.md").is_err());
        assert!(dir.join("projects/place_1/backups/deleted-docs").read_dir().unwrap().count() == 1);
        assert!(store.document("place_1").is_ok());
        assert!(store.project_dir("../evil").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn journal_updates_recent_section() {
        let (store, dir) = temp();
        store.journal("p", json!({ "kind": "change", "status": "applied", "summary": "Tambah <Shop>" })).unwrap();
        store.journal("p", json!({ "kind": "change", "status": "applied", "summary": "Kedua" })).unwrap();
        let doc = store.document("p").unwrap();
        assert_eq!(doc.matches(RECENT_START).count(), 1);
        assert!(doc.contains("Tambah  Shop "));
        assert!(doc.contains("Kedua"));
        assert_eq!(store.history("p", 10).unwrap()[0]["summary"], "Kedua");
        let _ = std::fs::remove_dir_all(dir);
    }
}
