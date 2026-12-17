//! Aturan yang selalu diberikan ke AI, sama dengan memory.mjs v1: aturan global (global-rules.md di folder data,
//! untuk semua place di PC ini), AGENTS.md (atau CLAUDE.md) dari folder proyek Rojo place ini, dan dokumen yang
//! disematkan di tab Docs. Dipakai tab AI, sub-agen, `pronesia2 ask` dan berkas konteks CLI di terminal.
use crate::store::Store;
use crate::util::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Batas aturan global (sama dengan RULES_LIMIT v1).
pub const RULES_LIMIT: usize = 20_000;
/// Batas satu dokumen yang disematkan dan totalnya (PINNED_LIMIT / PINNED_TOTAL v1).
const PINNED_LIMIT: usize = 12_000;
const PINNED_TOTAL: usize = 30_000;
const REPO_FILES: [&str; 2] = ["AGENTS.md", "CLAUDE.md"];

pub fn global_rules(store: &Store) -> String {
    store.global_rules()
}

/// Simpan aturan global; kosong = berkas dihapus.
pub fn save_global_rules(store: &Store, value: &str) -> R<String> {
    check(value.chars().count() <= RULES_LIMIT, &format!("Global rules: max {RULES_LIMIT} characters"))?;
    let content = value.replace("\r\n", "\n").trim().to_string();
    let file = store.root.join("global-rules.md");
    if content.is_empty() {
        let _ = std::fs::remove_file(file);
    } else {
        atomic_write(&file, format!("{content}\n").as_bytes())?;
    }
    Ok(content)
}

/// Folder proyek Rojo place ini (hanya di PC ini, tidak pernah ikut ke map).
pub fn rojo_folder(store: &Store, project: &str) -> R<String> {
    Ok(store.state(project)?["rojoFolder"].as_str().unwrap_or("").to_string())
}

fn absolute(path: &str) -> bool {
    let p = Path::new(path);
    // Path Windows seperti C:\game juga diterima saat tes berjalan di Linux.
    p.is_absolute() || (path.len() > 2 && path.as_bytes()[1] == b':' && path.as_bytes()[0].is_ascii_alphabetic() && "\\/".contains(&path[2..3]))
}

/// Atur folder Rojo; kosong = hapus. Folder data ProNesia sendiri ditolak (AGENTS.md di sana ditulis aplikasi ini).
pub fn set_rojo_folder(store: &Store, project: &str, value: &str) -> R<String> {
    check(value.chars().count() <= 1000, "Rojo folder: max 1000 characters")?;
    let folder = value.trim().trim_matches('"').to_string();
    let folder = if folder.is_empty() {
        String::new()
    } else {
        check(absolute(&folder), "Rojo folder must be a full path, for example C:\\Users\\me\\my-game")?;
        let path = PathBuf::from(&folder);
        check(path.is_dir(), &format!("Folder not found: {folder}"))?;
        let resolved = std::fs::canonicalize(&path).unwrap_or(path.clone());
        let root = std::fs::canonicalize(&store.root).unwrap_or(store.root.clone());
        check(!resolved.starts_with(&root), "Pick the folder of your Rojo project, not a ProNesiaCLI data folder")?;
        // Simpan seperti yang diketik pengguna (tanpa awalan \\?\ dari canonicalize di Windows).
        folder.trim_end_matches(['\\', '/']).to_string()
    };
    let saved = folder.clone();
    store.update(project, |s| {
        if saved.is_empty() {
            if let Some(map) = s.as_object_mut() {
                map.remove("rojoFolder");
            }
        } else {
            s["rojoFolder"] = json!(saved);
        }
    })?;
    Ok(folder)
}

/// AGENTS.md (atau CLAUDE.md) dari folder Rojo: None kalau folder belum diatur.
pub fn repo_rules(store: &Store, project: &str) -> R<Option<Value>> {
    let folder = rojo_folder(store, project)?;
    if folder.is_empty() {
        return Ok(None);
    }
    for name in REPO_FILES {
        let file = Path::new(&folder).join(name);
        if !file.is_file() {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&file) else { continue };
        let raw = raw.trim_start_matches('\u{feff}').to_string();
        let size = raw.chars().count();
        let content = if size > PINNED_LIMIT { format!("{}\n…(truncated, {size} characters in {name})", clip(&raw, PINNED_LIMIT)) } else { raw };
        return Ok(Some(json!({ "folder": folder, "file": name, "size": size, "content": content })));
    }
    Ok(Some(json!({ "folder": folder, "file": "", "size": 0, "content": "" })))
}

