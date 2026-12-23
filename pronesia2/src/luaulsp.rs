//! Cek tipe dan nama API Roblox dengan luau-lsp (github.com/JohnnyMorganz/luau-lsp, open source, MIT): menangkap
//! property atau method yang salah ketik atau tidak ada (`humanoid.Healt`, `tween:Paly()`) sebelum script masuk
//! Studio. luau-lsp tidak ikut di exe: pengguna mengunduhnya sendiri dari Pengaturan (rilis yang disematkan dengan
//! SHA-256), lalu definisi tipe Roblox (globalTypes.d.luau dari repo yang sama) diperbarui tiap minggu.
//!
//! Script diperiksa dalam mode strict, tapi yang dilaporkan hanya galat yang hampir pasti salah: anggota yang tidak
//! ada atau tidak bisa diisi pada class Roblox tertentu, dan global yang tidak dikenal. Galat tipe lain (misalnya
//! nilai yang mungkin nil) tidak dilaporkan, supaya script nonstrict tidak dibanjiri peringatan.
use crate::store::Store;
use crate::util::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::time::Duration;

pub const VERSION: &str = "1.71.0";
#[cfg(windows)]
const ASSET: (&str, &str, &str) = ("luau-lsp-win64.zip", "161e790671463b39b2f5060df1846c2e7cb1caa62bb579d0e49c695045cf1693", "luau-lsp.exe");
#[cfg(not(windows))]
const ASSET: (&str, &str, &str) = ("luau-lsp-linux-x86_64.zip", "8da6ed202c577bca5907ba40d43eb8f50c8807f427a866622c8831fdc11418c2", "luau-lsp");
const DEFS_URL: &str = "https://raw.githubusercontent.com/JohnnyMorganz/luau-lsp/main/scripts/globalTypes.d.luau";
const DEFS_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 3600);
const RUN_TIMEOUT: Duration = Duration::from_secs(30);

pub fn dir(store: &Store) -> PathBuf {
    store.root.join("tools").join("luau-lsp")
}

fn exe(store: &Store) -> PathBuf {
    dir(store).join(ASSET.2)
}

fn defs(store: &Store) -> PathBuf {
    dir(store).join("globalTypes.d.luau")
}

/// Terpasang dan dinyalakan: program dan definisi tipe ada, dan pengguna tidak mematikannya.
pub fn ready(store: &Store) -> bool {
    exe(store).exists() && defs(store).exists() && store.config()["luauLsp"] != false
}

pub fn status(store: &Store) -> Value {
    let age_days = std::fs::metadata(defs(store)).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).map(|d| d.as_secs() / 86_400);
    json!({ "installed": exe(store).exists() && defs(store).exists(), "enabled": store.config()["luauLsp"] != false, "version": VERSION, "definitionsAgeDays": age_days })
}

fn client() -> R<reqwest::Client> {
    reqwest::Client::builder().timeout(Duration::from_secs(120)).build().map_err(|e| ApiError::bad(e.to_string()))
}

async fn fetch(url: &str) -> R<Vec<u8>> {
    let response = client()?.get(url).send().await.map_err(|e| ApiError::bad(format!("Download failed: {e}")))?;
    check(response.status().is_success(), &format!("Download failed: HTTP {}", response.status()))?;
    Ok(response.bytes().await.map_err(|e| ApiError::bad(format!("Download failed: {e}")))?.to_vec())
}

/// Program luau-lsp dari zip rilis, hanya kalau SHA-256 zip sama dengan yang disematkan.
pub fn unpack(zip_bytes: &[u8], expected_sha: &str, name: &str) -> R<Vec<u8>> {
    let digest = hex::encode(Sha256::digest(zip_bytes));
    check(digest == expected_sha, "The downloaded luau-lsp does not match the expected checksum; nothing was installed")?;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes)).map_err(|e| ApiError::bad(format!("Bad luau-lsp archive: {e}")))?;
    let mut file = archive.by_name(name).map_err(|_| ApiError::bad("luau-lsp archive has no program"))?;
    let mut out = Vec::new();
    std::io::Read::read_to_end(&mut file, &mut out)?;
    Ok(out)
}

async fn refresh_defs(store: &Store) -> R<()> {
    let text = fetch(DEFS_URL).await?;
    check(text.len() > 100_000 && text.starts_with(b"--"), "The Roblox type definitions look wrong; kept the old ones")?;
    std::fs::write(defs(store), text)?;
    Ok(())
}

