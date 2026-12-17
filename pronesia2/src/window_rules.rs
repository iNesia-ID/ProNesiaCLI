//! Aturan alamat jendela aplikasi, dipakai pronesia2.exe dan jendela WebView2 (viewer/).

/// Asal (skema, host, port) sebuah URL: `http://127.0.0.1:38475/open?code=x` jadi `http://127.0.0.1:38475`.
pub fn origin(url: &str) -> String {
    url.splitn(4, '/').take(3).collect::<Vec<_>>().join("/")
}

/// Navigasi yang boleh terjadi di dalam jendela: hanya halaman ProNesia CLI 2 sendiri. Yang lain dibuka di browser.
pub fn stays_inside(url: &str, origin: &str) -> bool {
    url == origin || url.starts_with(&format!("{origin}/")) || url.starts_with("about:") || url.starts_with("data:") || url.starts_with("blob:")
}

/// Host dan port server dari asalnya: `http://127.0.0.1:38475` jadi `127.0.0.1:38475`.
pub fn host_port(origin: &str) -> &str {
    origin.split("://").nth(1).unwrap_or(origin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_own_pages_stay_in_the_window() {
        let origin = origin("http://127.0.0.1:38475/open?code=abc");
        assert_eq!(origin, "http://127.0.0.1:38475");
        assert_eq!(host_port(&origin), "127.0.0.1:38475");
        assert!(stays_inside("http://127.0.0.1:38475/", &origin));
        assert!(stays_inside("http://127.0.0.1:38475/api/screen?project=a&id=b", &origin));
        assert!(stays_inside("about:blank", &origin));
        assert!(!stays_inside("http://127.0.0.1:384750/", &origin));
        assert!(!stays_inside("https://create.roblox.com/docs", &origin));
        assert!(!stays_inside("http://127.0.0.1:38476/", &origin));
    }
}
