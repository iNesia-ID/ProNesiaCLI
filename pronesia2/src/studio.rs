//! Hubungan dengan plugin penghubung di Roblox Studio. Protokolnya sama dengan bridge v1:
//! /connect (sewa 45 detik), /sync (long-poll, perintah maksimal 5, dikirim ulang setelah 5 detik),
//! /results, /disconnect, /logs/push.
use crate::util::*;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::sync::{oneshot, watch};

pub const LEASE: Duration = Duration::from_secs(45);
/// Jendela lama yang tidak sedang long-poll dan diam selama ini dianggap sudah tertutup, sehingga Studio yang
/// membuka ulang place yang sama tidak menunggu sewa 45 detik habis. Sesi hidup selalu kembali long-poll dalam
/// beberapa detik, jadi 8 detik masih aman.
pub const TAKEOVER: Duration = Duration::from_secs(8);
pub const REDELIVER: Duration = Duration::from_secs(5);
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
const LOG_KEEP: usize = 3000;
pub const OUTDATED_HINT: &str = "Studio is still running an older ProNesia Connector: the new one loads when the place is reopened, or at once when the Studio setting \"Reload plugin on file changes\" (File > Studio Settings, Studio tab) is on";

struct Session {
    id: String,
    label: String,
    seen: Instant,
    polling: usize,
    connected_at: String,
    /// Sidik plugin yang dikirim saat menyambung (kosong untuk plugin lama yang belum mengirimnya).
    connector: String,
}

struct Command {
    id: String,
    project: String,
    name: String,
    args: Value,
    sent: Option<Instant>,
    reply: Option<oneshot::Sender<Result<Value, String>>>,
}

#[derive(Default)]
struct Inner {
    sessions: HashMap<String, Session>,
    commands: Vec<Command>,
    logs: HashMap<String, VecDeque<Value>>,
    log_seq: u64,
    /// Place yang baru saja dibuka di Studio kedua padahal masih tersambung di Studio lain: (place, nama, kapan).
    conflict: Option<(String, String, Instant)>,
}

/// Pusat sesi Studio. `wake` naik setiap ada yang berubah, untuk long-poll plugin dan UI.
pub struct Hub {
    inner: Mutex<Inner>,
    wake_tx: watch::Sender<u64>,
}

impl Default for Hub {
    fn default() -> Self {
        Self::new()
    }
}

impl Hub {
    pub fn new() -> Self {
        let (wake_tx, _) = watch::channel(0);
        Self { inner: Mutex::new(Inner::default()), wake_tx }
    }

    pub fn revision(&self) -> u64 {
        *self.wake_tx.borrow()
    }

