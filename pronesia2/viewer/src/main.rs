//! pronesia2-window.exe <alamat sekali pakai> <port> <folder data WebView2>
//!
//! Jendela ProNesia CLI 2 dengan WebView2 bawaan Windows. Dijalankan dan dikendalikan oleh pronesia2.exe lewat
//! stdin/stdout, satu perintah per baris:
//! - keluar: `ready` (jendela dan WebView2 sudah dibuat), `close-requested` (pengguna menekan X);
//! - masuk: `focus` (munculkan ke depan), `close` (tutup), `keep` (jangan tutup). stdin habis = pronesia2.exe
//!   berhenti, jendela ikut tutup.
//!
//! Kalau WebView2 tidak bisa dibuat, alasannya ditulis ke stderr dan exe keluar dengan kode 3; alamat sekali pakai
//! belum terpakai, jadi pronesia2.exe bisa membukanya di browser.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[path = "../../src/window_rules.rs"]
#[allow(dead_code)]
mod window_rules;

#[cfg(not(windows))]
fn main() {
    eprintln!("pronesia2-window hanya untuk Windows.");
    std::process::exit(3);
}

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(url), Some(port), Some(data_dir)) = (args.first(), args.get(1).and_then(|p| p.parse().ok()), args.get(2)) else {
        eprintln!("Pakai: pronesia2-window <url> <port> <folder data>");
        std::process::exit(2);
    };
    if let Err(reason) = win::run(url, port, std::path::Path::new(data_dir)) {
        eprintln!("{reason}");
        std::process::exit(3);
    }
}

#[cfg(windows)]
mod win {
    use crate::window_rules::{centered, initial_size, is_app_url};
    use std::io::{BufRead, Write};
    use std::path::Path;
    use tao::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoopBuilder};
    use tao::window::WindowBuilder;
    use wry::{NewWindowResponse, WebContext, WebViewBuilder};

    #[derive(Debug)]
    enum Command {
        Focus,
        Close,
        Keep,
    }

    /// Tautan luar dibuka di browser bawaan (ShellExecuteW, seperti Explorer).
    fn open_outside(url: &str) {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return;
        }
        use std::ffi::c_void;
        #[link(name = "shell32")]
        extern "system" {
            fn ShellExecuteW(window: *mut c_void, operation: *const u16, file: *const u16, parameters: *const u16, directory: *const u16, show: i32) -> isize;
        }
        let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let (operation, file) = (wide("open"), wide(url));
        unsafe {
            ShellExecuteW(std::ptr::null_mut(), operation.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), 1);
        }
    }

    fn say(line: &str) {
        let mut out = std::io::stdout();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }

    pub fn run(url: &str, port: u16, data_dir: &Path) -> Result<(), String> {
        let version = wry::webview_version().map_err(|e| format!("WebView2 Runtime tidak ditemukan ({e})"))?;
        let event_loop = EventLoopBuilder::<Command>::with_user_event().build();
        let mut builder = WindowBuilder::new().with_title("ProNesia CLI 2").with_visible(true).with_focused(true);
        match event_loop.primary_monitor().or_else(|| event_loop.available_monitors().next()) {
            Some(monitor) => {
                let screen = monitor.size();
                let size = initial_size((screen.width, screen.height), monitor.scale_factor());
                let pos = monitor.position();
                let (x, y) = centered((pos.x, pos.y), (screen.width, screen.height), size);
                builder = builder.with_inner_size(PhysicalSize::new(size.0, size.1)).with_position(PhysicalPosition::new(x, y));
            }
            None => builder = builder.with_inner_size(LogicalSize::new(1280.0, 860.0)),
        }
        let window = builder.build(&event_loop).map_err(|e| format!("jendela tidak bisa dibuat ({e})"))?;

        let _ = std::fs::create_dir_all(data_dir);
        let mut context = WebContext::new(Some(data_dir.to_path_buf()));
        let webview = WebViewBuilder::new_with_web_context(&mut context)
            .with_url(url)
            .with_background_color((15, 19, 32, 255))
            .with_focused(true)
            .with_navigation_handler(move |target| {
                if is_app_url(&target, port) {
                    return true;
                }
                // Tautan luar (misalnya halaman kunci API) dibuka di browser, bukan di jendela ini.
                open_outside(&target);
                false
            })
            .with_new_window_req_handler(|target, _features| {
                open_outside(&target);
                NewWindowResponse::Deny
            })
            .build(&window)
            .map_err(|e| format!("WebView2 {version} gagal dibuat ({e})"))?;
        window.set_visible(true);
        window.set_focus();

        // Perintah dari pronesia2.exe. stdin habis (pronesia2.exe berhenti) = tutup.
        let proxy = event_loop.create_proxy();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let command = match line.as_deref().map(str::trim) {
                    Ok("focus") => Command::Focus,
                    Ok("close") => Command::Close,
                    Ok("keep") => Command::Keep,
                    Ok(_) => continue,
                    Err(_) => break,
                };
                if proxy.send_event(command).is_err() {
                    return;
                }
            }
            let _ = proxy.send_event(Command::Close);
        });
        say("ready");

        event_loop.run(move |event, _, control_flow| {
            let _keep = (&webview, &context);
            *control_flow = ControlFlow::Wait;
            match event {
                Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => say("close-requested"),
                Event::UserEvent(Command::Close) => {
                    window.set_visible(false);
                    *control_flow = ControlFlow::Exit;
                }
                Event::UserEvent(Command::Focus) => {
                    window.set_visible(true);
                    window.set_minimized(false);
                    window.set_focus();
                }
                Event::UserEvent(Command::Keep) => {}
                _ => {}
            }
        })
    }
}
