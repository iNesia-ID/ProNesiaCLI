//! Screenshot Studio: viewport lewat server MCP Studio, atau jendela Studio (Windows) sebagai cadangan.
//! Gambar disimpan per place (150 terbaru, termasuk gambar yang dilampirkan pengguna, sama dengan v1) supaya tampil di
//! tab AI dan bisa dilihat model.
use crate::store::Store;
use crate::studio_mcp::Image;
use crate::util::*;
use base64::Engine;
use serde_json::{json, Value};
use std::path::PathBuf;

const KEEP: usize = 150;

fn dir(store: &Store, project: &str) -> R<PathBuf> {
    let dir = store.project_dir(project)?.join("screens");
    std::fs::create_dir_all(&dir).map_err(|e| ApiError::bad(format!("Cannot save screenshot: {e}")))?;
    Ok(dir)
}

fn ext(mime: &str) -> &'static str {
    match mime {
        "image/jpeg" | "image/jpg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "png",
    }
}

pub fn mime_of(id: &str) -> &'static str {
    if id.ends_with(".jpg") {
        "image/jpeg"
    } else if id.ends_with(".webp") {
        "image/webp"
    } else if id.ends_with(".gif") {
        "image/gif"
    } else {
        "image/png"
    }
}

/// Simpan gambar, kembalikan id (nama berkas). Yang paling lama dibuang setelah 150.
pub fn save(store: &Store, project: &str, image: &Image) -> R<String> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(image.data.trim()).map_err(|_| ApiError::bad("Screenshot data is not valid"))?;
    let id = format!("{}-{}.{}", now_ms(), &new_id()[..8], ext(&image.mime));
    save_bytes(store, project, &id, &bytes)?;
    Ok(id)
}

/// Gambar lampiran disimpan seperti v1: `<id>.<ext>`, dipanggil dengan id tanpa ekstensi.
pub fn save_attached(store: &Store, project: &str, key: &str, mime: &str, bytes: &[u8]) -> R<String> {
    save_bytes(store, project, &format!("{key}.{}", ext(mime)), bytes)?;
    Ok(key.to_string())
}

fn save_bytes(store: &Store, project: &str, name: &str, bytes: &[u8]) -> R<()> {
    let dir = dir(store, project)?;
    atomic_write(&dir.join(name), bytes).map_err(|e| ApiError::bad(format!("Cannot save screenshot: {e}")))?;
    // Yang terbaru menurut waktu berkas (nama v1 acak, nama v2 diawali waktu).
    let mut files: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(&dir)
        .map(|r| {
            r.flatten()
                .map(|e| (e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), e.file_name().to_string_lossy().into_owned()))
                .collect()
        })
        .unwrap_or_default();
    if files.len() > KEEP {
        files.sort();
        for (_, old) in &files[..files.len() - KEEP] {
            if old != name {
                let _ = std::fs::remove_file(dir.join(old));
            }
        }
    }
    Ok(())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() < 80 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.') && !id.contains("..")
}

/// Nama berkas sebuah gambar: id v2 sudah berisi ekstensi, id v1 (lampiran) belum.
pub fn file_name(store: &Store, project: &str, id: &str) -> R<String> {
    check(valid_id(id), "Unknown screenshot")?;
    let dir = dir(store, project)?;
    if dir.join(id).is_file() {
        return Ok(id.to_string());
    }
    let prefix = format!("{id}.");
    std::fs::read_dir(&dir)
        .ok()
        .and_then(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).find(|n| n.starts_with(&prefix)))
        .ok_or_else(|| ApiError::bad("Screenshot not found (older ones are cleaned up)"))
}

pub fn read(store: &Store, project: &str, id: &str) -> R<Vec<u8>> {
    let name = file_name(store, project, id)?;
    std::fs::read(dir(store, project)?.join(name)).map_err(|_| ApiError::bad("Screenshot not found (older ones are cleaned up)"))
}