/// Unduh dan pasang (dipanggil dari tombol di Pengaturan).
pub async fn install(store: &Store) -> R<Value> {
    std::fs::create_dir_all(dir(store))?;
    let url = format!("https://github.com/JohnnyMorganz/luau-lsp/releases/download/{VERSION}/{}", ASSET.0);
    let program = unpack(&fetch(&url).await?, ASSET.1, ASSET.2)?;
    let target = exe(store);
    std::fs::write(&target, program)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755))?;
    }
    refresh_defs(store).await?;
    set_enabled(store, true)?;
    Ok(
        json!({ "installed": true, "message": format!("luau-lsp {VERSION} installed. Scripts are now type-checked against the Roblox API before they are proposed.") }),
    )
}

pub fn set_enabled(store: &Store, enabled: bool) -> R<()> {
    let mut config = store.config();
    config["luauLsp"] = json!(enabled);
    store.save_config(&config)
}

pub fn remove(store: &Store) -> R<Value> {
    let _ = std::fs::remove_dir_all(dir(store));
    Ok(json!({ "installed": false, "message": "luau-lsp removed." }))
}

/// Galat yang dilaporkan: anggota tidak ada / tidak bisa diisi pada class Roblox tertentu, dan global tidak dikenal.
/// `line_offset` = jumlah baris yang ditambahkan di depan source.
pub fn findings(output: &str, line_offset: u64) -> Vec<String> {
    let mut out = Vec::new();
    for raw in output.lines() {
        // Format default: "<file>(<baris>,<kolom>): <Jenis>: <pesan>"
        let Some(open) = raw.rfind(".luau(") else { continue };
        let rest = &raw[open + 6..];
        let Some(close) = rest.find("): ") else { continue };
        let line: u64 = rest[..close].split(',').next().and_then(|n| n.parse().ok()).unwrap_or(0);
        let body = &rest[close + 3..];
        let Some((kind, message)) = body.split_once(": ") else { continue };
        let line = line.saturating_sub(line_offset).max(1);
        let report = match kind {
            "TypeError" => {
                if let Some(text) = member_problem(message) {
                    Some(text)
                } else if message.starts_with("Unknown global '") {
                    let name = message.split(';').next().unwrap_or(message);
                    Some(format!("{name} (not a Roblox or Luau global: a typo or a missing local?)"))
                } else {
                    None
                }
            }
            "UnknownGlobal" => Some(message.to_string()),
            _ => None,
        };
        if let Some(text) = report {
            let entry = format!("line {line}: {text} (type check)");
            if !out.contains(&entry) {
                out.push(entry);
            }
        }
    }
    out
}

/// Class yang terlalu umum untuk menyimpulkan bahwa anggotanya tidak ada (hasil FindFirstChild, any, dsb.).
const GENERIC: &[&str] = &["Instance", "any", "unknown", "Object", "LuaSourceContainer"];

fn member_problem(message: &str) -> Option<String> {
    // "Key 'Paly' not found in external type 'Tween'" / "Key 'X' not found in class 'Y'"
    if let Some(rest) = message.strip_prefix("Key '") {
        let (key, tail) = rest.split_once('\'')?;
        let class = tail.rsplit_once(" type '").or_else(|| tail.rsplit_once(" class '")).map(|(_, c)| c.trim_end_matches('\''))?;
        if GENERIC.contains(&class) {
            return None;
        }
        return Some(format!("{class} has no member '{key}': check the spelling with read_roblox_doc(\"{class}\")"));
    }
    // "Property Healt of type 'Humanoid' is read-only": mengisi anggota yang tidak ada atau hanya-baca.
    if let Some(rest) = message.strip_prefix("Property ") {
        let (name, tail) = rest.split_once(" of type '")?;
        let (class, _) = tail.split_once("' is read-only")?;
        if GENERIC.contains(&class) || name.contains(' ') {
            return None;
        }
        return Some(format!("{class}.{name} does not exist or cannot be set: check the spelling with read_roblox_doc(\"{class}\")"));
    }
    None
}

