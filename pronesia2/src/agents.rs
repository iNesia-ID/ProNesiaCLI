//! Sub-agen: agen anak dengan konteks sendiri, didefinisikan sebagai berkas Markdown seperti skill. Sama dengan v1:
//! definisi bawaan dari `bridge/agents/*.md` (Penjelajah, Peninjau, Pembangun), buatan pengguna di
//! `<data>/agents/*.md` (semua place di PC ini), dan daftar yang dimatikan di `<data>/agents.json`. Agen utama di tab
//! AI memakainya lewat tool `delegate`; loop anaknya ada di ai.rs.
use crate::store::Store;
use crate::util::*;
use include_dir::{include_dir, Dir};
use serde_json::{json, Value};
use std::path::PathBuf;

static BUNDLED: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/../bridge/agents");

pub const AGENT_MAX: usize = 30_000;
pub const MAX_CUSTOM: usize = 30;
pub const DEFAULT_STEPS: usize = 30;
pub const REPORT_MAX: usize = 12_000;
/// Id lama berbahasa Inggris tetap berarti agen bawaan (chat lama, agents.json lama, model yang masih menyebutnya).
pub const ALIASES: &[(&str, &str)] = &[("explorer", "penjelajah"), ("reviewer", "peninjau"), ("builder", "pembangun")];

#[derive(Clone, Debug)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub description: String,
    /// read atau write
    pub access: String,
    pub tools: Vec<String>,
    pub skills: Vec<String>,
    pub steps: usize,
    pub body: String,
    /// built-in atau custom
    pub source: String,
    pub broken: bool,
    pub enabled: bool,
}

impl Agent {
    pub fn writes(&self) -> bool {
        self.access == "write"
    }

    pub fn json(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "description": self.description, "access": self.access, "tools": self.tools, "skills": self.skills,
                "steps": self.steps, "source": self.source, "broken": self.broken, "enabled": self.enabled })
    }
}

pub fn canonical(id: &str) -> String {
    let key = id.trim().to_lowercase();
    ALIASES.iter().find(|(old, _)| *old == key).map(|(_, new)| new.to_string()).unwrap_or(key)
}

fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && id.len() <= 41
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn list_field(value: &str) -> Vec<String> {
    value.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()
}

/// Front matter: beberapa baris "key: value" (bagian kecil YAML, seperti SKILL.md). Nilai boleh diberi tanda kutip.
pub fn parse(content: &str, id: &str) -> R<Agent> {
    check(content.chars().count() <= AGENT_MAX && !content.contains('\0'), &format!("An agent definition can be up to {AGENT_MAX} characters"))?;
    let normalized = content.replace("\r\n", "\n");
    let rest = normalized.strip_prefix("---\n").ok_or_else(|| ApiError::bad("Start the agent with front matter: ---, name:, description:, access:, ---"))?;
    let end = rest.find("\n---").ok_or_else(|| ApiError::bad("Start the agent with front matter: ---, name:, description:, access:, ---"))?;
    let front = &rest[..end];
    let body = rest[end + 4..].trim().to_string();
    let mut fields = std::collections::HashMap::new();
    for line in front.lines() {
        if let Some((key, value)) = line.split_once(':') {
            let key = key.trim().to_lowercase();
            if !key.is_empty() && key.chars().all(|c| c.is_ascii_alphabetic() || c == '_') {
                let value = value.trim();
                let unquoted = if value.len() >= 2 && ((value.starts_with('"') && value.ends_with('"')) || (value.starts_with('\'') && value.ends_with('\''))) {
                    &value[1..value.len() - 1]
                } else {
                    value
                };
                fields.insert(key, unquoted.to_string());
            }
        }
    }
    let field = |k: &str| fields.get(k).cloned().unwrap_or_default();
    let squash = |s: String| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = squash(field("name")).chars().take(60).collect();
    check(!name.is_empty(), "The agent needs a name (name: ...)")?;
    let description: String = squash(field("description")).chars().take(400).collect();
    check(!description.is_empty(), &format!("Agent \"{name}\": write one sentence about when to use it (description: ...)"))?;
    let access = if field("access").is_empty() { "read".to_string() } else { field("access").to_lowercase() };
    check(access == "read" || access == "write", &format!("Agent \"{name}\": access must be read or write"))?;
    let tools = list_field(if field("tools").is_empty() { "*" } else { fields.get("tools").map(|s| s.as_str()).unwrap_or("*") });
    check(
        tools.len() <= 60 && tools.iter().all(|t| t.len() <= 80 && t.chars().all(|c| c.is_ascii_alphanumeric() || "_.*-".contains(c))),
        &format!("Agent \"{name}\": tools is a comma list of tool names or patterns such as roblox_*"),
    )?;
    let skills = list_field(&field("skills"));
    check(
        skills.len() <= 6 && skills.iter().all(|s| s.len() <= 100 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')),
        &format!("Agent \"{name}\": skills is a comma list of up to 6 skill ids"),
    )?;
    let steps = if field("steps").is_empty() { DEFAULT_STEPS } else { field("steps").parse::<usize>().unwrap_or(0) };
    check((1..=60).contains(&steps), &format!("Agent \"{name}\": steps must be 1-60"))?;
    check(body.chars().count() >= 20, &format!("Agent \"{name}\": write its instructions under the front matter"))?;
    Ok(Agent { id: id.to_string(), name, description, access, tools, skills, steps, body, source: String::new(), broken: false, enabled: true })
}

/// Apakah nama tool cocok dengan daftar tool agen ("*", nama persis, atau pola seperti roblox_*).
pub fn allows(agent: &Agent, tool: &str) -> bool {
    crate::tools::names_for(tool).iter().any(|tool| agent.tools.iter().any(|pattern| glob(&pattern.to_lowercase(), &tool.to_lowercase())))
}

fn glob(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let mut rest = text;
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            match rest.strip_prefix(part) {
                Some(r) => rest = r,
                None => return false,
            }
        } else if i == parts.len() - 1 {
            return rest.ends_with(part);
        } else {
            match rest.find(part) {
                Some(at) => rest = &rest[at + part.len()..],
                None => return false,
            }
        }
    }
    true
}

