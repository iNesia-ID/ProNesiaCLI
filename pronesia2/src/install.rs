//! Pasang plugin penghubung (ProNesiaConnector.rbxmx) ke folder Plugins Roblox Studio, dengan token PC ini
//! disisipkan sebagai modul Config, sama seperti installer v1.
use crate::store::Store;
use crate::util::*;
use std::path::{Path, PathBuf};

pub const PLUGIN_FILE: &str = "ProNesiaConnector.rbxmx";
const TEMPLATE: &str = include_str!("../connector/ProNesiaConnector.rbxmx");
const MARKER: &str = "<!--PRONESIA_CONFIG-->";
/// Editor animasi Nesia dari v1 sebagai plugin terpisah. Dipasang hanya kalau diminta (Pengaturan), karena besar.
pub const ANIMATOR_FILE: &str = "ProNesiaAnimator.rbxmx";
pub const ANIMATOR: &str = include_str!("../connector/ProNesiaAnimator.rbxmx");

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

/// Setelan Studio "Reload plugin on file changes" (Studio Settings > tab Studio; `Studio.ReloadLocalPluginsOnChange`).
/// Kalau menyala, Studio memuat ulang plugin lokal sendiri begitu berkasnya berubah, jadi plugin baru yang ditulis
/// aplikasi langsung dipakai tanpa menutup Studio. Plugin tidak bisa membaca setelan ini (keamanan mesin), jadi
/// dibaca dari GlobalSettings_*.xml milik Studio. Hanya dibaca, tidak pernah diubah. None = tidak diketahui.
pub fn studio_reloads_plugins() -> Option<bool> {
    let dir = plugins_dir()?.parent()?.to_path_buf();
    reload_setting_in(&dir)
}

/// Baca setelan dari GlobalSettings_*.xml terbaru di `dir` (folder Roblox).
pub fn reload_setting_in(dir: &Path) -> Option<bool> {
    let newest = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.starts_with("GlobalSettings_") && name.ends_with(".xml")
        })
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())?;
    let text = std::fs::read_to_string(newest.path()).ok()?;
    let key = "name=\"ReloadLocalPluginsOnChange\">";
    let at = text.find(key)? + key.len();
    let value = text[at..].split('<').next()?.trim();
    Some(value.eq_ignore_ascii_case("true"))
}

