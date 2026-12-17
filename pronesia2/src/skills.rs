//! Skill: bawaan (dibundel ke dalam exe dari folder skills/ repo) dan skill buatan sendiri per place.
//! Format state.skills dan folder projects/<id>/skills/<key>/SKILL.md sama dengan v1.
use crate::store::Store;
use crate::util::*;
use include_dir::{include_dir, Dir};
use serde_json::{json, Value};

static BUNDLED: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/../skills");
pub const LOCAL_MAX: usize = 60_000;

/// Ambil name/description dari front matter YAML sederhana (sama dengan skillMetadata v1).
pub fn metadata(content: &str) -> (String, String) {
    let front = content.strip_prefix("---").and_then(|rest| rest.split_once("\n---").map(|(f, _)| f.to_string())).unwrap_or_default();
    let field = |name: &str| -> Option<String> {
        let lines: Vec<&str> = front.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            if let Some(value) = line.strip_prefix(&format!("{name}:")) {
                let value = value.trim();
                if value.starts_with('>') || value.starts_with('|') {
                    let mut parts = Vec::new();
                    for next in &lines[i + 1..] {
                        if !next.is_empty() && !next.starts_with(char::is_whitespace) {
                            break;
                        }
                        parts.push(next.trim());
                    }
                    let joined = if value.starts_with('>') { parts.join(" ") } else { parts.join("\n") };
                    return Some(joined.trim().to_string());
                }
                let unquoted = serde_json::from_str::<String>(value).unwrap_or_else(|_| value.trim_matches(|c| c == '"' || c == '\'').to_string());
                return Some(unquoted);
            }
        }
        None
    };
    let name = field("name").unwrap_or_else(|| "Imported skill".into());
    let description = field("description")
        .or_else(|| content.lines().find(|l| l.starts_with("# ")).map(|l| l[2..].to_string()))
        .unwrap_or_else(|| "Read SKILL.md for instructions".into());
    (name.chars().take(120).collect(), description.chars().take(400).collect())
}

fn split_body(content: &str) -> String {
    if let Some(rest) = content.strip_prefix("---") {
        if let Some((_, body)) = rest.split_once("\n---") {
            return body.trim_start_matches(['\r', '\n']).trim_start().to_string();
        }
    }
    content.to_string()
}

/// Berkas teks yang dibundel (path relatif terhadap folder skills/ repo).
pub fn bundled_text(path: &str) -> Option<&'static str> {
    BUNDLED.get_file(path).and_then(|f| f.contents_utf8())
}

/// Nama berkas di satu folder bundel, urut.
pub fn bundled_names(dir: &str) -> Vec<String> {
    let mut names: Vec<String> =
        BUNDLED.get_dir(dir).map(|d| d.files().filter_map(|f| f.path().file_name()?.to_str().map(String::from)).collect()).unwrap_or_default();
    names.sort();
    names
}

pub fn bundled() -> Vec<Value> {
    let mut rows = Vec::new();
    for dir in BUNDLED.dirs() {
        let id = dir.path().file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        let Some(file) = BUNDLED.get_file(format!("{id}/SKILL.md")) else { continue };
        let (name, description) = metadata(file.contents_utf8().unwrap_or(""));
        let mut references: Vec<String> = BUNDLED
            .get_dir(format!("{id}/references"))
            .map(|d| d.files().filter_map(|f| f.path().file_name()?.to_str().map(|n| format!("references/{n}"))).filter(|n| n.ends_with(".md")).collect())
            .unwrap_or_default();
        references.sort();
        rows.push(json!({ "id": id, "name": name, "description": description, "source": "bundled", "commit": "", "bundled": true, "references": references }));
    }
    rows.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    rows
}

fn slug(value: &str) -> String {
    let mut out = String::new();
    for c in value.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out: String = out.trim_matches('-').chars().take(60).collect();
    if out.is_empty() {
        "skill".into()
    } else {
        out
    }
}

pub fn list(store: &Store, project: &str) -> R<Vec<Value>> {
    let state = store.state(project)?;
    let switches = state["bundledSkills"].clone();
    let mut rows: Vec<Value> = bundled()
        .into_iter()
        .map(|mut s| {
            let id = s["id"].as_str().unwrap_or("").to_string();
            s["enabled"] = json!(switches[&id] != json!(false));
            s
        })
        .collect();
    rows.extend(state["skills"].as_array().cloned().unwrap_or_default());
    Ok(rows)
}

