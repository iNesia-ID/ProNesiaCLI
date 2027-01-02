//! ProNesia CLI 2: ProNesiaCLI sebagai aplikasi terpisah di luar Roblox Studio, ditulis dengan Rust.
pub mod agents;
pub mod ai;
pub mod app;
pub mod ask;
pub mod attachments;
pub mod audit;
pub mod buildkit;
pub mod buildspec;
pub mod changes;
pub mod chatctx;
pub mod cliwatch;
pub mod deprecated;
pub mod flow;
pub mod hooks;
pub mod install;
pub mod luaucheck;
pub mod luaulsp;
pub mod mcp;
pub mod memory;
pub mod playtest;
pub mod plugins;
pub mod projectmap;
pub mod providers;
pub mod rbxui;
pub mod robloxdocs;
pub mod scenario;
pub mod screens;
pub mod scriptedit;
pub mod server;
pub mod skills;
pub mod snapshots;
pub mod store;
pub mod studio;
pub mod studio_mcp;
pub mod telegram;
pub mod terminal;
pub mod termlock;
pub mod tools;
pub mod util;
pub mod views;
pub mod window;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

use std::net::SocketAddr;
use std::sync::Arc;

/// Mulai server di port yang diberikan (0 = port acak, untuk tes). Mengembalikan port yang dipakai.
pub async fn serve(app: Arc<app::App>, port: u16) -> anyhow::Result<(u16, tokio::task::JoinHandle<()>)> {
    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await?;
    let port = listener.local_addr()?.port();
    app.port.store(port, std::sync::atomic::Ordering::Relaxed);
    let router = server::router(app.clone());
    // Studio memakai "localhost", yang di Windows bisa menjadi ::1. Dengarkan keduanya seperti v1.
    if let Ok(v6) = tokio::net::TcpListener::bind(SocketAddr::from(([0, 0, 0, 0, 0, 0, 0, 1], port))).await {
        let router6 = router.clone();
        tokio::spawn(async move {
            let _ = axum::serve(v6, router6).await;
        });
    }
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    // Bot Telegram (kalau dinyalakan di Pengaturan) berjalan selama server berjalan.
    telegram::start(&app);
    // Terminal yang dikunci dibuka lagi, dan isi layarnya disimpan berkala selama aplikasi berjalan.
    termlock::restore_all(&app);
    let saver = app.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(15));
        loop {
            tick.tick().await;
            let terminals = saver.clone();
            let _ = tokio::task::spawn_blocking(move || terminals.terminals.save_snapshots()).await;
        }
    });
    Ok((port, handle))
}
