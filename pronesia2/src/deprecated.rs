//! API Roblox yang sudah usang menurut referensi resmi (repo Roblox/creator-docs, sumber create.roblox.com/docs):
//! class, member, global dan enum yang bertanda Deprecated, dengan pesan pengganti dari dokumentasi itu sendiri.
//! Datanya `assets/roblox-deprecated.json`, dibuat ulang dengan `tools/gen_deprecated.py` saat Roblox merilis versi
//! Studio baru. Dipakai cek Luau (peringatan per baris) dan aturan AI.
use serde_json::Value;
use std::sync::OnceLock;

const DATA: &str = include_str!("assets/roblox-deprecated.json");

struct Entry {
    /// Nama lengkap di dokumentasi, misalnya "BasePart.Velocity" atau "Humanoid:LoadAnimation".
    full: String,
    message: String,
}

struct Member {
    short: String,
    owners: Vec<Entry>,
    shared: bool,
}

struct Data {
    source: String,
    studio: String,
    classes: Vec<Entry>,
    globals: Vec<Entry>,
    enums: Vec<Entry>,
    /// Nama pendek → semua member usang dengan nama itu, dan apakah nama itu masih hidup di class lain. Nama yang
    /// masih hidup hanya diperingatkan kalau nama variabel di depannya menyebut class pemiliknya (`humanoid:LoadAnimation`).
    methods: Vec<Member>,
    fields: Vec<Member>,
}

fn entries(value: &Value) -> Vec<Entry> {
    value.as_object().map(|map| map.iter().map(|(k, v)| Entry { full: k.clone(), message: v.as_str().unwrap_or("").to_string() }).collect()).unwrap_or_default()
}

fn data() -> &'static Data {
    static DATA_CELL: OnceLock<Data> = OnceLock::new();
    DATA_CELL.get_or_init(|| {
        let raw: Value = serde_json::from_str(DATA).expect("roblox-deprecated.json is valid");
        let live: Vec<&str> = raw["liveNames"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let mut methods: Vec<Member> = Vec::new();
        let mut fields: Vec<Member> = Vec::new();
        for (full, info) in raw["members"].as_object().into_iter().flatten() {
            let short = full.rsplit([':', '.']).next().unwrap_or(full).to_string();
            if short.len() < 3 {
                continue;
            }
            let entry = Entry { full: full.clone(), message: info["message"].as_str().unwrap_or("").to_string() };
            let list = if info["kind"] == "method" || info["kind"] == "function" { &mut methods } else { &mut fields };
            match list.iter_mut().find(|m| m.short == short) {
                Some(member) => member.owners.push(entry),
                None => list.push(Member { shared: live.contains(&short.as_str()), short, owners: vec![entry] }),
            }
        }
        Data {
            source: raw["source"].as_str().unwrap_or("").to_string(),
            studio: raw["studioVersion"].as_str().unwrap_or("").to_string(),
            classes: entries(&raw["classes"]),
            globals: entries(&raw["globals"]),
            enums: entries(&raw["enums"]),
            methods,
            fields,
        }
    })
}

