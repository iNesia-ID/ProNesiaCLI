//! Cek Luau sebelum script masuk Studio: kompilasi sungguhan dengan `loadstring` di Studio (kompiler Luau yang sama
//! dengan yang menjalankan script), ditambah peringatan untuk kesalahan Roblox yang sering terjadi. Kompilasi hanya
//! mengecek sintaks, bukan tipe atau API: itu tetap dicek dengan read_roblox_doc dan playtest.
use serde_json::Value;

/// Perintah plugin yang mengompilasi tanpa menjalankan: validate_custom_plugin (StudioTools v1, `loadstring` biasa,
/// juga saat Play). Galatnya memakai nama potongan "CustomPlugin"; diganti "Script" supaya tidak membingungkan.
pub const COMPILE_COMMAND: &str = "validate_custom_plugin";
/// Batas kode validate_custom_plugin di plugin (byte).
pub const COMPILE_MAX_BYTES: usize = 700_000;

/// Hasil validate_custom_plugin: None = bisa dikompilasi, Some(pesan) = galat kompilasi.
pub fn compile_error(result: &Value) -> Option<String> {
    if result["valid"].as_bool() == Some(true) {
        return None;
    }
    let message = result["error"].as_str().unwrap_or("does not compile").trim();
    let message = message.strip_prefix('=').unwrap_or(message);
    Some(message.strip_prefix("CustomPlugin:").map(|rest| format!("Script:{rest}")).unwrap_or_else(|| message.to_string()))
}

