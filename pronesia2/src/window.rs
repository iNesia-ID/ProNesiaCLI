//! Jendela aplikasi. Di Windows: jendela sendiri yang ringan (pronesia2-window.exe, memakai WebView2 bawaan
//! Windows), tanpa membuka Chrome atau Edge. Browser bawaan PC hanya cadangan kalau WebView2 tidak bisa dipakai,
//! atau kalau PRONESIA2_BROWSER diisi.
//!
//! Dulu jendela dibuka dengan mode aplikasi Edge (`msedge --app`). Perintah itu diserahkan ke proses Edge yang
//! sudah berjalan di latar (startup boost), dan di sebagian PC jendelanya tidak pernah muncul tanpa galat apa pun.
//! Sekarang jendela dibuat oleh exe kita sendiri, jadi berhasil atau gagalnya terlihat dan dicatat di pronesia2.log.
use std::sync::OnceLock;

static LOGGER: OnceLock<fn(&str)> = OnceLock::new();

/// Tempat mencatat (pronesia2.log), diisi main.rs.
pub fn set_logger(log: fn(&str)) {
    let _ = LOGGER.set(log);
}

#[cfg_attr(not(windows), allow(dead_code))]
fn log(line: &str) {
    if let Some(log) = LOGGER.get() {
        log(line);
    }
}

/// Buka jendela aplikasi ke alamat sekali pakai ini.
pub fn open(url: &str) {
    #[cfg(windows)]
    if std::env::var_os("PRONESIA2_BROWSER").is_none() {
        match native::open(url) {
            Ok(()) => return,
            Err(reason) => log(&format!("Jendela aplikasi tidak bisa dibuka, memakai browser sebagai cadangan: {reason}")),
        }
    }
    open_in_browser(url);
}

/// Browser bawaan PC. Di Windows lewat ShellExecuteW (cara yang sama dengan Explorer membuka tautan).
#[cfg(windows)]
pub fn open_in_browser(url: &str) {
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
pub fn open_in_browser(url: &str) {
    let program = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let _ = std::process::Command::new(program).arg(url).spawn();
}

#[cfg(windows)]
mod native {
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    const VIEWER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pronesia2-window.exe"));
    const LOADER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/WebView2Loader.dll"));
    /// pronesia2-window.exe: WebView2 tidak bisa dibuat (alamat sekali pakai belum terpakai).
    const NO_WEBVIEW: i32 = 3;
    /// Windows menolak menjalankan exe: DLL tidak ada (0xC0000135) atau gagal dimulai (0xC0000142).
    const DLL_NOT_FOUND: i32 = 0xC000_0135_u32 as i32;
    const DLL_INIT_FAILED: i32 = 0xC000_0142_u32 as i32;

    /// Keluarkan jendela dan WebView2Loader.dll ke folder data (sekali per versi), lalu jalankan.
    pub fn open(url: &str) -> Result<(), String> {
        if VIEWER.is_empty() {
            return Err("exe ini dibangun tanpa jendela aplikasi".into());
        }
        let root = crate::store::default_root();
        let dir = root.join("window").join(crate::VERSION);
        let viewer = dir.join("pronesia2-window.exe");
        unpack(&dir, &viewer, VIEWER)?;
        unpack(&dir, &dir.join("WebView2Loader.dll"), LOADER)?;
        let mut child = std::process::Command::new(&viewer)
            .arg(url)
            .arg(root.join("webview2"))
            .current_dir(&dir)
            .spawn()
            .map_err(|e| format!("{} tidak bisa dijalankan: {e}", viewer.display()))?;
        // Tunggu sebentar: kalau WebView2 tidak ada di PC ini, jendela keluar cepat dan browser dipakai.
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(20) {
            match child.try_wait() {
                Ok(Some(status)) => {
                    return match status.code() {
                        Some(NO_WEBVIEW) => Err("WebView2 tidak tersedia atau tidak bisa dimulai di PC ini".into()),
                        Some(DLL_NOT_FOUND | DLL_INIT_FAILED) => Err(format!("jendela gagal dimulai (kode {:#x})", status.code().unwrap_or(0))),
                        _ => {
                            super::log(&format!("Jendela aplikasi tertutup ({status})."));
                            Ok(())
                        }
                    };
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(100)),
                Err(_) => break,
            }
            // Begitu jendela bertahan beberapa detik, WebView2 sudah jalan.
            if started.elapsed() > Duration::from_secs(4) {
                break;
            }
        }
        super::log("Jendela aplikasi dibuka (WebView2).");
        std::thread::spawn(move || {
            if let Ok(status) = child.wait() {
                super::log(&format!("Jendela aplikasi ditutup ({status})."));
            }
        });
        Ok(())
    }

    fn unpack(dir: &Path, path: &PathBuf, bytes: &[u8]) -> Result<(), String> {
        if std::fs::metadata(path).map(|m| m.len() == bytes.len() as u64).unwrap_or(false) {
            return Ok(());
        }
        std::fs::create_dir_all(dir).map_err(|e| format!("folder {} tidak bisa dibuat: {e}", dir.display()))?;
        let temp = path.with_extension("tmp");
        std::fs::write(&temp, bytes).map_err(|e| format!("{} tidak bisa ditulis: {e}", temp.display()))?;
        std::fs::rename(&temp, path).map_err(|e| format!("{} tidak bisa ditulis: {e}", path.display()))
    }
}