    pub fn wake(&self) {
        self.wake_tx.send_modify(|v| *v += 1);
    }

    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.wake_tx.subscribe()
    }

    /// Tunggu sampai revisi berubah dari `since` atau batas waktu habis.
    pub async fn wait_change(&self, since: u64, wait: Duration) {
        let mut rx = self.subscribe();
        if *rx.borrow() != since {
            return;
        }
        let _ = tokio::time::timeout(wait, async {
            while rx.changed().await.is_ok() {
                if *rx.borrow() != since {
                    break;
                }
            }
        })
        .await;
    }

    pub fn connect(&self, project: &str, session: &str, label: &str) -> R<Value> {
        safe_id(project)?;
        safe_id(session)?;
        let label = clip(if label.is_empty() { project } else { label }, 300);
        let mut inner = self.inner.lock().unwrap();
        if let Some(previous) = inner.sessions.get_mut(project) {
            if previous.id == session {
                previous.seen = Instant::now();
                previous.label = label;
                drop(inner);
                self.wake();
                return Ok(json!({ "connected": true, "project": project, "version": crate::VERSION }));
            }
            let age = previous.seen.elapsed();
            let released = previous.polling == 0 && age > TAKEOVER;
            if !(released || age > LEASE) {
                let fresh = inner.conflict.as_ref().is_none_or(|(p, _, at)| p != project || at.elapsed() > Duration::from_secs(20));
                inner.conflict = Some((project.to_string(), label.clone(), Instant::now()));
                drop(inner);
                if fresh {
                    self.wake();
                }
                return Err(ApiError::bad("This map is still registered to another Studio window. Close it there or use a different project key."));
            }
        }
        inner.sessions.insert(
            project.to_string(),
            Session { id: session.to_string(), label, seen: Instant::now(), polling: 0, connected_at: now_iso(), connector: String::new() },
        );
        // Perintah untuk sesi lama dikirim ulang ke sesi baru.
        for command in inner.commands.iter_mut().filter(|c| c.project == project) {
            command.sent = None;
        }
        drop(inner);
        self.wake();
        Ok(json!({ "connected": true, "project": project, "version": crate::VERSION }))
    }

    /// Place yang dalam 30 detik terakhir dibuka di Studio kedua dan ditolak karena masih tersambung di Studio lain.
    pub fn conflict(&self) -> Option<Value> {
        let inner = self.inner.lock().unwrap();
        let (project, label, at) = inner.conflict.as_ref()?;
        (at.elapsed() < Duration::from_secs(30)).then(|| json!({ "project": project, "name": label }))
    }

    /// Catat sidik plugin yang dipakai sesi aktif place ini.
    pub fn set_connector(&self, project: &str, session: &str, build: &str) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(active) = inner.sessions.get_mut(project) {
            if active.id == session {
                active.connector = clip(build, 64);
            }
        }
    }

    /// Sidik plugin sesi aktif place ini, kalau Studio tersambung.
    pub fn connector(&self, project: &str) -> Option<String> {
        let inner = self.inner.lock().unwrap();
        inner.sessions.get(project).filter(|s| s.seen.elapsed() < LEASE).map(|s| s.connector.clone())
    }

    /// Sesi ini harus sesi aktif place tersebut.
    pub fn touch(&self, project: &str, session: &str) -> R<()> {
        let mut inner = self.inner.lock().unwrap();
        match inner.sessions.get_mut(project) {
            Some(active) if active.id == session => {
                active.seen = Instant::now();
                Ok(())
            }
            Some(_) => Err(ApiError::bad("Studio session disconnected; reconnect")),
            None => Err(ApiError::bad("Connect this Studio session first")),
        }
    }

    pub fn disconnect(&self, project: &str, session: &str) {
        let mut inner = self.inner.lock().unwrap();
        if inner.sessions.get(project).map(|s| s.id == session).unwrap_or(false) {
            inner.sessions.remove(project);
        }
        drop(inner);
        self.wake();
    }

    pub fn is_connected(&self, project: &str) -> bool {
        let inner = self.inner.lock().unwrap();
        inner.sessions.get(project).map(|s| s.seen.elapsed() < LEASE).unwrap_or(false)
    }

    /// Place yang Studio-nya tersambung sekarang.
    pub fn places(&self) -> Vec<Value> {
        let inner = self.inner.lock().unwrap();
        let mut rows: Vec<Value> = inner
            .sessions
            .iter()
            .filter(|(_, s)| s.seen.elapsed() < LEASE)
            .map(|(project, s)| json!({ "project": project, "name": s.label, "connectedAt": s.connected_at, "connector": s.connector }))
            .collect();
        // Urutan tetap (yang tersambung lebih dulu di kiri), supaya tab tidak berpindah saat nama place berubah.
        rows.sort_by(|a, b| a["connectedAt"].as_str().cmp(&b["connectedAt"].as_str()).then(a["project"].as_str().cmp(&b["project"].as_str())));
        rows
    }

    /// Kirim perintah ke Studio dan tunggu hasilnya (maksimal 30 detik).
    pub async fn command(&self, project: &str, name: &str, args: Value) -> R<Value> {
        self.command_with_timeout(project, name, args, COMMAND_TIMEOUT).await
    }

    pub async fn command_with_timeout(&self, project: &str, name: &str, args: Value, timeout: Duration) -> R<Value> {
        check(
            self.is_connected(project),
            "Roblox Studio is not connected for this place. Open the place in Studio with the ProNesia Connector plugin installed.",
        )?;
        let (tx, rx) = oneshot::channel();
        let id = new_id();
        {
            let mut inner = self.inner.lock().unwrap();
            check(inner.commands.iter().filter(|c| c.project == project).count() < 50, "Too many Studio commands waiting")?;
            inner.commands.push(Command { id: id.clone(), project: project.to_string(), name: name.to_string(), args, sent: None, reply: Some(tx) });
        }
        self.wake();
        let outcome = tokio::time::timeout(timeout, rx).await;
        self.inner.lock().unwrap().commands.retain(|c| c.id != id);
        match outcome {
            Ok(Ok(Ok(data))) => Ok(data),
            Ok(Ok(Err(error))) => Err(ApiError::bad(self.explain(project, error))),
            Ok(Err(_)) => Err(ApiError::bad("Studio command was cancelled")),
            Err(_) => Err(ApiError::bad("Studio command timed out. Check the plugin connection.")),
        }
    }

    /// Galat dari plugin lama (Studio belum memuat plugin yang baru dipasang) diberi penjelasan, supaya AI dan pengguna
    /// tahu sebabnya dan tidak mengira perintahnya salah.
    fn explain(&self, project: &str, error: String) -> String {
        // Sidik kosong = plugin sangat lama atau tiruan di tes: tidak cukup untuk menyimpulkan apa pun.
        let outdated = self.connector(project).is_some_and(|build| !build.is_empty() && build != crate::install::connector_build());
        let telling = ["Unsupported Studio command", "Instance not found", "Ambiguous path"].iter().any(|m| error.contains(m));
        if outdated && telling && !error.contains(OUTDATED_HINT) {
            format!("{error} ({OUTDATED_HINT})")
        } else {
            error
        }
    }

    fn take_commands(&self, project: &str) -> (Vec<Value>, usize) {
        let mut inner = self.inner.lock().unwrap();
        let mut out = Vec::new();
        let mut pending = 0;
        for command in inner.commands.iter_mut().filter(|c| c.project == project) {
            pending += 1;
            let due = command.sent.map(|t| t.elapsed() >= REDELIVER).unwrap_or(true);
            if due && out.len() < 5 {
                command.sent = Some(Instant::now());
                out.push(json!({ "id": command.id, "name": command.name, "args": command.args }));
            }
        }
        (out, pending)
    }

    fn next_redelivery(&self, project: &str) -> Option<Duration> {
        let inner = self.inner.lock().unwrap();
        inner.commands.iter().filter(|c| c.project == project).filter_map(|c| c.sent.map(|t| REDELIVER.saturating_sub(t.elapsed()))).min()
    }

    /// Long-poll dari plugin: kembali segera bila ada perintah, atau setelah `wait` (maks 9 detik).
    pub async fn sync(&self, project: &str, session: &str, wait_ms: u64) -> R<Value> {
        self.touch(project, session)?;
        let wait = Duration::from_millis(wait_ms.min(9000));
        let started = Instant::now();
        {
            let mut inner = self.inner.lock().unwrap();
            if let Some(s) = inner.sessions.get_mut(project) {
                s.polling += 1;
            }
        }
        let result = loop {
            let revision = self.revision();
            let (commands, pending) = self.take_commands(project);
            if !commands.is_empty() || started.elapsed() >= wait {
                break json!({ "commands": commands, "pending": pending, "revision": revision });
            }
            let mut remaining = wait.saturating_sub(started.elapsed());
            if let Some(next) = self.next_redelivery(project) {
                remaining = remaining.min(next + Duration::from_millis(10));
            }
            self.wait_change(revision, remaining).await;
            // Beri waktu singkat agar beberapa perintah bisa dikirim sekaligus.
            tokio::time::sleep(Duration::from_millis(40)).await;
        };
        let mut inner = self.inner.lock().unwrap();
        if let Some(s) = inner.sessions.get_mut(project) {
            s.polling = s.polling.saturating_sub(1);
            if s.id == session {
                s.seen = Instant::now();
            }
        }
        Ok(result)
    }

    pub fn result(&self, project: &str, session: &str, body: &Value) -> R<Value> {
        self.touch(project, session)?;
        let id = text_arg(body, "id", 100)?;
        let mut inner = self.inner.lock().unwrap();
        if let Some(command) = inner.commands.iter_mut().find(|c| c.id == id && c.project == project) {
            if let Some(reply) = command.reply.take() {
                let outcome = if body["ok"].as_bool().unwrap_or(false) {
                    Ok(body.get("data").cloned().unwrap_or(Value::Null))
                } else {
                    Err(body["error"].as_str().unwrap_or("Studio command failed").to_string())
                };
                let _ = reply.send(outcome);
            }
        }
        Ok(json!({ "ok": true }))
    }

    /// Output Studio (mode edit dan Play) yang dikirim plugin.
    pub fn push_logs(&self, project: &str, entries: &Value) -> R<Value> {
        let entries = entries.as_array().ok_or_else(|| ApiError::bad("entries must be a list"))?;
        check(entries.len() <= 500, "Too many log entries (max 500)")?;
        let mut inner = self.inner.lock().unwrap();
        let mut seq = inner.log_seq;
        let mut rows = Vec::new();
        for entry in entries {
            // Baris hasil tes skenario adalah catatan alat, bukan Output game.
            if crate::scenario::is_marker(entry["message"].as_str().unwrap_or("")) {
                continue;
            }
            seq += 1;
            rows.push(json!({
                "seq": seq,
                "at": entry["at"].as_i64().unwrap_or(now_ms() / 1000),
                "type": clip(entry["type"].as_str().unwrap_or("MessageOutput"), 40),
                "source": clip(entry["source"].as_str().unwrap_or("edit"), 20),
                "message": clip(entry["message"].as_str().unwrap_or(""), 8000),
            }));
        }
        inner.log_seq = seq;
        let list = inner.logs.entry(project.to_string()).or_default();
        list.extend(rows);
        while list.len() > LOG_KEEP {
            list.pop_front();
        }
        drop(inner);
        self.wake();
        Ok(json!({ "ok": true, "count": entries.len() }))
    }

    pub fn logs(&self, project: &str, after: u64, limit: usize) -> Vec<Value> {
        let inner = self.inner.lock().unwrap();
        inner.logs.get(project).map(|list| list.iter().filter(|e| e["seq"].as_u64().unwrap_or(0) > after).take(limit).cloned().collect()).unwrap_or_default()
    }

    pub fn clear_logs(&self, project: &str) {
        self.inner.lock().unwrap().logs.remove(project);
        self.wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn lease_blocks_second_window() {
        let hub = Hub::new();
        hub.connect("place_1", "a", "Map").unwrap();
        assert!(hub.conflict().is_none());
        let error = hub.connect("place_1", "b", "Map").unwrap_err();
        assert!(error.message.contains("another Studio window"));
        assert_eq!(hub.conflict().unwrap()["project"], "place_1", "Studio kedua untuk place yang sama terlihat di aplikasi");
        assert!(hub.connect("place_1", "a", "Map").is_ok(), "jendela yang sama boleh menyambung ulang");
        assert!(hub.touch("place_1", "b").is_err());
        hub.disconnect("place_1", "a");
        assert!(hub.connect("place_1", "b", "Map").is_ok());
    }

    #[test]
    fn closed_window_is_taken_over_quickly() {
        let hub = Hub::new();
        hub.connect("place_1", "a", "Map").unwrap();
        // Jendela lama tertutup tanpa /disconnect: diam lebih lama dari TAKEOVER dan tidak sedang long-poll.
        hub.inner.lock().unwrap().sessions.get_mut("place_1").unwrap().seen = Instant::now() - TAKEOVER - Duration::from_secs(1);
        assert!(hub.connect("place_1", "b", "Map").is_ok(), "Studio yang membuka ulang place tidak menunggu sewa 45 detik");
        assert!(hub.touch("place_1", "a").is_err());
        // Sesi yang sedang long-poll tetap dilindungi walau lama.
        {
            let mut inner = hub.inner.lock().unwrap();
            let s = inner.sessions.get_mut("place_1").unwrap();
            s.polling = 1;
            s.seen = Instant::now() - TAKEOVER - Duration::from_secs(1);
        }
        assert!(hub.connect("place_1", "c", "Map").is_err());
    }

    #[tokio::test]
    async fn command_round_trip() {
        let hub = Arc::new(Hub::new());
        hub.connect("p", "s", "Map").unwrap();
        let studio = hub.clone();
        let fake = tokio::spawn(async move {
            let sync = studio.sync("p", "s", 3000).await.unwrap();
            let command = sync["commands"][0].clone();
            assert_eq!(command["name"], "get_selection");
            studio.result("p", "s", &json!({ "id": command["id"], "ok": true, "data": { "selection": [] } })).unwrap();
        });
        let data = hub.command("p", "get_selection", json!({})).await.unwrap();
        assert_eq!(data, json!({ "selection": [] }));
        fake.await.unwrap();
    }

    #[tokio::test]
    async fn command_error_and_not_connected() {
        let hub = Arc::new(Hub::new());
        assert!(hub.command("p", "x", json!({})).await.is_err());
        hub.connect("p", "s", "Map").unwrap();
        let studio = hub.clone();
        tokio::spawn(async move {
            let sync = studio.sync("p", "s", 3000).await.unwrap();
            let id = sync["commands"][0]["id"].clone();
            studio.result("p", "s", &json!({ "id": id, "ok": false, "error": "Instance not found" })).unwrap();
        });
        let error = hub.command("p", "read_script", json!({})).await.unwrap_err();
        assert_eq!(error.message, "Instance not found");
    }

    #[tokio::test]
    async fn errors_from_an_old_plugin_are_explained() {
        let hub = Arc::new(Hub::new());
        hub.connect("p", "s", "Map").unwrap();
        hub.set_connector("p", "s", "old-build");
        let studio = hub.clone();
        tokio::spawn(async move {
            for _ in 0..2 {
                let sync = studio.sync("p", "s", 3000).await.unwrap();
                let id = sync["commands"][0]["id"].clone();
                let error = if sync["commands"][0]["name"] == "x" { "Unsupported Studio command" } else { "Script is busy" };
                studio.result("p", "s", &json!({ "id": id, "ok": false, "error": error })).unwrap();
            }
        });
        let error = hub.command("p", "x", json!({})).await.unwrap_err();
        assert!(error.message.starts_with("Unsupported Studio command (Studio is still running an older ProNesia Connector"), "{}", error.message);
        let other = hub.command("p", "y", json!({})).await.unwrap_err();
        assert_eq!(other.message, "Script is busy", "other errors stay as they are");
    }

    #[test]
    fn logs_are_kept_in_order() {
        let hub = Hub::new();
        hub.push_logs("p", &json!([{ "message": "a" }, { "message": "b", "type": "MessageWarning" }])).unwrap();
        let rows = hub.logs("p", 0, 10);
        assert_eq!(rows.len(), 2);
        assert_eq!(hub.logs("p", rows[0]["seq"].as_u64().unwrap(), 10).len(), 1);
        assert!(hub.push_logs("p", &json!("x")).is_err());
    }
}