/// Gambar untuk dikirim ke model: { mimeType, data (base64) }.
pub fn load_for_model(store: &Store, project: &str, id: &str) -> Option<Value> {
    let name = file_name(store, project, id).ok()?;
    let bytes = read(store, project, &name).ok()?;
    Some(json!({ "mimeType": mime_of(&name), "data": base64::engine::general_purpose::STANDARD.encode(bytes) }))
}

/// Ambil gambar jendela Roblox Studio (bukan seluruh layar) dengan PowerShell. Hanya Windows.
pub async fn capture_window(root: &std::path::Path, title: &str) -> R<Image> {
    if !cfg!(windows) {
        return Err(ApiError::bad("Capturing the Studio window only works on Windows."));
    }
    let tmp = root.join("tmp");
    std::fs::create_dir_all(&tmp).map_err(|e| ApiError::bad(e.to_string()))?;
    let tag = &new_id()[..8];
    let script = tmp.join(format!("capture-{tag}.ps1"));
    let out = tmp.join(format!("studio-{tag}.jpg"));
    std::fs::write(&script, include_str!("assets/capture-studio.ps1")).map_err(|e| ApiError::bad(e.to_string()))?;
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let shell = PathBuf::from(system).join("System32").join("WindowsPowerShell").join("v1.0").join("powershell.exe");
    let title64 = base64::engine::general_purpose::STANDARD.encode(title.as_bytes());
    let mut cmd = tokio::process::Command::new(shell);
    cmd.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        .arg("-Out")
        .arg(&out)
        .arg("-TitleBase64")
        .arg(if title64.is_empty() { "IA==".to_string() } else { title64 })
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }
    let result = tokio::time::timeout(std::time::Duration::from_secs(25), cmd.output()).await;
    let _ = std::fs::remove_file(&script);
    let output = match result {
        Ok(Ok(output)) => output,
        Ok(Err(e)) => return Err(ApiError::bad(format!("Could not start PowerShell: {e}"))),
        Err(_) => return Err(ApiError::bad("Capturing the Studio window took too long.")),
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let last = stdout.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("").to_string();
    let bytes = std::fs::read(&out).ok();
    let _ = std::fs::remove_file(&out);
    if let Some(reason) = last.strip_prefix("ERROR:") {
        return Err(ApiError::bad(reason.trim().to_string()));
    }
    match bytes {
        Some(bytes) if last.starts_with("OK:") => Ok(Image { mime: "image/jpeg".into(), data: base64::engine::general_purpose::STANDARD.encode(bytes) }),
        _ => Err(ApiError::bad("Could not capture the Studio window.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_trims_screens() {
        let root = std::env::temp_dir().join(format!("pn2-screens-{}", new_id()));
        let store = Store::open(root.clone()).unwrap();
        let png = Image { mime: "image/png".into(), data: base64::engine::general_purpose::STANDARD.encode(b"\x89PNG fake") };
        let mut last = String::new();
        for _ in 0..KEEP + 3 {
            last = save(&store, "place_1", &png).unwrap();
        }
        assert_eq!(read(&store, "place_1", &last).unwrap(), b"\x89PNG fake");
        assert_eq!(std::fs::read_dir(store.project_dir("place_1").unwrap().join("screens")).unwrap().count(), KEEP);
        assert!(read(&store, "place_1", "../state.json").is_err());
        // Lampiran v1: id tanpa ekstensi.
        save_attached(&store, "place_1", "abcDEF123", "image/jpeg", b"\xff\xd8\xff").unwrap();
        assert_eq!(read(&store, "place_1", "abcDEF123").unwrap(), b"\xff\xd8\xff");
        assert_eq!(load_for_model(&store, "place_1", "abcDEF123").unwrap()["mimeType"], "image/jpeg");
        assert_eq!(load_for_model(&store, "place_1", &last).unwrap()["mimeType"], "image/png");
        let _ = std::fs::remove_dir_all(root);
    }
}
