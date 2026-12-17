//! Untuk Windows: bangun jendela aplikasi (viewer/, WebView2) lalu simpan bersama WebView2Loader.dll di OUT_DIR.
//! src/window.rs memasukkan keduanya ke dalam pronesia2.exe dan mengeluarkannya saat pertama dibuka.
//! Jendela sengaja dibuat sebagai exe terpisah: WebView2Loader.dll diimpor langsung, jadi kalau ikut di
//! pronesia2.exe, exe itu tidak bisa jalan sama sekali di PC yang tidak menyediakannya.
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    for path in ["build.rs", "viewer/Cargo.toml", "viewer/Cargo.lock", "viewer/src", "src/window_rules.rs"] {
        println!("cargo:rerun-if-changed={path}");
    }
    println!("cargo:rerun-if-env-changed=PRONESIA2_SKIP_WINDOW");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let viewer = out.join("pronesia2-window.exe");
    let loader = out.join("WebView2Loader.dll");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if std::env::var_os("PRONESIA2_SKIP_WINDOW").is_some() {
        // Build cepat tanpa jendela: berkas kosong, aplikasi memakai browser.
        std::fs::write(&viewer, b"").unwrap();
        std::fs::write(&loader, b"").unwrap();
        return;
    }
    let target = std::env::var("TARGET").unwrap();
    let target_dir = out.join("window-target");
    let manifest = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("viewer").join("Cargo.toml");
    let status = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(["build", "--release", "--locked", "--target", &target])
        .arg("--manifest-path")
        .arg(&manifest)
        .arg("--target-dir")
        .arg(&target_dir)
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTFLAGS")
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .env_remove("CARGO_BUILD_TARGET")
        .env("CARGO_BUILD_BUILD_DIR", &target_dir)
        .status()
        .expect("cargo untuk membangun jendela aplikasi tidak bisa dijalankan");
    assert!(status.success(), "jendela aplikasi (viewer/) gagal dibangun");
    let release = target_dir.join(&target).join("release");
    std::fs::copy(release.join("pronesia2-window.exe"), &viewer).unwrap();
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86") => "x86",
        Ok("aarch64") => "arm64",
        _ => "x64",
    };
    // Salinan dari build script webview2-com-sys (<...>/out/<arch>/WebView2Loader.dll). Letak folder build berbeda
    // antar versi cargo, jadi dicari di seluruh folder target jendela.
    let found = find_loader(&target_dir, arch).expect("WebView2Loader.dll tidak ditemukan di hasil build webview2-com-sys");
    std::fs::copy(found, &loader).unwrap();
}

fn find_loader(dir: &Path, arch: &str) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_loader(&path, arch) {
                return Some(found);
            }
        } else if entry.file_name() == "WebView2Loader.dll" && path.parent().and_then(|p| p.file_name()).is_some_and(|name| name == arch) {
            return Some(path);
        }
    }
    None
}