/// Versi data: commit dokumentasi dan versi Studio yang dipakai saat data dibuat.
pub fn version() -> String {
    let d = data();
    format!("{} (Studio {})", d.source, d.studio)
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn advice(full: &str, message: &str) -> String {
    if message.trim().is_empty() {
        format!("`{full}` is deprecated in the official Roblox reference; read_roblox_doc(\"{full}\") for the modern replacement.")
    } else {
        format!("`{full}` is deprecated: {message}")
    }
}

fn at_lines(lines: &[usize]) -> String {
    let shown: Vec<String> = lines.iter().take(5).map(|n| n.to_string()).collect();
    let more = if lines.len() > 5 { format!(" (+{} more)", lines.len() - 5) } else { String::new() };
    format!("line {}{more}", shown.join(", "))
}

/// Baris yang memuat `needle` dengan batas kata di kedua sisi (sisi kiri dicek kalau `left` true).
fn word_lines(code: &str, needle: &str, left: bool, right: impl Fn(&str) -> bool) -> Vec<usize> {
    let mut out = Vec::new();
    for (number, line) in code.lines().enumerate() {
        let hit = line.match_indices(needle).any(|(at, _)| {
            let before_ok = !left || !line[..at].chars().last().is_some_and(is_ident);
            before_ok && right(&line[at + needle.len()..])
        });
        if hit {
            out.push(number + 1);
        }
    }
    out
}

/// Pemanggil yang menerima nama class sebagai string.
const CLASS_TAKERS: &[&str] =
    &["Instance.new", "GetService", "IsA", "FindFirstChildOfClass", "FindFirstChildWhichIsA", "FindFirstAncestorOfClass", "FindFirstAncestorWhichIsA"];

/// Peringatan untuk API usang di `source`. `code` = source tanpa isi string dan komentar (luaucheck::code_only).
pub fn scan(source: &str, code: &str) -> Vec<String> {
    let d = data();
    let mut out = Vec::new();
    // Global usang (wait, spawn, delay, ypcall, getfenv, …), kecuali kalau script membuat fungsinya sendiri.
    for entry in &d.globals {
        let name = entry.full.as_str();
        let own = code.contains(&format!("function {name}(")) || code.contains(&format!("local {name} =")) || code.contains(&format!("local {name}="));
        let lines = word_lines(code, name, true, |rest| rest.trim_start().starts_with('('));
        let lines: Vec<usize> = lines.into_iter().filter(|&n| !preceded_by_access(code, n, name)).collect();
        if !lines.is_empty() && !own {
            out.push(format!("{}: {}", at_lines(&lines), advice(name, &entry.message)));
        }
    }
    // Class usang yang dibuat atau dicari dengan namanya (nama class ada di dalam string, jadi dicari di source asli).
    for entry in &d.classes {
        let quoted = [format!("(\"{}\")", entry.full), format!("('{}')", entry.full)];
        let lines: Vec<usize> = source
            .lines()
            .enumerate()
            .filter(|(_, line)| {
                quoted.iter().any(|q| line.match_indices(q.as_str()).any(|(at, _)| CLASS_TAKERS.iter().any(|t| line[..at].trim_end().ends_with(t))))
            })
            .map(|(n, _)| n + 1)
            .collect();
        if !lines.is_empty() {
            out.push(format!("{}: {}", at_lines(&lines), advice(&entry.full, &entry.message)));
        }
    }
    // Method usang: `:Nama(`. Property, event dan callback usang: `.Nama` yang bukan panggilan.
    for (members, sep, call) in [(&d.methods, ':', true), (&d.fields, '.', false)] {
        for member in members {
            let needle = format!("{sep}{}", member.short);
            let mut owners: Vec<&Entry> = member.owners.iter().collect();
            let mut lines = Vec::new();
            for (number, line) in code.lines().enumerate() {
                for (at, _) in line.match_indices(needle.as_str()) {
                    let rest = &line[at + needle.len()..];
                    if rest.starts_with(is_ident) || rest.trim_start().starts_with('(') != call {
                        continue;
                    }
                    if member.shared {
                        // Nama yang juga hidup di class lain: hanya kalau variabelnya menyebut class pemiliknya.
                        let receiver: String = line[..at].chars().rev().take_while(|c| is_ident(*c)).collect::<String>().chars().rev().collect();
                        let receiver = receiver.to_lowercase();
                        let matched: Vec<&Entry> = member.owners.iter().filter(|o| names_owner(&receiver, owner_class(&o.full))).collect();
                        if matched.is_empty() {
                            continue;
                        }
                        owners = matched;
                    }
                    lines.push(number + 1);
                    break;
                }
            }
            if !lines.is_empty() {
                out.push(member_warning(&lines, &owners));
            }
        }
    }
    for entry in &d.enums {
        let lines = word_lines(code, &entry.full, true, |rest| !rest.starts_with(is_ident) && !rest.starts_with('.'));
        if !lines.is_empty() {
            out.push(format!("{}: {}", at_lines(&lines), advice(&entry.full, &entry.message)));
        }
    }
    out
}

/// `x.wait(` atau `x:wait(` bukan global.
fn preceded_by_access(code: &str, line: usize, name: &str) -> bool {
    let Some(text) = code.lines().nth(line - 1) else { return false };
    text.match_indices(name).all(|(at, _)| matches!(text[..at].trim_end().chars().last(), Some('.') | Some(':')))
}

/// Variabel `receiver` (huruf kecil) kemungkinan berisi instance `owner`: "humanoid" untuk Humanoid, "part" atau
/// "hitpart" untuk BasePart, "workspace" untuk WorldRoot.
fn names_owner(receiver: &str, owner: &str) -> bool {
    let owner = owner.to_lowercase();
    if receiver.len() < 3 {
        return false;
    }
    receiver.contains(&owner)
        || owner.ends_with(receiver)
        || (owner == "basepart" && receiver.ends_with("part"))
        || (owner == "worldroot" && (receiver == "workspace" || receiver == "world"))
}

fn owner_class(full: &str) -> &str {
    full.split([':', '.']).next().unwrap_or(full)
}

fn member_warning(lines: &[usize], owners: &[&Entry]) -> String {
    let first = &owners[0];
    let names: Vec<&str> = owners.iter().map(|o| o.full.as_str()).collect();
    if owners.len() == 1 {
        format!("{}: {}", at_lines(lines), advice(&first.full, &first.message))
    } else {
        let message = owners.iter().map(|o| o.message.as_str()).find(|m| !m.trim().is_empty()).unwrap_or("");
        format!("{}: {} (also deprecated: {}).", at_lines(lines), advice(&first.full, message).trim_end_matches('.'), names[1..].join(", "))
    }
}

/// Pengganti yang paling sering dibutuhkan, untuk prompt AI. Setiap baris hanya memuat API yang ditandai usang di
/// data resmi (dicek di tes), dengan pengganti dari pesan dokumentasinya.
pub const MODERN_RULE: &str = "Roblox deprecates APIs over time; your training data contains many old ones. Write modern code: task.wait/task.spawn/task.delay (not wait/spawn/delay), WorldRoot:Raycast with RaycastParams (not FindPartOnRay), BasePart.AssemblyLinearVelocity/AssemblyAngularVelocity (not Velocity/RotVelocity), LinearVelocity, AlignPosition, AlignOrientation, VectorForce and AngularVelocity constraints (not BodyVelocity, BodyPosition, BodyGyro, BodyForce, BodyThrust, BodyAngularVelocity), Animator:LoadAnimation (not Humanoid:LoadAnimation), TextChatService (not Chat), WorldRoot collision groups (not PhysicsService), TextLabel (not Message/Hint), Tool (not HopperBin), PascalCase methods such as :Destroy(), :Clone(), :GetChildren(), :FindFirstChild() (not :remove(), :clone(), :children(), :findFirstChild()). Scripts you write are checked against the official list of deprecated APIs and the warnings name the replacement: fix every one. When unsure whether an API is current, read_roblox_doc shows DEPRECATED for old ones.";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::luaucheck::code_only;

    fn warn(source: &str) -> Vec<String> {
        scan(source, &code_only(source))
    }

    #[test]
    fn the_official_data_is_loaded() {
        let d = data();
        assert!(d.classes.len() > 30 && d.globals.len() > 5 && d.enums.len() > 50, "{}", version());
        assert!(version().starts_with("Roblox/creator-docs"));
    }

    #[test]
    fn every_api_named_in_the_rule_is_deprecated_in_the_data() {
        let raw: Value = serde_json::from_str(DATA).unwrap();
        for global in ["wait", "spawn", "delay"] {
            assert!(raw["globals"].get(global).is_some(), "{global}");
        }
        for class in [
            "BodyVelocity",
            "BodyPosition",
            "BodyGyro",
            "BodyForce",
            "BodyThrust",
            "BodyAngularVelocity",
            "Chat",
            "PhysicsService",
            "Message",
            "Hint",
            "HopperBin",
        ] {
            assert!(raw["classes"].get(class).is_some(), "{class}");
            assert!(MODERN_RULE.contains(class));
        }
        for member in [
            "WorldRoot:FindPartOnRay",
            "BasePart.Velocity",
            "BasePart.RotVelocity",
            "Humanoid:LoadAnimation",
            "Instance:remove",
            "Instance:clone",
            "Instance:children",
            "Instance:findFirstChild",
        ] {
            assert!(raw["members"].get(member).is_some(), "{member}");
        }
    }

    #[test]
    fn deprecated_calls_are_found_with_the_official_replacement() {
        let text = warn("wait(1)\nlocal hit = workspace:FindPartOnRay(ray)\nlocal t = humanoid:LoadAnimation(anim)\npart:remove()\nlocal v = part.Velocity\n")
            .join("\n");
        assert!(text.contains("line 1: `wait` is deprecated: This method has been superseded by `task.wait()`"), "{text}");
        assert!(text.contains("line 2: `WorldRoot:FindPartOnRay` is deprecated: This function has been deprecated. Use `WorldRoot:Raycast()`"), "{text}");
        assert!(text.contains("line 3: `Humanoid:LoadAnimation`") && text.contains("Animator:LoadAnimation()"), "{text}");
        assert!(text.contains("line 4: `Instance:remove`"), "{text}");
        assert!(text.contains("line 5: `BasePart.Velocity` is deprecated: This property is deprecated. Use `AssemblyLinearVelocity` instead."), "{text}");
    }

    #[test]
    fn deprecated_classes_by_name() {
        let text = warn(
            "local bv = Instance.new(\"BodyVelocity\")\nlocal chat = game:GetService('Chat')\nif x:IsA(\"BodyGyro\") then end\nprint(\"BodyVelocity is old\")",
        )
        .join("\n");
        assert!(text.contains("line 1: `BodyVelocity` is deprecated") && text.contains("`LinearVelocity`"), "{text}");
        assert!(text.contains("line 2: `Chat` is deprecated") && text.contains("`TextChatService`"), "{text}");
        assert!(text.contains("line 3: `BodyGyro`"), "{text}");
        assert!(!text.contains("line 4"), "a class name in a normal string is fine: {text}");
    }

    #[test]
    fn modern_code_and_lookalikes_are_quiet() {
        let source = "--!strict\nlocal Players = game:GetService(\"Players\")\ntask.wait(1)\nlocal result = workspace:Raycast(origin, dir, params)\nlocal track = animator:LoadAnimation(anim)\npart.AssemblyLinearVelocity = Vector3.zero\npart:Destroy()\nlocal clone = model:Clone()\nlocal function wait2() end\nlocal obj = {}\nobj.wait(1)\n-- wait(5) in a comment\nprint(\"spawn(f)\")\n";
        let warnings = warn(source);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(warn("local function wait(t) return t end\nwait(1)").is_empty(), "own wait");
    }

    #[test]
    fn shared_names_need_the_owner_in_the_variable_name() {
        // LoadAnimation masih hidup di Animator: hanya humanoid:LoadAnimation yang diperingatkan.
        assert!(data().methods.iter().any(|m| m.short == "LoadAnimation" && m.shared));
        assert!(warn("local track = animator:LoadAnimation(a)").is_empty());
        assert!(warn("local track = loader:LoadAnimation(a)").is_empty());
        assert!(warn("local track = controller:LoadAnimation(a)")[0].contains("AnimationController:LoadAnimation"), "also deprecated");
        assert_eq!(warn("local track = char.Humanoid:LoadAnimation(a)").len(), 1);
        assert_eq!(warn("print(hitPart.Velocity)").len(), 1, "BasePart.Velocity on a part variable");
        assert!(warn("local v = constraint.Velocity").is_empty(), "Velocity is live on other classes");
    }
}