pub fn template() -> &'static str {
    "---\nname: Auditor script\ndescription: Memeriksa setiap script untuk API usang (wait, spawn, delay) dan mendaftar apa yang perlu diganti.\naccess: read\ntools: *\nskills: roblox-luau\nsteps: 30\n---\n\nKamu mengaudit script di place ini.\n\n1. Cari script dengan search_scripts untuk wait(, spawn(, delay(.\n2. Baca hanya baris di sekitar setiap temuan.\n3. Laporkan setiap temuan sebagai: path:baris, apa yang salah, penggantinya (task.wait, task.spawn, task.delay).\n"
}

fn folder(store: &Store) -> PathBuf {
    store.root.join("agents")
}

fn settings_file(store: &Store) -> PathBuf {
    store.root.join("agents.json")
}

fn disabled(store: &Store) -> Vec<String> {
    read_json(&settings_file(store), json!({ "disabled": [] }))["disabled"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).map(canonical).collect())
        .unwrap_or_default()
}

pub fn bundled() -> Vec<Agent> {
    let mut files: Vec<_> = BUNDLED.files().filter(|f| f.path().extension().and_then(|e| e.to_str()) == Some("md")).collect();
    files.sort_by_key(|f| f.path().to_path_buf());
    files
        .iter()
        .filter_map(|f| {
            let id = f.path().file_stem()?.to_str()?.to_string();
            let mut agent = parse(f.contents_utf8()?, &id).ok()?;
            agent.source = "built-in".into();
            valid_id(&id).then_some(agent)
        })
        .collect()
}

/// Id yang tidak boleh dipakai agen buatan sendiri: id bawaan dan alias lamanya.
fn reserved() -> Vec<String> {
    let mut ids: Vec<String> = bundled().into_iter().map(|a| a.id).collect();
    ids.extend(ALIASES.iter().map(|(old, _)| old.to_string()));
    ids
}

pub fn custom(store: &Store) -> Vec<Agent> {
    let mut rows = Vec::new();
    let Ok(entries) = std::fs::read_dir(folder(store)) else { return rows };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|s| s.to_str()).map(String::from) else { continue };
        if !valid_id(&id) {
            continue;
        }
        let parsed = std::fs::read_to_string(&path).map_err(|e| ApiError::bad(e.to_string())).and_then(|c| parse(&c, &id));
        rows.push(match parsed {
            Ok(mut agent) => {
                agent.source = "custom".into();
                agent
            }
            Err(error) => Agent {
                id: id.clone(),
                name: id,
                description: format!("Not usable: {}", error.message),
                access: "read".into(),
                tools: vec![],
                skills: vec![],
                steps: 0,
                body: String::new(),
                source: "custom".into(),
                broken: true,
                enabled: false,
            },
        });
    }
    rows
}

/// Semua agen dengan status nyala/matinya. Agen buatan sendiri tidak pernah menutupi agen bawaan.
pub fn list(store: &Store) -> Vec<Agent> {
    let off = disabled(store);
    let taken = reserved();
    let mut all = bundled();
    all.extend(custom(store).into_iter().filter(|a| !taken.contains(&a.id)));
    for agent in &mut all {
        agent.enabled = !agent.broken && !off.contains(&agent.id);
    }
    all
}