/// Periksa satu source. Hasil kosong kalau luau-lsp belum siap; Err kalau program gagal dijalankan.
pub async fn check_source(store: &Store, source: &str) -> R<Vec<String>> {
    if !ready(store) {
        return Ok(vec![]);
    }
    // Definisi tipe Roblox diperbarui seminggu sekali (gagal = tetap pakai yang lama).
    let stale = std::fs::metadata(defs(store)).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).map(|d| d > DEFS_MAX_AGE).unwrap_or(true);
    if stale {
        let _ = refresh_defs(store).await;
    }
    let work = dir(store).join("check");
    std::fs::create_dir_all(&work)?;
    let file = work.join(format!("{}.luau", new_id()));
    // Mode strict supaya tipe Roblox dipakai; baris mode milik script sendiri dibuang supaya tidak bertabrakan.
    let body: Vec<&str> = source.lines().collect();
    let skip = body.first().map(|l| l.trim_start().starts_with("--!")).unwrap_or(false);
    let text = format!("--!strict\n{}", if skip { body[1..].join("\n") } else { body.join("\n") });
    std::fs::write(&file, text)?;
    let mut cmd = tokio::process::Command::new(exe(store));
    cmd.arg("analyze").arg("--platform").arg("roblox").arg(format!("--definitions=@roblox={}", defs(store).display())).arg(&file);
    cmd.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let outcome = tokio::time::timeout(RUN_TIMEOUT, cmd.output()).await;
    let _ = std::fs::remove_file(&file);
    let output = outcome.map_err(|_| ApiError::bad("luau-lsp took too long"))?.map_err(|e| ApiError::bad(format!("luau-lsp could not run: {e}")))?;
    let text = format!("{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    // Baris mode script asli diganti --!strict (satu baris); kalau tidak ada, satu baris ditambahkan di depan.
    Ok(findings(&text, if skip { 0 } else { 1 }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keluaran luau-lsp 1.71.0 sungguhan untuk script uji (dijalankan saat menulis modul ini).
    const SAMPLE: &str = "[INFO] Loading definitions file: @roblox - globalTypes.d.luau\n\
../../tmp/lt/b.luau(4,1): TypeError: Property Anchord of type 'Part' is read-only\n\
../../tmp/lt/b.luau(6,1): TypeError: Property Healt of type 'Humanoid' is read-only\n\
../../tmp/lt/b.luau(8,1): TypeError: Value of type 'Instance?' could be nil\n\
../../tmp/lt/b.luau(8,1): TypeError: Property Position of type 'Instance' is read-only\n\
../../tmp/lt/b.luau(10,1): TypeError: Key 'Paly' not found in external type 'Tween'\n\
../../tmp/lt/b.luau(12,3): TypeError: Unknown global 'pritn'; consider assigning to it first\n\
../../tmp/lt/b.luau(2,7): LocalUnused: Variable 'Players' is never used; prefix with '_' to silence\n\
../../tmp/lt/b.luau(11,1): DeprecatedApi: Function 'wait' is deprecated, use 'task.wait' instead\n";

    #[test]
    fn only_sure_mistakes_are_reported() {
        let found = findings(SAMPLE, 1);
        assert_eq!(
            found,
            vec![
                "line 3: Part.Anchord does not exist or cannot be set: check the spelling with read_roblox_doc(\"Part\") (type check)",
                "line 5: Humanoid.Healt does not exist or cannot be set: check the spelling with read_roblox_doc(\"Humanoid\") (type check)",
                "line 9: Tween has no member 'Paly': check the spelling with read_roblox_doc(\"Tween\") (type check)",
                "line 11: Unknown global 'pritn' (not a Roblox or Luau global: a typo or a missing local?) (type check)",
            ]
        );
    }

    #[test]
    fn checksum_is_enforced() {
        assert!(unpack(b"not a zip", "00", "luau-lsp").unwrap_err().message.contains("checksum"));
    }

    #[test]
    fn not_ready_means_no_findings() {
        let root = std::env::temp_dir().join(format!("pn2-lsp-{}", new_id()));
        let store = Store::open(root.clone()).unwrap();
        assert!(!ready(&store));
        let rt = tokio::runtime::Runtime::new().unwrap();
        assert!(rt.block_on(check_source(&store, "print(1)")).unwrap().is_empty());
        assert_eq!(status(&store)["installed"], false);
        let _ = std::fs::remove_dir_all(root);
    }
}