/// Dokumen yang disematkan (document.md bawaan yang belum diubah dilewati), dengan batas v1.
fn pinned(store: &Store, project: &str) -> R<Vec<(String, String)>> {
    let mut out = Vec::new();
    let mut total = 0;
    for doc in store.list_docs(project)? {
        if doc["pinned"] != true {
            continue;
        }
        let name = doc["name"].as_str().unwrap_or("").to_string();
        let Ok(content) = store.read_doc(project, &name) else { continue };
        if name == crate::store::MAIN_DOC && untouched_template(&content) {
            continue;
        }
        let room = PINNED_LIMIT.min(PINNED_TOTAL.saturating_sub(total));
        if room <= 200 {
            break;
        }
        let cut =
            if content.chars().count() > room { format!("{}\n…(truncated — read_doc(\"{name}\") for the rest)", clip(&content, room)) } else { content };
        total += cut.chars().count();
        out.push((name, cut));
    }
    Ok(out)
}

fn untouched_template(content: &str) -> bool {
    let words: Vec<&str> = content.split_whitespace().collect();
    content.chars().count() < 400
        && words.starts_with(&["#", "ProNesiaCLI", "Project", "##", "Architecture", "Describe", "the", "systems", "in", "this", "project."])
}

/// Bagian aturan untuk prompt AI (memoryRules v1): global, AGENTS.md Rojo, lalu dokumen yang disematkan.
pub fn rules(store: &Store, project: &str) -> Vec<String> {
    let mut out = Vec::new();
    let global = global_rules(store);
    if !global.is_empty() {
        out.push(format!("User's global rules (all places; a place's own rules win when they conflict):\n{global}"));
    }
    if let Ok(Some(repo)) = repo_rules(store, project) {
        let content = repo["content"].as_str().unwrap_or("");
        if !content.is_empty() {
            out.push(format!(
                "{} from this place's Rojo project ({}); follow it for code style and structure:\n{content}",
                repo["file"].as_str().unwrap_or(""),
                repo["folder"].as_str().unwrap_or("")
            ));
        }
    }
    for (name, content) in pinned(store, project).unwrap_or_default() {
        out.push(format!("Project rules from {name} (always follow):\n{content}"));
    }
    out
}

/// Untuk kartu Aturan AI di Pengaturan (rulesView v1).
pub fn view(store: &Store, project: &str) -> R<Value> {
    let repo = repo_rules(store, project)?;
    Ok(json!({
        "global": global_rules(store), "limit": RULES_LIMIT, "file": store.root.join("global-rules.md"),
        "rojoFolder": rojo_folder(store, project)?,
        "agents": repo.map(|r| json!({ "found": r["file"] != "", "file": r["file"], "size": r["size"] })),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_follow_v1_order_and_limits() {
        let dir = std::env::temp_dir().join(format!("pn2-memory-{}", new_id()));
        let store = Store::open(dir.join("data")).unwrap();
        assert!(rules(&store, "p").is_empty(), "document.md bawaan yang belum diubah tidak dikirim");
        save_global_rules(&store, "  Pakai --!strict.\r\nJawab singkat.  ").unwrap();
        assert_eq!(std::fs::read_to_string(store.root.join("global-rules.md")).unwrap(), "Pakai --!strict.\nJawab singkat.\n");
        assert!(save_global_rules(&store, &"x".repeat(RULES_LIMIT + 1)).is_err());

        let rojo = dir.join("game");
        std::fs::create_dir_all(&rojo).unwrap();
        assert!(set_rojo_folder(&store, "p", "relatif/game").is_err());
        assert!(set_rojo_folder(&store, "p", &dir.join("missing").to_string_lossy()).is_err());
        std::fs::create_dir_all(store.root.join("inside")).unwrap();
        assert!(set_rojo_folder(&store, "p", &store.root.join("inside").to_string_lossy()).is_err(), "folder data ditolak");
        set_rojo_folder(&store, "p", &format!("\"{}\"", rojo.to_string_lossy())).unwrap();
        assert_eq!(view(&store, "p").unwrap()["agents"]["found"], false);
        std::fs::write(rojo.join("CLAUDE.md"), "Pakai Knit.").unwrap();
        assert_eq!(repo_rules(&store, "p").unwrap().unwrap()["file"], "CLAUDE.md");
        std::fs::write(rojo.join("AGENTS.md"), "\u{feff}Struktur src/server.").unwrap();
        let view = view(&store, "p").unwrap();
        assert_eq!((view["agents"]["file"].as_str(), view["agents"]["found"].as_bool()), (Some("AGENTS.md"), Some(true)));

        store.save_doc("p", "document.md", "# Game saya\nAturan: semua uang di server.").unwrap();
        let lines = rules(&store, "p");
        assert_eq!(lines.len(), 3);
        assert!(lines[0].starts_with("User's global rules") && lines[0].contains("Jawab singkat."));
        assert!(lines[1].starts_with("AGENTS.md from this place's Rojo project") && lines[1].ends_with("Struktur src/server."));
        assert!(lines[2].starts_with("Project rules from document.md") && lines[2].contains("semua uang di server"));

        set_rojo_folder(&store, "p", "").unwrap();
        assert!(repo_rules(&store, "p").unwrap().is_none());
        save_global_rules(&store, "").unwrap();
        assert!(!store.root.join("global-rules.md").exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
