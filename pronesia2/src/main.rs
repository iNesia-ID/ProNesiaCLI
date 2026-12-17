//! pronesia2.exe: tanpa argumen membuka aplikasi (server lokal + jendela).
use pronesia2::{app::App, install, store, window};
use std::path::PathBuf;

const HELP: &str = "ProNesia CLI 2 — ProNesiaCLI di luar Roblox Studio

Pakai:
  pronesia2                 Buka aplikasi (server lokal + jendela)
  pronesia2 serve           Jalankan server saja, cetak alamat jendela
  pronesia2 install         Pasang plugin penghubung ke Roblox Studio
        [--plugins-dir DIR] folder Plugins lain
  pronesia2 token           Tampilkan folder data dan berkas token
  pronesia2 mcp             Server MCP stdio (dipakai CLI AI di terminal ProNesia)
  pronesia2 --version

Data dipakai bersama ProNesiaCLI v1: %LOCALAPPDATA%\\ProNesiaCLI\\.pronesia (atau PRONESIA_DATA).
Port: 38475 (atau PRONESIA2_PORT).";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map(|s| s.as_str()).unwrap_or("");
    match command {
        "--help" | "-h" | "help" => {
            println!("{HELP}");
            Ok(())
        }
        "--version" | "-V" | "version" => {
            println!("pronesia2 {}", pronesia2::VERSION);
            Ok(())
        }
        "mcp" => pronesia2::mcp::run(),
        "install" => {
            let store = store::Store::open(store::default_root())?;
            let path = install::install(&store, arg_value(&args, "--plugins-dir").map(PathBuf::from)).map_err(|e| anyhow::anyhow!(e.message))?;
            println!("Plugin penghubung terpasang: {}\nBuka ulang place di Roblox Studio.", path.display());
            Ok(())
        }
        "token" => {
            let store = store::Store::open(store::default_root())?;
            println!("Folder data: {}\nToken: {}", store.root.display(), store.root.join("connection-token.txt").display());
            Ok(())
        }
        "" | "start" | "serve" => {
            let open_window = command != "serve" && !args.iter().any(|a| a == "--no-window");
            let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
            runtime.block_on(start(open_window))
        }
        other => {
            eprintln!("Perintah tidak dikenal: {other}\n\n{HELP}");
            std::process::exit(2);
        }
    }
}

async fn start(open_window: bool) -> anyhow::Result<()> {
    let port: u16 = std::env::var("PRONESIA2_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(pronesia2::app::DEFAULT_PORT);
    let store = store::Store::open(store::default_root())?;
    let token = store.token.clone();
    let app = App::new(store);
    let (port, server) = match pronesia2::serve(app.clone(), port).await {
        Ok(started) => started,
        Err(error) => {
            // Sudah jalan? Minta jendela baru dari aplikasi yang sudah terbuka.
            let url = format!("http://127.0.0.1:{port}/launch");
            let response = reqwest::Client::new().post(&url).bearer_auth(&token).send().await;
            if let Ok(response) = response {
                if let Ok(body) = response.json::<serde_json::Value>().await {
                    if let Some(window_url) = body["url"].as_str() {
                        println!("ProNesia CLI 2 sudah berjalan; membuka jendela baru.");
                        window::open(window_url);
                        return Ok(());
                    }
                }
            }
            anyhow::bail!("Port {port} sedang dipakai program lain ({error}). Tutup program itu atau set PRONESIA2_PORT.");
        }
    };
    println!("ProNesia CLI 2 {} berjalan di http://127.0.0.1:{port}", pronesia2::VERSION);
    println!("Folder data: {}", app.store.root.display());
    let url = app.launch_url();
    if open_window {
        window::open(&url);
        println!("Jendela dibuka. Tutup terminal ini untuk keluar dari aplikasi.");
    } else {
        println!("Buka jendela: {url}");
    }
    tokio::select! {
        _ = server => {}
        _ = tokio::signal::ctrl_c() => {}
    }
    app.terminals.close_all();
    Ok(())
}
