//! Pasang plugin penghubung (ProNesiaConnector.rbxmx) ke folder Plugins Roblox Studio, dengan token PC ini
//! disisipkan sebagai modul Config, sama seperti installer v1.
use crate::store::Store;
use crate::util::*;
use std::path::{Path, PathBuf};

pub const PLUGIN_FILE: &str = "ProNesiaConnector.rbxmx";
const TEMPLATE: &str = include_str!("../connector/ProNesiaConnector.rbxmx");
const MARKER: &str = "<!--PRONESIA_CONFIG-->";

/// Folder plugin lokal Studio: %LOCALAPPDATA%\Roblox\Plugins (Windows) atau ~/Documents/Roblox/Plugins (macOS).
pub fn plugins_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("PRONESIA_PLUGINS_DIR") {
        if !dir.trim().is_empty() {
            return Some(PathBuf::from(dir));
        }
    }
    if cfg!(windows) {
        return std::env::var("LOCALAPPDATA").ok().map(|d| Path::new(&d).join("Roblox").join("Plugins"));
    }
    if cfg!(target_os = "macos") {
        return std::env::var("HOME").ok().map(|h| Path::new(&h).join("Documents").join("Roblox").join("Plugins"));
    }
    None
}

/// Isi plugin dengan token tertanam.
pub fn plugin_xml(token: &str) -> R<String> {
    check(token.len() >= 32 && token.chars().all(|c| c.is_ascii_hexdigit()), "Connection token is invalid")?;
    check(TEMPLATE.matches(MARKER).count() == 1, "Connector template is damaged")?;
    let config = format!(
        "<Item class=\"ModuleScript\" referent=\"PNC2_Config\"><Properties><string name=\"Name\">Config</string><ProtectedString name=\"Source\">-- Dibuat oleh pronesia2 install. Token ini hanya untuk PC ini; jangan dibagikan.\nreturn {{ token = \"{token}\" }}\n</ProtectedString></Properties></Item>"
    );
    Ok(TEMPLATE.replacen(MARKER, &config, 1))
}

pub fn install(store: &Store, dir: Option<PathBuf>) -> R<PathBuf> {
    let dir = dir.or_else(plugins_dir).ok_or_else(|| ApiError::bad("Roblox Studio plugin folder not found. Use: pronesia2 install --plugins-dir <folder>"))?;
    std::fs::create_dir_all(&dir)?;
    let target = dir.join(PLUGIN_FILE);
    atomic_write(&target, plugin_xml(&store.token)?.as_bytes())?;
    Ok(target)
}

/// Pasang atau perbarui plugin hanya kalau isinya berbeda. Some(path) = berkas baru ditulis (Studio perlu
/// membuka ulang place), None = sudah terbaru.
pub fn ensure(store: &Store, dir: Option<PathBuf>) -> R<Option<PathBuf>> {
    let dir = dir.or_else(plugins_dir).ok_or_else(|| ApiError::bad("Roblox Studio plugin folder not found"))?;
    let target = dir.join(PLUGIN_FILE);
    let xml = plugin_xml(&store.token)?;
    if std::fs::read_to_string(&target).map(|current| current == xml).unwrap_or(false) {
        return Ok(None);
    }
    std::fs::create_dir_all(&dir)?;
    atomic_write(&target, xml.as_bytes())?;
    Ok(Some(target))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embeds_token_once() {
        let token = "ab".repeat(32);
        let xml = plugin_xml(&token).unwrap();
        assert_eq!(xml.matches(&token).count(), 1);
        assert!(!xml.contains(MARKER));
        assert!(xml.contains("localhost:38475"), "Bridge diarahkan ke ProNesia CLI 2");
        assert!(!xml.contains("localhost:38471"));
        for module in ["Bridge", "StudioTools", "Extras", "LogForwarder", "Animation", "Attach", "Version"] {
            assert!(xml.contains(&format!("<string name=\"Name\">{module}</string>")), "{module} ada di plugin");
        }
        assert!(plugin_xml("not-hex").is_err());
    }

    #[test]
    fn installs_into_folder() {
        let root = std::env::temp_dir().join(format!("pn2-install-{}", new_id()));
        let store = Store::open(root.join("data")).unwrap();
        let path = install(&store, Some(root.join("Plugins"))).unwrap();
        assert!(std::fs::read_to_string(path).unwrap().contains(&store.token));
        assert!(ensure(&store, Some(root.join("Plugins"))).unwrap().is_none(), "Sudah terbaru: tidak ditulis ulang");
        std::fs::write(root.join("Plugins").join(PLUGIN_FILE), "lama").unwrap();
        assert!(ensure(&store, Some(root.join("Plugins"))).unwrap().is_some(), "Isi lama diperbarui");
        assert!(ensure(&store, Some(root.join("Fresh"))).unwrap().is_some(), "Folder baru dibuat");
        let _ = std::fs::remove_dir_all(root);
    }
}
