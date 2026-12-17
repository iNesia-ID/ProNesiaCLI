//! Buka jendela aplikasi di browser bawaan PC. Di Windows lewat ShellExecuteW (cara yang sama dengan Explorer
//! membuka tautan), karena mode aplikasi Edge (--app) di sebagian PC tidak menampilkan jendela apa pun.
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
