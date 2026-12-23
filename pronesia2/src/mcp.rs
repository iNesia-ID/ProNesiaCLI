//! `pronesia2 mcp`: server MCP stdio untuk Claude Code, Codex, Gemini CLI di terminal ProNesia.
//! Meneruskan tools/list dan tools/call ke /rpc aplikasi dengan token sesi terminal.
use serde_json::{json, Value};
use std::io::{BufRead, Write};

/// Petunjuk server MCP untuk CLI AI di terminal (juga ditulis ke AGENTS.md/CLAUDE.md/GEMINI.md).
pub const INSTRUCTIONS: &str = "Before project work, read get_context (section \"work\") and project_map (every script, module, remote and who uses what), then project_tree for the area you work on. Changes you propose wait in the Changes tab of ProNesia CLI 2; never claim a pending proposal has been applied. To change part of a script, use edit_script with the exact lines to replace (copied from read_script); propose_change update_script is for rewriting most of a script. Both compile the code in Studio first (code that does not compile is refused) and return warnings for common Roblox mistakes: fix the real ones. You can test and look: playtest (start, stop, or test = play a few seconds, read the Output, stop), studio_output for prints/warnings/errors, studio_screenshot to see the viewport (plan a 3D build's size in studs first; after it, inspect_build with expect = that size lists what differs, and studio_screenshot views [\"all\"] with model = the built model shows it from four angles in one sheet: compare and fix). Verify script changes with playtest action \"test\". Check gameplay as a player with run_scenario (walk_to, server/client code, studio input, expect); named scenarios are saved and can be run again after changes (list_scenarios). GUI: read_skill(\"roblox-ui-studio\"), write the screen as an rbxui document, ui_check then ui_install (ui_pull to edit an existing GUI, ui_examples for templates), then screenshot and fix. Animation: read_skill(\"roblox-animation\"), anim_rig for the joints, then anim_build (opens in the ProNesia Animator editor when that plugin is installed; anim_nesia drives it). Complete offline plugins: use manage_hosted_plugin with nesia-plugin-v1 packages. Read custom_plugin_reference first; use ctx for panels, settings and lifecycle. Legacy custom command tools are separate and do not appear in the offline library. Not sure an engine API exists or how it behaves: read_roblox_doc(\"TweenService:Create\") or search_roblox_docs(\"words\") before writing code; the official reference wins over DevForum posts and memory.";

/// Petunjuk lengkap untuk klien MCP: INSTRUCTIONS plus aturan membangun model 3D (sama dengan server.mjs v1).
pub fn instructions() -> String {
    format!("{INSTRUCTIONS} {} {} {}", crate::ai::GROUNDING_RULE, crate::deprecated::MODERN_RULE, crate::buildkit::rules("run_luau"))
}

pub fn run() -> anyhow::Result<()> {
    let url = std::env::var("PRONESIA_BRIDGE_URL").unwrap_or_default();
    let token = std::env::var("PRONESIA_RUN_TOKEN").unwrap_or_default();
    if url.is_empty() || token.is_empty() {
        eprintln!("Jalankan server MCP ini dari terminal ProNesia CLI 2.");
        std::process::exit(1);
    }
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let http = reqwest::Client::builder().timeout(std::time::Duration::from_secs(170)).build()?;
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(message) => runtime.block_on(handle(&http, &url, &token, message)),
            Err(_) => Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "Parse error" } })),
        };
        if let Some(reply) = reply {
            writeln!(stdout, "{}", serde_json::to_string(&reply)?)?;
            stdout.flush()?;
        }
    }
    Ok(())
}

pub async fn handle(http: &reqwest::Client, url: &str, token: &str, message: Value) -> Option<Value> {
    let id = message.get("id")?.clone();
    let method = message["method"].as_str().unwrap_or("");
    let result = match method {
        "initialize" => {
            let asked = message["params"]["protocolVersion"].as_str().unwrap_or("");
            let version = if ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"].contains(&asked) { asked } else { "2025-03-26" };
            Ok(json!({ "protocolVersion": version, "capabilities": { "tools": {} },
                "serverInfo": { "name": "ProNesiaCLI2", "version": crate::VERSION },
                "instructions": instructions() }))
        }
        "ping" => Ok(json!({})),
        "tools/list" | "tools/call" => {
            let response = http.post(format!("{url}/rpc")).bearer_auth(token).json(&json!({ "method": method, "params": message["params"] })).send().await;
            match response {
                Ok(r) => {
                    let ok = r.status().is_success();
                    let body: Value = r.json().await.unwrap_or(json!({}));
                    if ok {
                        Ok(body)
                    } else {
                        Err(body["error"].as_str().unwrap_or("ProNesia CLI 2 refused the request").to_string())
                    }
                }
                Err(e) => Err(format!("ProNesia CLI 2 is not reachable: {e}")),
            }
        }
        _ => return Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "Method not found" } })),
    };
    Some(match result {
        Ok(value) => json!({ "jsonrpc": "2.0", "id": id, "result": value }),
        Err(error) if method == "tools/call" => {
            json!({ "jsonrpc": "2.0", "id": id, "result": { "isError": true, "content": [{ "type": "text", "text": error }] } })
        }
        Err(error) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32603, "message": error } }),
    })
}
