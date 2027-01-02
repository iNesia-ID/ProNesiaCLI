//! Terminal sungguhan (ConPTY di Windows, pty di Linux/macOS) dengan layar vt100.
//! Shell dibuka di folder projects/<id>/terminal seperti v1, lengkap dengan alias claude/codex/gemini yang
//! tersambung ke tool ProNesia lewat MCP (`pronesia2 mcp`).
use crate::studio::Hub;
use crate::util::*;
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Baris riwayat yang disimpan tiap terminal untuk digulir ke atas.
const SCROLLBACK: usize = 5000;

pub struct Terminal {
    pub id: String,
    pub project: String,
    pub shell: String,
    pub run_token: String,
    pub created_at: String,
    pub cwd: PathBuf,
    /// Dikunci: dibuka lagi saat aplikasi dinyalakan berikutnya, dan isi layarnya disimpan berkala.
    pub locked: AtomicBool,
    /// Terminal ini dibuka lagi dari kunci: { closedAt }. Hilang setelah pengguna memilih lanjut atau mulai baru.
    pub restored: Mutex<Option<Value>>,
    saved_version: AtomicU64,
    parser: Mutex<vt100::Parser<Title>>,
    writer: Mutex<Box<dyn Write + Send>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    child: Mutex<Box<dyn Child + Send + Sync>>,
    pub version: AtomicU64,
    pub alive: AtomicBool,
    history: Mutex<Vec<String>>,
    line: Mutex<String>,
}

/// Judul jendela yang diatur program lewat OSC 0/2 (vt100 0.16 melaporkannya lewat callback).
#[derive(Default)]
pub struct Title(String);

impl vt100::Callbacks for Title {
    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        self.0 = String::from_utf8_lossy(title).into_owned();
    }
}

pub struct Spawn<'a> {
    pub project: &'a str,
    pub shell: &'a str,
    pub cwd: PathBuf,
    pub cols: u16,
    pub rows: u16,
    pub env: Vec<(String, String)>,
    pub run_token: String,
    /// Id tetap (terminal terkunci yang dibuka lagi memakai id lamanya); kosong = id baru.
    pub id: Option<String>,
    /// Teks yang ditampilkan lebih dulu di layar (isi layar sebelum aplikasi ditutup).
    pub prelude: Option<String>,
}

#[derive(Default)]
pub struct Terminals {
    map: Mutex<HashMap<String, Arc<Terminal>>>,
}

fn clamp_size(cols: u16, rows: u16) -> (u16, u16) {
    (cols.clamp(20, 400), rows.clamp(5, 200))
}

/// Perintah shell untuk tiap pilihan. Di Windows memakai skrip start-session yang menyiapkan alias CLI.
fn shell_command(shell: &str, cwd: &Path) -> R<CommandBuilder> {
    let mut cmd;
    if cfg!(windows) {
        match shell {
            "cmd" => {
                cmd = CommandBuilder::new("cmd.exe");
                let script = cwd.join("start-session.cmd");
                if script.exists() {
                    cmd.args(["/K", &script.to_string_lossy()]);
                }
            }
            "powershell" | "" => {
                cmd = CommandBuilder::new("powershell.exe");
                cmd.args(["-NoLogo", "-NoExit", "-ExecutionPolicy", "Bypass"]);
                let script = cwd.join("start-session.ps1");
                if script.exists() {
                    cmd.args(["-File", &script.to_string_lossy()]);
                }
            }
            "pwsh" => {
                cmd = CommandBuilder::new("pwsh.exe");
                cmd.args(["-NoLogo", "-NoExit"]);
                let script = cwd.join("start-session.ps1");
                if script.exists() {
                    cmd.args(["-File", &script.to_string_lossy()]);
                }
            }
            _ => return Err(ApiError::bad("Shell: powershell, pwsh or cmd")),
        }
    } else {
        let program = match shell {
            "" | "default" => std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into()),
            "sh" => "/bin/sh".into(),
            "bash" => "bash".into(),
            "zsh" => "zsh".into(),
            _ => return Err(ApiError::bad("Shell: default, sh, bash or zsh")),
        };
        cmd = CommandBuilder::new(program);
    }
    cmd.cwd(cwd);
    Ok(cmd)
}

