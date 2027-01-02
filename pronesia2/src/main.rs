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
  pronesia2 window [--project KUNCI]
                            Jendela tambahan untuk aplikasi yang sedang berjalan (misalnya place kedua)
  pronesia2 install         Pasang plugin penghubung ke Roblox Studio
        [--plugins-dir DIR] folder Plugins lain
        [--animator]        juga pasang editor animasi ProNesia Animator (sekitar 11 MB)
  pronesia2 token           Tampilkan folder data dan berkas token
  pronesia2 ask \"<tugas>\"   Agen AI dari terminal (pronesia2 ask --help untuk opsinya)
  pronesia2 places          Daftar place yang tersambung
  pronesia2 telegram        Bot Telegram: status, token, on, off, pair, unpair, notif on|off
  pronesia2 mcp             Server MCP stdio (dipakai CLI AI di terminal ProNesia)
  pronesia2 studio-mcp      Server MCP Roblox Studio untuk CLI AI di terminal ProNesia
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

    #[link(name = "user32")]
    extern "system" {
        fn AllowSetForegroundWindow(process: u32) -> i32;
    }

    /// Klik dua kali lagi: izinkan aplikasi yang sudah jalan memajukan jendelanya.
    pub fn allow_foreground() {
        unsafe {
            AllowSetForegroundWindow(u32::MAX);
        }
    }

    /// Tanya sebelum menutup jendela saat masih ada terminal (claude, codex, dll.) yang berjalan.
    pub fn confirm_close(window: &tao::window::Window, terminals: usize) -> bool {
        use tao::platform::windows::WindowExtWindows;
        let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let text = wide(&format!(
            "Masih ada {terminals} terminal yang berjalan. Menutup jendela menghentikan ProNesia CLI 2, menutup terminal itu, dan memutus Studio.\n\nTutup sekarang?"
        ));
        let caption = wide("ProNesia CLI 2");
        // MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2; IDYES = 6.
        unsafe { MessageBoxW(window.hwnd() as *mut c_void, text.as_ptr(), caption.as_ptr(), 0x4 | 0x30 | 0x100) == 6 }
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
    pub fn allow_foreground() {}
    pub fn message(text: &str, _error: bool) {
        eprintln!("{text}");
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().cloned().unwrap_or_default();
    // Mode aplikasi (klik dua kali) tidak punya konsol: galat harus terlihat sebagai kotak pesan.
    let gui = matches!(command.as_str(), "" | "start" | "window");
    if !["mcp", "studio-mcp", "cli-event"].contains(&command.as_str()) && !gui {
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
        "studio-mcp" => pronesia2::studio_mcp::run_stdio_proxy(),
        // Dipanggil Codex (notify) dan Gemini CLI (hook) di terminal ProNesia, bukan oleh pengguna.
        "cli-event" => {
            pronesia2::cliwatch::run_event(&args[1..]);
            Ok(())
        }
        "install" => {
            let store = store::Store::open(store::default_root())?;
            let path = install::install(&store, arg_value(args, "--plugins-dir").map(PathBuf::from)).map_err(|e| anyhow::anyhow!(e.message))?;
            println!("Plugin penghubung terpasang: {}", path.display());
            if args.iter().any(|a| a == "--animator") {
                let dir = path.parent().map(PathBuf::from);
                match install::install_animator(dir).map_err(|e| anyhow::anyhow!(e.message))? {
                    Some(animator) => println!("ProNesia Animator terpasang: {}", animator.display()),
                    None => println!("ProNesia Animator sudah terbaru."),
                }
            }
            println!("Buka ulang place di Roblox Studio.");
            Ok(())
        }
        "token" => {
            let store = store::Store::open(store::default_root())?;
            println!("Folder data: {}\nToken: {}", store.root.display(), store.root.join("connection-token.txt").display());
            Ok(())
        }
        "telegram" => pronesia2::telegram::cli(&args[1..]),
        "ask" | "places" => {
            let rest = &args[1..];
            if rest.iter().any(|a| a == "--help" || a == "-h") {
                println!("{}", pronesia2::ask::USAGE);
                return Ok(());
            }
            let code = if command == "ask" { pronesia2::ask::ask_cli(rest)? } else { pronesia2::ask::places_cli(rest)? };
            std::process::exit(code);
        }
        "window" => {
            let project = arg_value(args, "--project").unwrap_or_default();
            let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
            let (url, port) = runtime.block_on(extra_window_url(&project))?;
            drop(runtime);
            show_window(&url, port, None);
            Ok(())
        }
        "" | "start" | "serve" => {
            let open_window = command != "serve" && !args.iter().any(|a| a == "--no-window");
            let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
            match runtime.block_on(start(open_window, gui))? {
                Started::Handled => Ok(()),
                // Aplikasi lain (versi sama) sudah jalan tanpa jendela sendiri: jendela ini hanya tampilan.
                Started::Client { url, port } => {
                    show_window(&url, port, None);
                    Ok(())
                }
                Started::Server { app, url, server } => {
                    if open_window {
                        let stopped = {
                            let app = app.clone();
                            async move { wait_stopped(&app, server, gui).await }
                        };
                        show_window(&url, app.port(), Some((app.clone(), &runtime, Box::pin(stopped))));
                    } else {
                        println!("Buka jendela: {url}");
                        runtime.block_on(wait_stopped(&app, server, gui));
                    }
                    app.terminals.close_all();
                    Ok(())
                }
            }
        }
        other => {
            eprintln!("Perintah tidak dikenal: {other}\n\n{HELP}");
            std::process::exit(2);
        }
    }
}

/// Hasil menyalakan aplikasi.
enum Started {
    /// Aplikasi yang sudah jalan menangani klik dua kali ini (memunculkan jendelanya, atau mencetak alamat).
    Handled,
    /// Aplikasi versi sama sudah jalan tanpa jendela sendiri: buka jendela untuk alamat ini saja.
    Client { url: String, port: u16 },
    /// Server baru berjalan di proses ini.
    Server { app: std::sync::Arc<App>, url: String, server: tokio::task::JoinHandle<()> },
}

/// Aplikasi lain di port ini? Kalau ProNesia CLI 2 versi lain, minta berhenti (pembaruan); kalau versi sama,
/// munculkan jendelanya atau minta alamat jendela baru. Ok(None) = jalankan server sendiri.
async fn existing_instance(port: u16, token: &str, open_window: bool) -> anyhow::Result<Option<Started>> {
    let http = reqwest::Client::builder().timeout(Duration::from_secs(5)).no_proxy().build()?;
    let base = format!("http://127.0.0.1:{port}");
    let health: serde_json::Value = match http.get(format!("{base}/health")).send().await {
        Ok(response) => response.json().await.unwrap_or_default(),
        Err(_) => return Ok(None),
    };
    if health["name"] != "ProNesia CLI 2" {
        anyhow::bail!("Port {port} sedang dipakai program lain. Tutup program itu, lalu buka pronesia2.exe lagi.");
    }
    if health["version"] != pronesia2::VERSION {
        let quit = http.post(format!("{base}/quit")).bearer_auth(token).send().await;
        if quit.map(|r| r.status().is_success()).unwrap_or(false) {
            log(&format!("Menghentikan ProNesia CLI 2 versi {} untuk diganti {}", health["version"], pronesia2::VERSION));
            return Ok(None);
        }
        anyhow::bail!(
            "ProNesia CLI 2 versi lama ({}) masih berjalan. Tutup jendela PowerShell atau konsol yang menjalankannya, lalu buka pronesia2.exe lagi.",
            health["version"].as_str().unwrap_or("?")
        );
    }
    if open_window {
        // Proses yang diklik pengguna boleh memberi izin jendela lain maju ke depan (aturan foreground Windows).
        win::allow_foreground();
        let focused: serde_json::Value = match http.post(format!("{base}/window/focus")).bearer_auth(token).send().await {
            Ok(response) => response.json().await.unwrap_or_default(),
            Err(_) => serde_json::Value::Null,
        };
        if focused["ok"] == true {
            return Ok(Some(Started::Handled));
        }
    }
    let body: serde_json::Value = http.post(format!("{base}/launch")).bearer_auth(token).send().await?.json().await?;
    match body["url"].as_str() {
        Some(url) if open_window => Ok(Some(Started::Client { url: url.to_string(), port })),
        Some(url) => {
            println!("ProNesia CLI 2 sudah berjalan. Buka jendela: {url}");
            Ok(Some(Started::Handled))
        }
        None => anyhow::bail!("ProNesia CLI 2 lain sudah berjalan tapi menolak membuka jendela (token beda?)."),
    }
}

/// Alamat jendela tambahan dari aplikasi yang sedang berjalan, langsung ke place `project` kalau diberikan.
async fn extra_window_url(project: &str) -> anyhow::Result<(String, u16)> {
    let port: u16 = std::env::var("PRONESIA2_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(pronesia2::app::DEFAULT_PORT);
    let store = store::Store::open(store::default_root())?;
    let http = reqwest::Client::builder().timeout(Duration::from_secs(5)).no_proxy().build()?;
    let response = http
        .post(format!("http://127.0.0.1:{port}/launch"))
        .bearer_auth(&store.token)
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("ProNesia CLI 2 belum berjalan. Buka pronesia2.exe dulu."))?;
    let body: serde_json::Value = response.json().await?;
    let url = body["url"].as_str().ok_or_else(|| anyhow::anyhow!("ProNesia CLI 2 menolak membuka jendela (token beda?)."))?;
    let project = project.trim();
    let ok = !project.is_empty() && project.len() <= 100 && project.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    Ok((if ok { format!("{url}&project={project}") } else { url.to_string() }, port))
}

type StopFuture<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>>;

/// Tampilkan ProNesia CLI 2 di jendela sendiri (WebView2), atau di browser kalau tidak bisa.
/// `owner` = aplikasi ini pemilik server: menutup jendela menghentikan aplikasi, dan berhentinya aplikasi (tombol
/// Keluar, versi baru) menutup jendela. Tanpa `owner`, menutup jendela hanya menutup tampilan ini.
#[cfg(windows)]
fn show_window(url: &str, port: u16, owner: Option<(std::sync::Arc<App>, &tokio::runtime::Runtime, StopFuture<'static>)>) {
    let data_dir = store::default_root().join("webview2");
    let native = match window::Native::create(url, port, &data_dir) {
        Ok(native) => native,
        Err(reason) => {
            log(&format!("Jendela sendiri tidak bisa dibuka, pakai browser: {reason}"));
            window::open(url);
            if let Some((_, runtime, stopped)) = owner {
                runtime.block_on(stopped);
            }
            return;
        }
    };
    log("Jendela ProNesia CLI 2 dibuka (WebView2).");
    let app = owner.map(|(app, runtime, stopped)| {
        let control = native.control();
        let focus = control.clone();
        *app.window_focus.lock().unwrap() = Some(std::sync::Arc::new(move || focus.focus()));
        runtime.spawn(async move {
            stopped.await;
            control.close();
        });
        app
    });
    native.run(|window| {
        let Some(app) = &app else { return true };
        let open = app.terminals.alive_count();
        open == 0 || win::confirm_close(window, open)
    });
    if let Some(app) = app {
        *app.window_focus.lock().unwrap() = None;
        log("Jendela ditutup, aplikasi berhenti.");
    }
}

#[cfg(not(windows))]
fn show_window(url: &str, _port: u16, owner: Option<(std::sync::Arc<App>, &tokio::runtime::Runtime, StopFuture<'static>)>) {
    window::open(url);
    if let Some((_, runtime, stopped)) = owner {
        runtime.block_on(stopped);
    }
}

/// Tunggu sampai aplikasi berhenti: server mati, tombol Keluar atau /quit, atau Ctrl+C di konsol.
async fn wait_stopped(app: &App, server: tokio::task::JoinHandle<()>, gui: bool) {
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
}

async fn start(open_window: bool, gui: bool) -> anyhow::Result<Started> {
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
                if attempt == 1 {
                    if let Some(handled) = existing_instance(port, &token, open_window).await? {
                        return Ok(handled);
                    }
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
                    app.set_notice("Plugin penghubung Roblox Studio sudah diperbarui. Studio yang sedang terbuka tetap tersambung dengan plugin lama; versi baru dipakai saat Studio memuat ulang plugin.");
                }
                Ok(None) => {}
                Err(error) => log(&format!("Plugin penghubung gagal diperbarui: {}", error.message)),
            }
            match install::refresh_animator(None) {
                Ok(Some(path)) => log(&format!("ProNesia Animator diperbarui: {}", path.display())),
                Ok(None) => {}
                Err(error) => log(&format!("ProNesia Animator gagal diperbarui: {}", error.message)),
            }
        } else {
            app.set_notice("Plugin penghubung Roblox Studio belum terpasang. Pasang dari Pengaturan kalau ingin menyambung ke Studio.");
        }
    }
    let url = app.launch_url();
    Ok(Started::Server { app, url, server })
}