pub fn enabled(store: &Store) -> Vec<Agent> {
    list(store).into_iter().filter(|a| a.enabled).collect()
}

/// Lewat id, id lama berbahasa Inggris, atau nama ("explorer", "Penjelajah", "penjelajah" sama saja).
pub fn get(store: &Store, id: &str) -> R<Agent> {
    let key = canonical(id);
    let all = list(store);
    let agent = all.iter().find(|a| a.id == key).or_else(|| all.iter().find(|a| a.name.to_lowercase() == key)).cloned();
    let names: Vec<String> = all.iter().filter(|a| a.enabled).map(|a| a.id.clone()).collect();
    let agent =
        agent.ok_or_else(|| ApiError::bad(format!("No sub-agent \"{id}\". Available: {}", if names.is_empty() { "none".into() } else { names.join(", ") })))?;
    check(agent.enabled, &format!("The sub-agent \"{}\" is switched off in ProNesia CLI 2 (tab Skill > Sub-agen)", agent.id))?;
    Ok(agent)
}

pub fn read(store: &Store, id: &str) -> R<Value> {
    let key = canonical(id);
    let agent = list(store).into_iter().find(|a| a.id == key).ok_or_else(|| ApiError::bad("Agent not found"))?;
    let content = if agent.source == "built-in" {
        BUNDLED.get_file(format!("{key}.md")).and_then(|f| f.contents_utf8()).unwrap_or("").to_string()
    } else {
        std::fs::read_to_string(folder(store).join(format!("{key}.md")))?
    };
    Ok(json!({ "id": key, "source": agent.source, "editable": agent.source == "custom", "content": content }))
}

/// Simpan agen buatan sendiri. Tanpa id dibuat id baru dari namanya; agen bawaan tidak bisa ditimpa.
pub fn save(store: &Store, id: Option<&str>, content: &str) -> R<Value> {
    let mut parsed = parse(content, "")?;
    let custom = custom(store);
    let builtin = reserved();
    let key = match id.filter(|s| !s.is_empty()) {
        Some(key) => {
            check(valid_id(key), "Invalid agent id")?;
            check(!builtin.contains(&key.to_string()), "Built-in agents cannot be edited: make a new agent instead (you can copy its text)")?;
            check(custom.iter().any(|a| a.id == key), "Agent not found")?;
            key.to_string()
        }
        None => {
            check(custom.len() < MAX_CUSTOM, &format!("Up to {MAX_CUSTOM} custom agents"))?;
            let base: String = parsed
                .name
                .to_lowercase()
                .chars()
                .map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() { c } else { '-' })
                .collect::<String>()
                .split('-')
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("-")
                .chars()
                .take(36)
                .collect();
            let base = if base.is_empty() { "agent".to_string() } else { base };
            let taken: Vec<String> = builtin.iter().cloned().chain(custom.iter().map(|a| a.id.clone())).collect();
            let mut key = base.clone();
            let mut n = 2;
            while taken.contains(&key) {
                key = format!("{base}-{n}");
                n += 1;
            }
            key
        }
    };
    std::fs::create_dir_all(folder(store))?;
    atomic_write(&folder(store).join(format!("{key}.md")), content.replace("\r\n", "\n").as_bytes())?;
    parsed.id = key.clone();
    parsed.source = "custom".into();
    parsed.enabled = !disabled(store).contains(&key);
    Ok(parsed.json())
}

pub fn remove(store: &Store, id: &str) -> R<Value> {
    check(valid_id(id), "Invalid agent id")?;
    check(!reserved().contains(&canonical(id)), "Built-in agents cannot be removed: switch them off instead")?;
    let file = folder(store).join(format!("{id}.md"));
    check(file.exists(), "Agent not found")?;
    std::fs::remove_file(file)?;
    toggle(store, id, true)?;
    Ok(json!({ "removed": id }))
}

/// Disimpan dengan id sekarang; id lama di agents.json ditulis ulang saat pertama kali ada yang diubah.
pub fn toggle(store: &Store, id: &str, enabled: bool) -> R<Value> {
    check(valid_id(&id.to_lowercase()), "Invalid agent id")?;
    let key = canonical(id);
    let mut off = disabled(store);
    off.retain(|x| *x != key);
    if !enabled {
        off.push(key.clone());
    }
    off.sort();
    off.dedup();
    write_json(&settings_file(store), &json!({ "disabled": off }))?;
    Ok(json!({ "id": key, "enabled": enabled }))
}

