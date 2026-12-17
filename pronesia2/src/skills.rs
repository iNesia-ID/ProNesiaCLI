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
            && segments.iter().all(|s| !s.is_empty() && *s != "." && *s != ".." && s.chars().all(|c| c.is_alphanumeric() || "_.- ".contains(c))),
        "Use a relative skill file path without traversal",
    )?;
    check(skill["local"] != true, "Custom skills only contain SKILL.md")?;
    if skill["bundled"] == true {
        let refs = skill["references"].as_array().cloned().unwrap_or_default();
        check(refs.iter().any(|r| r == relative), "Unknown file for this skill")?;
        return Ok(BUNDLED.get_file(format!("{key}/{relative}")).and_then(|f| f.contents_utf8()).unwrap_or("").to_string());
    }
    // Skill dari GitHub: hanya file yang sudah diunduh v1 yang tersedia di v2.
    let commit = skill["commit"].as_str().unwrap_or("");
    let target = folder(store, project, key)?.join("resources").join(commit).join(relative);
    std::fs::read_to_string(target).map_err(|_| ApiError::bad("This skill file has not been downloaded yet. Open it once in ProNesiaCLI v1."))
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
}
