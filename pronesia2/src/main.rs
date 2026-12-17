//! pronesia2.exe: klik dua kali membuka aplikasi (server lokal + jendela), memasang plugin penghubung Studio
//! sendiri, dan berjalan tanpa jendela konsol. Galat ditampilkan di kotak pesan dan dicatat di pronesia2.log.
#![cfg_attr(windows, windows_subsystem = "windows")]
use pronesia2::{app::App, install, store, window};
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

const HELP: &str = "ProNesia CLI 2 — ProNesiaCLI di luar Roblox Studio

Pakai:
  pronesia2                 Buka aplikasi (klik dua kali juga bisa). Plugin Studio dipasang sendiri.
  pronesia2 serve           Jalankan server saja, cetak alamat jendela
  pronesia2 install         Pasang plugin penghubung ke Roblox Studio
        [--plugins-dir DIR] folder Plugins lain
  pronesia2 token           Tampilkan folder data dan berkas token
  pronesia2 telegram        Bot Telegram: status, token, on, off, pair, unpair, notif on|off
  pronesia2 mcp             Server MCP stdio (dipakai CLI AI di terminal ProNesia)
  pronesia2 --version

Data dipakai bersama ProNesiaCLI v1: %LOCALAPPDATA%\\ProNesiaCLI\\.pronesia (atau PRONESIA_DATA).
Port: 38475 (atau PRONESIA2_PORT). Catatan galat: pronesia2.log di folder data.";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn log_path() -> PathBuf {
    store::default_root().join("pronesia2.log")
}

/// Catat ke pronesia2.log (berkas dimulai ulang kalau sudah lebih dari 1 MB).
fn log(line: &str) {
    let path = log_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if std::fs::metadata(&path).map(|m| m.len() > 1_000_000).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{} {line}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(process: u32) -> i32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(window: *mut c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
    }

    /// Perintah teks (help, install, token) menulis ke konsol yang menjalankannya.
    pub fn attach_console() {
        unsafe {
            AttachConsole(u32::MAX);
        }
    }

    pub fn message(text: &str, error: bool) {
        let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let (text, caption) = (wide(text), wide("ProNesia CLI 2"));
        let icon = if error { 0x10 } else { 0x40 };
        unsafe {
            MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), icon | 0x10000);
        }
    }
}

#[cfg(not(windows))]
mod win {
    pub fn attach_console() {}
    pub fn message(text: &str, _error: bool) {
        eprintln!("{text}");
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().cloned().unwrap_or_default();
    // Mode aplikasi (klik dua kali) tidak punya konsol: galat harus terlihat sebagai kotak pesan.
    let gui = matches!(command.as_str(), "" | "start");
    if command != "mcp" && !gui {
        win::attach_console();
    }
    std::panic::set_hook(Box::new(move |info| {
        let text = format!("Galat tak terduga: {info}");
        log(&text);
        eprintln!("{text}");
        if gui && std::thread::current().name() == Some("main") {
            win::message(&format!("{text}\n\nCatatan ada di {}", log_path().display()), true);
        }
    }));
    if let Err(error) = run(&command, &args, gui) {
        let text = format!("{error:#}");
        log(&format!("Gagal: {text}"));
        if gui {
            win::message(&format!("ProNesia CLI 2 tidak bisa dibuka.\n\n{text}\n\nCatatan ada di {}", log_path().display()), true);
        } else {
            eprintln!("{text}");
        }
        std::process::exit(1);
    }
}

fn run(command: &str, args: &[String], gui: bool) -> anyhow::Result<()> {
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
            let path = install::install(&store, arg_value(args, "--plugins-dir").map(PathBuf::from)).map_err(|e| anyhow::anyhow!(e.message))?;
            println!("Plugin penghubung terpasang: {}\nBuka ulang place di Roblox Studio.", path.display());
            Ok(())
        }
        "token" => {
            let store = store::Store::open(store::default_root())?;
            println!("Folder data: {}\nToken: {}", store.root.display(), store.root.join("connection-token.txt").display());
            Ok(())
        }
        "telegram" => pronesia2::telegram::cli(&args[1..]),
        "" | "start" | "serve" => {
            let open_window = command != "serve" && !args.iter().any(|a| a == "--no-window");
            let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
            runtime.block_on(start(open_window, gui))
        }
        other => {
            eprintln!("Perintah tidak dikenal: {other}\n\n{HELP}");
            std::process::exit(2);
        }
    }
}