/// Salinan source dengan isi string dan komentar diganti spasi (baris baru tetap), supaya peringatan tidak muncul dari
/// teks di dalam string atau komentar.
pub fn code_only(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let blank = |c: char| if c == '\n' { '\n' } else { ' ' };
    let long_level = |at: usize| -> Option<usize> {
        // `[` diikuti `=`* lalu `[`
        if chars.get(at) != Some(&'[') {
            return None;
        }
        let mut level = 0;
        while chars.get(at + 1 + level) == Some(&'=') {
            level += 1;
        }
        (chars.get(at + 1 + level) == Some(&'[')).then_some(level)
    };
    let find_close = |from: usize, level: usize| -> usize {
        let mut i = from;
        while i < chars.len() {
            if chars[i] == ']' && (0..level).all(|k| chars.get(i + 1 + k) == Some(&'=')) && chars.get(i + 1 + level) == Some(&']') {
                return i + level + 2;
            }
            i += 1;
        }
        chars.len()
    };
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '-' && chars.get(i + 1) == Some(&'-') {
            let end = match long_level(i + 2) {
                Some(level) => find_close(i + 4 + level, level),
                None => chars[i..].iter().position(|&x| x == '\n').map(|p| i + p).unwrap_or(chars.len()),
            };
            out.extend(chars[i..end].iter().map(|&x| blank(x)));
            i = end;
        } else if let Some(level) = long_level(i) {
            let end = find_close(i + 2 + level, level);
            out.extend(chars[i..end].iter().map(|&x| blank(x)));
            i = end;
        } else if c == '"' || c == '\'' || c == '`' {
            let mut j = i + 1;
            while j < chars.len() && chars[j] != c {
                if chars[j] == '\\' {
                    j += 1;
                } else if chars[j] == '\n' && c != '`' {
                    break;
                }
                j += 1;
            }
            let closed = j < chars.len() && chars[j] == c;
            out.push('"');
            out.extend(chars[i + 1..j.min(chars.len())].iter().map(|&x| blank(x)));
            if closed {
                out.push('"');
            }
            i = if closed { j + 1 } else { j.min(chars.len()) };
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Baris (mulai 1) setiap kemunculan `word(` sebagai panggilan global (bukan `x.word(`, `x:word(` atau `myword(`).
fn bare_calls(code: &str, word: &str) -> Vec<usize> {
    let mut lines = Vec::new();
    for (number, line) in code.lines().enumerate() {
        let mut from = 0;
        while let Some(found) = line[from..].find(word) {
            let at = from + found;
            let before = line[..at].chars().rev().find(|c| !c.is_whitespace());
            let prev = line[..at].chars().last();
            let after = line[at + word.len()..].trim_start();
            let global = !matches!(before, Some('.') | Some(':')) && !prev.map(is_ident).unwrap_or(false) && after.starts_with('(');
            let local_def = line[..at].trim_end().ends_with("function") || line[..at].trim_end().ends_with("local");
            if global && !local_def {
                lines.push(number + 1);
            }
            from = at + word.len();
        }
    }
    lines
}

fn lines_of(code: &str, needle: &str) -> Vec<usize> {
    code.lines().enumerate().filter(|(_, l)| l.contains(needle)).map(|(n, _)| n + 1).collect()
}

fn at_lines(lines: &[usize]) -> String {
    let shown: Vec<String> = lines.iter().take(5).map(|n| n.to_string()).collect();
    let more = if lines.len() > 5 { format!(" (+{} more)", lines.len() - 5) } else { String::new() };
    format!("line {}{more}", shown.join(", "))
}

/// Di mana script itu berada dan jenisnya, kalau diketahui.
#[derive(Default)]
pub struct Where<'a> {
    /// Script, LocalScript atau ModuleScript
    pub class: Option<&'a str>,
    /// Service pertama path (ServerScriptService, StarterPlayer, …)
    pub root: Option<&'a str>,
}

const SERVER_ROOTS: &[&str] = &["ServerScriptService", "ServerStorage"];

/// Peringatan untuk kesalahan Roblox yang sering terjadi. Tidak memblokir apa pun.
pub fn lint(source: &str, at: &Where) -> Vec<String> {
    let code = code_only(source);
    let mut out = Vec::new();
    // `wait`, `spawn` dan `delay` global yang sudah usang; pengganti task.* lebih tepat waktu.
    let defined = |name: &str| code.contains(&format!("function {name}(")) || code.contains(&format!("local {name} ="));
    for (old, new) in [("wait", "task.wait"), ("spawn", "task.spawn"), ("delay", "task.delay")] {
        let lines = bare_calls(&code, old);
        if !lines.is_empty() && !defined(old) {
            out.push(format!("{}: {old}() is deprecated; use {new}() instead.", at_lines(&lines)));
        }
    }
    let lower_connect = lines_of(&code, ":connect(");
    if !lower_connect.is_empty() {
        out.push(format!("{}: :connect() is deprecated; use :Connect().", at_lines(&lower_connect)));
    }
    // Instance.new("Part", parent): Parent diisi sebelum properti lain, lebih lambat dan memicu event terlalu awal.
    let new_with_parent: Vec<usize> = code
        .lines()
        .enumerate()
        .filter(|(_, l)| {
            l.match_indices("Instance.new(").any(|(i, m)| {
                // Koma di tingkat teratas argumen = argumen kedua (parent); koma di dalam f(a, b) tidak dihitung.
                let mut depth = 0;
                for c in l[i + m.len()..].chars() {
                    match c {
                        '(' | '{' | '[' => depth += 1,
                        ')' | '}' | ']' if depth == 0 => return false,
                        ')' | '}' | ']' => depth -= 1,
                        ',' if depth == 0 => return true,
                        _ => {}
                    }
                }
                false
            })
        })
        .map(|(n, _)| n + 1)
        .collect();
    if !new_with_parent.is_empty() {
        out.push(format!(
            "{}: Instance.new(class, parent) sets Parent before the other properties; create it, set properties, then set .Parent last.",
            at_lines(&new_with_parent)
        ));
    }
    let server_side = at.root.map(|r| SERVER_ROOTS.contains(&r)).unwrap_or(false) && at.class != Some("LocalScript");
    if server_side {
        let local_player = lines_of(&code, ".LocalPlayer");
        if !local_player.is_empty() {
            out.push(format!("{}: Players.LocalPlayer is nil on the server (this script is in {}).", at_lines(&local_player), at.root.unwrap_or("")));
        }
        // Service input hanya ada di client; namanya ada di dalam string GetService("…"), jadi dicari di source asli
        // (baris komentar dilewati lewat `code`).
        let code_lines: Vec<&str> = code.lines().collect();
        let mut client_only: Vec<usize> = source
            .lines()
            .enumerate()
            .filter(|(n, line)| {
                ["UserInputService", "ContextActionService"]
                    .iter()
                    .any(|service| [format!("GetService(\"{service}\")"), format!("GetService('{service}')")].iter().any(|call| line.contains(call.as_str())))
                    && code_lines.get(*n).is_some_and(|c| c.contains("GetService("))
            })
            .map(|(n, _)| n + 1)
            .collect();
        client_only.extend(lines_of(&code, ":GetMouse("));
        if !client_only.is_empty() && at.class == Some("Script") {
            client_only.sort_unstable();
            client_only.dedup();
            out.push(format!("{}: keyboard, mouse and touch input only work in a LocalScript on the client, not in a server Script.", at_lines(&client_only)));
        }
    }
    if at.class == Some("LocalScript") && matches!(at.root, Some("ServerScriptService") | Some("ServerStorage") | Some("Workspace") | Some("Lighting")) {
        out.push(format!(
            "A LocalScript does not run in {}: put it in StarterPlayer/StarterPlayerScripts, StarterGui, StarterPack or StarterCharacterScripts.",
            at.root.unwrap_or("")
        ));
    }
    if at.class == Some("Script") && at.root == Some("ReplicatedStorage") {
        out.push("A server Script does not run in ReplicatedStorage: put it in ServerScriptService (or make it a ModuleScript).".into());
    }
    if at.class == Some("ModuleScript") && !code.contains("return") {
        out.push("A ModuleScript must return a value (usually a table): require() fails without it.".into());
    }
    // while true do tanpa jeda membekukan Studio dan server.
    let loops = lines_of(&code, "while true do");
    let waits = ["wait(", "Wait(", ":Wait()", "task.wait", "Heartbeat", "RenderStepped", "Stepped", "WaitForChild", "Event:Wait", "coroutine.yield"];
    let exits = code.split(|c: char| !is_ident(c)).any(|word| word == "break" || word == "return");
    if !loops.is_empty() && !exits && !waits.iter().any(|w| code.contains(w)) {
        out.push(format!("{}: while true do without any wait freezes the game; add task.wait() inside the loop.", at_lines(&loops)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compile_result_is_read() {
        assert_eq!(compile_error(&json!({ "valid": true, "error": null })), None);
        assert_eq!(compile_error(&json!({ "valid": false, "error": "CustomPlugin:3: Expected 'end'" })), Some("Script:3: Expected 'end'".into()));
        assert_eq!(compile_error(&json!({ "valid": false })), Some("does not compile".into()));
    }

    #[test]
    fn strings_and_comments_are_blanked() {
        let code = code_only("print(\"wait(1)\") -- wait(2)\nlocal s = [[\nwait(3)\n]] --[==[ spawn(f)\n]==] x = 'a\\'b'\nlocal t = `{wait(4)}`");
        assert!(!code.contains("wait("), "{code}");
        assert!(!code.contains("spawn("));
        assert_eq!(code.lines().count(), 6, "line numbers stay");
        assert!(code.contains("print(") && code.contains("x = "));
    }

    #[test]
    fn deprecated_globals_are_flagged_but_not_methods() {
        let warnings = lint(
            "wait(1)\nspawn(function() end)\ntask.wait(1)\nhumanoid.Died:Wait()\nobj:delay(2)\nlocal waited = mywait(3)\nfoo.Changed:connect(f)",
            &Where::default(),
        );
        let text = warnings.join("\n");
        assert!(text.contains("line 1: wait() is deprecated"), "{text}");
        assert!(text.contains("line 2: spawn() is deprecated"), "{text}");
        assert!(!text.contains("delay() is deprecated"), "obj:delay is a method: {text}");
        assert!(text.contains("line 7: :connect() is deprecated"), "{text}");
        assert!(lint("local function wait(t) return t end\nwait(1)", &Where::default()).is_empty(), "own wait function");
    }

    #[test]
    fn placement_mistakes_are_flagged() {
        let server = Where { class: Some("Script"), root: Some("ServerScriptService") };
        let text = lint("local p = game.Players.LocalPlayer\nlocal UIS = game:GetService(\"UserInputService\")", &server).join("\n");
        assert!(text.contains("LocalPlayer is nil on the server"), "{text}");
        assert!(text.contains("only work in a LocalScript"), "{text}");
        let commented =
            lint("-- local UIS = game:GetService(\"UserInputService\")\nlocal cam = workspace.CurrentCamera\nlocal myLocalPlayerCount = 1", &server);
        assert!(commented.is_empty(), "comments, CurrentCamera and names containing LocalPlayer are fine: {commented:?}");
        let local = lint("print(1)", &Where { class: Some("LocalScript"), root: Some("ServerScriptService") });
        assert!(local[0].contains("does not run in ServerScriptService"));
        assert!(lint("local M = {}", &Where { class: Some("ModuleScript"), root: Some("ReplicatedStorage") })[0].contains("must return"));
        assert!(lint("local p = game.Players.LocalPlayer", &Where { class: Some("LocalScript"), root: Some("StarterPlayer") }).is_empty());
    }

    #[test]
    fn busy_loops_and_instance_new_parent() {
        assert!(lint("while true do\n\tx += 1\nend", &Where::default())[0].contains("freezes"));
        assert!(lint("while true do\n\ttask.wait(1)\nend", &Where::default()).is_empty());
        assert!(lint("while true do\n\tif done() then break end\nend", &Where::default()).is_empty(), "loop that ends");
        assert!(lint("local p = Instance.new(pick(a, b))", &Where::default()).is_empty(), "comma inside a call");
        let warnings = lint("local p = Instance.new(\"Part\", workspace)\nlocal q = Instance.new(\"Part\")", &Where::default());
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].starts_with("line 1: Instance.new(class, parent)"));
    }

    #[test]
    fn clean_modern_code_has_no_warnings() {
        let source = "--!strict\nlocal Players = game:GetService(\"Players\")\nlocal M = {}\nfunction M.start()\n\tPlayers.PlayerAdded:Connect(function(player: Player)\n\t\ttask.wait(1)\n\t\tprint(`hi {player.Name}`)\n\tend)\nend\nreturn M\n";
        assert!(lint(source, &Where { class: Some("ModuleScript"), root: Some("ServerScriptService") }).is_empty());
    }
}
