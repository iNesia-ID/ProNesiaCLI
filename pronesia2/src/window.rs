//! Jendela aplikasi. Di Windows: jendela sendiri dengan WebView2 bawaan Windows (tanpa tab, alamat, atau ekstensi
//! browser). Kalau WebView2 tidak ada atau gagal dibuat, ProNesia CLI 2 terbuka di browser bawaan seperti sebelumnya.
//!
//! Supaya jendela pasti tampil:
//! - event loop dan jendela dibuat di thread utama (thread lain bisa membuat jendela yang tidak pernah muncul);
//! - data WebView2 disimpan di folder data ProNesia, bukan di samping exe (folder exe bisa tidak boleh ditulisi,
//!   dan WebView2 lalu gagal tanpa jendela);
//! - jendela dibuat terlihat, ukurannya dibatasi layar, posisinya di tengah layar utama, lalu diberi fokus.

/// Buka URL di browser bawaan PC. Di Windows lewat ShellExecuteW (cara yang sama dengan Explorer membuka tautan).
#[cfg(windows)]
pub fn open(url: &str) {
    use std::ffi::c_void;
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(window: *mut c_void, operation: *const u16, file: *const u16, parameters: *const u16, directory: *const u16, show: i32) -> isize;
    }
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (operation, file) = (wide("open"), wide(url));
    // SW_SHOWNORMAL = 1. Nilai di atas 32 berarti berhasil.
    let result = unsafe { ShellExecuteW(std::ptr::null_mut(), operation.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), 1) };
    if result <= 32 {
        // rundll32 membuka URL di browser bawaan tanpa melewati cmd (aman untuk & di URL).
        let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
    }
}

#[cfg(not(windows))]
pub fn open(url: &str) {
    let program = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let _ = std::process::Command::new(program).arg(url).spawn();
}

/// Alamat yang boleh dibuka di dalam jendela: hanya server ProNesia CLI 2 sendiri. Selain itu dibuka di browser.
pub fn is_app_url(url: &str, port: u16) -> bool {
    [format!("http://127.0.0.1:{port}/"), format!("http://localhost:{port}/"), format!("http://[::1]:{port}/")]
        .iter()
        .any(|base| url.starts_with(base.as_str()))
}

/// Ukuran awal jendela (piksel fisik): 1280 x 860 dikali skala layar, tapi tidak lebih dari 90% layar.
pub fn initial_size(screen: (u32, u32), scale: f64) -> (u32, u32) {
    let want = ((1280.0 * scale) as u32, (860.0 * scale) as u32);
    let limit = ((screen.0 as f64 * 0.9) as u32, (screen.1 as f64 * 0.9) as u32);
    (want.0.min(limit.0).max(640.min(screen.0)), want.1.min(limit.1).max(480.min(screen.1)))
}

/// Posisi kiri atas supaya jendela di tengah layar (koordinat fisik, layar bisa mulai dari angka negatif).
pub fn centered(screen_pos: (i32, i32), screen: (u32, u32), window: (u32, u32)) -> (i32, i32) {
    let x = screen_pos.0 + (screen.0 as i32 - window.0 as i32).max(0) / 2;
    let y = screen_pos.1 + (screen.1 as i32 - window.1 as i32).max(0) / 2;
    (x, y)
}

#[cfg(windows)]
pub use native::{Control, Native};