impl Terminals {
    pub fn start(&self, hub: Arc<Hub>, spec: Spawn<'_>) -> R<Arc<Terminal>> {
        check(self.map.lock().unwrap().values().filter(|t| t.alive.load(Ordering::Relaxed)).count() < 12, "Too many terminals open (max 12)")?;
        let (cols, rows) = clamp_size(spec.cols, spec.rows);
        std::fs::create_dir_all(&spec.cwd)?;
        let pair = native_pty_system()
            .openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })
            .map_err(|e| ApiError::bad(format!("Could not open a terminal: {e}")))?;
        let mut cmd = shell_command(spec.shell, &spec.cwd)?;
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        for (key, value) in &spec.env {
            cmd.env(key, value);
        }
        let child = pair.slave.spawn_command(cmd).map_err(|e| ApiError::bad(format!("Could not start the shell: {e}")))?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().map_err(|e| ApiError::bad(e.to_string()))?;
        let writer = pair.master.take_writer().map_err(|e| ApiError::bad(e.to_string()))?;
        let id = match spec.id {
            Some(id) => {
                safe_id(&id)?;
                check(!self.map.lock().unwrap().contains_key(&id), "That terminal is already open")?;
                id
            }
            None => new_id(),
        };
        let mut parser = vt100::Parser::new_with_callbacks(rows, cols, SCROLLBACK, Title::default());
        if let Some(prelude) = &spec.prelude {
            parser.process(prelude.replace("\r\n", "\n").replace('\n', "\r\n").as_bytes());
        }
        let terminal = Arc::new(Terminal {
            id,
            project: spec.project.to_string(),
            shell: spec.shell.to_string(),
            run_token: spec.run_token,
            created_at: now_iso(),
            cwd: spec.cwd.clone(),
            locked: AtomicBool::new(false),
            restored: Mutex::new(None),
            saved_version: AtomicU64::new(0),
            parser: Mutex::new(parser),
            writer: Mutex::new(writer),
            master: Mutex::new(pair.master),
            child: Mutex::new(child),
            version: AtomicU64::new(1),
            alive: AtomicBool::new(true),
            history: Mutex::new(Vec::new()),
            line: Mutex::new(String::new()),
        });
        let reading = terminal.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 16384];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        reading.parser.lock().unwrap().process(&buf[..n]);
                        reading.version.fetch_add(1, Ordering::Relaxed);
                        hub.wake();
                    }
                }
            }
            reading.alive.store(false, Ordering::Relaxed);
            reading.version.fetch_add(1, Ordering::Relaxed);
            hub.wake();
        });
        self.map.lock().unwrap().insert(terminal.id.clone(), terminal.clone());
        Ok(terminal)
    }

    pub fn get(&self, id: &str) -> R<Arc<Terminal>> {
        self.map.lock().unwrap().get(id).cloned().ok_or_else(|| ApiError::bad("Terminal not found"))
    }

    pub fn by_token(&self, token: &str) -> Option<Arc<Terminal>> {
        self.map.lock().unwrap().values().find(|t| t.alive.load(Ordering::Relaxed) && token_eq(&t.run_token, token)).cloned()
    }

    pub fn list(&self, project: &str) -> Vec<Value> {
        let mut rows: Vec<Value> = self
            .map
            .lock()
            .unwrap()
            .values()
            .filter(|t| t.project == project)
            .map(|t| {
                json!({ "id": t.id, "shell": t.shell, "alive": t.alive.load(Ordering::Relaxed),
                             "version": t.version.load(Ordering::Relaxed), "createdAt": t.created_at,
                             "locked": t.locked.load(Ordering::Relaxed), "restored": t.restored.lock().unwrap().clone() })
            })
            .collect();
        rows.sort_by(|a, b| a["createdAt"].as_str().cmp(&b["createdAt"].as_str()));
        rows
    }

    pub fn versions(&self, project: &str) -> Value {
        let map = self.map.lock().unwrap();
        let mut out = serde_json::Map::new();
        for t in map.values().filter(|t| t.project == project) {
            out.insert(t.id.clone(), json!(t.version.load(Ordering::Relaxed)));
        }
        Value::Object(out)
    }

    pub fn close(&self, id: &str) -> R<()> {
        let terminal = self.map.lock().unwrap().remove(id).ok_or_else(|| ApiError::bad("Terminal not found"))?;
        terminal.kill();
        Ok(())
    }

    /// Terminal hidup di place ini untuk disambung HP: yang sedang dipakai HP kalau masih hidup, lalu yang terbaru.
    /// Shell kosong berarti shell apa saja.
    pub fn attach_target(&self, project: &str, shell: &str, current: Option<&str>) -> Option<Arc<Terminal>> {
        let map = self.map.lock().unwrap();
        let fits = |t: &&Arc<Terminal>| t.project == project && t.alive.load(Ordering::Relaxed) && (shell.is_empty() || t.shell == shell);
        if let Some(t) = current.and_then(|id| map.get(id)).filter(fits) {
            return Some(t.clone());
        }
        map.values().filter(fits).max_by(|a, b| a.created_at.cmp(&b.created_at)).cloned()
    }

    /// Terminal yang masih hidup di satu place.
    pub fn alive_in(&self, project: &str) -> usize {
        self.map.lock().unwrap().values().filter(|t| t.project == project && t.alive.load(Ordering::Relaxed)).count()
    }

    /// Terminal yang masih hidup di semua place, yang paling baru dibuka lebih dulu.
    pub fn alive(&self) -> Vec<Arc<Terminal>> {
        let mut rows: Vec<Arc<Terminal>> = self.map.lock().unwrap().values().filter(|t| t.alive.load(Ordering::Relaxed)).cloned().collect();
        rows.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        rows
    }

    pub fn alive_count(&self) -> usize {
        self.map.lock().unwrap().values().filter(|t| t.alive.load(Ordering::Relaxed)).count()
    }

    /// Simpan isi layar terminal yang dikunci (yang berubah sejak terakhir disimpan), supaya tampil lagi setelah
    /// aplikasi atau PC dinyalakan ulang. Dipanggil berkala dan sebelum aplikasi berhenti.
    pub fn save_snapshots(&self) {
        let list: Vec<Arc<Terminal>> = self.map.lock().unwrap().values().filter(|t| t.locked.load(Ordering::Relaxed)).cloned().collect();
        for terminal in list {
            let version = terminal.version.load(Ordering::Relaxed);
            if terminal.saved_version.swap(version, Ordering::Relaxed) == version {
                continue;
            }
            let file = crate::termlock::screen_file(&terminal.cwd, &terminal.id);
            let text = json!({ "savedAt": now_iso(), "text": terminal.transcript(2000) });
            if write_json(&file, &text).is_err() {
                terminal.saved_version.store(0, Ordering::Relaxed);
            }
        }
    }

    pub fn close_all(&self) {
        self.save_snapshots();
        for (_, terminal) in self.map.lock().unwrap().drain() {
            terminal.kill();
        }
    }
}

impl Terminal {
    pub fn write(&self, data: &str) -> R<()> {
        check(data.len() <= 100_000, "Input too large")?;
        check(self.alive.load(Ordering::Relaxed), "The shell has exited. Open a new terminal.")?;
        self.remember(data);
        let mut writer = self.writer.lock().unwrap();
        writer.write_all(data.as_bytes())?;
        writer.flush()?;
        Ok(())
    }

    /// Simpan baris perintah yang diketik (untuk riwayat di UI).
    fn remember(&self, data: &str) {
        let mut line = self.line.lock().unwrap();
        for c in data.chars() {
            match c {
                '\r' | '\n' => {
                    let entry = line.trim().to_string();
                    if !entry.is_empty() {
                        let mut history = self.history.lock().unwrap();
                        history.push(clip(&entry, 500));
                        if history.len() > 200 {
                            history.remove(0);
                        }
                    }
                    line.clear();
                }
                '\u{7f}' | '\u{8}' => {
                    line.pop();
                }
                c if !c.is_control() => line.push(c),
                _ => {}
            }
        }
    }

    pub fn history(&self) -> Vec<String> {
        self.history.lock().unwrap().clone()
    }

