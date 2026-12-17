//! Aturan jendela aplikasi, dipakai pronesia2.exe dan jendela WebView2 (viewer/, lewat #[path]).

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
