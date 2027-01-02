//! Keadaan bersama aplikasi.
use crate::ai::Ai;
use crate::store::Store;
use crate::studio::Hub;
use crate::studio_mcp::StudioMcp;
use crate::terminal::Terminals;
use crate::util::*;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const DEFAULT_PORT: u16 = 38475;

pub struct App {
    pub store: Store,
    pub hub: Arc<Hub>,
    pub terminals: Terminals,
    pub ai: Ai,
    /// Server MCP bawaan Roblox Studio (Play/Stop, Output, screenshot).
    pub studio_mcp: StudioMcp,
    /// Bot Telegram: perintah dari HP.
    pub telegram: crate::telegram::Telegram,
    /// Kabar langsung dari CLI AI di terminal (jawaban selesai, izin yang ditunggu).
    pub cli: crate::cliwatch::CliWatch,
    /// Dokumentasi Roblox resmi dan DevForum (search_roblox_docs, read_roblox_doc).
    pub docs: crate::robloxdocs::RobloxDocs,
    /// Perintah Luau kustom per place (custom-plugins.json, sama dengan v1).
    pub plugins: crate::plugins::Plugins,
    /// Skill dari GitHub: pratinjau, pasang, unduhan berkas pendukung (sama dengan v1).
    pub skill_github: crate::skills::GitHub,
    pub proposals: Mutex<HashMap<String, Value>>,
    pub proposals_loaded: Mutex<HashSet<String>>,
    /// Token sesi jendela UI (cookie). Berbeda dari token plugin.
    pub ui_token: String,
    launch_codes: Mutex<HashMap<String, Instant>>,
    pub port: AtomicU16,
    pub exe: PathBuf,
    /// Dipicu oleh tombol Keluar atau /quit: aplikasi berhenti.
    pub shutdown: tokio::sync::Notify,
    /// Pesan sekali untuk jendela UI, misalnya plugin penghubung baru dipasang.
    pub notice: Mutex<Option<String>>,
    /// Ada kalau aplikasi ini punya jendela sendiri (WebView2): memunculkan jendela itu ke depan.
    pub window_focus: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl App {
    pub fn new(store: Store) -> Arc<Self> {
        Arc::new(Self {
            store,
            hub: Arc::new(Hub::new()),
            terminals: Terminals::default(),
            ai: Ai::default(),
            studio_mcp: StudioMcp::default(),
            telegram: Default::default(),
            cli: Default::default(),
            docs: Default::default(),
            plugins: Default::default(),
            skill_github: Default::default(),
            proposals: Mutex::new(HashMap::new()),
            proposals_loaded: Mutex::new(HashSet::new()),
            ui_token: random_hex(32),
            launch_codes: Mutex::new(HashMap::new()),
            port: AtomicU16::new(DEFAULT_PORT),
            exe: std::env::current_exe().unwrap_or_else(|_| PathBuf::from("pronesia2")),
            shutdown: tokio::sync::Notify::new(),
            notice: Mutex::new(None),
            window_focus: Mutex::new(None),
        })
    }

    pub fn port(&self) -> u16 {
        self.port.load(Ordering::Relaxed)
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port())
    }

    /// Kode sekali pakai (berlaku 2 menit) untuk membuka jendela UI tanpa menaruh token di URL.
    pub fn launch_code(&self) -> String {
        let code = random_hex(24);
        let mut codes = self.launch_codes.lock().unwrap();
        codes.retain(|_, at| at.elapsed() < Duration::from_secs(120));
        codes.insert(code.clone(), Instant::now());
        code
    }

    pub fn use_launch_code(&self, code: &str) -> bool {
        let mut codes = self.launch_codes.lock().unwrap();
        match codes.remove(code) {
            Some(at) => at.elapsed() < Duration::from_secs(120),
            None => false,
        }
    }

    pub fn set_notice(&self, text: impl Into<String>) {
        *self.notice.lock().unwrap() = Some(text.into());
    }

    pub fn quit(&self) {
        self.shutdown.notify_one();
    }

    pub fn has_window(&self) -> bool {
        self.window_focus.lock().unwrap().is_some()
    }

    /// Munculkan jendela sendiri ke depan. false kalau aplikasi ini tidak punya jendela sendiri.
    pub fn focus_window(&self) -> bool {
        let focus = self.window_focus.lock().unwrap().clone();
        match focus {
            Some(focus) => {
                focus();
                true
            }
            None => false,
        }
    }

    pub fn launch_url(&self) -> String {
        format!("{}/open?code={}", self.base_url(), self.launch_code())
    }
}
