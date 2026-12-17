//! Buka jendela aplikasi. Di Windows memakai Microsoft Edge mode aplikasi (jendela sendiri tanpa tab dan alamat),
//! kalau tidak ada, browser bawaan.
use std::process::Command;

pub fn open(url: &str) {
    if cfg!(windows) {
        let edge_paths = [
            std::env::var("ProgramFiles(x86)").map(|p| format!("{p}\\Microsoft\\Edge\\Application\\msedge.exe")).unwrap_or_default(),
            std::env::var("ProgramFiles").map(|p| format!("{p}\\Microsoft\\Edge\\Application\\msedge.exe")).unwrap_or_default(),
        ];
        for edge in edge_paths.iter().filter(|p| !p.is_empty() && std::path::Path::new(p).exists()) {
            if Command::new(edge).arg(format!("--app={url}")).arg("--window-size=1280,860").spawn().is_ok() {
                return;
            }
        }
        // rundll32 membuka URL di browser bawaan tanpa melewati cmd (aman untuk & di URL).
        let _ = Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
    } else if cfg!(target_os = "macos") {
        let _ = Command::new("open").arg(url).spawn();
    } else {
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
}