fn folder(store: &Store, project: &str, key: &str) -> R<std::path::PathBuf> {
    Ok(store.project_dir(project)?.join("skills").join(safe_id(key)?))
}

/// Isi SKILL.md lengkap (untuk tombol Baca di UI), tidak peduli nyala/mati.
pub fn content(store: &Store, project: &str, key: &str) -> R<String> {
    let skill = list(store, project)?.into_iter().find(|s| s["id"] == key).ok_or_else(|| ApiError::bad("Skill not found"))?;
    if skill["bundled"] == true {
        return Ok(BUNDLED.get_file(format!("{key}/SKILL.md")).and_then(|f| f.contents_utf8()).unwrap_or("").to_string());
    }
    std::fs::read_to_string(folder(store, project, key)?.join("SKILL.md")).map_err(|_| ApiError::bad("Skill file missing"))
}

/// Untuk tool AI read_skill: hanya skill yang menyala.
pub fn read(store: &Store, project: &str, key: &str) -> R<String> {
    let skill = list(store, project)?.into_iter().find(|s| s["id"] == key && s["enabled"] == true).ok_or_else(|| ApiError::bad("Skill missing or disabled"))?;
    let body = content(store, project, key)?;
    let refs: Vec<String> = skill["references"].as_array().map(|r| r.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
    Ok(if skill["bundled"] == true && !refs.is_empty() { format!("{body}\n\n(Reference files for read_skill_file: {})", refs.join(", ")) } else { body })
}

pub fn read_file(store: &Store, project: &str, key: &str, relative: &str) -> R<String> {
    if relative == "SKILL.md" {
        return read(store, project, key);
    }
    let skill = list(store, project)?.into_iter().find(|s| s["id"] == key && s["enabled"] == true).ok_or_else(|| ApiError::bad("Skill missing or disabled"))?;
    let segments: Vec<&str> = relative.split('/').collect();
    check(
        relative.len() <= 500
            && segments.len() <= 12
            && segments.iter().all(|s| {
                let lower = s.to_ascii_lowercase();
                let stem = lower.split('.').next().unwrap_or("");
                let reserved = ["con", "prn", "aux", "nul"].contains(&stem)
                    || ((stem.starts_with("com") || stem.starts_with("lpt")) && stem.len() == 4 && stem[3..].chars().all(|c| ('1'..='9').contains(&c)));
                !s.is_empty()
                    && *s != "."
                    && *s != ".."
                    && !s.ends_with('.')
                    && !s.ends_with(' ')
                    && !reserved
                    && s.chars().all(|c| c.is_ascii_alphanumeric() || "_.- ".contains(c))
            }),
        "Use a relative skill file path without traversal",
    )?;
    check(skill["local"] != true, "Custom skills only contain SKILL.md")?;
    if skill["bundled"] == true {
        let refs = skill["references"].as_array().cloned().unwrap_or_default();
        check(refs.iter().any(|r| r == relative), "Unknown file for this skill")?;
        return Ok(BUNDLED.get_file(format!("{key}/{relative}")).and_then(|f| f.contents_utf8()).unwrap_or("").to_string());
    }
    // Skill dari GitHub: berkas yang sudah diunduh (oleh v1 atau v2) dibaca dari disk; sisanya diunduh oleh GitHub::read_file.
    let commit = skill["commit"].as_str().unwrap_or("");
    check(is_commit(commit), "Invalid pinned skill commit")?;
    let target = folder(store, project, key)?.join("resources").join(commit).join(relative);
    std::fs::read_to_string(target).map_err(|_| ApiError::bad(NOT_DOWNLOADED))
}

pub fn save_local(store: &Store, project: &str, input: &Value, author: &str) -> R<Value> {
    let name = clip(input["name"].as_str().unwrap_or("").trim(), 120);
    let description = clip(input["description"].as_str().unwrap_or("").trim(), 400).replace(['\r', '\n'], " ");
    let instructions = input["instructions"].as_str().unwrap_or("").to_string();
    check(!name.is_empty(), "Skill name required")?;
    check(!description.is_empty(), "Describe when the AI should use this skill (one sentence)")?;
    check(instructions.trim().len() >= 10, "Write the skill instructions (at least a few lines)")?;
    check(instructions.len() <= LOCAL_MAX && !instructions.contains('\0'), "Skill instructions are too long or invalid")?;
    let state = store.state(project)?;
    let existing = input["id"].as_str().and_then(|id| state["skills"].as_array().and_then(|l| l.iter().find(|s| s["id"] == id).cloned()));
    if let Some(id) = input["id"].as_str() {
        check(!bundled().iter().any(|b| b["id"] == id), "Built-in skills cannot be edited; create a new custom skill instead")?;
        let existing = existing.as_ref().ok_or_else(|| ApiError::bad("Skill not found"))?;
        check(existing["local"] == true, "Only custom skills can be edited here")?;
    }
    let key = match &existing {
        Some(e) => e["id"].as_str().unwrap_or("").to_string(),
        None => {
            let taken: Vec<String> = list(store, project)?.iter().filter_map(|s| s["id"].as_str().map(String::from)).collect();
            let base = slug(&name);
            let mut key = base.clone();
            let mut n = 2;
            while taken.contains(&key) {
                key = format!("{base}-{n}");
                n += 1;
            }
            key
        }
    };
    safe_id(&key)?;
    let file = format!("---\nname: {}\ndescription: {}\n---\n\n{}\n", serde_json::to_string(&name)?, serde_json::to_string(&description)?, instructions.trim());
    atomic_write(&folder(store, project, &key)?.join("SKILL.md"), file.as_bytes())?;
    let now = now_iso();
    let enabled = match (&existing, input.get("enabled")) {
        (_, Some(Value::Bool(b))) => *b,
        (Some(e), _) => e["enabled"] != false,
        (None, _) => true,
    };
    let entry = json!({
        "id": key, "name": name, "description": description, "source": if author == "ai" { "ai" } else { "local" },
        "commit": "", "local": true, "enabled": enabled,
        "installedAt": existing.as_ref().and_then(|e| e["installedAt"].as_str().map(String::from)).unwrap_or_else(|| now.clone()),
        "updatedAt": now, "author": existing.as_ref().and_then(|e| e["author"].as_str().map(String::from)).unwrap_or_else(|| author.to_string()),
        "mode": "local",
    });
    let saved = entry.clone();
    store.update(project, |s| {
        let list = s["skills"].as_array_mut().unwrap();
        list.retain(|x| x["id"] != saved["id"]);
        list.push(saved);
    })?;
    let verb = if existing.is_some() { "Edited" } else { "Created" };
    store.journal(project, json!({ "kind": "skill", "summary": format!("{verb} skill {name}{}", if author == "ai" { " (AI)" } else { "" }) }))?;
    Ok(entry)
}

pub fn local_source(store: &Store, project: &str, key: &str) -> R<Value> {
    let state = store.state(project)?;
    let skill = state["skills"].as_array().and_then(|l| l.iter().find(|s| s["id"] == key).cloned()).filter(|s| s["local"] == true);
    let skill = skill.ok_or_else(|| ApiError::bad("Only custom skills can be edited"))?;
    let body = split_body(&std::fs::read_to_string(folder(store, project, key)?.join("SKILL.md"))?);
    Ok(json!({ "id": key, "name": skill["name"], "description": skill["description"], "instructions": body, "enabled": skill["enabled"] }))
}

pub fn toggle(store: &Store, project: &str, key: &str, enabled: bool) -> R<()> {
    if bundled().iter().any(|b| b["id"] == key) {
        return store.update(project, |s| {
            if !s["bundledSkills"].is_object() {
                s["bundledSkills"] = json!({});
            }
            s["bundledSkills"][key] = json!(enabled);
        });
    }
    let found = store.update(project, |s| {
        let list = s["skills"].as_array_mut().unwrap();
        match list.iter_mut().find(|x| x["id"] == key) {
            Some(skill) => {
                skill["enabled"] = json!(enabled);
                true
            }
            None => false,
        }
    })?;
    check(found, "Skill not found")
}

pub fn remove(store: &Store, project: &str, key: &str) -> R<()> {
    check(!bundled().iter().any(|b| b["id"] == key), "Built-in skills cannot be removed; switch them off instead")?;
    let target = folder(store, project, key)?;
    let _ = std::fs::remove_dir_all(target);
    store.update(project, |s| s["skills"].as_array_mut().unwrap().retain(|x| x["id"] != key))?;
    store.journal(project, json!({ "kind": "skill", "summary": format!("Removed skill {key}") }))?;
    Ok(())
}

/// Indeks pendek skill yang menyala, dikirim bersama setiap permintaan AI.
pub fn index(store: &Store, project: &str) -> R<String> {
    let rows: Vec<String> = list(store, project)?
        .iter()
        .filter(|s| s["enabled"] == true)
        .map(|s| {
            let description = s["description"].as_str().unwrap_or("");
            let first = description.split(". ").next().unwrap_or(description);
            format!("- {}: {}", s["id"].as_str().unwrap_or(""), clip(first, 170))
        })
        .collect();
    Ok(rows.join("\n"))
}

// ---------- Skill dari GitHub (sama dengan v1: pratinjau dulu, lalu pasang dalam keadaan mati) ----------

/// Batas satu unduhan (SKILL.md atau berkas pendukung), sama dengan v1.
const GITHUB_MAX: usize = 300_000;
/// Pratinjau berlaku 10 menit.
const PREVIEW_TTL_MS: i64 = 600_000;

/// Sumber skill: https://github.com/owner/repo[/tree|blob/ref/folder…[/SKILL.md]].
#[derive(Debug, PartialEq)]
pub struct Source {
    pub owner: String,
    pub repo: String,
    pub reference: String,
    pub folder: String,
}

fn bad_segment(segment: &str) -> bool {
    segment.is_empty() || segment == "." || segment == ".." || segment.contains('\\') || segment.contains('/')
}

pub fn parse_source(source: &str) -> R<Source> {
    check(source.len() <= 2000, "Use an https://github.com URL")?;
    let url = reqwest::Url::parse(source.trim()).map_err(|_| ApiError::bad("Use an https://github.com URL"))?;
    check(
        url.scheme() == "https" && url.host_str() == Some("github.com") && url.username().is_empty() && url.password().is_none() && url.port().is_none(),
        "Use an https://github.com URL",
    )?;
    let mut parts: Vec<String> = Vec::new();
    for raw in url.path().trim_end_matches('/').split('/').skip(1) {
        let decoded = percent_decode(raw).ok_or_else(|| ApiError::bad("Invalid GitHub URL"))?;
        parts.push(decoded);
    }
    let get = |i: usize| parts.get(i).cloned().unwrap_or_default();
    let (owner, repo, kind, reference) = (get(0), get(1), get(2), get(3));
    let repo_ok = |s: &str, dots: bool| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || (dots && c == '.'));
    check(repo_ok(&owner, false) && repo_ok(&repo, true), "Invalid GitHub repository")?;
    check(kind.is_empty() || kind == "tree" || kind == "blob", "Use repository, tree, or SKILL.md URL")?;
    if !kind.is_empty() {
        check(!reference.is_empty(), "Missing branch or commit")?;
    }
    let mut rest: Vec<String> = parts.iter().skip(4).cloned().collect();
    if kind == "blob" {
        check(rest.pop().as_deref() == Some("SKILL.md"), "Blob URL must point to SKILL.md")?;
    }
    check(!rest.iter().any(|p| bad_segment(p)), "Invalid skill folder")?;
    Ok(Source {
        owner,
        repo: repo.strip_suffix(".git").unwrap_or(&repo).to_string(),
        reference: if reference.is_empty() { "HEAD".into() } else { reference },
        folder: rest.join("/"),
    })
}

