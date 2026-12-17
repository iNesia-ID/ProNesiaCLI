//! pronesia2-window.exe <alamat sekali pakai> <folder data WebView2>
//!
//! Jendela ringan untuk UI ProNesia CLI 2 memakai WebView2 bawaan Windows, jadi tidak perlu Chrome atau Edge.
//! Kode keluar 3 = WebView2 tidak bisa dibuat (pronesia2.exe lalu membuka browser sebagai cadangan; alamat sekali
//! pakai belum terpakai). Jendela menutup sendiri kalau server ProNesia CLI 2 berhenti (tombol Keluar).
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
    let (Some(url), Some(data_dir)) = (args.first(), args.get(1)) else {
        std::process::exit(2);
    };
    if let Err(reason) = win::run(url, std::path::PathBuf::from(data_dir)) {
        eprintln!("{reason}");
        std::process::exit(3);
    }
}

#[cfg(windows)]
mod win {
    use crate::window_rules::{host_port, origin, stays_inside};
    use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
    use std::time::{Duration, Instant};
    use tao::dpi::LogicalSize;
    use tao::event::{Event, StartCause, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoop};
    use tao::window::WindowBuilder;
    use wry::{NewWindowResponse, WebContext, WebViewBuilder};

    const BACKGROUND: (u8, u8, u8, u8) = (0x0f, 0x13, 0x20, 255);
    const CHECK_EVERY: Duration = Duration::from_secs(2);

    /// Buka di browser bawaan (tautan luar), lewat ShellExecuteW seperti Explorer.
    fn open_outside(url: &str) {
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

    fn server_alive(addr: &SocketAddr) -> bool {
        TcpStream::connect_timeout(addr, Duration::from_millis(800)).is_ok()
    }

    pub fn run(url: &str, data_dir: std::path::PathBuf) -> Result<(), String> {
        let origin = origin(url);
        let server = host_port(&origin).to_socket_addrs().ok().and_then(|mut a| a.next()).ok_or("alamat server tidak dikenal")?;
        let _ = std::fs::create_dir_all(&data_dir);
        let event_loop = EventLoop::new();
        let window = WindowBuilder::new()
            .with_title("ProNesia CLI 2")
            .with_inner_size(LogicalSize::new(1280.0, 820.0))
            .with_min_inner_size(LogicalSize::new(640.0, 420.0))
            .with_background_color(BACKGROUND)
            .build(&event_loop)
            .map_err(|e| format!("jendela: {e}"))?;
        let mut context = WebContext::new(Some(data_dir));
        let inside = origin.clone();
        let popup = origin.clone();
        let webview = WebViewBuilder::new_with_web_context(&mut context)
            .with_url(url)
            .with_background_color(BACKGROUND)
            .with_clipboard(true)
            .with_devtools(false)
            .with_navigation_handler(move |next| {
                if stays_inside(&next, &inside) {
                    return true;
                }
                open_outside(&next);
                false
            })
            .with_new_window_req_handler(move |next, _features| {
                // Gambar screenshot dan halaman ProNesia lain boleh membuka jendela sendiri; situs luar ke browser.
                if stays_inside(&next, &popup) {
                    return NewWindowResponse::Allow;
                }
                open_outside(&next);
                NewWindowResponse::Deny
            })
            .build(&window)
            .map_err(|e| format!("WebView2: {e}"))?;
        window.set_visible(true);
        window.set_focus();
        let mut misses = 0;
        event_loop.run(move |event, _, flow| {
            let _keep = (&webview, &window);
            match event {
                Event::NewEvents(StartCause::Init) | Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                    // Server berhenti (Keluar atau ditutup): jendela ikut tutup.
                    if server_alive(&server) {
                        misses = 0;
                    } else {
                        misses += 1;
                    }
                    *flow = if misses >= 2 { ControlFlow::Exit } else { ControlFlow::WaitUntil(Instant::now() + CHECK_EVERY) };
                }
                Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *flow = ControlFlow::Exit,
                _ => {}
            }
        })
    }
}