    pub fn resize(&self, cols: u16, rows: u16) -> R<()> {
        let (cols, rows) = clamp_size(cols, rows);
        self.master.lock().unwrap().resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 }).map_err(|e| ApiError::bad(e.to_string()))?;
        self.parser.lock().unwrap().screen_mut().set_size(rows, cols);
        self.version.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    /// (kolom, baris) layar sekarang.
    pub fn size(&self) -> (u16, u16) {
        let (rows, cols) = self.parser.lock().unwrap().screen().size();
        (cols, rows)
    }

    pub fn kill(&self) {
        let _ = self.child.lock().unwrap().kill();
        self.alive.store(false, Ordering::Relaxed);
    }

    /// Isi layar sebagai baris berwarna: tiap baris berisi potongan [teks, fg, bg, flag].
    /// Warna: -1 default, 0..255 indeks, >= 0x1000000 berarti RGB (nilai - 0x1000000).
    pub fn screen(&self, scrollback: usize) -> Value {
        let mut parser = self.parser.lock().unwrap();
        // Panjang riwayat yang bisa digulir: vt100 membatasi offset ke panjang riwayat.
        parser.screen_mut().set_scrollback(usize::MAX);
        let history = parser.screen().scrollback();
        parser.screen_mut().set_scrollback(scrollback);
        let screen = parser.screen();
        let (rows, cols) = screen.size();
        let color = |c: vt100::Color| -> i64 {
            match c {
                vt100::Color::Default => -1,
                vt100::Color::Idx(i) => i as i64,
                vt100::Color::Rgb(r, g, b) => 0x100_0000 + ((r as i64) << 16) + ((g as i64) << 8) + b as i64,
            }
        };
        let mut lines = Vec::with_capacity(rows as usize);
        // Untuk memblok dan menyalin: baris yang bersambung ke baris berikutnya (teks panjang yang dilipat) dan
        // kolom tempat karakter lebar (dua sel) dimulai, supaya posisi mouse cocok dengan karakternya.
        let mut wrapped = Vec::with_capacity(rows as usize);
        let mut wide: Vec<Value> = Vec::new();
        for row in 0..rows {
            wrapped.push(screen.row_wrapped(row));
            let mut runs: Vec<Value> = Vec::new();
            let mut text = String::new();
            let mut style = (-1i64, -1i64, 0u8);
            for col in 0..cols {
                let (contents, cell_style) = match screen.cell(row, col) {
                    Some(cell) => {
                        if cell.is_wide_continuation() {
                            continue;
                        }
                        if cell.is_wide() {
                            wide.push(json!([row, col]));
                        }
                        let flags = (cell.bold() as u8) | ((cell.italic() as u8) << 1) | ((cell.underline() as u8) << 2) | ((cell.inverse() as u8) << 3);
                        let c = cell.contents();
                        (if c.is_empty() { " ".to_string() } else { c.to_string() }, (color(cell.fgcolor()), color(cell.bgcolor()), flags))
                    }
                    None => (" ".to_string(), (-1, -1, 0)),
                };
                if cell_style != style && !text.is_empty() {
                    runs.push(json!([text, style.0, style.1, style.2]));
                    text = String::new();
                }
                style = cell_style;
                text.push_str(&contents);
            }
            // Spasi di ujung baris yang dilipat adalah bagian teksnya; spasi kosong di ujung baris biasa dibuang.
            if style == (-1, -1, 0) && !wrapped[row as usize] {
                let trimmed = text.trim_end().to_string();
                text = trimmed;
            }
            if !text.is_empty() {
                runs.push(json!([text, style.0, style.1, style.2]));
            }
            lines.push(Value::Array(runs));
        }
        let (cursor_row, cursor_col) = screen.cursor_position();
        let scrolled = screen.scrollback();
        // Program layar penuh (layar alternatif) tidak punya riwayat: gulir mouse diteruskan ke programnya.
        let alt = screen.alternate_screen();
        let mouse = screen.mouse_protocol_mode() != vt100::MouseProtocolMode::None;
        let sgr = screen.mouse_protocol_encoding() == vt100::MouseProtocolEncoding::Sgr;
        let app_cursor = screen.application_cursor();
        let hidden = screen.hide_cursor();
        parser.screen_mut().set_scrollback(0);
        json!({
            "id": self.id, "rows": rows, "cols": cols, "lines": lines, "wrapped": wrapped, "wide": wide,
            "cursor": { "row": cursor_row, "col": cursor_col, "visible": !hidden && scrolled == 0 },
            "scrollback": scrolled, "history": history, "altScreen": alt, "mouse": mouse, "sgrMouse": sgr, "appCursor": app_cursor,
            "alive": self.alive.load(Ordering::Relaxed),
            "version": self.version.load(Ordering::Relaxed), "title": parser.callbacks().0.clone(),
        })
    }

    /// Teks polos riwayat dan layar (paling banyak `max_lines` baris terakhir), untuk disimpan saat dikunci.
    pub fn transcript(&self, max_lines: usize) -> String {
        let mut parser = self.parser.lock().unwrap();
        parser.screen_mut().set_scrollback(usize::MAX);
        let history = parser.screen().scrollback();
        let (rows, cols) = parser.screen().size();
        let mut lines: Vec<String> = Vec::new();
        // Riwayat dibaca per layar: pada geseran o, baris atas layar adalah baris riwayat ke (riwayat - o).
        // Baris yang dilipat karena terlalu panjang digabung lagi, seperti saat disalin dari terminal lain.
        let mut joined = false;
        let mut take_rows = |screen: &vt100::Screen, take: usize, lines: &mut Vec<String>| {
            for (row, text) in screen.rows(0, cols).take(take).enumerate() {
                let wraps = screen.row_wrapped(row as u16);
                let text = if wraps { text } else { text.trim_end().to_string() };
                match lines.last_mut() {
                    Some(last) if joined => last.push_str(&text),
                    _ => lines.push(text),
                }
                joined = wraps;
            }
        };
        let mut offset = history;
        while offset > 0 {
            parser.screen_mut().set_scrollback(offset);
            let take = offset.min(rows as usize);
            take_rows(parser.screen(), take, &mut lines);
            offset -= take;
        }
        parser.screen_mut().set_scrollback(0);
        take_rows(parser.screen(), rows as usize, &mut lines);
        while lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        let start = lines.len().saturating_sub(max_lines);
        lines[start..].join("\n")
    }

    /// Teks sebelum kursor di barisnya, dan apakah kursor itu ada di dalam kotak ketik CLI (baris di atas atau di
    /// bawahnya garis mendatar), bukan di prompt shell.
    pub fn cursor_line(&self) -> (String, bool) {
        let parser = self.parser.lock().unwrap();
        let screen = parser.screen();
        let (_, cols) = screen.size();
        let (row, col) = screen.cursor_position();
        let before = screen.rows(0, col).nth(row as usize).unwrap_or_default();
        let rule = |at: Option<u16>| at.and_then(|r| screen.rows(0, cols).nth(r as usize)).is_some_and(|l| l.matches('─').count() >= 10);
        (before, rule(row.checked_sub(1)) || rule(row.checked_add(1)))
    }

    /// Baris tepat di atas kursor.
    pub fn line_above(&self) -> String {
        let parser = self.parser.lock().unwrap();
        let screen = parser.screen();
        let (row, _) = screen.cursor_position();
        row.checked_sub(1).and_then(|r| screen.rows(0, screen.size().1).nth(r as usize)).unwrap_or_default()
    }

    /// (layar penuh, menerima tempelan bertanda): cara program yang sedang berjalan membaca masukan.
    pub fn modes(&self) -> (bool, bool) {
        let parser = self.parser.lock().unwrap();
        (parser.screen().alternate_screen(), parser.screen().bracketed_paste())
    }

    /// Teks polos layar (untuk tes dan untuk AI).
    pub fn text(&self) -> String {
        self.parser.lock().unwrap().screen().contents()
    }
}