/// Aplikasi lain di port ini? Kalau ProNesia CLI 2 versi lain, minta berhenti (pembaruan); kalau versi sama,
/// minta jendela baru. Ok(true) = sudah ditangani, tidak perlu menjalankan server sendiri.
async fn existing_instance(port: u16, token: &str, open_window: bool) -> anyhow::Result<bool> {
    let http = reqwest::Client::builder().timeout(Duration::from_secs(5)).no_proxy().build()?;
    let base = format!("http://127.0.0.1:{port}");
    let health: serde_json::Value = match http.get(format!("{base}/health")).send().await {
        Ok(response) => response.json().await.unwrap_or_default(),
        Err(_) => return Ok(false),
    };
    if health["name"] != "ProNesia CLI 2" {
        anyhow::bail!("Port {port} sedang dipakai program lain. Tutup program itu, lalu buka pronesia2.exe lagi.");
    }
    if health["version"] != pronesia2::VERSION {
        let quit = http.post(format!("{base}/quit")).bearer_auth(token).send().await;
        if quit.map(|r| r.status().is_success()).unwrap_or(false) {
            log(&format!("Menghentikan ProNesia CLI 2 versi {} untuk diganti {}", health["version"], pronesia2::VERSION));
            return Ok(false);
        }
        anyhow::bail!(
            "ProNesia CLI 2 versi lama ({}) masih berjalan. Tutup jendela PowerShell atau konsol yang menjalankannya, lalu buka pronesia2.exe lagi.",
            health["version"].as_str().unwrap_or("?")
        );
    }
    let body: serde_json::Value = http.post(format!("{base}/launch")).bearer_auth(token).send().await?.json().await?;
    match body["url"].as_str() {
        Some(url) => {
            if open_window {
                window::open(url);
            } else {
                println!("ProNesia CLI 2 sudah berjalan. Buka jendela: {url}");
            }
            Ok(true)
        }
        None => anyhow::bail!("ProNesia CLI 2 lain sudah berjalan tapi menolak membuka jendela (token beda?)."),
    }
}

async fn start(open_window: bool, gui: bool) -> anyhow::Result<()> {
    let port: u16 = std::env::var("PRONESIA2_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(pronesia2::app::DEFAULT_PORT);
    let root = store::default_root();
    let store = store::Store::open(&root).map_err(|e| anyhow::anyhow!("Folder data {} tidak bisa dipakai: {e}", root.display()))?;
    let token = store.token.clone();
    let app = App::new(store);
    let mut attempt = 0;
    let (port, server) = loop {
        match pronesia2::serve(app.clone(), port).await {
            Ok(started) => break started,
            Err(error) => {
                attempt += 1;
                if attempt == 1 && existing_instance(port, &token, open_window).await? {
                    return Ok(());
                }
                if attempt >= 20 {
                    anyhow::bail!("Port {port} masih dipakai ({error}). Tutup program yang memakainya, lalu buka pronesia2.exe lagi.");
                }
                // Versi lama sedang berhenti: tunggu port kosong.
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
    };
    log(&format!("ProNesia CLI 2 {} berjalan di port {port} ({})", pronesia2::VERSION, app.exe.display()));
    println!("ProNesia CLI 2 {} berjalan di http://127.0.0.1:{port}", pronesia2::VERSION);
    println!("Folder data: {}", app.store.root.display());
    if gui {
        // Plugin penghubung yang sudah terpasang diperbarui sendiri. Pemasangan pertama sengaja lewat Pengaturan
        // dulu, sampai laporan Studio tertutup sendiri saat plugin v1 dan v2 aktif bersamaan sudah jelas.
        let installed = install::plugins_dir().map(|dir| dir.join(install::PLUGIN_FILE).exists()).unwrap_or(false);
        if installed {
            match install::ensure(&app.store, None) {
                Ok(Some(path)) => {
                    log(&format!("Plugin penghubung diperbarui: {}", path.display()));
                    app.set_notice("Plugin penghubung Roblox Studio sudah diperbarui. Kalau Studio sedang terbuka, tutup lalu buka lagi place-nya.");
                }
                Ok(None) => {}
                Err(error) => log(&format!("Plugin penghubung gagal diperbarui: {}", error.message)),
            }
        } else {
            app.set_notice("Plugin penghubung Roblox Studio belum terpasang. Pasang dari Pengaturan kalau ingin menyambung ke Studio.");
        }
    }
    let url = app.launch_url();
    if open_window {
        window::open(&url);
    } else {
        println!("Buka jendela: {url}");
    }
    let ctrl_c = async {
        // Tanpa konsol, ctrl_c bisa gagal; jangan sampai itu menutup aplikasi.
        if gui || tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    tokio::select! {
        _ = server => log("Server berhenti."),
        _ = app.shutdown.notified() => log("Keluar dari aplikasi."),
        _ = ctrl_c => {}
    }
    app.terminals.close_all();
    Ok(())
}