/// Sidik isi plugin penghubung (FNV-1a 64 bit dari templatnya). Plugin mengirimkannya saat menyambung, jadi
/// aplikasi tahu apakah Studio sudah memuat plugin terbaru atau masih menjalankan yang lama.
pub fn connector_build() -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in TEMPLATE.bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Isi plugin dengan token tertanam.
pub fn plugin_xml(token: &str) -> R<String> {
    check(token.len() >= 32 && token.chars().all(|c| c.is_ascii_hexdigit()), "Connection token is invalid")?;
    check(TEMPLATE.matches(MARKER).count() == 1, "Connector template is damaged")?;
    let config = format!(
        "<Item class=\"ModuleScript\" referent=\"PNC2_Config\"><Properties><string name=\"Name\">Config</string><ProtectedString name=\"Source\">-- Dibuat oleh pronesia2 install. Token ini hanya untuk PC ini; jangan dibagikan.\nreturn {{ token = \"{token}\", build = \"{build}\" }}\n</ProtectedString></Properties></Item>",
        build = connector_build()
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

fn plugins_or_bad(dir: Option<PathBuf>) -> R<PathBuf> {
    dir.or_else(plugins_dir).ok_or_else(|| ApiError::bad("Roblox Studio plugin folder not found"))
}

/// Apakah plugin ProNesia Animator ada di folder plugin.
pub fn animator_installed(dir: Option<PathBuf>) -> bool {
    plugins_or_bad(dir).map(|d| d.join(ANIMATOR_FILE).exists()).unwrap_or(false)
}

/// Pasang atau perbarui ProNesia Animator. Some(path) = berkas baru ditulis, None = sudah terbaru.
pub fn install_animator(dir: Option<PathBuf>) -> R<Option<PathBuf>> {
    let dir = plugins_or_bad(dir)?;
    let target = dir.join(ANIMATOR_FILE);
    if std::fs::metadata(&target).map(|m| m.len() == ANIMATOR.len() as u64).unwrap_or(false)
        && std::fs::read_to_string(&target).map(|current| current == ANIMATOR).unwrap_or(false)
    {
        return Ok(None);
    }
    std::fs::create_dir_all(&dir)?;
    atomic_write(&target, ANIMATOR.as_bytes())?;
    Ok(Some(target))
}

/// Perbarui ProNesia Animator hanya kalau sudah pernah dipasang.
pub fn refresh_animator(dir: Option<PathBuf>) -> R<Option<PathBuf>> {
    if !animator_installed(dir.clone()) {
        return Ok(None);
    }
    install_animator(dir)
}

/// Lepas ProNesia Animator. true = berkas dihapus.
pub fn remove_animator(dir: Option<PathBuf>) -> R<bool> {
    let target = plugins_or_bad(dir)?.join(ANIMATOR_FILE);
    if !target.exists() {
        return Ok(false);
    }
    std::fs::remove_file(target)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_studio_reload_setting_without_changing_it() {
        let dir = std::env::temp_dir().join(format!("pn2-gs-{}", crate::util::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(reload_setting_in(&dir), None, "tidak ada berkas setelan");
        let file = dir.join("GlobalSettings_13.xml");
        std::fs::write(
            &file,
            "<roblox><Item class=\"Studio\"><Properties><bool name=\"ReloadBuiltinPluginsOnChange\">true</bool></Properties></Item></roblox>",
        )
        .unwrap();
        assert_eq!(reload_setting_in(&dir), None, "setelan tidak ada di berkas");
        let off = "<roblox><Item class=\"Studio\"><Properties><bool name=\"ReloadLocalPluginsOnChange\">false</bool></Properties></Item></roblox>";
        std::fs::write(&file, off).unwrap();
        assert_eq!(reload_setting_in(&dir), Some(false));
        std::fs::write(&file, off.replace(">false<", ">true<")).unwrap();
        assert_eq!(reload_setting_in(&dir), Some(true));
        assert!(std::fs::read_to_string(&file).unwrap().contains(">true<"), "berkas tidak diubah");
        let _ = std::fs::remove_dir_all(dir);
    }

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
        assert!(xml.contains(&format!("build = \"{}\"", connector_build())), "sidik plugin ikut tertanam");
        assert_eq!(connector_build().len(), 16);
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

    #[test]
    fn animator_plugin_is_complete_and_installs_on_request() {
        // Mesin editor v1, peluncur dan jembatan ke plugin penghubung ada di satu plugin terpisah.
        for needle in [
            "<string name=\"Name\">ProNesiaAnimator</string>",
            "<string name=\"Name\">AnimatorEngine</string>",
            "<string name=\"Name\">AnimatorNative</string>",
            "<string name=\"Name\">AnimatorWorkspace</string>",
            "ProNesiaAnimatorHost",
            "OpenFromProNesia",
            "<SharedStrings>",
        ] {
            assert!(ANIMATOR.contains(needle), "{needle} ada di ProNesiaAnimator.rbxmx");
        }
        assert!(TEMPLATE.contains("ProNesiaAnimatorHost"), "Plugin penghubung meneruskan anim_nesia ke editor animasi");
        assert!(!TEMPLATE.contains("AnimatorEngine"), "Plugin penghubung tetap ringan");
        let root = std::env::temp_dir().join(format!("pn2-animator-{}", new_id()));
        let dir = Some(root.join("Plugins"));
        assert!(!animator_installed(dir.clone()));
        assert!(refresh_animator(dir.clone()).unwrap().is_none(), "Belum dipasang: tidak dipasang sendiri");
        assert!(install_animator(dir.clone()).unwrap().is_some());
        assert!(animator_installed(dir.clone()));
        assert!(install_animator(dir.clone()).unwrap().is_none(), "Sudah terbaru");
        std::fs::write(root.join("Plugins").join(ANIMATOR_FILE), "lama").unwrap();
        assert!(refresh_animator(dir.clone()).unwrap().is_some(), "Isi lama diperbarui");
        assert!(remove_animator(dir.clone()).unwrap());
        assert!(!remove_animator(dir.clone()).unwrap());
        assert!(!animator_installed(dir));
        let _ = std::fs::remove_dir_all(root);
    }
}