/// Fungsi PowerShell (juga untuk Windows PowerShell 5.1) yang mencatat CLI AI yang dijalankan di terminal ini ke
/// berkas $env:PRONESIA_SESSION_FILE: { cli, startedAt, session?, mode?, port? }, lalu endedAt saat CLI-nya ditutup.
/// Mengembalikan argumen tambahan untuk CLI itu: untuk Claude Code, --session-id baru kalau tidak sedang melanjutkan
/// sesi lain; untuk OpenCode 1.x, --port di komputer ini saja (dijaga token sesi terminal) supaya jawabannya bisa
/// dibaca bot Telegram. Perintah yang bukan sesi percakapan (claude -p, codex exec, opencode run, bantuan, versi)
/// tidak dicatat dan tidak diubah.
pub const RECORD_PS: &str = r#"function global:__pnEnd {
  if ($global:__pnPass) { Remove-Item Env:OPENCODE_SERVER_PASSWORD -ErrorAction SilentlyContinue; $global:__pnPass = $false }
  if (-not $global:__pnOn) { return }
  $global:__pnOn = $false
  $file = $env:PRONESIA_SESSION_FILE
  try {
    $rec = [IO.File]::ReadAllText($file) | ConvertFrom-Json
    $rec | Add-Member -NotePropertyName endedAt -NotePropertyValue ([DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()) -Force
    [IO.File]::WriteAllText($file, ($rec | ConvertTo-Json -Compress))
  } catch { }
}
function global:__pnRecord {
  param([string]$Cli, [object[]]$Rest, [string]$Exe)
  $extra = @()
  $file = $env:PRONESIA_SESSION_FILE
  if (-not $file) { return ,$extra }
  $f = @($Rest | ForEach-Object { "$_" })
  $first = if ($f.Count -gt 0) { $f[0] } else { '' }
  $uuid = '^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$'
  $quiet = @('-h','--help','-v','-V','--version')
  foreach ($q in $quiet) { if ($f -contains $q) { return ,$extra } }
  $rec = [ordered]@{ cli = $Cli; startedAt = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() }
  if ($Cli -eq 'claude') {
    if ($f -contains '-p' -or $f -contains '--print') { return ,$extra }
    if (@('update','mcp','config','doctor','install','migrate-installer','setup-token','plugin','plugins','rm','attach','gateway','agents','auth') -contains $first) { return ,$extra }
    $r = [Array]::IndexOf($f, '--resume'); if ($r -lt 0) { $r = [Array]::IndexOf($f, '-r') }
    $s = [Array]::IndexOf($f, '--session-id')
    if ($f -contains '--fork-session') { $rec.mode = 'continue' }
    elseif ($s -ge 0 -and $s + 1 -lt $f.Count) { $rec.session = $f[$s + 1] }
    elseif ($r -ge 0) {
      if ($r + 1 -lt $f.Count -and $f[$r + 1] -match '^[A-Za-z0-9._-]{1,100}$' -and -not $f[$r + 1].StartsWith('-')) { $rec.session = $f[$r + 1] } else { $rec.mode = 'continue' }
    }
    elseif ($f -contains '-c' -or $f -contains '--continue') { $rec.mode = 'continue' }
    else { $id = [guid]::NewGuid().ToString(); $rec.session = $id; $extra = @('--session-id', $id) }
  } elseif ($Cli -eq 'codex') {
    if (@('exec','e','login','logout','mcp','mcp-server','app-server','completion','sandbox','debug','apply','a','cloud','features','help','archive','fork') -contains $first) { return ,$extra }
    if ($first -eq 'resume') { if ($f.Count -gt 1 -and $f[1] -match $uuid) { $rec.session = $f[1] } else { $rec.mode = 'continue' } }
  } elseif ($Cli -eq 'gemini') {
    if ($f -contains '-p' -or $f -contains '--prompt' -or $f -contains '--list-sessions' -or $f -contains '--delete-session') { return ,$extra }
    if (@('mcp','extensions','extension') -contains $first) { return ,$extra }
    $r = [Array]::IndexOf($f, '--resume'); if ($r -lt 0) { $r = [Array]::IndexOf($f, '-r') }
    if ($r -ge 0) { if ($r + 1 -lt $f.Count -and $f[$r + 1] -match $uuid) { $rec.session = $f[$r + 1] } else { $rec.mode = 'continue' } }
  } elseif ($Cli -eq 'opencode') {
    if ($first -and -not $first.StartsWith('-') -and -not (Test-Path -LiteralPath $first -PathType Container)) { return ,$extra }
    if ($Exe -and -not $env:OPENCODE_SERVER_PASSWORD -and -not ($f -contains '--port') -and -not ($f -like '--port=*')) {
      if (-not $global:__pnOpenCode) { try { $global:__pnOpenCode = "$(& $Exe --version 2>$null)".Trim() } catch { } }
      if ($global:__pnOpenCode -match '^v?1\.') {
        $listener = New-Object System.Net.Sockets.TcpListener ([System.Net.IPAddress]::Loopback), 0
        $listener.Start(); $port = $listener.LocalEndpoint.Port; $listener.Stop()
        $rec.port = $port
        $extra = @('--port', "$port")
        $env:OPENCODE_SERVER_PASSWORD = $env:PRONESIA_RUN_TOKEN; $global:__pnPass = $true
      }
    }
  }
  try { [IO.File]::WriteAllText($file, ($rec | ConvertTo-Json -Compress)); $global:__pnOn = $true } catch { }
  return ,$extra
}"#;

fn ps_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// Siapkan folder terminal: konfigurasi MCP untuk Claude Code, Codex dan Gemini CLI, plus skrip start-session
/// yang membuat alias claude/codex/gemini memakai tool ProNesia. Token di sini adalah token sesi terminal,
/// bukan token utama.
/// Buka terminal untuk satu place: shell di folder projects/<id>/terminal dengan alias CLI AI yang tersambung ke
/// tool ProNesia. Dipakai tab Terminal di PC dan bot Telegram.
pub fn open(app: &crate::app::App, project: &str, shell: &str, cols: u16, rows: u16) -> R<Arc<Terminal>> {
    open_with(app, project, shell, cols, rows, None, None)
}

/// Seperti `open`, dengan id tetap dan isi layar awal (terminal terkunci yang dibuka lagi).
pub fn open_with(app: &crate::app::App, project: &str, shell: &str, cols: u16, rows: u16, id: Option<String>, prelude: Option<String>) -> R<Arc<Terminal>> {
    let cwd = app.store.project_dir(project)?.join("terminal");
    let id = id.unwrap_or_else(new_id);
    let run_token = random_hex(24);
    let url = app.base_url();
    let studio = crate::studio_mcp::command_spec().is_some();
    prepare_shell(&cwd, &app.exe, &url, &run_token, &app.store.config()["cliPaths"], studio)?;
    write_context(&app.store, project, &cwd, studio)?;
    // Skrip terminal mencatat CLI AI yang dijalankan (dan sesinya) di berkas ini, untuk dilanjutkan nanti.
    let session_file = crate::termlock::session_file(&cwd, &id);
    if let Some(dir) = session_file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let env = vec![
        ("PRONESIA_RUN_TOKEN".to_string(), run_token.clone()),
        ("PRONESIA_BRIDGE_URL".to_string(), url),
        ("PRONESIA_PROJECT".to_string(), project.to_string()),
        ("PRONESIA_TERMINAL_ID".to_string(), id.clone()),
        ("PRONESIA_SESSION_FILE".to_string(), session_file.to_string_lossy().to_string()),
    ];
    let terminal = app.terminals.start(app.hub.clone(), Spawn { project, shell, cwd, cols, rows, env, run_token, id: Some(id), prelude })?;
    terminal.locked.store(crate::termlock::is_locked(&app.store, project, &terminal.id), Ordering::Relaxed);
    Ok(terminal)
}