fn percent_decode(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = raw.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// encodeURIComponent untuk satu segmen path.
fn encode_segment(segment: &str) -> String {
    let mut out = String::new();
    for b in segment.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn encode_path(path: &str) -> String {
    path.split('/').map(encode_segment).collect::<Vec<_>>().join("/")
}

fn is_commit(value: &str) -> bool {
    value.len() == 40 && value.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// Pratinjau dan unduhan skill GitHub. `fake` menggantikan jaringan di tes.
#[derive(Default)]
pub struct GitHub {
    previews: std::sync::Mutex<std::collections::HashMap<String, Value>>,
    http: std::sync::OnceLock<reqwest::Client>,
    pub fake: std::sync::Mutex<Option<crate::robloxdocs::FakeFetch>>,
}

impl GitHub {
    async fn fetch(&self, url: &str) -> R<String> {
        let fake = self.fake.lock().unwrap().clone();
        let (status, body) = match fake {
            Some(fake) => fake(url).map_err(|e| ApiError::bad(format!("Could not reach GitHub: {e}")))?,
            None => {
                let http = self.http.get_or_init(|| {
                    reqwest::Client::builder()
                        .timeout(std::time::Duration::from_secs(20))
                        .redirect(reqwest::redirect::Policy::none())
                        .build()
                        .unwrap_or_default()
                });
                let mut response = http
                    .get(url)
                    .header("User-Agent", "ProNesiaCLI/0.1")
                    .header("Accept", "application/vnd.github+json")
                    .send()
                    .await
                    .map_err(|e| ApiError::bad(format!("Could not reach GitHub: {}", e.without_url())))?;
                let status = response.status().as_u16();
                check(response.content_length().unwrap_or(0) as usize <= GITHUB_MAX, "Skill file exceeds 300 KB")?;
                let mut bytes = Vec::new();
                while let Some(chunk) = response.chunk().await.map_err(|e| ApiError::bad(format!("Could not reach GitHub: {}", e.without_url())))? {
                    bytes.extend_from_slice(&chunk);
                    check(bytes.len() <= GITHUB_MAX, "Skill download exceeds 300 KB")?;
                }
                (status, String::from_utf8_lossy(&bytes).into_owned())
            }
        };
        check((200..300).contains(&status), &format!("GitHub returned {status}; check URL/ref or rate limit"))?;
        check(body.len() <= GITHUB_MAX, "Skill download exceeds 300 KB")?;
        Ok(body)
    }

    /// Ambil commit dan SKILL.md, simpan sebagai pratinjau (belum dipasang).
    pub async fn preview(&self, store: &Store, project: &str, source: &str, existing: Option<&str>) -> R<Value> {
        let parsed = parse_source(source)?;
        if let Some(existing) = existing {
            check(list(store, project)?.iter().any(|s| s["id"] == existing && s["source"] == source), "Update source does not match installed skill")?;
        }
        let base = format!("https://api.github.com/repos/{}/{}", parsed.owner, parsed.repo);
        let commit: Value = serde_json::from_str(&self.fetch(&format!("{base}/commits/{}", encode_segment(&parsed.reference))).await?)
            .map_err(|_| ApiError::bad("Unexpected answer from GitHub"))?;
        let sha = commit["sha"].as_str().unwrap_or("").to_string();
        check(is_commit(&sha), "Invalid commit")?;
        let folder = if parsed.folder.is_empty() { String::new() } else { format!("{}/", encode_path(&parsed.folder)) };
        let content = self.fetch(&format!("https://raw.githubusercontent.com/{}/{}/{sha}/{folder}SKILL.md", parsed.owner, parsed.repo)).await?;
        check(!content.is_empty() && !content.contains('\0'), "Invalid SKILL.md")?;
        let (name, description) = metadata(&content);
        let preview = json!({
            "id": new_id(), "project": project, "source": source, "existingId": existing, "commit": sha, "content": content,
            "name": name, "description": description, "expires": now_ms() + PREVIEW_TTL_MS,
        });
        let mut previews = self.previews.lock().unwrap();
        previews.retain(|_, p| p["expires"].as_i64().unwrap_or(0) >= now_ms());
        previews.insert(preview["id"].as_str().unwrap_or("").to_string(), preview.clone());
        Ok(preview)
    }

    /// Pasang pratinjau. Skill baru selalu mati dulu, seperti v1.
    pub fn install(&self, store: &Store, project: &str, preview_id: &str) -> R<Value> {
        let preview = self.previews.lock().unwrap().get(preview_id).cloned();
        let preview = preview
            .filter(|p| p["project"] == project && p["expires"].as_i64().unwrap_or(0) > now_ms())
            .ok_or_else(|| ApiError::bad("Preview expired; preview again"))?;
        let key = match preview["existingId"].as_str() {
            Some(existing) => existing.to_string(),
            None => new_id(),
        };
        safe_id(&key)?;
        atomic_write(&folder(store, project, &key)?.join("SKILL.md"), preview["content"].as_str().unwrap_or("").as_bytes())?;
        let entry = json!({
            "id": key, "name": preview["name"], "description": preview["description"], "source": preview["source"], "commit": preview["commit"],
            "enabled": false, "installedAt": now_iso(), "mode": "lazy-text-resources",
        });
        let saved = entry.clone();
        store.update(project, |s| {
            let list = s["skills"].as_array_mut().unwrap();
            list.retain(|x| x["id"] != saved["id"]);
            list.push(saved);
        })?;
        let verb = if preview["existingId"].is_string() { "Updated" } else { "Installed" };
        store.journal(
            project,
            json!({ "kind": "skill", "summary": format!("{verb} {}", preview["name"].as_str().unwrap_or("")), "commit": preview["commit"] }),
        )?;
        self.previews.lock().unwrap().remove(preview_id);
        Ok(entry)
    }

    /// read_skill_file: berkas pendukung skill GitHub diunduh dari commit yang dipatok lalu disimpan, seperti v1.
    pub async fn read_file(&self, store: &Store, project: &str, key: &str, relative: &str) -> R<String> {
        match read_file(store, project, key, relative) {
            Err(e) if e.message == NOT_DOWNLOADED => {}
            other => return other,
        }
        let skill = list(store, project)?.into_iter().find(|s| s["id"] == key).ok_or_else(|| ApiError::bad("Skill missing or disabled"))?;
        let commit = skill["commit"].as_str().unwrap_or("").to_string();
        let source = parse_source(skill["source"].as_str().unwrap_or(""))?;
        let prefix = if source.folder.is_empty() { String::new() } else { format!("{}/", encode_path(&source.folder)) };
        let content =
            self.fetch(&format!("https://raw.githubusercontent.com/{}/{}/{commit}/{prefix}{}", source.owner, source.repo, encode_path(relative))).await?;
        check(!content.contains('\0') && !content.contains('\u{FFFD}'), "Only UTF-8 text resources are supported")?;
        atomic_write(&folder(store, project, key)?.join("resources").join(&commit).join(relative), content.as_bytes())?;
        Ok(content)
    }
}

const NOT_DOWNLOADED: &str = "This skill file has not been downloaded yet";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_skills_are_embedded() {
        let rows = bundled();
        assert!(rows.len() >= 20, "skill bawaan ikut di dalam exe");
        assert!(rows.iter().any(|s| s["id"] == "roblox-luau"));
    }

    #[test]
    fn custom_skill_lifecycle() {
        let dir = std::env::temp_dir().join(format!("pn2-skill-{}", new_id()));
        let store = Store::open(&dir).unwrap();
        let entry = save_local(
            &store,
            "p",
            &json!({ "name": "Pet follow", "description": "Use for pets: follow player", "instructions": "1. Do this\n2. Then that" }),
            "ai",
        )
        .unwrap();
        assert_eq!(entry["id"], "pet-follow");
        let text = read(&store, "p", "pet-follow").unwrap();
        assert_eq!(metadata(&text).1, "Use for pets: follow player");
        assert_eq!(local_source(&store, "p", "pet-follow").unwrap()["instructions"], "1. Do this\n2. Then that\n");
        toggle(&store, "p", "pet-follow", false).unwrap();
        assert!(read(&store, "p", "pet-follow").is_err());
        toggle(&store, "p", "roblox-luau", false).unwrap();
        assert!(!index(&store, "p").unwrap().contains("roblox-luau"));
        assert!(remove(&store, "p", "roblox-luau").is_err());
        remove(&store, "p", "pet-follow").unwrap();
        assert!(content(&store, "p", "pet-follow").is_err());
        assert!(read_file(&store, "p", "roblox-ui", "../x").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn github_sources_parse_like_v1() {
        let src = parse_source("https://github.com/acme/skills/tree/main/skills/pet-follow").unwrap();
        assert_eq!(src, Source { owner: "acme".into(), repo: "skills".into(), reference: "main".into(), folder: "skills/pet-follow".into() });
        let blob = parse_source("https://github.com/acme/skills.git/blob/v1.2/a%20b/SKILL.md").unwrap();
        assert_eq!((blob.repo.as_str(), blob.reference.as_str(), blob.folder.as_str()), ("skills", "v1.2", "a b"));
        assert_eq!(parse_source("https://github.com/acme/skills/").unwrap().reference, "HEAD");
        // Seperti URL di v1, segmen titik diselesaikan dulu, jadi folder tidak bisa keluar dari repo.
        assert_eq!(parse_source("https://github.com/a/b/tree/main/x/%2E%2E/y").unwrap().folder, "y");
        for bad in [
            "http://github.com/a/b",
            "https://gitlab.com/a/b",
            "https://user@github.com/a/b",
            "https://github.com:8443/a/b",
            "https://github.com/a",
            "https://github.com/a/b/issues/1",
            "https://github.com/a/b/tree",
            "https://github.com/a/b/blob/main/README.md",
            "https://github.com/a/b/tree/main/x%5Cy",
            "not a url",
        ] {
            assert!(parse_source(bad).is_err(), "{bad} ditolak");
        }
    }

    #[tokio::test]
    async fn github_skill_preview_install_and_lazy_files() {
        let dir = std::env::temp_dir().join(format!("pn2-ghskill-{}", new_id()));
        let store = Store::open(&dir).unwrap();
        let github = GitHub::default();
        let sha = "0123456789abcdef0123456789abcdef01234567";
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let log = seen.clone();
        *github.fake.lock().unwrap() = Some(std::sync::Arc::new(move |url: &str| {
            log.lock().unwrap().push(url.to_string());
            match url {
                "https://api.github.com/repos/acme/skills/commits/main" => Ok((200, format!("{{\"sha\":\"{sha}\"}}"))),
                u if u == format!("https://raw.githubusercontent.com/acme/skills/{sha}/skills/pet%20follow/SKILL.md") => {
                    Ok((200, "---\nname: Pet follow\ndescription: Use for pets\n---\n\nSteps".into()))
                }
                u if u == format!("https://raw.githubusercontent.com/acme/skills/{sha}/skills/pet%20follow/references/a.md") => Ok((200, "ref".into())),
                _ => Ok((404, String::new())),
            }
        }));
        let source = "https://github.com/acme/skills/tree/main/skills/pet%20follow";
        let preview = github.preview(&store, "p", source, None).await.unwrap();
        assert_eq!((preview["name"].as_str(), preview["commit"].as_str()), (Some("Pet follow"), Some(sha)));
        assert!(github.install(&store, "q", preview["id"].as_str().unwrap()).is_err(), "pratinjau terikat ke place");
        let entry = github.install(&store, "p", preview["id"].as_str().unwrap()).unwrap();
        assert_eq!(entry["enabled"], false, "skill GitHub dipasang mati");
        assert!(github.install(&store, "p", preview["id"].as_str().unwrap()).is_err(), "pratinjau sekali pakai");
        let key = entry["id"].as_str().unwrap().to_string();
        assert!(content(&store, "p", &key).unwrap().contains("Steps"));
        assert!(read(&store, "p", &key).is_err(), "mati sampai dinyalakan");
        toggle(&store, "p", &key, true).unwrap();
        assert_eq!(github.read_file(&store, "p", &key, "references/a.md").await.unwrap(), "ref");
        let calls = seen.lock().unwrap().len();
        assert_eq!(github.read_file(&store, "p", &key, "references/a.md").await.unwrap(), "ref");
        assert_eq!(seen.lock().unwrap().len(), calls, "berkas pendukung disimpan setelah unduhan pertama");
        assert!(github.read_file(&store, "p", &key, "references/missing.md").await.is_err());
        assert!(github.read_file(&store, "p", &key, "../x").await.is_err());
        assert!(github.read_file(&store, "p", &key, "con.md").await.is_err());
        // Cek pembaruan hanya dari sumber yang sama.
        assert!(github.preview(&store, "p", "https://github.com/acme/other", Some(&key)).await.is_err());
        let update = github.preview(&store, "p", source, Some(&key)).await.unwrap();
        assert_eq!(github.install(&store, "p", update["id"].as_str().unwrap()).unwrap()["id"], key.as_str());
        assert_eq!(list(&store, "p").unwrap().iter().filter(|s| s["id"] == key.as_str()).count(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
