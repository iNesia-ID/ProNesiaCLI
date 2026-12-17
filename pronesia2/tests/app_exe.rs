//! Uji exe sungguhan seperti klik dua kali: plugin dipasang sendiri, jalan kedua membuka jendela di aplikasi yang
//! sama, tombol Keluar (/quit) menghentikan aplikasi. Jalan juga di Windows (CI) dengan exe tanpa konsol.
use serde_json::Value;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn launch(root: &std::path::Path, port: u16) -> std::process::Child {
    Command::new(env!("CARGO_BIN_EXE_pronesia2"))
        .args(["start", "--no-window"])
        .env("PRONESIA_DATA", root.join("data"))
        .env("PRONESIA_PLUGINS_DIR", root.join("Plugins"))
        .env("PRONESIA2_PORT", port.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

fn wait_exit(child: &mut std::process::Child, limit: Duration) -> Option<std::process::ExitStatus> {
    let started = Instant::now();
    while started.elapsed() < limit {
        if let Some(status) = child.try_wait().unwrap() {
            return Some(status);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

#[tokio::test]
async fn double_click_installs_plugin_and_quits() {
    let root = std::env::temp_dir().join(format!("pn2-exe-{}", pronesia2::util::new_id()));
    let port = free_port();
    let base = format!("http://127.0.0.1:{port}");
    let http = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(5)).build().unwrap();
    let mut first = launch(&root, port);
    let started = Instant::now();
    let health: Value = loop {
        if let Ok(r) = http.get(format!("{base}/health")).send().await {
            break r.json().await.unwrap();
        }
        assert!(first.try_wait().unwrap().is_none(), "aplikasi tertutup sendiri saat dibuka; lihat pronesia2.log");
        assert!(started.elapsed() < Duration::from_secs(30), "aplikasi tidak menjawab");
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    assert_eq!(health["name"], "ProNesia CLI 2");
    let plugin = root.join("Plugins").join(pronesia2::install::PLUGIN_FILE);
    let token = std::fs::read_to_string(root.join("data").join("connection-token.txt")).unwrap();
    assert!(std::fs::read_to_string(&plugin).unwrap().contains(token.trim()), "plugin dipasang sendiri dengan token PC ini");
    assert!(std::fs::read_to_string(root.join("data").join("pronesia2.log")).unwrap().contains("Plugin penghubung dipasang"));

    // Klik dua kali lagi: tidak membuat server kedua, hanya meminta jendela lalu selesai.
    let mut second = launch(&root, port);
    let status = wait_exit(&mut second, Duration::from_secs(20)).expect("jalan kedua selesai");
    assert!(status.success());
    assert!(first.try_wait().unwrap().is_none(), "aplikasi pertama tetap jalan");

    let denied = http.post(format!("{base}/quit")).bearer_auth("00").send().await.unwrap();
    assert_eq!(denied.status(), 401, "quit butuh token");
    let quit = http.post(format!("{base}/quit")).bearer_auth(token.trim()).send().await.unwrap();
    assert!(quit.status().is_success());
    let status = wait_exit(&mut first, Duration::from_secs(20)).expect("aplikasi berhenti setelah Keluar");
    assert!(status.success());
    let _ = std::fs::remove_dir_all(&root);
}