/// Berkas yang dibaca setiap CLI AI saat mulai (AGENTS.md, CLAUDE.md, GEMINI.md), sama dengan contextText v1:
/// cara kerja dengan tool ProNesia, aturan global, AGENTS.md dari folder Rojo, dokumen yang disematkan dan skill.
pub fn context_text(store: &crate::store::Store, project: &str, studio: bool) -> String {
    let mut lines = vec![
        "# Roblox Studio session (ProNesia CLI 2)".to_string(),
        format!("You are working inside the user's open Roblox Studio place \"{project}\" through the pronesia MCP tools."),
        String::new(),
        "## How to work".to_string(),
        format!("- {}", crate::mcp::INSTRUCTIONS),
        format!("- {}", crate::ai::GROUNDING_RULE),
        format!("- {}", crate::deprecated::MODERN_RULE),
        "- For each new project task, refresh memory with get_context (section \"work\"); do not rely on the copy below. Save verified progress with remember_work.".to_string(),
        format!("- Building models: pronesia run_luau, big builds in stages (structure first, then details), each checked with the Build.finish report or inspect_build and a screenshot. {}", crate::buildkit::rules("pronesia run_luau")),
        "- Reply style (default): work silently, then report only the result in 1-3 short lines: what was made or changed and where. Explain or show code only when the user asks.".to_string(),
    ];
    if studio {
        lines.push("- Roblox_Studio tools (execute_luau, insert_asset, generate_procedural_model…) are also connected. For builds use pronesia run_luau: it preloads the Build kit and returns its quality report (Roblox_Studio execute_luau does not have the kit); use insert_asset only for marketplace items.".into());
        lines.push(format!("- {}", crate::studio_mcp::asset_rule("", "pronesia run_luau")));
    } else {
        lines.push(
            "- Tip for the user: enabling Roblox Studio as MCP server (Assistant > ... > Manage MCP Servers) adds asset, mesh and playtest tools here.".into(),
        );
    }
    let docs: Vec<String> = store.list_docs(project).unwrap_or_default().iter().filter_map(|d| d["name"].as_str().map(String::from)).collect();
    if !docs.is_empty() {
        lines.push(String::new());
        lines.push("## Project documents (Docs tab; read_doc when a task touches their topic)".into());
        lines.extend(docs.iter().map(|d| format!("- {d}")));
    }
    for rule in crate::memory::rules(store, project) {
        let (head, body) = rule.split_once('\n').unwrap_or((&rule, ""));
        lines.push(String::new());
        lines.push(format!("## {}", head.trim_end_matches(':')));
        lines.push(body.to_string());
    }
    let skills = crate::skills::index(store, project).unwrap_or_default();
    if !skills.trim().is_empty() {
        lines.push(String::new());
        lines.push("## Skills (use automatically; the user does not need to ask)".into());
        lines.push("Claude Code and Devin CLI: use the matching project skill before working. Other CLIs: call the pronesia tool read_skill(id) first and follow it; read_skill_file(id, path) for its reference notes.".into());
        lines.push(skills);
    }
    lines.join("\n") + "\n"
}

/// Tulis berkas konteks dan skill untuk CLI di folder terminal place ini.
pub fn write_context(store: &crate::store::Store, project: &str, cwd: &Path, studio: bool) -> R<()> {
    let text = context_text(store, project, studio);
    for file in ["AGENTS.md", "CLAUDE.md", "GEMINI.md"] {
        atomic_write(&cwd.join(file), text.as_bytes())?;
    }
    // Claude Code dan Devin CLI memakai skill yang menyala langsung dari folder skill-nya sendiri, seperti v1.
    write_native_skills(store, project, cwd)
}

/// Setelah aturan atau skill berubah: perbarui berkas konteks terminal yang sudah pernah dibuka (seperti refreshContext v1).
/// `all`: aturan global berubah, jadi folder terminal semua place diperbarui.
pub fn refresh_context(app: &crate::app::App, project: &str, all: bool) {
    let studio = crate::studio_mcp::command_spec().is_some();
    let mut projects = if all { app.store.projects() } else { Vec::new() };
    projects.retain(|p| p != project);
    projects.insert(0, project.to_string());
    for name in projects {
        let Ok(dir) = safe_id(&name).map(|id| app.store.root.join("projects").join(id).join("terminal")) else { continue };
        if dir.is_dir() {
            if let Err(error) = write_context(&app.store, &name, &dir, studio) {
                eprintln!("Berkas konteks terminal {name} tidak bisa ditulis: {}", error.message);
            }
        }
    }
}

/// Skill yang menyala ditulis ke .claude/skills dan .devin/skills (sama dengan writeNativeSkills v1), dan ke
/// .agents/skills yang dibaca Codex CLI dan Gemini CLI (tambahan v2). Skill yang mati atau dihapus juga hilang dari sana.
/// Folder skill bawaan CLI: Claude Code (.claude), Devin CLI (.devin), Codex CLI dan Gemini CLI (.agents). Gemini juga
/// membaca .gemini/skills, tapi tidak ditulis supaya skill yang sama tidak muncul dua kali.
pub const NATIVE_SKILL_DIRS: [&str; 3] = [".claude", ".devin", ".agents"];

pub fn write_native_skills(store: &crate::store::Store, project: &str, cwd: &Path) -> R<()> {
    let enabled: Vec<Value> = crate::skills::list(store, project)?.into_iter().filter(|s| s["enabled"] == true).collect();
    for config in NATIVE_SKILL_DIRS {
        let root = cwd.join(config).join("skills");
        std::fs::create_dir_all(&root)?;
        let wanted: Vec<&str> = enabled.iter().filter_map(|s| s["id"].as_str()).collect();
        for entry in std::fs::read_dir(&root)?.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !wanted.contains(&name.as_str()) {
                let _ = if entry.path().is_dir() { std::fs::remove_dir_all(entry.path()) } else { std::fs::remove_file(entry.path()) };
            }
        }
        for skill in &enabled {
            let id = skill["id"].as_str().unwrap_or("");
            let Ok(dir) = safe_id(id).map(|id| root.join(id)) else { continue };
            let Ok(content) = crate::skills::content(store, project, id) else { continue };
            atomic_write(&dir.join("SKILL.md"), content.as_bytes())?;
            for reference in skill["references"].as_array().into_iter().flatten().filter_map(|r| r.as_str()) {
                if let Some(text) = crate::skills::bundled_text(&format!("{id}/{reference}")) {
                    atomic_write(&dir.join(reference), text.as_bytes())?;
                }
            }
        }
    }
    Ok(())
}