#[cfg(windows)]
mod native {
    use std::path::Path;
    use tao::dpi::{PhysicalPosition, PhysicalSize};
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy};
    use tao::platform::run_return::EventLoopExtRunReturn;
    use tao::window::{Window, WindowBuilder};
    use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder};

    #[derive(Debug, Clone)]
    enum Command {
        Focus,
        Close,
        /// Judul halaman berubah (nama place): judul jendela ikut, supaya beberapa jendela bisa dibedakan.
        Title(String),
    }

    /// Kendali jendela dari thread lain (server, tombol Keluar, klik dua kali lagi).
    #[derive(Clone)]
    pub struct Control(EventLoopProxy<Command>);

    impl Control {
        pub fn focus(&self) {
            let _ = self.0.send_event(Command::Focus);
        }
        pub fn close(&self) {
            let _ = self.0.send_event(Command::Close);
        }
    }

    pub struct Native {
        event_loop: EventLoop<Command>,
        window: Window,
        // WebView dan WebContext harus hidup selama jendela ada.
        _webview: WebView,
        _context: WebContext,
    }

    impl Native {
        /// Buat jendela yang memuat `url`. Gagal (dengan alasan) kalau WebView2 tidak ada atau tidak bisa dibuat;
        /// pemanggil lalu memakai browser. Harus dipanggil di thread utama.
        pub fn create(url: &str, port: u16, data_dir: &Path) -> Result<Self, String> {
            let version = wry::webview_version().map_err(|e| format!("WebView2 Runtime tidak ditemukan ({e})"))?;
            let event_loop = EventLoopBuilder::<Command>::with_user_event().build();
            let mut builder = WindowBuilder::new().with_title("ProNesia CLI 2").with_visible(true).with_focused(true);
            let monitor = event_loop.primary_monitor().or_else(|| event_loop.available_monitors().next());
            let mut position = None;
            if let Some(monitor) = &monitor {
                let screen = monitor.size();
                let size = super::initial_size((screen.width, screen.height), monitor.scale_factor());
                let pos = monitor.position();
                let (x, y) = super::centered((pos.x, pos.y), (screen.width, screen.height), size);
                builder = builder.with_inner_size(PhysicalSize::new(size.0, size.1));
                position = Some(PhysicalPosition::new(x, y));
            } else {
                builder = builder.with_inner_size(tao::dpi::LogicalSize::new(1280.0, 860.0));
            }
            if let Some(position) = position {
                builder = builder.with_position(position);
            }
            let window = builder.build(&event_loop).map_err(|e| format!("jendela tidak bisa dibuat ({e})"))?;

            let _ = std::fs::create_dir_all(data_dir);
            let mut context = WebContext::new(Some(data_dir.to_path_buf()));
            let titles = event_loop.create_proxy();
            let webview = WebViewBuilder::new_with_web_context(&mut context)
                .with_document_title_changed_handler(move |title| {
                    let _ = titles.send_event(Command::Title(title));
                })
                .with_url(url)
                .with_background_color((15, 19, 32, 255))
                .with_focused(true)
                .with_navigation_handler(move |target| {
                    if super::is_app_url(&target, port) {
                        return true;
                    }
                    // Tautan luar (misalnya halaman kunci API) dibuka di browser, bukan di jendela ini.
                    if target.starts_with("http://") || target.starts_with("https://") {
                        super::open(&target);
                    }
                    false
                })
                .with_new_window_req_handler(|target, _features| {
                    if target.starts_with("http://") || target.starts_with("https://") {
                        super::open(&target);
                    }
                    NewWindowResponse::Deny
                })
                .build(&window)
                .map_err(|e| format!("WebView2 {version} gagal dibuat ({e})"))?;

            window.set_visible(true);
            window.set_focus();
            Ok(Self { event_loop, window, _webview: webview, _context: context })
        }

        pub fn control(&self) -> Control {
            Control(self.event_loop.create_proxy())
        }

        /// Jalankan jendela sampai ditutup. `may_close` ditanya saat pengguna menekan X; false = jendela tetap.
        pub fn run(mut self, may_close: impl Fn(&Window) -> bool) {
            let window = self.window;
            self.event_loop.run_return(|event, _, control_flow| {
                *control_flow = ControlFlow::Wait;
                match event {
                    Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                        if may_close(&window) {
                            window.set_visible(false);
                            *control_flow = ControlFlow::Exit;
                        }
                    }
                    Event::UserEvent(Command::Close) => {
                        window.set_visible(false);
                        *control_flow = ControlFlow::Exit;
                    }
                    Event::UserEvent(Command::Title(title)) => {
                        let title: String = title.chars().take(120).collect();
                        window.set_title(if title.trim().is_empty() { "ProNesia CLI 2" } else { &title });
                    }
                    Event::UserEvent(Command::Focus) => {
                        window.set_visible(true);
                        window.set_minimized(false);
                        window.set_focus();
                    }
                    _ => {}
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_own_server_stays_in_window() {
        assert!(is_app_url("http://127.0.0.1:38475/open?code=ab", 38475));
        assert!(is_app_url("http://localhost:38475/", 38475));
        assert!(!is_app_url("http://127.0.0.1:38471/", 38475));
        assert!(!is_app_url("http://127.0.0.1:38475.evil.test/", 38475));
        assert!(!is_app_url("https://platform.openai.com/api-keys", 38475));
    }

    #[test]
    fn window_fits_the_screen() {
        assert_eq!(initial_size((1920, 1080), 1.0), (1280, 860));
        // Laptop 1366x768: dibatasi 90% layar.
        assert_eq!(initial_size((1366, 768), 1.0), (1229, 691));
        // Skala 150% di layar 1920x1080 fisik.
        assert_eq!(initial_size((1920, 1080), 1.5), (1728, 972));
        let size = initial_size((1366, 768), 1.0);
        assert_eq!(centered((0, 0), (1366, 768), size), (68, 38));
        assert_eq!(centered((-1920, 0), (1920, 1080), (1280, 860)), (-1600, 110));
    }
}
