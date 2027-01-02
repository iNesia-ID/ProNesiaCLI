//! Jalur kabar dari CLI AI ke aplikasi, dengan program `pronesia2` sungguhan: notify Codex (JSON di argumen) dan hook
//! Gemini CLI (JSON di stdin, lewat PowerShell di Windows seperti yang dilakukan Gemini CLI sendiri).
use pronesia2::cliwatch::{self, Kind};
use pronesia2::{app::App, store::Store, terminal::Terminal};
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast::Receiver;

const EXE: &str = env!("CARGO_BIN_EXE_pronesia2");

async fn start() -> (Arc<App>, Arc<Terminal>, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!("pn2-cw-{}", pronesia2::util::new_id()));
    let app = App::new(Store::open(root.join("data")).unwrap());
    pronesia2::serve(app.clone(), 0).await.unwrap();
    let terminal = pronesia2::terminal::open(&app, "place-cw", if cfg!(windows) { "" } else { "sh" }, 80, 24).unwrap();
    (app, terminal, root)
}

async fn next(events: &mut Receiver<cliwatch::Event>) -> Kind {
    tokio::time::timeout(Duration::from_secs(20), events.recv()).await.expect("tidak ada kabar yang datang").unwrap().kind
}

fn with_env<'a>(command: &'a mut Command, app: &App, terminal: &Terminal) -> &'a mut Command {
    command.env("PRONESIA_BRIDGE_URL", app.base_url()).env("PRONESIA_RUN_TOKEN", &terminal.run_token)
}

#[tokio::test(flavor = "multi_thread")]
async fn codex_notify_reaches_the_app_and_keeps_the_users_own() {
    let (app, terminal, root) = start().await;
    let mut events = app.cli.subscribe();
    // notify milik pengguna di config.toml tetap dijalankan, dengan JSON yang sama.
    let home = root.join("codex");
    std::fs::create_dir_all(&home).unwrap();
    let mark = root.join("bunyi.json");
    let own = if cfg!(windows) {
        let script = root.join("bunyi.ps1");
        std::fs::write(&script, format!("[IO.File]::WriteAllText('{}', 'ada')", mark.display())).unwrap();
        format!("notify = ['powershell.exe', '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', '{}']\n[tui]\n", script.display())
    } else {
        format!("notify = ['sh', '-c', 'echo ada > {}']\n[tui]\n", mark.display())
    };
    std::fs::write(home.join("config.toml"), own).unwrap();
    let body =
        json!({ "type": "agent-turn-complete", "thread-id": "t", "input-messages": ["Perbaiki toko →"], "last-assistant-message": "Selesai \"rapi\" ✓" });
    let status = with_env(Command::new(EXE).args(["cli-event", "codex", &body.to_string()]).env("CODEX_HOME", &home), &app, &terminal).status().unwrap();
    assert!(status.success());
    assert_eq!(next(&mut events).await, Kind::Done { prompts: vec!["Perbaiki toko →".into()], text: "Selesai \"rapi\" ✓".into(), waiting: false });
    for _ in 0..200 {
        if mark.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(mark.exists(), "notify milik pengguna ikut jalan");

    // Token salah atau aplikasi mati tidak pernah menggagalkan CLI-nya.
    let status = Command::new(EXE)
        .args(["cli-event", "codex", "{}"])
        .env("PRONESIA_BRIDGE_URL", "http://127.0.0.1:9")
        .env("PRONESIA_RUN_TOKEN", "salah")
        .env("CODEX_HOME", root.join("kosong"))
        .status()
        .unwrap();
    assert!(status.success());
    app.terminals.close_all();
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn gemini_hooks_reach_the_app() {
    let (app, terminal, root) = start().await;
    let mut events = app.cli.subscribe();
    let hooks = cliwatch::gemini_hooks(Path::new(EXE));
    let line = hooks["AfterAgent"][0]["hooks"][0]["command"].as_str().unwrap().to_string();
    let fire = |body: Value| {
        let mut shell = if cfg!(windows) {
            let mut c = Command::new("powershell.exe");
            c.args(["-NoProfile", "-Command", &line]);
            c
        } else {
            let mut c = Command::new("bash");
            c.args(["-c", &line]);
            c
        };
        let mut child = with_env(&mut shell, &app, &terminal).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(body.to_string().as_bytes()).unwrap();
        child.wait_with_output().unwrap()
    };
    let out = fire(json!({ "hook_event_name": "BeforeAgent", "prompt": "Perbaiki toko →" }));
    assert!(out.status.success(), "{out:?}");
    assert_eq!(next(&mut events).await, Kind::Prompt("Perbaiki toko →".into()));
    fire(json!({ "hook_event_name": "AfterAgent", "prompt": "Perbaiki toko →", "prompt_response": "Selesai ✓" }));
    assert_eq!(next(&mut events).await, Kind::Done { prompts: vec!["Perbaiki toko →".into()], text: "Selesai ✓".into(), waiting: false });
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert!(stdout.is_empty() || stdout == "{}", "hook tidak menulis apa pun selain JSON kosong: {stdout:?}");
    app.terminals.close_all();
    let _ = std::fs::remove_dir_all(root);
}

/// Tanpa HP yang menunggu (bot mati), permintaan izin Claude Code langsung dikembalikan: dialognya hanya di PC.
#[tokio::test]
async fn claude_is_never_held_when_nobody_listens() {
    let (app, terminal, root) = start().await;
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let url = format!("{}/cli/claude", app.base_url());
    let body = json!({ "hook_event_name": "PermissionRequest", "tool_name": "Bash", "tool_input": { "command": "ls" } });
    let reply = http.post(&url).bearer_auth(&terminal.run_token).json(&body).timeout(Duration::from_secs(5)).send().await.unwrap();
    assert_eq!(reply.json::<Value>().await.unwrap(), json!({}));
    let denied = http.post(&url).bearer_auth("salah").json(&body).send().await.unwrap();
    assert_eq!(denied.status(), 401, "hanya program di terminal itu yang bisa mengirim kabar");
    app.terminals.close_all();
    let _ = std::fs::remove_dir_all(root);
}