pub fn prepare_shell(cwd: &Path, exe: &Path, url: &str, run_token: &str, cli_paths: &Value, studio: bool) -> R<()> {
    std::fs::create_dir_all(cwd)?;
    let exe_text = exe.to_string_lossy().to_string();
    let env = json!({ "PRONESIA_RUN_TOKEN": run_token, "PRONESIA_BRIDGE_URL": url });
    let server = json!({ "command": exe_text, "args": ["mcp"], "env": env });
    // Server MCP bawaan Roblox Studio (execute_luau, insert_asset, …) ikut tersambung kalau sudah diaktifkan di Studio.
    let studio_server = json!({ "command": exe_text, "args": ["studio-mcp"] });
    let mut servers = json!({ "pronesia": server });
    if studio {
        servers["Roblox_Studio"] = studio_server.clone();
    }
    let config_path = cwd.join("pronesia.mcp.json");
    write_json(&config_path, &json!({ "mcpServers": servers }))?;
    let mut gemini = server.clone();
    gemini["trust"] = json!(true);
    gemini["timeout"] = json!(180000);
    let mut gemini_servers = json!({ "pronesia": gemini });
    if studio {
        let mut studio_gemini = studio_server.clone();
        studio_gemini["trust"] = json!(true);
        studio_gemini["timeout"] = json!(600000);
        gemini_servers["Roblox_Studio"] = studio_gemini;
    }
    write_json(&cwd.join(".gemini").join("settings.json"), &json!({ "mcpServers": gemini_servers, "hooks": crate::cliwatch::gemini_hooks(exe) }))?;
    // Devin CLI membaca .devin/mcp_config.local.json di folder kerja (sama dengan writeDevinMcp v1).
    write_json(&cwd.join(".devin").join("mcp_config.local.json"), &json!({ "mcpServers": servers }))?;

    let toml = |v: &str| format!("'{}'", v.replace('\'', ""));
    let resolve = |name: &str| -> String { cli_paths.get(name).and_then(|v| v.as_str()).filter(|v| !v.trim().is_empty()).unwrap_or(name).to_string() };
    let cfg = config_path.to_string_lossy().to_string();
    // Kabar dari CLI (jawaban selesai, izin yang ditunggu) untuk bot Telegram; lihat cliwatch.rs.
    let settings = cwd.join("pronesia.claude.json");
    write_json(&settings, &crate::cliwatch::claude_settings(url))?;
    let settings = settings.to_string_lossy().to_string();
    let mut claude: Vec<String> = vec!["--settings".into(), settings, "--mcp-config".into(), cfg.clone(), "--allowedTools".into(), "mcp__pronesia".into()];
    let mut codex: Vec<String> = vec![
        "-c".into(),
        format!("mcp_servers.pronesia.command={}", toml(&exe_text)),
        "-c".into(),
        "mcp_servers.pronesia.args=['mcp']".into(),
        "-c".into(),
        "mcp_servers.pronesia.env_vars=['PRONESIA_RUN_TOKEN','PRONESIA_BRIDGE_URL']".into(),
        "-c".into(),
        "mcp_servers.pronesia.tool_timeout_sec=180".into(),
        "-c".into(),
        crate::cliwatch::codex_notify(exe),
    ];
    if studio {
        claude.push("mcp__Roblox_Studio".into());
        for setting in [
            format!("mcp_servers.Roblox_Studio.command={}", toml(&exe_text)),
            "mcp_servers.Roblox_Studio.args=['studio-mcp']".into(),
            "mcp_servers.Roblox_Studio.tool_timeout_sec=600".into(),
        ] {
            codex.push("-c".into());
            codex.push(setting);
        }
    }
    let clis: Vec<(&str, Vec<String>)> = vec![("claude", claude), ("codex", codex), ("gemini", vec![]), ("opencode", vec![]), ("devin", vec![])];
    let mut ps = vec!["if (Get-Module -ListAvailable PSReadLine) { Import-Module PSReadLine }".to_string(), RECORD_PS.to_string()];
    let mut cmd = vec!["@echo off".to_string()];
    for (name, args) in &clis {
        let program = resolve(name);
        let args_ps: Vec<String> = args.iter().map(|a| ps_quote(a)).collect();
        // Setiap peluncuran dicatat (CLI dan sesinya) supaya bisa dilanjutkan setelah aplikasi atau PC dinyalakan
        // ulang; argumen tambahannya (misalnya --session-id Claude Code) datang dari __pnRecord.
        ps.push(format!(
            "$pn = Get-Command {} -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1\nif ($pn) {{ Set-Item -Path function:global:{} -Value ([ScriptBlock]::Create(\"`$pnx = __pnRecord '{}' `$args '\" + ($pn.Source -replace \"'\",\"''\") + \"'; try {{ & '\" + ($pn.Source -replace \"'\",\"''\") + \"' {} @pnx @args }} finally {{ __pnEnd }}\")) }}",
            ps_quote(&program),
            name,
            name,
            args_ps.join(" ").replace('"', "`\"")
        ));
        let quoted: Vec<String> = args.iter().map(|a| format!("\"{}\"", a.replace('"', ""))).collect();
        cmd.push(format!("doskey {name}={program} {} $*", quoted.join(" ")));
    }
    ps.push("function global:prompt { $e = [char]27; $n = Split-Path (Get-Location).Path -Leaf; if (-not $n) { $n = (Get-Location).Path }; \"$e[38;2;110;175;255m$n$e[0m $e[38;2;125;140;180m>$e[0m \" }".into());
    ps.push("Write-Host 'ProNesia CLI 2 siap. Ketik claude, codex, gemini, opencode, devin, atau perintah shell apa pun.'".into());
    cmd.push("prompt $E[38;2;110;175;255m$P$E[38;2;125;140;180m$G$E[0m$S".into());
    cmd.push("echo ProNesia CLI 2 siap. Ketik claude, codex, gemini, opencode, devin, atau perintah shell apa pun.".into());
    atomic_write(&cwd.join("start-session.ps1"), ps.join("\r\n").as_bytes())?;
    atomic_write(&cwd.join("start-session.cmd"), cmd.join("\r\n").as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn shell_echo_and_screen() {
        let hub = Arc::new(Hub::new());
        let terminals = Terminals::default();
        let dir = std::env::temp_dir().join(format!("pn2-term-{}", new_id()));
        let terminal = terminals
            .start(hub, Spawn { project: "p", shell: "sh", cwd: dir.clone(), cols: 80, rows: 24, env: vec![], run_token: "t".into(), id: None, prelude: None })
            .unwrap();
        terminal.write("echo halo-$((40+2))\r").unwrap();
        let mut found = false;
        for _ in 0..100 {
            if terminal.text().contains("halo-42") {
                found = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(found, "output shell tampil di layar: {}", terminal.text());
        let screen = terminal.screen(0);
        assert_eq!(screen["cols"], 80);
        assert_eq!(terminal.history(), vec!["echo halo-$((40+2))".to_string()]);
        terminal.resize(100, 30).unwrap();
        assert_eq!(terminal.screen(0)["cols"], 100);
        assert_eq!(terminals.list("p").len(), 1);
        terminals.close(&terminal.id).unwrap();
        assert!(terminals.get(&terminal.id).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Untuk memblok dan menyalin: baris yang dilipat ditandai, karakter lebar disebut kolomnya, dan "salin semua
    /// isi" menggabungkan lagi baris yang dilipat tanpa spasi pengisi.
    #[cfg(unix)]
    #[test]
    fn screen_reports_wrapped_rows_and_wide_characters() {
        let hub = Arc::new(Hub::new());
        let terminals = Terminals::default();
        let dir = std::env::temp_dir().join(format!("pn2-wrap-{}", new_id()));
        let terminal = terminals
            .start(hub, Spawn { project: "p", shell: "sh", cwd: dir.clone(), cols: 20, rows: 8, env: vec![], run_token: "t".into(), id: None, prelude: None })
            .unwrap();
        terminal.write("clear; printf 'abcdefghij%.0s' 1 2 3; printf '\\n\\346\\274\\242x   \\n'\r").unwrap();
        let mut screen = terminal.screen(0);
        for _ in 0..100 {
            if screen["lines"].to_string().contains("x") && screen["lines"].to_string().contains("abcdefghijabcdefghij") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            screen = terminal.screen(0);
        }
        let text = |row: usize| screen["lines"][row].as_array().unwrap().iter().map(|run| run[0].as_str().unwrap()).collect::<String>();
        let row = (0..8).find(|r| text(*r).starts_with("abcdefghijabcdefghij")).expect("baris panjang");
        assert_eq!(screen["wrapped"][row], true, "baris pertama dilipat");
        assert_eq!(screen["wrapped"][row + 1], false);
        assert_eq!(text(row + 1), "abcdefghij");
        assert_eq!(text(row + 2), "漢x", "spasi kosong di ujung baris tidak dikirim");
        assert_eq!(screen["wide"], json!([[row + 2, 0]]), "karakter lebar mengisi dua kolom");
        let all = terminal.transcript(100);
        assert!(all.lines().any(|l| l == "abcdefghijabcdefghijabcdefghij"), "baris yang dilipat digabung: {all}");
        assert!(all.lines().any(|l| l == "漢x"));
        terminals.close(&terminal.id).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn scrolls_far_back_and_reports_full_screen_programs() {
        let hub = Arc::new(Hub::new());
        let terminals = Terminals::default();
        let dir = std::env::temp_dir().join(format!("pn2-scroll-{}", new_id()));
        let terminal = terminals
            .start(hub, Spawn { project: "p", shell: "sh", cwd: dir.clone(), cols: 80, rows: 24, env: vec![], run_token: "t".into(), id: None, prelude: None })
            .unwrap();
        let wait = |needle: &str| {
            for _ in 0..100 {
                if terminal.text().contains(needle) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            panic!("{needle} tidak muncul: {}", terminal.text());
        };
        terminal.write("i=0; while [ $i -lt 120 ]; do echo baris-$i; i=$((i+1)); done; echo selesai-$((1+1))\r").unwrap();
        wait("selesai-2");
        let row0 = |screen: &Value| screen["lines"][0].as_array().unwrap().iter().map(|run| run[0].as_str().unwrap()).collect::<String>();
        let now = terminal.screen(0);
        assert!(now["history"].as_u64().unwrap() >= 90, "riwayat tersimpan: {}", now["history"]);
        assert_eq!(now["altScreen"], false);
        // Menggulir lebih jauh dari satu layar (dulu membuat vt100 panik).
        let far = terminal.screen(60);
        assert_eq!(far["scrollback"], 60);
        assert!(row0(&far).starts_with("baris-"), "baris lama tampil: {}", row0(&far));
        let top = terminal.screen(5000);
        assert_eq!(top["scrollback"], top["history"], "gulir dibatasi panjang riwayat");
        assert!(top["lines"].as_array().unwrap().iter().any(|l| l.to_string().contains("baris-0\"")), "baris pertama bisa dicapai");
        assert_eq!(terminal.screen(0)["scrollback"], 0, "posisi gulir tidak tertinggal");

        terminal.write("printf '\\033[?1049h\\033[?1000h\\033[?1006hlayar-penuh'\r").unwrap();
        wait("layar-penuh");
        let full = terminal.screen(0);
        assert_eq!(full["altScreen"], true);
        assert_eq!(full["mouse"], true);
        assert_eq!(full["sgrMouse"], true);
        terminals.close(&terminal.id).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn prepare_shell_writes_configs() {
        let dir = std::env::temp_dir().join(format!("pn2-prep-{}", new_id()));
        prepare_shell(&dir, Path::new("C:\\Apps\\pronesia2.exe"), "http://127.0.0.1:38475", "runtok", &json!({}), false).unwrap();
        let mcp = read_json(&dir.join("pronesia.mcp.json"), json!(null));
        assert_eq!(mcp["mcpServers"]["pronesia"]["args"][0], "mcp");
        assert_eq!(mcp["mcpServers"]["pronesia"]["env"]["PRONESIA_RUN_TOKEN"], "runtok");
        assert!(mcp["mcpServers"]["Roblox_Studio"].is_null(), "server Studio hanya kalau sudah diaktifkan");
        let devin = read_json(&dir.join(".devin").join("mcp_config.local.json"), json!(null));
        assert_eq!(devin["mcpServers"]["pronesia"], mcp["mcpServers"]["pronesia"], "Devin CLI dapat server ProNesia yang sama");
        let ps = std::fs::read_to_string(dir.join("start-session.ps1")).unwrap();
        assert!(ps.contains("function:global:claude"));
        assert!(ps.contains("function global:__pnRecord") && ps.contains("__pnRecord 'claude' `$args"), "peluncuran CLI dicatat untuk kunci terminal");
        assert!(ps.contains("mcp_servers.pronesia.args"));
        assert!(!ps.contains("Roblox_Studio"));
        // Kabar untuk bot Telegram: hook Claude Code, notify Codex, hook Gemini CLI, port OpenCode.
        assert!(ps.contains("pronesia.claude.json") && ps.contains("''cli-event'',''codex''") && ps.contains("function:global:opencode"), "{ps}");
        assert_eq!(read_json(&dir.join("pronesia.claude.json"), json!(null))["hooks"]["Stop"][0]["hooks"][0]["type"], "http");
        assert!(!std::fs::read_to_string(dir.join("pronesia.claude.json")).unwrap().contains("runtok"), "token tidak ditulis di berkas hook");

        prepare_shell(&dir, Path::new("C:\\Apps\\pronesia2.exe"), "http://127.0.0.1:38475", "runtok2", &json!({}), true).unwrap();
        let devin = read_json(&dir.join(".devin").join("mcp_config.local.json"), json!(null));
        assert_eq!(devin["mcpServers"]["Roblox_Studio"]["args"], json!(["studio-mcp"]));
        assert_eq!(devin["mcpServers"]["pronesia"]["env"]["PRONESIA_RUN_TOKEN"], "runtok2");
        let gemini = read_json(&dir.join(".gemini").join("settings.json"), json!(null));
        assert_eq!(gemini["mcpServers"]["Roblox_Studio"]["timeout"], 600000);
        assert!(gemini["hooks"]["AfterAgent"][0]["hooks"][0]["command"].as_str().unwrap().ends_with("cli-event gemini"));
        let ps = std::fs::read_to_string(dir.join("start-session.ps1")).unwrap();
        assert!(ps.contains("mcp__Roblox_Studio") && ps.contains("mcp_servers.Roblox_Studio.args=[''studio-mcp'']"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Skrip terminal di Windows PowerShell sungguhan: peluncuran CLI dicatat, Claude Code mendapat --session-id
    /// sendiri, dan perintah yang bukan sesi percakapan tidak dicatat.
    #[cfg(windows)]
    #[test]
    fn powershell_records_cli_sessions() {
        let dir = std::env::temp_dir().join(format!("pn2-psrec-{}", new_id()));
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        for cli in ["claude", "codex", "gemini"] {
            std::fs::write(bin.join(format!("{cli}.cmd")), format!("@echo {cli}-args: %*\r\n")).unwrap();
        }
        let opencode = |version: &str| {
            let script = format!("@if \"%1\"==\"--version\" (echo {version}) else (echo opencode-args: %* sandi=%OPENCODE_SERVER_PASSWORD%)\r\n");
            std::fs::write(bin.join("opencode.cmd"), script).unwrap();
        };
        opencode("1.19.6");
        let term = dir.join("term");
        prepare_shell(&term, Path::new("C:\\Apps\\pronesia2.exe"), "http://127.0.0.1:1", "tok", &json!({}), false).unwrap();
        let record = dir.join("s.json");
        let run = |line: &str| -> String {
            let _ = std::fs::remove_file(&record);
            let path = format!("{};{}", bin.display(), std::env::var("PATH").unwrap_or_default());
            let script = format!(". '{}' *> $null; {line}", term.join("start-session.ps1").display());
            let out = std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script])
                .env("PATH", path)
                .env("PRONESIA_RUN_TOKEN", "token-sesi")
                .env("PRONESIA_SESSION_FILE", &record)
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).to_string()
        };
        let out = run("claude 'buat obby'");
        let rec = read_json(&record, json!(null));
        assert_eq!(rec["cli"], "claude", "{out}");
        let id = rec["session"].as_str().unwrap().to_string();
        assert!(out.contains(&format!("--session-id {id}")) && out.contains("buat obby"), "{out}");
        run("claude -c");
        assert_eq!(read_json(&record, json!(null))["mode"], "continue");
        run("claude -p hai");
        assert!(!record.exists(), "claude -p bukan sesi percakapan");
        run("codex resume 019add38-07f3-7e93-ae71-3e0095eb0315");
        assert_eq!(read_json(&record, json!(null))["session"], "019add38-07f3-7e93-ae71-3e0095eb0315");
        run("gemini --list-sessions");
        assert!(!record.exists());
        // CLI yang sudah ditutup ditandai, supaya HP tahu terminalnya kembali ke shell.
        run("gemini");
        assert!(read_json(&record, json!(null))["endedAt"].as_i64().unwrap() > 0);
        // OpenCode 1.x mendapat port sendiri yang dijaga token sesi; sandinya tidak tertinggal di shell.
        let out = run("opencode; \"sesudah=[$env:OPENCODE_SERVER_PASSWORD]\"");
        let port = read_json(&record, json!(null))["port"].as_u64().unwrap();
        assert!(out.contains(&format!("opencode-args: --port {port} sandi=token-sesi")) && out.contains("sesudah=[]"), "{out}");
        // Perintah lain dan pilihan pengguna sendiri tidak diubah.
        let out = run("opencode run 'hai'");
        assert!(out.contains("opencode-args: run") && !out.contains("--port") && !record.exists(), "{out}");
        let out = run("opencode --port 4096");
        assert!(out.contains("opencode-args: --port 4096 sandi=") && !out.contains("token-sesi"), "{out}");
        assert!(read_json(&record, json!(null))["port"].is_null());
        // OpenCode 2 memakai cara lain: dijalankan apa adanya.
        opencode("2.0.1");
        let out = run("opencode");
        assert!(!out.contains("--port") && read_json(&record, json!(null))["cli"] == "opencode", "{out}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn native_skills_follow_the_switches() {
        let dir = std::env::temp_dir().join(format!("pn2-native-{}", new_id()));
        let store = crate::store::Store::open(dir.join("data")).unwrap();
        let cwd = dir.join("terminal");
        crate::skills::save_local(&store, "p", &json!({ "name": "Pet follow", "description": "Use for pets", "instructions": "Ikuti pemain." }), "user")
            .unwrap();
        write_native_skills(&store, "p", &cwd).unwrap();
        for config in NATIVE_SKILL_DIRS {
            let root = cwd.join(config).join("skills");
            assert!(std::fs::read_to_string(root.join("pet-follow").join("SKILL.md")).unwrap().contains("Ikuti pemain."));
            assert!(root.join("roblox-ui-studio").join("SKILL.md").is_file(), "skill bawaan yang menyala ikut");
        }
        let has_refs = crate::skills::bundled().into_iter().find(|s| s["references"].as_array().is_some_and(|r| !r.is_empty())).unwrap();
        let (id, reference) = (has_refs["id"].as_str().unwrap().to_string(), has_refs["references"][0].as_str().unwrap().to_string());
        assert!(cwd.join(".devin").join("skills").join(&id).join(&reference).is_file(), "berkas referensi ikut");
        crate::skills::toggle(&store, "p", "pet-follow", false).unwrap();
        write_native_skills(&store, "p", &cwd).unwrap();
        assert!(!cwd.join(".devin").join("skills").join("pet-follow").exists(), "skill yang dimatikan hilang dari folder CLI");
        assert!(!cwd.join(".agents").join("skills").join("pet-follow").exists(), "juga dari folder Codex/Gemini");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn context_files_carry_rules_and_skills() {
        let dir = std::env::temp_dir().join(format!("pn2-ctx-{}", new_id()));
        let store = crate::store::Store::open(dir.join("data")).unwrap();
        crate::memory::save_global_rules(&store, "Selalu pakai --!strict.").unwrap();
        let cwd = dir.join("terminal");
        write_context(&store, "p", &cwd, false).unwrap();
        for file in ["AGENTS.md", "CLAUDE.md", "GEMINI.md"] {
            let text = std::fs::read_to_string(cwd.join(file)).unwrap();
            assert!(text.contains("Selalu pakai --!strict."), "{file} berisi aturan global");
            assert!(text.contains("roblox-luau:"), "{file} berisi daftar skill");
            assert!(text.contains("get_context"));
            assert!(text.contains(crate::ai::GROUNDING_RULE), "{file} berisi aturan jangan mengarang");
            assert!(text.contains(crate::deprecated::MODERN_RULE), "{file} berisi aturan API modern");
            assert!(text.contains("Build with pronesia run_luau."), "{file} berisi aturan model 3D");
        }
        assert!(crate::mcp::instructions().contains(crate::ai::GROUNDING_RULE));
        assert!(cwd.join(".claude").join("skills").join("roblox-luau").join("SKILL.md").is_file());
        assert!(!std::fs::read_to_string(cwd.join("AGENTS.md")).unwrap().contains("Roblox_Studio tools"));
        assert!(context_text(&store, "p", true).contains("Roblox_Studio tools"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