/// Tool `delegate` untuk agen utama di tab AI saja (tidak ada di /rpc, jadi CLI di terminal tidak melihatnya).
pub fn delegate_tool(agents: &[Agent]) -> Value {
    let list: Vec<String> =
        agents.iter().map(|a| format!("- {} ({}): {}", a.id, if a.writes() { "can change the place" } else { "read-only" }, a.description)).collect();
    let ids: Vec<&str> = agents.iter().map(|a| a.id.as_str()).collect();
    json!({
        "name": "delegate",
        "description": format!(
            "Hand one self-contained task to a sub-agent. It works with its own context (it does not see this chat) and returns a short report, so long reading or building does not fill this conversation. \
             Use it for: reading/mapping many scripts of a large place, a code or security review, or a long self-contained build. Do not use it for a single lookup you can do in one or two tool calls. \
             Write the task completely: what to do, where, constraints the user gave, and what the report must contain. Its changes follow the same mode and approvals as yours. Sub-agents:\n{}",
            list.join("\n")
        ),
        "inputSchema": { "type": "object", "properties": {
            "agent": { "type": "string", "enum": ids, "description": "Sub-agent id" },
            "task": { "type": "string", "description": "The complete task for the sub-agent, in the user's language" },
            "context": { "type": "string", "description": "Optional facts from this chat the sub-agent needs (paths, decisions, the user's constraints)" },
        }, "required": ["agent", "task"] },
        "readOnly": true,
    })
}

/// Tool yang hanya membaca (boleh dipakai agen read dan di mode plan).
pub fn read_only(definition: &Value) -> bool {
    let name = definition["name"].as_str().unwrap_or("");
    if crate::tools::CHANGING.contains(&name) || crate::tools::NEEDS_APPROVAL.contains(&name) {
        return false;
    }
    !name.starts_with("roblox_") || definition["readOnly"] == true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_agents_parse_like_v1() {
        let all = bundled();
        let ids: Vec<&str> = all.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["pembangun", "peninjau", "penjelajah"]);
        let reviewer = all.iter().find(|a| a.id == "peninjau").unwrap();
        assert_eq!(reviewer.access, "read");
        assert_eq!(reviewer.skills, ["roblox-code-review", "roblox-security"]);
        assert_eq!(reviewer.steps, 40);
        assert!(all.iter().find(|a| a.id == "pembangun").unwrap().writes());
        assert_eq!(canonical("Explorer"), "penjelajah");
    }

    #[test]
    fn parse_errors_and_globs() {
        assert!(parse("tanpa front matter", "x").is_err());
        let bad = parse("---\nname: A\ndescription: d\naccess: admin\n---\nisi yang cukup panjang di sini", "x");
        assert!(bad.unwrap_err().message.contains("read or write"));
        let agent =
            parse("---\nname: \"Auditor\"\ndescription: cek\ntools: read_*, roblox_script_grep\nsteps: 5\n---\nisi yang cukup panjang di sini", "a").unwrap();
        assert_eq!(agent.name, "Auditor");
        assert!(allows(&agent, "read_script"));
        assert!(allows(&agent, "ROBLOX_script_grep"));
        assert!(!allows(&agent, "propose_change"));
        assert!(glob("*", "apa"));
        assert!(glob("a*c*e", "abcde"));
        assert!(!glob("a*c", "abcd"));
    }

    #[test]
    fn custom_agents_are_saved_toggled_and_removed() {
        let root = std::env::temp_dir().join(format!("pn2-agents-{}", new_id()));
        let store = Store::open(&root).unwrap();
        let saved = save(&store, None, template()).unwrap();
        assert_eq!(saved["id"], "auditor-script");
        assert_eq!(save(&store, None, template()).unwrap()["id"], "auditor-script-2");
        assert!(save(&store, Some("penjelajah"), template()).is_err(), "agen bawaan tidak bisa ditimpa");
        toggle(&store, "explorer", false).unwrap();
        assert!(get(&store, "penjelajah").unwrap_err().message.contains("switched off"));
        let disabled: Value = serde_json::from_str(&std::fs::read_to_string(root.join("agents.json")).unwrap()).unwrap();
        assert_eq!(disabled["disabled"], json!(["penjelajah"]));
        std::fs::write(root.join("agents").join("rusak.md"), "bukan agen").unwrap();
        assert!(list(&store).iter().any(|a| a.id == "rusak" && a.broken && !a.enabled));
        assert!(remove(&store, "peninjau").is_err());
        remove(&store, "auditor-script-2").unwrap();
        assert_eq!(get(&store, "Auditor script").unwrap().id, "auditor-script");
        let _ = std::fs::remove_dir_all(root);
    }
}
