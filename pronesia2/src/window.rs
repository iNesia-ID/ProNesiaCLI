//! Jendela aplikasi. Di Windows: jendela sendiri dengan WebView2 bawaan Windows (tanpa tab, alamat, atau ekstensi
//! browser). Kalau WebView2 tidak ada atau gagal dibuat, ProNesia CLI 2 terbuka di browser bawaan seperti sebelumnya.
//!
//! Jendelanya dijalankan oleh pronesia2-window.exe (viewer/), yang disimpan di dalam pronesia2.exe dan dikeluarkan ke
//! folder data saat pertama dibuka, bersama WebView2Loader.dll. Alasannya: wry memuat WebView2Loader.dll langsung
//! saat exe dimulai. Kalau wry ada di pronesia2.exe, exe itu langsung gagal ("WebView2Loader.dll was not found")
//! di PC mana pun yang tidak punya DLL itu di samping exe, dan tidak ada yang bisa dilakukan untuk jatuh ke browser.
//! Sekarang pronesia2.exe selalu jalan, dan kalau jendela gagal, browser dipakai.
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

pub use crate::window_rules::{centered, initial_size, is_app_url};

#[cfg(windows)]
pub use native::{Control, Native};

/// pronesia2-window.exe dan WebView2Loader.dll, dimasukkan build.rs (kosong kalau dibangun tanpa jendela).
#[cfg(windows)]
mod native {
    use std::io::{BufRead, BufReader, Write};
    use std::path::Path;
    use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    const VIEWER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pronesia2-window.exe"));
    const LOADER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/WebView2Loader.dll"));
    /// Waktu maksimal sampai WebView2 siap (pertama kali di PC lambat bisa beberapa detik).
    const READY_TIMEOUT: Duration = Duration::from_secs(45);

    /// Kendali jendela dari thread lain (server, tombol Keluar, klik dua kali lagi).
    #[derive(Clone)]
    pub struct Control(Arc<Mutex<ChildStdin>>);

    impl Control {
        fn send(&self, line: &str) {
            let mut stdin = self.0.lock().unwrap();
            let _ = writeln!(stdin, "{line}");
            let _ = stdin.flush();
        }
        pub fn focus(&self) {
            self.send("focus");
        }
        pub fn close(&self) {
            self.send("close");
        }
    }

    pub struct Native {
        child: Child,
        lines: mpsc::Receiver<String>,
        control: Control,
    }

    /// Keluarkan berkas ke folder data kalau belum ada atau ukurannya beda (versi lain).
    fn unpack(dir: &Path, name: &str, bytes: &[u8]) -> Result<std::path::PathBuf, String> {
        let path = dir.join(name);
        if std::fs::metadata(&path).map(|m| m.len() == bytes.len() as u64).unwrap_or(false) {
            return Ok(path);
        }
        std::fs::create_dir_all(dir).map_err(|e| format!("folder {} tidak bisa dibuat ({e})", dir.display()))?;
        let temp = dir.join(format!("{name}.tmp"));
        std::fs::write(&temp, bytes).map_err(|e| format!("{} tidak bisa ditulis ({e})", temp.display()))?;
        std::fs::rename(&temp, &path).map_err(|e| format!("{} tidak bisa ditulis ({e})", path.display()))?;
        Ok(path)
    }

    fn read_lines(stdout: ChildStdout) -> mpsc::Receiver<String> {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line.trim().to_string()).is_err() {
                    break;
                }
            }
        });
        rx
    }

    impl Native {
        /// Buat jendela yang memuat `url`. Gagal (dengan alasan) kalau WebView2 tidak ada atau tidak bisa dibuat;
        /// pemanggil lalu memakai browser, dan alamat sekali pakai belum terpakai.
        pub fn create(url: &str, port: u16, data_dir: &Path) -> Result<Self, String> {
            if VIEWER.is_empty() {
                return Err("exe ini dibangun tanpa jendela sendiri".into());
            }
            if std::env::var_os("PRONESIA2_BROWSER").is_some() {
                return Err("PRONESIA2_BROWSER diisi".into());
            }
            let dir = crate::store::default_root().join("window").join(crate::VERSION);
            let viewer = unpack(&dir, "pronesia2-window.exe", VIEWER)?;
            unpack(&dir, "WebView2Loader.dll", LOADER)?;
            let mut child = Command::new(&viewer)
                .arg(url)
                .arg(port.to_string())
                .arg(data_dir)
                .current_dir(&dir)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| format!("{} tidak bisa dijalankan ({e})", viewer.display()))?;
            let stdin = child.stdin.take().ok_or("jendela tanpa stdin")?;
            let lines = read_lines(child.stdout.take().ok_or("jendela tanpa stdout")?);
            let mut stderr = child.stderr.take();
            let control = Control(Arc::new(Mutex::new(stdin)));
            match lines.recv_timeout(READY_TIMEOUT) {
                Ok(line) if line == "ready" => Ok(Native { child, lines, control }),
                other => {
                    let _ = child.kill();
                    let status = child.wait().map(|s| s.to_string()).unwrap_or_default();
                    let mut detail = String::new();
                    if let Some(stderr) = stderr.as_mut() {
                        let _ = std::io::Read::read_to_string(stderr, &mut detail);
                    }
                    let detail = detail.trim();
                    Err(match other {
                        Err(mpsc::RecvTimeoutError::Timeout) => "WebView2 tidak siap dalam 45 detik".to_string(),
                        _ if !detail.is_empty() => detail.to_string(),
                        _ => format!("jendela berhenti sebelum tampil ({status})"),
                    })
                }
            }
        }

        pub fn control(&self) -> Control {
            self.control.clone()
        }

        /// Jalankan jendela sampai ditutup. `may_close` ditanya saat pengguna menekan X; false = jendela tetap.
        pub fn run(mut self, may_close: impl Fn() -> bool) {
            while let Ok(line) = self.lines.recv() {
                if line == "close-requested" {
                    self.control.send(if may_close() { "close" } else { "keep" });
                }
            }
            let _ = self.child.wait();
        }
    }
}
