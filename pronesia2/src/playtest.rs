//! Ringkasan galat dari Output Studio: setiap galat atau peringatan sekali (dengan jumlahnya), plus script dan baris
//! tempat ia terjadi, diterjemahkan ke script di mode edit (salinan di Players.<nama>.PlayerScripts berasal dari
//! StarterPlayerScripts, dan seterusnya). AI langsung tahu script mana yang harus dibaca, tanpa menebak path.
use serde_json::{json, Value};

const MAX_PROBLEMS: usize = 20;

/// "ServerScriptService.Systems.Shop:42: attempt to index nil" → ("ServerScriptService.Systems.Shop", 42, pesan).
fn located(message: &str) -> Option<(String, u64, String)> {
    // Ambil baris pertama; galat Roblox kadang memuat jejak di baris berikutnya.
    let first = message.lines().next().unwrap_or("").trim();
    let mut search = 0;
    while let Some(found) = first[search..].find(':') {
        let colon = search + found;
        let rest = &first[colon + 1..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() && rest[digits.len()..].starts_with(':') {
            // Konsol bisa menaruh jam atau tanda di depan: nama script = kata terakhir sebelum titik dua.
            let script = first[..colon].trim().rsplit(' ').next().unwrap_or("");
            if !script.is_empty() && script.contains('.') && !script.starts_with(|c: char| c.is_ascii_digit()) {
                let text = rest[digits.len() + 1..].trim().to_string();
                return Some((script.to_string(), digits.parse().unwrap_or(0), text));
            }
        }
        search = colon + 1;
    }
    None
}

/// "Script 'Players.Ana.PlayerScripts.UI', Line 7 - function open" → ("Players.Ana.PlayerScripts.UI", 7).
fn stack_line(message: &str) -> Option<(String, u64)> {
    let rest = message.trim().strip_prefix("Script '")?;
    let (script, tail) = rest.split_once("', Line ")?;
    let line: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
    Some((script.to_string(), line.parse().ok()?))
}

/// Path script saat Play → path script di mode edit, plus apakah ia berjalan di client.
pub fn edit_path(running: &str) -> (Vec<String>, &'static str) {
    let parts: Vec<String> = running.split('.').map(String::from).collect();
    let tail = |from: usize| parts.get(from..).map(|p| p.to_vec()).unwrap_or_default();
    if parts.first().map(String::as_str) == Some("Players") && parts.len() >= 4 {
        let rest = tail(3);
        let mut path = match parts[2].as_str() {
            "PlayerScripts" => vec!["StarterPlayer".to_string(), "StarterPlayerScripts".to_string()],
            "PlayerGui" => vec!["StarterGui".to_string()],
            "Backpack" => vec!["StarterPack".to_string()],
            _ => return (parts, "client"),
        };
        path.extend(rest);
        return (path, "client");
    }
    // Script karakter berjalan sebagai Workspace.<karakter>.<script>; aslinya di StarterCharacterScripts.
    // Hanya ditebak untuk nama script bawaan karakter, supaya script Workspace biasa tidak salah dipetakan.
    if parts.first().map(String::as_str) == Some("Workspace") && parts.len() == 3 && matches!(parts[2].as_str(), "Animate" | "Health" | "Sound") {
        return (vec!["StarterPlayer".into(), "StarterCharacterScripts".into(), parts[2].clone()], "client");
    }
    let side = if parts.first().map(String::as_str) == Some("ReplicatedFirst") { "client" } else { "server" };
    (parts, side)
}

/// Script (path mode edit) dan baris yang disebut satu baris Output: galat "Script:12: …" atau jejak "Script '…', Line 12".
pub fn location(message: &str) -> Option<(Vec<String>, u64)> {
    let (running, line) = match located(message) {
        Some((script, line, _)) => (script, line),
        None => stack_line(message)?,
    };
    Some((edit_path(&running).0, line))
}

struct Problem {
    kind: &'static str,
    message: String,
    script: Option<(String, u64)>,
    count: u64,
    source: String,
}

/// Galat dan peringatan dari baris Output ({type, source, message}) dan teks konsol Studio MCP (opsional).
pub fn problems(rows: &[Value], console: Option<&str>) -> Value {
    let mut list: Vec<Problem> = Vec::new();
    let mut add = |kind: &'static str, raw: &str, source: &str, stack: Option<(String, u64)>| {
        let raw = raw.trim();
        if raw.is_empty() {
            return;
        }
        let (script, message) = match located(raw) {
            Some((script, line, text)) => (Some((script, line)), text),
            None => (stack, raw.lines().next().unwrap_or(raw).to_string()),
        };
        let message: String = message.chars().take(300).collect();
        if let Some(existing) = list.iter_mut().find(|p| p.message == message && p.script == script) {
            existing.count += 1;
            return;
        }
        list.push(Problem { kind, message, script, count: 1, source: source.to_string() });
    };
    for (index, row) in rows.iter().enumerate() {
        let kind = match row["type"].as_str() {
            Some("MessageError") => "error",
            Some("MessageWarning") => "warning",
            _ => continue,
        };
        let message = row["message"].as_str().unwrap_or("");
        // Galat tanpa "Script:baris:" di pesannya: lokasi dari baris jejak "Script '…', Line n" sesudahnya.
        let stack = rows[index + 1..].iter().take(6).filter_map(|r| r["message"].as_str()).find_map(stack_line);
        add(kind, message, row["source"].as_str().unwrap_or(""), stack);
    }
    if rows.iter().all(|r| !matches!(r["type"].as_str(), Some("MessageError"))) {
        // Plugin tidak mengirim Output Play (misalnya plugin lama): pakai konsol Studio MCP.
        for line in console.unwrap_or("").lines() {
            let lower = line.to_lowercase();
            if located(line).is_some() && !lower.contains("stack") {
                add(if lower.contains("warn") { "warning" } else { "error" }, line, "console", None);
            }
        }
    }
    let errors = list.iter().filter(|p| p.kind == "error").count();
    let warnings = list.len() - errors;
    list.sort_by_key(|p| if p.kind == "error" { 0 } else { 1 });
    let shown: Vec<Value> = list
        .iter()
        .take(MAX_PROBLEMS)
        .map(|p| {
            let mut row = json!({ "kind": p.kind, "message": p.message, "count": p.count });
            if !p.source.is_empty() {
                row["source"] = json!(p.source);
            }
            if let Some((running, line)) = &p.script {
                let (path, side) = edit_path(running);
                row["script"] = json!(path);
                row["line"] = json!(line);
                row["runsOn"] = json!(side);
            }
            row
        })
        .collect();
    let verdict = match (errors, warnings) {
        (0, 0) => "No errors or warnings in the Output.".to_string(),
        (0, w) => format!("No errors; {w} distinct warning(s)."),
        (e, w) => format!("{e} distinct error(s) and {w} warning(s): read each script at its line (script is the edit-mode path) and fix the cause."),
    };
    json!({ "verdict": verdict, "errors": errors, "warnings": warnings, "problems": shown })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(kind: &str, message: &str) -> Value {
        json!({ "type": kind, "source": "server", "message": message })
    }

    #[test]
    fn errors_point_at_the_edit_mode_script() {
        let rows = vec![
            row("MessageOutput", "Hello world!"),
            row("MessageError", "ServerScriptService.Systems.Shop:42: attempt to index nil with 'Coins'"),
            row("MessageError", "ServerScriptService.Systems.Shop:42: attempt to index nil with 'Coins'"),
            row("MessageError", "Players.Ana.PlayerScripts.UIController:7: attempt to call a nil value"),
            row("MessageWarning", "Infinite yield possible on 'ReplicatedStorage:WaitForChild(\"Remotes\")'"),
        ];
        let out = problems(&rows, None);
        assert_eq!(out["errors"], 2);
        assert_eq!(out["warnings"], 1);
        let first = &out["problems"][0];
        assert_eq!(first["script"], json!(["ServerScriptService", "Systems", "Shop"]));
        assert_eq!((first["line"].as_u64(), first["count"].as_u64(), first["runsOn"].as_str()), (Some(42), Some(2), Some("server")));
        assert_eq!(first["message"], "attempt to index nil with 'Coins'");
        assert_eq!(out["problems"][1]["script"], json!(["StarterPlayer", "StarterPlayerScripts", "UIController"]));
        assert_eq!(out["problems"][1]["runsOn"], "client");
        assert!(out["problems"][2].get("script").is_none(), "warning without a location");
    }

    #[test]
    fn stack_lines_locate_errors_without_a_prefix() {
        let rows = vec![
            row("MessageError", "Workspace.Lava.Kill: something broke"),
            row("MessageInfo", "Stack Begin"),
            row("MessageInfo", "Script 'Players.Ana.PlayerGui.Shop.Buy', Line 12 - function onClick"),
            row("MessageInfo", "Stack End"),
        ];
        let out = problems(&rows, None);
        assert_eq!(out["problems"][0]["script"], json!(["StarterGui", "Shop", "Buy"]));
        assert_eq!(out["problems"][0]["line"], 12);
    }

    #[test]
    fn console_is_used_when_the_plugin_sent_no_errors() {
        let console = "12:00:01 Server started\n12:00:02 -- ServerScriptService.Main:3: Expected 'end'\n";
        let out = problems(&[], Some(console));
        assert_eq!(out["errors"], 1, "{out}");
        assert_eq!(out["problems"][0]["line"], 3);
        assert_eq!(problems(&[], Some("all good")).get("verdict").unwrap(), "No errors or warnings in the Output.");
    }

    #[test]
    fn single_lines_are_located() {
        assert_eq!(location("Players.Ana.PlayerGui.Shop.Buy:4: oops"), Some((vec!["StarterGui".into(), "Shop".into(), "Buy".into()], 4)));
        assert_eq!(location("Script 'ServerScriptService.Main', Line 9"), Some((vec!["ServerScriptService".into(), "Main".into()], 9)));
        assert_eq!(location("Hello world"), None);
    }

    #[test]
    fn play_paths_map_to_edit_paths() {
        assert_eq!(edit_path("Players.Ana.Backpack.Sword.Swing").0, vec!["StarterPack", "Sword", "Swing"]);
        assert_eq!(edit_path("Workspace.Ana.Animate").0, vec!["StarterPlayer", "StarterCharacterScripts", "Animate"]);
        assert_eq!(edit_path("Workspace.Door.Script"), (vec!["Workspace".to_string(), "Door".into(), "Script".into()], "server"));
        assert_eq!(edit_path("ReplicatedFirst.Loading").1, "client");
    }
}
