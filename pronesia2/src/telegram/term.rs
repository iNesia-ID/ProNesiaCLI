//! Terminal dari HP. Pesan biasa diketik ke terminal yang sama dengan di PC, lalu satu balasan dikirim ke HP:
//! - CLI AI (Claude Code, Codex, Gemini CLI, OpenCode): jawaban akhirnya, dari kabar CLI itu sendiri (cliwatch.rs).
//!   Animasi, penghitung waktu dan pekerjaan yang diketik di PC tidak ikut terkirim.
//! - Perintah shell: keluarannya, setelah prompt kembali.
//! - CLI lain yang tidak bisa mengabari: isi baru di layar, sekali, setelah layarnya tenang.
//!
//! Pilihan yang muncul di layar (percayai folder, pilih model, izin Codex) menjadi tombol.
use super::*;
use crate::cliwatch::Kind;
use crate::terminal::Terminal;
use std::collections::HashMap as Map;
use tokio::sync::{broadcast, mpsc};

const TICK: Duration = Duration::from_millis(300);
/// Jeda antara teks dan Enter. CLI AI menganggap Enter yang menempel pada teks sebagai bagian tempelan.
const BEFORE_ENTER: Duration = Duration::from_millis(400);
/// Pesan yang masih tertinggal di kolom ketik setelah ini ditekan Enter sekali lagi.
const ENTER_AGAIN: Duration = Duration::from_millis(2500);
/// Layar CLI tanpa kabar langsung dianggap selesai setelah diam selama ini.
const SCREEN_QUIET: Duration = Duration::from_secs(6);
/// Terminal yang dibuka dari HP.
const SIZE: (u16, u16) = (100, 30);

const KEYS: &[(&str, &str, &str)] = &[
    ("enter", "Enter", "\r"),
    ("esc", "Esc", "\x1b"),
    ("tab", "Tab", "\t"),
    ("ctrlc", "Ctrl+C", "\x03"),
    ("up", "↑", "\x1b[A"),
    ("down", "↓", "\x1b[B"),
    ("left", "←", "\x1b[D"),
    ("right", "→", "\x1b[C"),
];

// ---------- membaca layar ----------

/// Karakter hiasan layar: garis kotak, blok, dan spinner braille.
fn decoration(c: char) -> bool {
    matches!(c as u32, 0x2500..=0x259F | 0x2800..=0x28FF | 0xE000..=0xF8FF)
}

/// Baris petunjuk tombol di kaki CLI AI (esc interrupt, ctrl+p commands, ? for shortcuts, dan sejenisnya).
fn hint_line(line: &str) -> bool {
    let lower = line.to_lowercase();
    const SURE: &[&str] = &[
        "esc to interrupt",
        "esc interrupt",
        "esc to cancel",
        "esc back",
        "ctrl+p commands",
        "ctrl+c to",
        "for shortcuts",
        "shift+tab",
        "to interrupt",
        "ctrl+t to",
        "ctrl+r to",
        "ctrl+o to",
        "enter to send",
        "enter to confirm",
        "enter to select",
        "enter select",
        "esc to go back",
        "to navigate",
        "· /effort",
    ];
    SURE.iter().any(|p| lower.contains(p)) || ((lower.contains("ctrl+") || lower.contains("esc ") || lower.contains("ctrl-")) && line.contains("   "))
}

/// Spinner, penghitung waktu dan token: berubah terus dan bukan jawaban.
fn noise_line(line: &str) -> bool {
    let bare = line.trim_start_matches(|c: char| !c.is_alphanumeric());
    let marked = line.trim_start().chars().next().is_some_and(|c| "·✢✳✶✻✽*⏵⏸◐●•⎿".contains(c));
    let lower = bare.to_lowercase();
    (marked && (bare.contains("… (") || bare.ends_with('…') || lower.starts_with("tip:")))
        || (marked && lower.contains(" for ") && lower.split_whitespace().any(|w| w.trim_end_matches('s').parse::<f32>().is_ok() && w.ends_with('s')))
        || lower.starts_with("worked for ")
        || lower.starts_with("working (")
}

/// Baris layar yang berisi teks: hiasan, petunjuk tombol dan animasi dibuang.
fn clean_lines(text: &str) -> Vec<String> {
    text.split('\n')
        .map(|l| l.chars().map(|c| if decoration(c) { ' ' } else { c }).collect::<String>().trim().to_string())
        .filter(|l| l.chars().any(|c| c.is_alphanumeric()) && !hint_line(l) && !noise_line(l))
        .collect()
}

/// Baris yang baru muncul dibanding `before` (urutan layar tetap), tanpa gema pesan yang baru dikirim.
fn new_lines(before: &[String], after: &[String], prompt: &str) -> Vec<String> {
    let mut seen: Map<&str, usize> = Map::new();
    for line in before {
        *seen.entry(line.as_str()).or_default() += 1;
    }
    let prompt = prompt.trim();
    let mut out = Vec::new();
    for line in after {
        if let Some(n) = seen.get_mut(line.as_str()).filter(|n| **n > 0) {
            *n -= 1;
            continue;
        }
        let bare = line.trim_start_matches(['>', '›', '❯', '$', '#', '*', '•', ' ']).trim();
        // "PS C:\\p> perintah", "Nama: Nesia": gema setelah prompt atau pertanyaan.
        let typed = line.strip_suffix(prompt).is_some_and(|head| head.trim_end().ends_with(['>', '$', '#', '%', '❯', '›', ':', '?', ']', ')']));
        let echo = !prompt.is_empty() && (bare == prompt || typed || (bare.chars().count() >= prompt.chars().count().min(12) && prompt.contains(bare)));
        if !echo {
            out.push(line.clone());
        }
    }
    out
}

/// Masih ada tanda CLI AI sedang bekerja di layar.
fn looks_busy(text: &str) -> bool {
    let lower = text.to_lowercase();
    ["esc to interrupt", "esc interrupt", "esc to cancel)", "working ("].iter().any(|p| lower.contains(p))
}

/// Teks sebelum kursor yang tampak seperti prompt shell yang menunggu perintah.
fn prompt_like(line: &str) -> bool {
    let bare = line.trim_end();
    if bare.is_empty() || bare.chars().count() > 160 {
        return false;
    }
    let windows = bare.ends_with('>') && bare.contains(":\\");
    let spaced = line.len() > bare.len() && ['>', '$', '#', '%', '❯'].iter().any(|c| bare.ends_with(*c));
    (windows || spaced) && !bare.ends_with("%>") && !bare.trim_end_matches('%').ends_with(|c: char| c.is_ascii_digit() && bare.ends_with('%'))
}

/// Prompt shell yang sedang menunggu perintah di terminal ini. None kalau ada program yang berjalan.
fn shell_prompt(terminal: &Terminal) -> Option<String> {
    let (line, boxed) = terminal.cursor_line();
    (!boxed && prompt_like(&line)).then_some(line)
}

/// Yang terbuka di terminal ini CLI AI atau program layar penuh, bukan shell atau perintah biasa.
pub(super) fn in_program(app: &App, terminal: &Terminal) -> bool {
    app.cli.running(terminal).is_some() || terminal.modes().0 || terminal.cursor_line().1
}

/// Program di terminal sedang menunggu ketikan: "Lanjut? [y/N]", "Nama:", "Password:".
fn asks_input(line: &str) -> bool {
    let bare = line.trim_end();
    let lower = bare.to_lowercase();
    !bare.is_empty() && (bare.ends_with('?') || bare.ends_with(':') || ["y/n]", "y/n)", "(y/n)?", "yes/no)", "[y/n]?"].iter().any(|e| lower.ends_with(e)))
}

/// Keluaran satu perintah: baris di antara gema perintahnya dan prompt yang kembali.
fn shell_output(all: &str, prefix: &str, command: &str) -> Option<String> {
    let lines: Vec<&str> = all.lines().collect();
    let (prefix, first) = (prefix.trim_end(), command.lines().next().unwrap_or("").trim());
    if prefix.is_empty() || first.is_empty() {
        return None;
    }
    let start = lines.iter().rposition(|l| l.strip_prefix(prefix).is_some_and(|rest| rest.trim() == first))?;
    let end = lines.len() - usize::from(lines.len() > start + 1 && prompt_like(&format!("{} ", lines[lines.len() - 1])));
    Some(lines[start + 1..end.max(start + 1)].join("\n").trim_matches('\n').trim_end().to_string())
}

/// Daftar pilihan yang sedang tampil di layar, dengan satu baris yang tersorot.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Choice {
    title: String,
    options: Vec<String>,
    selected: usize,
}

/// Daftar pilihan yang tombolnya sudah tampil di HP.
#[derive(Clone, Default)]
pub(super) struct Shown {
    key: String,
    message: i64,
    /// Daftar sebelumnya yang membuka daftar ini (misalnya model, lalu tingkat berpikirnya).
    from: Vec<String>,
    /// Pilihannya baru saja ditekan dari HP; daftar berikutnya dirapikan oleh `choose_option`.
    picking: bool,
}

/// Nomor di awal pilihan ("2. Opus") dan sisanya.
fn numbered(text: &str) -> Option<(usize, &str)> {
    let digits = text.chars().take_while(|c| c.is_ascii_digit()).count();
    let number = text.get(..digits)?.parse().ok()?;
    let rest = text[digits..].strip_prefix(['.', ')'])?;
    rest.starts_with(' ').then(|| (number, rest.trim()))
}

/// Cari pilihan di bagian bawah layar. Kolom ketik CLI dan daftar bernomor di dalam jawaban bukan pilihan.
fn choices(screen: &str) -> Option<Choice> {
    let edge = |c: char| matches!(c, '│' | '┃' | '║');
    let rows: Vec<String> = screen.split('\n').map(|l| l.chars().map(|c| if edge(c) { ' ' } else { c }).collect::<String>().trim_end().to_string()).collect();
    let indent = |l: &str| l.chars().take_while(|c| *c == ' ').count();
    let marker = |l: &str| {
        let mut chars = l.trim_start().chars();
        chars.next().is_some_and(|c| "❯›●▶➜>".contains(c)) && chars.next().is_none_or(|c| c == ' ')
    };
    // Baris tersorot paling bawah. Kolom ketik (❯ kosong atau berisi teks) juga memakai tanda yang sama.
    let mut at = rows.iter().rposition(|l| marker(l))?;
    let label = |l: &str| l.trim_start().chars().skip(1).collect::<String>().trim().to_string();
    // Gemini CLI menulis catatan berawalan ">" di bawah daftarnya; pilihannya sendiri ditandai ●.
    if rows[at].trim_start().starts_with("> ") && numbered(&label(&rows[at])).is_none() {
        let real = (at.saturating_sub(12)..at).rev().find(|&i| rows[i].trim_start().starts_with('●') && numbered(&label(&rows[i])).is_some());
        at = real.unwrap_or(at);
    }
    let column = indent(&rows[at]) + 1 + rows[at].trim_start().chars().skip(1).take_while(|c| *c == ' ').count();
    let current = label(&rows[at]);
    let footer = rows[at..].iter().any(|l| {
        let l = l.to_lowercase();
        ["enter to confirm", "enter to select", "enter select", "enter to save", "enter to submit"].iter().any(|p| l.contains(p))
    });
    let rule = |l: &str| l.trim_start().starts_with("────");
    let (mut options, selected, top, bottom);
    if let Some((number, _)) = numbered(&current) {
        let option =
            |l: &str, wanted: usize| (indent(l) == column).then(|| numbered(l.trim()).filter(|(n, _)| *n == wanted).map(|(_, t)| t.to_string())).flatten();
        let mut first = at;
        options = vec![numbered(&current)?.1.to_string()];
        for wanted in (1..number).rev() {
            first = (0..first).rev().take(6).find(|&i| option(&rows[i], wanted).is_some())?;
            options.insert(0, option(&rows[first], wanted)?);
        }
        let mut last = at;
        while let Some(next) = (last + 1..rows.len()).take(5).find(|&i| option(&rows[i], options.len() + 1).is_some()) {
            options.push(option(&rows[next], options.len() + 1)?);
            last = next;
        }
        (selected, top, bottom) = (number - 1, first, last);
    } else {
        // Tanpa nomor: hanya kalau kakinya jelas meminta Enter (misalnya "Trust this folder?").
        if !footer || current.is_empty() {
            return None;
        }
        let same = |l: &String| !l.trim().is_empty() && indent(l) == column;
        let first = (0..at).rev().take_while(|&i| same(&rows[i])).last().unwrap_or(at);
        let last = (at + 1..rows.len()).take_while(|&i| same(&rows[i])).last().unwrap_or(at);
        options = (first..=last).map(|i| if i == at { current.clone() } else { rows[i].trim().to_string() }).collect();
        (selected, top, bottom) = (at - first, first, last);
    }
    // Di bawah pilihan hanya boleh ada penjelasan dan petunjuk tombol; garis berarti kolom ketik.
    let below: Vec<&String> = rows[bottom + 1..].iter().filter(|l| !l.trim().is_empty()).collect();
    if options.len() < 2 || below.len() > 6 || (!footer && below.iter().any(|l| rule(l))) {
        return None;
    }
    // "Default (recommended) ✔  Use the default model": cukup namanya.
    for option in &mut options {
        let name = option.split("   ").next().unwrap_or(option).split("  ").next().unwrap_or(option).trim();
        *option = name.to_string();
    }
    let mut title: Vec<String> = Vec::new();
    for row in rows[..top].iter().rev() {
        let text = clean_lines(row).pop();
        let bare = row.trim_start();
        if rule(row) || bare.starts_with(['▔', '╭', '┌', '●', '•', '❯', '›', '✻', '▸', '■']) || title.len() >= 8 {
            break;
        }
        // Di bawah gema pesan atau jawaban lama: bukan bagian pertanyaannya.
        if noise_line(row) {
            break;
        }
        if let Some(text) = text {
            title.insert(0, text);
        }
    }
    Some(Choice { title: title.join("\n"), options, selected })
}

impl Choice {
    fn key(&self) -> String {
        super::key(&format!("{}|{}", self.title, self.options.join("|")))
    }

    /// Pilihan yang dimaksud jawaban tertulis: nomornya, tulisannya, atau "ya" dan "tidak". Some(None): dibatalkan.
    fn find(&self, text: &str) -> Option<Option<usize>> {
        let text = text.trim().to_lowercase();
        let options: Vec<String> = self.options.iter().map(|o| o.to_lowercase()).collect();
        let starts = |words: &[&str]| options.iter().position(|o| words.contains(&o.split(|c: char| !c.is_alphanumeric()).next().unwrap_or("")));
        let number = text.parse::<usize>().ok().filter(|n| (1..=options.len()).contains(n)).map(|n| n - 1);
        if let Some(index) = number.or_else(|| options.iter().position(|o| *o == text)) {
            return Some(Some(index));
        }
        match super::yes_or_no(&text)? {
            super::Word::Yes => starts(&["yes", "allow", "approve", "accept"]).map(Some),
            super::Word::Always => options.iter().position(|o| o.contains("don't ask again") || o.contains("always")).map(Some),
            super::Word::No => Some(starts(&["no", "deny", "reject", "cancel"])),
        }
    }

    fn out(&self, who: &str) -> Out {
        let key = self.key();
        let title = if self.title.is_empty() { String::new() } else { format!("\n{}", format::escape(&clip(&self.title, 1500))) };
        let mut rows: Buttons = self.options.iter().take(12).enumerate().map(|(i, o)| vec![button(clip(o, 40), format!("c:{key}:{i}"))]).collect();
        rows.push(vec![button("Batal", format!("c:{key}:x"))]);
        Out::html(format!("<b>{} menunggu pilihanmu</b>{title}", format::escape(who))).buttons(rows)
    }
}

// ---------- terminal yang dipakai ----------

pub(super) fn connected(app: &App) -> Option<Arc<Terminal>> {
    let id = app.telegram.state().terminal.clone()?;
    app.terminals.get(&id).ok().filter(|t| t.alive.load(Ordering::Relaxed))
}

fn shell_name(shell: &str) -> &str {
    match shell {
        "powershell" => "PowerShell",
        "pwsh" => "PowerShell 7",
        "cmd" => "Command Prompt",
        "" | "default" if cfg!(windows) => "PowerShell",
        "" => "shell",
        other => other,
    }
}

/// Nama program yang sedang bertanya di terminal.
fn who(app: &App, terminal: &Terminal) -> String {
    app.cli.running(terminal).map(|r| r.label.to_string()).unwrap_or_else(|| "Terminal".into())
}

/// "OpenCode di terminal" atau "terminal PowerShell".
pub(super) fn describe(app: &App, terminal: &Terminal) -> String {
    match app.cli.running(terminal) {
        Some(cli) => format!("{} di terminal", cli.label),
        None => format!("terminal {}", shell_name(&terminal.shell)),
    }
}

/// Terminal terbuka di satu place, yang sedang dipakai HP lebih dulu, lalu yang terbaru.
fn open_in(app: &App, project: Option<&str>, shell: &str) -> Vec<Arc<Terminal>> {
    let current = app.telegram.state().terminal.clone();
    let mut rows = app.terminals.alive();
    rows.retain(|t| project.is_none_or(|p| t.project == p) && (shell.is_empty() || t.shell == shell));
    rows.sort_by_key(|t| Some(&t.id) != current.as_ref());
    rows
}

fn use_terminal(app: &App, terminal: &Terminal) {
    set_place(app, &terminal.project);
    {
        let mut state = app.telegram.state();
        state.terminal = Some(terminal.id.clone());
        state.target = Target::Terminal;
    }
    remember(app);
    app.hub.wake();
}

fn connected_out(app: &App, terminal: &Terminal, opened: bool) -> Out {
    let place = format::escape(&place_name(app, &terminal.project));
    let what = format::escape(&describe(app, terminal));
    let others = open_in(app, Some(&terminal.project), "").len() > 1;
    let head = if opened { format!("Terminal baru terbuka di {place}.") } else { format!("Tersambung ke <b>{what}</b>, {place}.") };
    let tail = match app.cli.running(terminal) {
        Some(_) => "Tulis pesanmu, jawabannya datang di sini.",
        None => "Tulis perintahnya, atau ketik opencode, claude, codex, atau gemini untuk membuka AI.",
    };
    let mut row = vec![button("Lihat layar", "m:layar")];
    if others && !opened {
        row.push(button("Ganti terminal", "t:list"));
    }
    Out::html(format!("{head}\n{tail}")).buttons(vec![row])
}

/// Daftar terminal yang terbuka (di semua place), untuk dipilih.
fn terminal_picker(app: &App, title: &str, ai: bool) -> Out {
    let here = app.telegram.state().place.clone();
    let mut rows: Buttons = open_in(app, None, "")
        .iter()
        .take(10)
        .map(|t| {
            let time =
                chrono::DateTime::parse_from_rfc3339(&t.created_at).map(|d| d.with_timezone(&chrono::Local).format(" %H:%M").to_string()).unwrap_or_default();
            let place = if Some(&t.project) == here.as_ref() { String::new() } else { format!(", {}", clip(&place_name(app, &t.project), 24)) };
            vec![button(format!("{}{time}{place}", describe(app, t)), format!("t:{}", t.id))]
        })
        .collect();
    let mut last = vec![button("Terminal baru", "m:new")];
    if ai {
        last.insert(0, button("AI ProNesia", "m:ai"));
    }
    rows.push(last);
    Out::text(title).buttons(rows)
}

/// /terminal: sambung ke terminal yang sudah terbuka di place ini. Belum ada satu pun: buka yang baru. Hanya ada di
/// place lain: tanya dulu.
pub(super) async fn attach(app: &Arc<App>, chat: i64, shell: &str) -> Result<(), String> {
    let shell = shell.trim().to_lowercase();
    let place = current_place(app).map(|(p, _)| p);
    if let Some(terminal) = open_in(app, place.as_deref(), &shell).first() {
        use_terminal(app, terminal);
        say(app, chat, connected_out(app, terminal, false)).await;
        return Ok(());
    }
    if shell.is_empty() && !open_in(app, None, "").is_empty() {
        let name = place.map(|p| place_name(app, &p)).unwrap_or_default();
        say(app, chat, terminal_picker(app, &format!("Belum ada terminal terbuka di {name}. Mau pakai yang mana?"), false)).await;
        return Ok(());
    }
    open(app, chat, None, &shell).await
}

/// Tombol Terminal di /menu: menunya sendiri yang berubah.
pub(super) async fn attach_from_menu(app: &Arc<App>, chat: i64, message: Option<i64>) -> Result<(), String> {
    let place = current_place(app).map(|(p, _)| p);
    let here = open_in(app, place.as_deref(), "");
    let out = match here.as_slice() {
        [one] => {
            use_terminal(app, one);
            menu(app)
        }
        [] if open_in(app, None, "").is_empty() => {
            Out::text("Belum ada terminal yang terbuka.").buttons(vec![vec![button("Buka terminal baru", "m:new"), button("Kembali", "m:menu")]])
        }
        _ => terminal_picker(app, "Pakai terminal yang mana?", false),
    };
    let _ = edit_or_send(app, chat, message, out).await;
    if here.len() == 1 {
        run_held(app, chat).await;
    }
    Ok(())
}

/// Tombol sebuah terminal di daftar pilihan.
pub(super) async fn choose(app: &Arc<App>, chat: i64, message: Option<i64>, id: &str) -> Result<(), String> {
    if id == "list" {
        let _ = edit_or_send(app, chat, message, terminal_picker(app, "Pakai terminal yang mana?", false)).await;
        return Ok(());
    }
    let Some(terminal) = app.terminals.get(id).ok().filter(|t| t.alive.load(Ordering::Relaxed)) else {
        let _ = edit_or_send(app, chat, message, terminal_picker(app, "Terminal itu sudah ditutup. Pilih yang lain:", true)).await;
        return Ok(());
    };
    use_terminal(app, &terminal);
    let _ = edit_or_send(app, chat, message, connected_out(app, &terminal, false)).await;
    run_held(app, chat).await;
    Ok(())
}

/// Terminal baru di place yang dipilih. `message`: pesan tombol yang diganti isinya.
pub(super) async fn open(app: &Arc<App>, chat: i64, message: Option<i64>, shell: &str) -> Result<(), String> {
    let (project, _) = need_place(app, chat).await?;
    let terminal = crate::terminal::open(app, &project, &shell.trim().to_lowercase(), SIZE.0, SIZE.1).map_err(|e| e.message)?;
    use_terminal(app, &terminal);
    let _ = edit_or_send(app, chat, message, connected_out(app, &terminal, true)).await;
    // Pesan yang tertahan baru diketik setelah shell-nya siap.
    if !app.telegram.state().held.is_empty() {
        settle(&terminal, Duration::from_secs(10)).await;
        run_held(app, chat).await;
    }
    Ok(())
}

/// /tutup: terminal yang masih mengerjakan sesuatu ditanyakan dulu.
pub(super) async fn close(app: &Arc<App>, chat: i64, button_of: Option<(&str, Option<i64>)>, sure: bool) -> Result<(), String> {
    let (terminal, message) = match button_of {
        Some(("no", message)) => {
            let _ = edit_or_send(app, chat, message, Out::text("Tidak jadi ditutup.")).await;
            return Ok(());
        }
        Some((id, message)) => (app.terminals.get(id).ok(), message),
        None => (connected(app), None),
    };
    let Some(terminal) = terminal else { return Err("Tidak ada terminal yang tersambung.".into()) };
    if let (Some(cli), false) = (app.cli.running(&terminal), sure) {
        let keys = vec![vec![button("Tutup", format!("x:{}", terminal.id)), button("Batal", "x:no")]];
        say(app, chat, Out::text(&format!("{} masih terbuka di terminal ini. Tetap tutup?", cli.label)).buttons(keys)).await;
        return Ok(());
    }
    {
        let mut state = app.telegram.state();
        state.turns.remove(&terminal.id);
        if state.terminal.as_deref() == Some(terminal.id.as_str()) {
            state.terminal = None;
            state.target = Target::Ai;
        }
    }
    remember(app);
    let _ = app.terminals.close(&terminal.id);
    app.hub.wake();
    let _ = edit_or_send(app, chat, message, Out::text("Terminal ditutup. Pesanmu sekarang dijawab AI ProNesia.")).await;
    Ok(())
}

// ---------- layar apa adanya ----------

/// Layar untuk dibaca di HP: garis hiasan, indentasi bersama dan baris kosong beruntun dibuang.
fn screen_text(screen: &str) -> String {
    let border = |c: char| matches!(c as u32, 0x2500..=0x259F);
    let rows: Vec<String> = screen
        .split('\n')
        .filter(|l| l.trim().is_empty() || !l.chars().all(|c| border(c) || c.is_whitespace()) || !l.contains(['─', '━', '▀', '▁', '▔', '═', '▄']))
        .map(|l| l.trim_end_matches(|c: char| border(c) || c.is_whitespace()).to_string())
        .collect();
    let indent = rows.iter().filter(|l| !l.trim().is_empty()).map(|l| l.chars().take_while(|c| *c == ' ').count()).min().unwrap_or(0);
    let mut out: Vec<String> = Vec::new();
    for row in rows {
        let row: String = row.chars().skip(indent).collect();
        let empty = |l: &String| l.chars().all(|c| border(c) || c.is_whitespace());
        if empty(&row) && out.last().is_none_or(empty) {
            continue;
        }
        out.push(if empty(&row) { String::new() } else { row });
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out.join("\n")
}

fn screen_out(terminal: &Terminal) -> Out {
    let mut body = format::escape(&screen_text(&terminal.text()));
    while body.chars().count() > 3900 {
        match body.find('\n') {
            Some(cut) => body.drain(..=cut),
            None => body.drain(..body.len() / 2),
        };
    }
    let body = if body.trim().is_empty() { "(layar kosong)".to_string() } else { body };
    let key = |i: usize| button(KEYS[i].1, format!("k:{}", KEYS[i].0));
    Out::html(format!("<pre>{body}</pre>")).buttons(vec![(0..4).map(key).collect(), (4..8).map(key).collect(), vec![button("Perbarui", "k:refresh")]])
}

/// Layar terminal dalam satu pesan, dengan tombol keyboard. Menekan tombolnya memperbarui pesan yang sama.
pub(super) async fn show_screen(app: &App, chat: i64, message: Option<i64>) -> Result<(), String> {
    let terminal = connected(app).ok_or("Terminal belum tersambung. Kirim /terminal dulu.")?;
    if message.is_none() {
        // Hanya satu pesan layar di chat: yang lama dihapus.
        let old = app.telegram.state().screen.take();
        if let Some(old) = old {
            api::delete(app, chat, old).await;
        }
    }
    let id = edit_or_send(app, chat, message, screen_out(&terminal)).await.map_err(|e| e.message)?;
    app.telegram.state().screen = Some(id);
    Ok(())
}

pub(super) async fn press(app: &App, chat: i64, message: Option<i64>, name: &str) -> Result<(), String> {
    let terminal = connected(app).ok_or("Terminal sudah ditutup.")?;
    if let Some((_, _, data)) = KEYS.iter().find(|k| k.0 == name) {
        terminal.write(data).map_err(|e| e.message)?;
        settle(&terminal, Duration::from_secs(3)).await;
    }
    show_screen(app, chat, message).await
}

/// Tunggu layar tenang (tidak berubah 600 ms), paling lama `limit`.
async fn settle(terminal: &Terminal, limit: Duration) {
    let end = Instant::now() + limit;
    let mut version = terminal.version.load(Ordering::Relaxed);
    let mut since = Instant::now();
    while Instant::now() < end && terminal.alive.load(Ordering::Relaxed) && since.elapsed() < Duration::from_millis(600) {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let now = terminal.version.load(Ordering::Relaxed);
        if now != version {
            (version, since) = (now, Instant::now());
        }
    }
}

// ---------- mengirim pesan ke terminal ----------

/// Satu pesan HP yang menunggu balasan dari terminal.
pub(super) struct Sent {
    message: i64,
    text: String,
    at: Instant,
    /// Diketik ke CLI AI (atau program lain), bukan ke prompt shell.
    agent: bool,
    /// CLI sudah mengabari bahwa pesan ini diterima.
    accepted: bool,
    /// Enter sudah diulang sekali karena pesannya tertinggal di kolom ketik.
    again: bool,
    /// Prompt shell saat perintah dikirim.
    prefix: String,
    /// Isi layar sebelum pesan dikirim.
    before: Vec<String>,
    /// Perintah ini membuka sebuah CLI AI.
    launched: Option<&'static str>,
    /// Pesan ini memunculkan daftar pilihan, dan daftarnya sudah dikirim ke HP.
    chose: bool,
}

pub(super) enum Input {
    Sent(Box<Sent>),
    Stop,
    /// Percakapan baru: pesan sebelumnya tidak ditunggu lagi.
    Fresh,
}

/// Terminal tujuan sudah tidak ada: pesannya ditahan, lalu dikirim setelah tujuannya dipilih.
async fn ask_where(app: &App, chat: i64, message: i64, text: &str) {
    app.telegram.state().held.push((message, text.to_string()));
    say(app, chat, terminal_picker(app, "Terminal yang tadi sudah ditutup. Pesanmu dikirim ke mana?", true)).await;
}

/// Serahkan pesan (atau permintaan berhenti) ke pengikut terminal itu; dijalankan kalau belum ada.
fn hand_over(app: &Arc<App>, chat: i64, terminal: &Arc<Terminal>, input: Input) {
    let mut state = app.telegram.state();
    let input = match state.turns.get(&terminal.id) {
        Some(tx) => match tx.send(input) {
            Ok(()) => return,
            Err(mpsc::error::SendError(input)) => input,
        },
        None => input,
    };
    let (tx, rx) = mpsc::unbounded_channel();
    let _ = tx.send(input);
    state.turns.insert(terminal.id.clone(), tx);
    drop(state);
    // Berlangganan sebelum pesannya diketik, supaya kabar pertama tidak terlewat.
    let turn = Turn::new(app, chat, terminal.clone());
    tokio::spawn(turn.follow(rx, app.cli.subscribe(), app.telegram.generation()));
}

/// Ketik teks lalu Enter. `cli`: CLI AI yang menerimanya; None untuk shell.
async fn type_text(terminal: &Terminal, text: &str, cli: Option<&str>) -> Result<(), String> {
    let send = |data: &str| terminal.write(data).map_err(|e| e.message);
    let (many, size) = (text.contains('\n'), text.chars().count());
    let paste = terminal.modes().1 && (many || size > 100);
    match cli {
        // Claude Code menandai tempelan sebagai "teks yang ditempel", bukan kata-kata penggunanya. Jadi diketik bertahap;
        // \n (Ctrl+J) menambah baris tanpa mengirim.
        Some("claude") => {
            for (i, line) in text.split('\n').enumerate() {
                if i > 0 {
                    send("\n")?;
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                let chars: Vec<char> = line.chars().collect();
                for piece in chars.chunks(120) {
                    send(&piece.iter().collect::<String>())?;
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
            }
        }
        _ if paste => send(&format!("\x1b[200~{text}\x1b[201~"))?,
        // Shell tanpa tempelan bertanda: tiap baris satu perintah.
        None if many => return send(&format!("{}\r", text.replace('\n', "\r"))),
        _ => send(text)?,
    }
    // Teks panjang butuh waktu lebih lama untuk diolah sebelum Enter boleh datang.
    tokio::time::sleep(BEFORE_ENTER + Duration::from_millis((size as u64 / 3).min(1200))).await;
    send("\r")
}

pub(super) async fn submit(app: &Arc<App>, chat: i64, message: i64, text: &str) -> Result<(), String> {
    let Some(terminal) = connected(app) else {
        ask_where(app, chat, message, text).await;
        return Ok(());
    };
    // Daftar pilihan di layar harus dijawab dulu: teks yang diketik ke sana bisa menutup CLI-nya.
    if let Some(choice) = choices(&terminal.text()) {
        if let Some(index) = choice.find(text) {
            let shown = app.telegram.state().choices.get(&terminal.id).map(|s| s.message);
            return choose_option(app, chat, shown, &terminal, &choice, index).await.map(|_| ());
        }
        app.telegram.state().held.push((message, text.to_string()));
        let shown = app.telegram.state().choices.get(&terminal.id).filter(|s| s.key == choice.key()).map(|s| s.message);
        match shown {
            Some(shown) => say(app, chat, Out::text("Jawab pilihan ini dulu, pesanmu kukirim setelahnya.").reply(Some(shown))).await,
            None => {
                let mut out = choice.out(&who(app, &terminal));
                out.html.push_str("\n\nPesanmu kukirim setelah ini dijawab.");
                let id = send(app, chat, out).await.map_err(|e| e.message)?;
                app.telegram.state().choices.insert(terminal.id.clone(), Shown { key: choice.key(), message: id, ..Default::default() });
            }
        }
        return Ok(());
    }
    let agent = in_program(app, &terminal);
    // Perintah yang sedang berjalan dan menunggu ketikan memakai prompt yang dicatat saat perintahnya dikirim.
    let prefix = match shell_prompt(&terminal).filter(|_| !agent) {
        Some(prompt) => {
            app.telegram.state().prompts.insert(terminal.id.clone(), prompt.clone());
            prompt
        }
        None => app.telegram.state().prompts.get(&terminal.id).cloned().unwrap_or_default(),
    };
    let sent = Sent {
        message,
        text: text.to_string(),
        at: Instant::now(),
        agent,
        accepted: false,
        again: false,
        prefix,
        before: clean_lines(&terminal.text()),
        launched: None,
        chose: false,
    };
    hand_over(app, chat, &terminal, Input::Sent(Box::new(sent)));
    let cli = agent.then(|| app.cli.running(&terminal).map(|r| r.cli).unwrap_or_else(|| "claude".into()));
    type_text(&terminal, text, cli.as_deref()).await
}

/// Pindahkan sorotan ke pilihan ini lalu Enter (None: Esc). Cara ini sama di semua CLI.
async fn pick(terminal: &Terminal, choice: &Choice, index: Option<usize>) -> Result<(), String> {
    let send = |data: &str| terminal.write(data).map_err(|e| e.message);
    let Some(index) = index else { return send("\x1b") };
    let (key, steps) = if index >= choice.selected { ("\x1b[B", index - choice.selected) } else { ("\x1b[A", choice.selected - index) };
    for _ in 0..steps {
        send(key)?;
        tokio::time::sleep(Duration::from_millis(80)).await;
    }
    tokio::time::sleep(Duration::from_millis(120)).await;
    send("\r")
}

/// Jalankan satu pilihan, lalu rapikan pesannya: jadi satu baris hasil, atau daftar berikutnya kalau pilihannya
/// membuka daftar lain. Pesan yang tadi ditahan dikirim setelah tidak ada pilihan lagi.
async fn choose_option(
    app: &Arc<App>,
    chat: i64,
    message: Option<i64>,
    terminal: &Arc<Terminal>,
    choice: &Choice,
    index: Option<usize>,
) -> Result<String, String> {
    // Dicatat sebagai sudah tampil, supaya pengikut pesan tidak mengirim daftar yang sama lagi.
    let mut from = app.telegram.state().choices.get(&terminal.id).map(|s| s.from.clone()).unwrap_or_default();
    app.telegram.state().choices.insert(terminal.id.clone(), Shown { key: choice.key(), message: message.unwrap_or(0), from: from.clone(), picking: true });
    if let Err(error) = pick(terminal, choice, index).await {
        app.telegram.state().choices.remove(&terminal.id);
        return Err(error);
    }
    let text = index.map(|i| format!("✓ {}", choice.options[i])).unwrap_or_else(|| "Dibatalkan".into());
    let title = choice.title.lines().next().unwrap_or("");
    let _ = edit_or_send(app, chat, message, Out::text(&if title.is_empty() { text.clone() } else { format!("{title}\n{text}") })).await;
    let (app, terminal, key) = (app.clone(), terminal.clone(), choice.key());
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(400)).await;
            settle(&terminal, Duration::from_secs(4)).await;
            let Some(next) = choices(&terminal.text()).filter(|next| next.key() != key) else { break };
            // Batal di daftar kedua kembali ke daftar pertama: itu juga ditutup.
            if index.is_none() && from.contains(&next.key()) {
                from.retain(|k| *k != next.key());
                let _ = terminal.write("\x1b");
                continue;
            }
            if let Ok(id) = edit_or_send(&app, chat, message, next.out(&who(&app, &terminal))).await {
                from.push(key);
                app.telegram.state().choices.insert(terminal.id.clone(), Shown { key: next.key(), message: id, from, picking: false });
            }
            return;
        }
        app.telegram.state().choices.remove(&terminal.id);
        run_held(&app, chat).await;
    });
    Ok(text)
}

/// Tombol pilihan: hanya berlaku kalau pilihan yang sama masih tampil di terminal.
pub(super) async fn choice_button(app: &Arc<App>, chat: i64, message: Option<i64>, key: &str, index: &str) -> Result<String, String> {
    let now = connected(app).and_then(|t| choices(&t.text()).filter(|c| c.key() == key).map(|c| (t, c)));
    let Some((terminal, choice)) = now else {
        let _ = edit_or_send(app, chat, message, Out::text("Pilihan ini sudah tidak tampil di terminal.")).await;
        return Err("Pilihan ini sudah tidak tampil di terminal.".into());
    };
    let index = index.parse::<usize>().ok().filter(|i| *i < choice.options.len());
    choose_option(app, chat, message, &terminal, &choice, index).await
}

/// /baru di terminal: percakapan baru di CLI yang sedang terbuka.
pub(super) async fn fresh(app: &Arc<App>, chat: i64) -> Result<(), String> {
    let terminal = connected(app).ok_or("Terminal yang tadi sudah ditutup. Kirim /terminal untuk menyambung lagi.")?;
    let Some(cli) = app.cli.running(&terminal) else {
        return Err("Belum ada AI yang terbuka di terminal ini. Ketik opencode, claude, codex, atau gemini untuk membukanya.".into());
    };
    let command = match cli.cli.as_str() {
        "opencode" | "codex" => "/new",
        "devin" => return Err("Devin CLI harus ditutup lalu dibuka lagi untuk percakapan baru.".into()),
        _ => "/clear",
    };
    // Pesan lama yang belum terjawab tidak ditunggu lagi.
    if app.telegram.state().turns.contains_key(&terminal.id) {
        hand_over(app, chat, &terminal, Input::Fresh);
    }
    type_text(&terminal, command, Some(&cli.cli)).await?;
    say(app, chat, Out::text(&format!("Percakapan baru di {}. Silakan tulis.", cli.label))).await;
    Ok(())
}

/// Tunggu sampai pengikut pesannya selesai, supaya pesan berikutnya tidak diketik selagi CLI-nya masih berhenti.
async fn turn_halted(app: &App, terminal: &Terminal) {
    for _ in 0..50 {
        if !app.telegram.state().turns.contains_key(&terminal.id) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// /stop di terminal: Esc untuk CLI AI, Ctrl+C untuk perintah shell.
pub(super) async fn stop(app: &Arc<App>, chat: i64) -> Result<(), String> {
    let terminal = connected(app).ok_or("Terminal yang tadi sudah ditutup.")?;
    let waiting = app.telegram.state().turns.contains_key(&terminal.id);
    super::cancel_asks(app, chat, &terminal.id).await;
    // Daftar pilihan (juga yang bertingkat) ditutup dulu dengan Esc.
    if choices(&terminal.text()).is_some() {
        if waiting {
            hand_over(app, chat, &terminal, Input::Stop);
        }
        for _ in 0..3 {
            terminal.write("\x1b").map_err(|e| e.message)?;
            settle(&terminal, Duration::from_secs(2)).await;
            if choices(&terminal.text()).is_none() {
                break;
            }
        }
        app.telegram.state().held.clear();
        if waiting {
            turn_halted(app, &terminal).await;
        } else {
            let shown = app.telegram.state().choices.remove(&terminal.id);
            let _ = edit_or_send(app, chat, shown.map(|s| s.message), Out::text("Dibatalkan.")).await;
        }
        return Ok(());
    }
    let cli = app.cli.running(&terminal);
    let busy = match &cli {
        Some(cli) => cli.busy || looks_busy(&terminal.text()),
        None => shell_prompt(&terminal).is_none(),
    };
    if !waiting && !busy {
        return Err("Tidak ada yang sedang berjalan.".into());
    }
    let keys: &[&str] = match cli.as_ref().map(|c| c.cli.as_str()) {
        // OpenCode meminta Esc dua kali.
        Some("opencode") => &["\x1b", "\x1b"],
        Some(_) => &["\x1b"],
        None if in_program(app, &terminal) => &["\x1b"],
        None => &["\x03"],
    };
    if waiting {
        // Sebelum tombolnya ditekan: kabar "Dihentikan." datang sekali, dari pengikut pesan itu.
        hand_over(app, chat, &terminal, Input::Stop);
    }
    for (i, key) in keys.iter().enumerate() {
        if i > 0 {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        terminal.write(key).map_err(|e| e.message)?;
    }
    if waiting {
        turn_halted(app, &terminal).await;
    } else {
        say(app, chat, Out::text("Dihentikan.")).await;
    }
    Ok(())
}

pub(super) async fn full_output(app: &App, chat: i64, id: &str) -> Result<(), String> {
    let text = app.telegram.state().outputs.iter().find(|(k, _)| k == id).map(|(_, t)| t.clone());
    let text = text.ok_or("Keluaran itu sudah tidak disimpan. Jalankan lagi perintahnya.")?;
    api::document(app, chat, "keluaran.txt", &text).await.map(|_| ()).map_err(|e| e.message)
}

// ---------- mengikuti sampai dijawab ----------

/// Jawaban yang dibaca dari layar: diperbarui di tempat kalau ternyata masih bertambah.
struct FromScreen {
    sent: Sent,
    message: i64,
    text: String,
    version: u64,
}

struct Turn {
    app: Arc<App>,
    chat: i64,
    terminal: Arc<Terminal>,
    waiting: Vec<Sent>,
    status: api::Status,
    step: String,
    version: u64,
    changed: Instant,
    /// Jawaban terakhir menyebut masih ada pekerjaan latar: jawaban lanjutannya juga dikirim.
    background: bool,
    stopping: Option<Instant>,
    /// CLI-nya baru ditutup: dikabarkan setelah prompt shell kembali.
    closed: Option<(&'static str, Instant)>,
    screen: Option<FromScreen>,
    /// Daftar pilihan yang baru terlihat di layar, dan sejak kapan.
    seen: Option<(String, Instant)>,
}

/// Isi pesan tanpa beda spasi, baris, dan penanda tempelan yang ditambahkan Claude Code.
fn words(text: &str) -> String {
    let lines = text.lines().filter(|l| !l.starts_with("<pasted_content") && !l.starts_with("</pasted_content"));
    lines.flat_map(str::split_whitespace).collect::<Vec<_>>().join(" ")
}

/// Pesan yang dilaporkan CLI adalah pesan dari HP ini. Codex juga memakai pesan yang sama untuk membuat judul
/// percakapan ("… User prompt: <pesan>"); itu bukan jawabannya.
fn same_prompt(reported: &str, sent: &str) -> bool {
    let (reported, sent) = (words(reported), words(sent));
    !sent.is_empty() && reported == sent
}

impl Turn {
    fn new(app: &Arc<App>, chat: i64, terminal: Arc<Terminal>) -> Self {
        let keys = vec![vec![button("Hentikan", "s:term"), button("Lihat layar", "m:layar")]];
        Self {
            app: app.clone(),
            chat,
            version: terminal.version.load(Ordering::Relaxed),
            terminal,
            waiting: Vec::new(),
            status: api::Status::new(chat, keys),
            step: "Menunggu jawaban".into(),
            changed: Instant::now(),
            background: false,
            stopping: None,
            closed: None,
            screen: None,
            seen: None,
        }
    }

    async fn follow(mut self, mut inputs: mpsc::UnboundedReceiver<Input>, mut events: broadcast::Receiver<cliwatch::Event>, generation: u64) {
        let app = self.app.clone();
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                biased;
                _ = until_stopped(&app, generation) => return,
                input = inputs.recv() => match input {
                    Some(Input::Sent(sent)) => self.sent(*sent).await,
                    Some(Input::Stop) if self.waiting.is_empty() => {
                        (self.background, self.screen) = (false, None);
                        say(&app, self.chat, Out::text("Dihentikan.")).await;
                    }
                    Some(Input::Stop) => self.stopping = Some(Instant::now()),
                    Some(Input::Fresh) => {
                        (self.waiting, self.screen, self.background, self.stopping) = (Vec::new(), None, false, None);
                        self.status.clear(&app).await;
                    }
                    None => break, // terminal ditutup dari HP
                },
                event = events.recv() => match event {
                    Ok(event) if event.terminal == self.terminal.id => self.event(event.kind, &event.cli).await,
                    Err(broadcast::error::RecvError::Closed) => break,
                    _ => {}
                },
                _ = tick.tick() => self.tick().await,
            }
            if self.waiting.is_empty() && !self.background && self.screen.is_none() && self.closed.is_none() {
                // Diperiksa sambil memegang state, supaya pesan yang baru diserahkan tidak tertinggal.
                let mut state = app.telegram.state();
                if inputs.is_empty() {
                    state.turns.remove(&self.terminal.id);
                    break;
                }
            }
        }
        self.drop_choice().await;
        self.status.clear(&app).await;
    }

    async fn sent(&mut self, sent: Sent) {
        // Daftar pilihan dari /model sudah dijawab: tidak ada lagi yang ditunggu dari perintah itu.
        self.waiting.retain(|s| !(s.chose && s.text.starts_with('/')));
        if self.waiting.is_empty() {
            self.status.clear(&self.app).await;
            self.step = if sent.agent { "Menunggu jawaban".into() } else { "Masih berjalan".into() };
        }
        self.screen = None;
        self.background = false;
        self.stopping = None;
        self.changed = Instant::now();
        self.waiting.push(sent);
    }

    /// Balasan untuk satu pesan HP. Dikutip kalau setelahnya sudah ada pesan HP yang lebih baru.
    fn quote(&self, message: i64) -> Option<i64> {
        (self.app.telegram.state().latest != message).then_some(message)
    }

    async fn reply(&mut self, message: i64, out: Out) -> i64 {
        let out = out.reply(self.quote(message));
        let id = match send(&self.app, self.chat, out).await {
            Ok(id) => id,
            Err(e) => {
                self.app.telegram.set_error(e.message);
                0
            }
        };
        self.status.clear(&self.app).await;
        self.step = "Menunggu jawaban".into();
        id
    }

    async fn answer(&mut self, message: Option<i64>, text: &str) {
        let text = if text.trim().is_empty() { "Selesai." } else { text };
        let quote = message.and_then(|m| self.quote(m));
        if let Err(e) = api::answer(&self.app, self.chat, text, quote, Vec::new()).await {
            self.app.telegram.set_error(e.message);
        }
        self.status.clear(&self.app).await;
        self.step = "Menunggu jawaban".into();
    }

    /// Ambil pesan HP yang dijawab oleh giliran ini.
    fn take(&mut self, prompts: &[String]) -> Vec<Sent> {
        let (done, rest) = std::mem::take(&mut self.waiting).into_iter().partition(|s| prompts.iter().any(|p| same_prompt(p, &s.text)));
        self.waiting = rest;
        done
    }

    async fn event(&mut self, kind: Kind, cli: &str) {
        match kind {
            Kind::Started => {
                for sent in self.waiting.iter_mut().filter(|s| !s.agent) {
                    sent.launched = Some(cliwatch::label(cli));
                }
                self.changed = Instant::now();
            }
            Kind::Prompt(text) => {
                if let Some(sent) = self.waiting.iter_mut().find(|s| !s.accepted && same_prompt(&text, &s.text)) {
                    sent.accepted = true;
                    self.step = "Berpikir".into();
                } else {
                    // Pengguna melanjutkan di PC: jawaban berikutnya untuk pesan itu, bukan untuk HP.
                    self.background = false;
                }
            }
            Kind::Step(step) => self.step = step,
            Kind::Done { prompts, text, waiting } => {
                // Jawaban yang tadi sempat dibaca dari layar diganti dengan jawaban aslinya.
                if let Some(screen) = self.screen.take_if(|s| prompts.iter().any(|p| same_prompt(p, &s.sent.text))) {
                    api::delete(&self.app, self.chat, screen.message).await;
                    self.background = waiting;
                    return self.answer(Some(screen.sent.message), &text).await;
                }
                let done = self.take(&prompts);
                // Lanjutan pekerjaan latar datang tanpa pesan baru dari siapa pun.
                if done.is_empty() && !(self.background && prompts.is_empty()) {
                    return;
                }
                self.background = waiting;
                self.stopping = None;
                self.answer(done.last().map(|s| s.message), &text).await;
            }
            Kind::Failed { prompts, text } => {
                if let Some(sent) = self.take(&prompts).last() {
                    let text = if text.is_empty() { "Jawabannya gagal. Coba kirim lagi.".to_string() } else { format!("Gagal: {text}") };
                    self.reply(sent.message, Out::text(&clip(&text, 1500))).await;
                }
            }
            Kind::Interrupted => self.stopped("Dihentikan.").await,
            Kind::Ended => {
                self.background = false;
                self.closed = Some((cliwatch::label(cli), Instant::now()));
            }
            Kind::Ask(_) | Kind::AskClosed(_) | Kind::Attention => {}
        }
    }

    /// Semua pesan yang ditunggu dihentikan; dikabarkan sekali.
    async fn stopped(&mut self, text: &str) {
        self.stopping = None;
        self.background = false;
        if let Some(sent) = std::mem::take(&mut self.waiting).last() {
            self.reply(sent.message, Out::text(text)).await;
            self.clear_composer(&sent.text).await;
        }
    }

    /// Claude Code mengembalikan pesan yang dihentikan ke kolom ketiknya. Dibersihkan, supaya pesan berikutnya tidak
    /// tersambung ke situ. Tulisan lain di kolom itu (milik pengguna di PC) tidak disentuh.
    async fn clear_composer(&self, text: &str) {
        tokio::time::sleep(Duration::from_millis(500)).await;
        for _ in 0..text.lines().count() * 2 {
            if !self.left_over(text) {
                return;
            }
            let _ = self.terminal.write("\x15");
            tokio::time::sleep(Duration::from_millis(150)).await;
            let _ = self.terminal.write("\x7f");
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }

    /// Kursor berada tepat di belakang teks ini: pesannya masih di kolom ketik.
    fn left_over(&self, text: &str) -> bool {
        let bare = |line: String| line.trim_end().trim_start_matches(|c: char| "❯›>┃│".contains(c) || c.is_whitespace()).to_string();
        // Enter yang dianggap baris baru meninggalkan kursor di baris kosong di bawah teksnya.
        let now = bare(self.terminal.cursor_line().0);
        let before = if now.is_empty() { bare(self.terminal.line_above()) } else { now };
        let before = before.as_str();
        // Baris panjang dilipat di layar: cukup ujungnya yang cocok.
        !before.is_empty()
            && text.lines().map(str::trim_end).any(|l| !l.is_empty() && (l.ends_with(before) || (before.chars().count() > 20 && before.ends_with(l))))
    }

    async fn tick(&mut self) {
        let version = self.terminal.version.load(Ordering::Relaxed);
        if version != self.version {
            (self.version, self.changed) = (version, Instant::now());
        }
        let quiet = self.changed.elapsed();
        if !self.terminal.alive.load(Ordering::Relaxed) {
            self.screen = None;
            return self.stopped("Terminalnya ditutup.").await;
        }
        if let Some((cli, since)) = self.closed {
            if shell_prompt(&self.terminal).is_none() && since.elapsed() < Duration::from_secs(8) {
                return;
            }
            self.closed = None;
            let (agent, rest): (Vec<Sent>, Vec<Sent>) = std::mem::take(&mut self.waiting).into_iter().partition(|s| s.agent || s.launched.is_some());
            self.waiting = rest;
            if let Some(sent) = agent.last() {
                self.reply(sent.message, Out::text(&format!("{cli} ditutup. Pesanmu sekarang masuk ke terminal {}.", shell_name(&self.terminal.shell)))).await;
            }
            return;
        }
        if self.waiting.is_empty() {
            return self.refresh_screen(quiet).await;
        }
        if let Some(since) = self.stopping.map(|t| t.elapsed()).filter(|_| self.waiting.iter().any(|s| s.agent)) {
            // CLI yang tidak mengabari dihentikan: layarnya tenang dan tidak lagi menunjukkan sedang bekerja.
            let calm = since > Duration::from_secs(1) && quiet > Duration::from_millis(600) && !looks_busy(&self.terminal.text());
            if calm || since > Duration::from_secs(3) {
                return self.stopped("Dihentikan.").await;
            }
        }
        // Izin atau pertanyaan sudah tampil di HP: tidak perlu status apa pun sampai dijawab.
        if self.app.cli.waiting(&self.terminal.id) {
            return self.status.clear(&self.app).await;
        }
        let text = self.terminal.text();
        if self.stopping.is_none() && self.watch_choice(&text).await {
            return;
        }
        let sent = &self.waiting[0];
        if sent.agent {
            self.agent_tick(&text, quiet).await;
        } else if let Some(cli) = sent.launched {
            if quiet >= Duration::from_millis(1500) || sent.at.elapsed() > Duration::from_secs(25) {
                let sent = self.waiting.remove(0);
                self.reply(sent.message, Out::text(&format!("{cli} terbuka. Tulis pesanmu, jawabannya datang di sini."))).await;
                return;
            }
        } else {
            self.shell_tick(quiet).await;
        }
        if let Some(sent) = self.waiting.first().filter(|_| self.stopping.is_none()) {
            // Perintah yang lama: baris keluaran terakhirnya lebih berguna daripada kalimat tetap.
            let last = (!sent.agent && sent.launched.is_none())
                .then(|| clean_lines(&text).pop())
                .flatten()
                .filter(|l| !sent.before.contains(l) && !l.ends_with(&sent.text));
            let step = last.map(|l| clip(&l, 100)).unwrap_or_else(|| self.step.clone());
            self.status.tick(&self.app, &step).await;
        }
    }

    /// Daftar pilihan di layar: dikirim sekali sebagai tombol. true selama masih menunggu dipilih.
    async fn watch_choice(&mut self, text: &str) -> bool {
        if self.app.telegram.state().choices.get(&self.terminal.id).is_some_and(|s| s.picking) {
            return true;
        }
        let Some(choice) = choices(text) else {
            self.drop_choice().await;
            return false;
        };
        self.waiting[0].chose = true;
        let key = choice.key();
        self.status.clear(&self.app).await;
        if self.app.telegram.state().choices.get(&self.terminal.id).is_some_and(|s| s.key == key) {
            return true;
        }
        // Tunggu daftarnya tampil utuh. Bagian layar lain boleh tetap bergerak.
        if self.seen.as_ref().is_none_or(|(k, _)| *k != key) {
            self.seen = Some((key, Instant::now()));
            return true;
        }
        if self.seen.as_ref().is_some_and(|(_, since)| since.elapsed() < Duration::from_millis(900)) {
            return true;
        }
        self.drop_choice().await;
        let (message, who) = (self.waiting[0].message, who(&self.app, &self.terminal));
        let id = self.reply(message, choice.out(&who)).await;
        self.app.telegram.state().choices.insert(self.terminal.id.clone(), Shown { key, message: id, ..Default::default() });
        true
    }

    /// Pilihannya sudah tidak tampil (dijawab di PC): tombolnya dilepas.
    async fn drop_choice(&mut self) {
        let shown = self.app.telegram.state().choices.remove(&self.terminal.id);
        if let Some(Shown { message, .. }) = shown {
            let _ = call(&self.app, "editMessageReplyMarkup", json!({ "chat_id": self.chat, "message_id": message, "reply_markup": api::markup(&Vec::new()) }))
                .await;
        }
    }

    async fn agent_tick(&mut self, text: &str, quiet: Duration) {
        let running = self.app.cli.running(&self.terminal);
        let sent = &mut self.waiting[0];
        // Enter yang dianggap bagian tempelan: pesannya masih di kolom ketik. Tekan sekali lagi.
        if !sent.accepted && !sent.again && sent.at.elapsed() > ENTER_AGAIN + BEFORE_ENTER && quiet > Duration::from_millis(800) {
            sent.again = true;
            let text = sent.text.clone();
            if self.left_over(&text) {
                let _ = self.terminal.write("\r");
                self.changed = Instant::now();
                return;
            }
        }
        let sent = &self.waiting[0];
        // CLI yang mengabari sendiri: tunggu kabarnya selama masih bekerja.
        if running.as_ref().is_some_and(|r| r.live && r.busy) && sent.accepted {
            return;
        }
        let slash = sent.text.starts_with('/');
        let wait = if slash { Duration::from_secs(2) } else { SCREEN_QUIET };
        let limit = if looks_busy(text) { Duration::from_secs(45) } else { wait };
        if quiet < limit || sent.at.elapsed() < limit {
            return;
        }
        let sent = self.waiting.remove(0);
        // Perintah yang isinya daftar pilihan (/model): pilihannya sendiri sudah menjadi balasannya.
        if sent.chose && slash {
            self.status.clear(&self.app).await;
            return;
        }
        // Perintah CLI layar penuh membuka jendelanya sendiri: tampilkan layarnya dengan tombol panah dan Enter.
        if slash && self.terminal.modes().0 {
            self.status.clear(&self.app).await;
            if let Err(e) = show_screen(&self.app, self.chat, None).await {
                self.app.telegram.set_error(e);
            }
            return;
        }
        let body = screen_answer(&sent, text);
        let message = sent.message;
        let shown = if body.is_empty() { "Terkirim ke terminal, tapi belum ada balasan yang bisa kubaca.".to_string() } else { body.clone() };
        let keys = vec![vec![button("Lihat layar", "m:layar")]];
        let id = self.reply(message, Out::text(&shown).buttons(keys)).await;
        if !slash {
            self.screen = Some(FromScreen { sent, message: id, text: shown, version: self.version });
        }
    }

    /// Jawaban yang dibaca dari layar masih bertambah: pesan yang sama diperbarui tanpa bunyi.
    async fn refresh_screen(&mut self, quiet: Duration) {
        let Some(screen) = self.screen.as_mut() else { return };
        if screen.sent.at.elapsed() > Duration::from_secs(4 * 60) {
            self.screen = None;
            return;
        }
        let text = self.terminal.text();
        if screen.version == self.version || quiet < SCREEN_QUIET || looks_busy(&text) {
            return;
        }
        screen.version = self.version;
        let body = screen_answer(&screen.sent, &text);
        if body.is_empty() || body == screen.text {
            return;
        }
        screen.text = body.clone();
        let out = Out::text(&body).buttons(vec![vec![button("Lihat layar", "m:layar")]]);
        if !matches!(api::edit(&self.app, self.chat, screen.message, out).await, Ok(true)) {
            self.screen = None;
        }
    }

    async fn shell_tick(&mut self, quiet: Duration) {
        let sent = &self.waiting[0];
        let (line, boxed) = self.terminal.cursor_line();
        let age = sent.at.elapsed();
        let same = !sent.prefix.trim().is_empty() && line.trim_end() == sent.prefix.trim_end();
        let back = !boxed && ((same && quiet >= Duration::from_millis(400)) || (prompt_like(&line) && quiet >= Duration::from_millis(1500)));
        // CLI AI yang dibuka tanpa tercatat (misalnya dari Command Prompt): kotak ketiknya sudah tampil.
        if (boxed || self.terminal.modes().0) && quiet >= Duration::from_millis(1500) && age > Duration::from_secs(2) {
            let sent = self.waiting.remove(0);
            self.reply(sent.message, Out::text("Programnya sudah terbuka. Tulis pesanmu, jawabannya datang di sini.")).await;
            return;
        }
        if back && age > BEFORE_ENTER + Duration::from_millis(600) {
            let sent = self.waiting.remove(0);
            let all = self.terminal.transcript(3000);
            let output = shell_output(&all, &sent.prefix, &sent.text).unwrap_or_else(|| {
                let mut lines = new_lines(&sent.before, &clean_lines(&self.terminal.text()), &sent.text);
                lines.retain(|l| l.trim() != line.trim());
                lines.join("\n")
            });
            let halted = self.stopping.take().is_some() && ["", "^C"].contains(&output.trim());
            let out = if halted { Out::text("Dihentikan.") } else { self.output_out(&output) };
            self.reply(sent.message, out).await;
            return;
        }
        if quiet >= Duration::from_secs(3) && !prompt_like(&line) && asks_input(&line) {
            let sent = self.waiting.remove(0);
            let text = format!("Terminal menunggu jawabanmu:\n<pre>{}</pre>", format::escape(line.trim()));
            self.reply(sent.message, Out::html(text)).await;
        }
    }

    /// Keluaran perintah. Yang panjang ditampilkan bagian akhirnya, lengkapnya lewat tombol.
    fn output_out(&self, output: &str) -> Out {
        let output = output.trim_matches('\n');
        if output.trim().is_empty() {
            return Out::text("Selesai.");
        }
        let limit = 3000;
        let count = output.chars().count();
        if count <= limit {
            return Out::html(format!("<pre>{}</pre>", format::escape(output)));
        }
        let tail: String = output.chars().skip(count - limit).collect();
        let tail = tail.split_once('\n').map(|(_, rest)| rest.to_string()).unwrap_or(tail);
        let id = random_hex(6);
        {
            let mut state = self.app.telegram.state();
            state.outputs.push_back((id.clone(), output.to_string()));
            while state.outputs.len() > 5 {
                state.outputs.pop_front();
            }
        }
        let skipped = output.lines().count().saturating_sub(tail.lines().count());
        Out::html(format!("<i>{skipped} baris di atasnya tidak ditampilkan</i>\n<pre>{}</pre>", format::escape(&tail)))
            .buttons(vec![vec![button("Kirim lengkap", format!("o:{id}"))]])
    }
}

/// Isi baru di layar sejak pesan dikirim, sebanyak muat di satu pesan.
fn screen_answer(sent: &Sent, screen: &str) -> String {
    let lines = new_lines(&sent.before, &clean_lines(screen), &sent.text);
    let text = lines.join("\n");
    let skip = text.chars().count().saturating_sub(3000);
    if skip == 0 {
        return text;
    }
    let tail: String = text.chars().skip(skip).collect();
    format!("…\n{}", tail.split_once('\n').map(|(_, rest)| rest).unwrap_or(&tail))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: &str = "────────────────────────────────────────────────────────────";

    #[test]
    fn lists_are_found_on_real_screens() {
        // Claude Code 2.1: folder baru. Pilihan awalnya keluar, jadi teks biasa tidak boleh diketik ke sini.
        let trust = format!("{RULE}\n Trust this folder?\n\n C:\\game\\terminal\n\n Files here can run code without asking.\n\n ❯ No, exit\n   Yes, I trust this folder\n\n enter to confirm · esc to cancel");
        let choice = choices(&trust).unwrap();
        assert_eq!((choice.options.clone(), choice.selected), (vec!["No, exit".to_string(), "Yes, I trust this folder".into()], 0));
        assert!(choice.title.starts_with("Trust this folder?"), "{}", choice.title);
        // Claude Code: /model, dengan penjelasan di samping dan di bawah pilihan.
        let model = "✻ Brewed for 0s · done 9:56 AM\n▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔\n  Select model\n\n  ❯ 1. Default (recommended) ✔  Use the default model\n    2. Opus                     For complex work\n    3. Haiku                    Fastest for quick answers\n                                ($0.50/$2.50 for prompts over 100k)\n\n  ◐ Medium effort (default) ←/→ to adjust\n\n  ↑/↓ to navigate · enter to save · esc to cancel";
        let choice = choices(model).unwrap();
        assert_eq!((choice.title.as_str(), choice.options.len(), choice.options[1].as_str()), ("Select model", 3, "Opus"));
        assert_eq!((choice.find("3"), choice.find("opus"), choice.find("9"), choice.find("halo")), (Some(Some(2)), Some(Some(1)), None, None));
        assert_eq!((choice.find("ya"), choice.find("batal")), (None, Some(None)));
        // Claude Code: pertanyaan dengan keterangan di bawah tiap pilihan.
        let ask = format!("❯ TANYA dong\n{RULE}\n  Ask · Warna\n\n  Warna tombolnya apa?\n\n  ❯ 1. Merah\n       Mencolok\n    2. Biru\n       Kalem\n    3. Type something else\n\n  ↑/↓ to navigate · enter to select · esc to cancel");
        assert_eq!(choices(&ask).unwrap().options, vec!["Merah", "Biru", "Type something else"]);
        // Codex: izin, di bawah langkah yang masih berkedip.
        let codex = "    ▸ Running ln -sf a x\n\n  Would you like to run the following command?\n\n  Reason: Buat berkas\n\n  $ ln -sf a x\n\n\n› 1. Yes, proceed (y)\n  2. Yes, and don't ask again for commands that start with `ln -sf a x` (p)\n  3. No, and tell Codex what to do differently (esc)\n\n  Press enter to confirm or esc to cancel";
        let choice = choices(codex).unwrap();
        assert!(choice.title.starts_with("Would you like") && choice.title.ends_with("$ ln -sf a x"), "{}", choice.title);
        assert_eq!(choice.options.len(), 3);
        assert_eq!((choice.find("Ya"), choice.find("selalu"), choice.find("tidak")), (Some(Some(0)), Some(Some(1)), Some(Some(2))));
        // Gemini CLI: di dalam kotak.
        let gemini = "╭──────────────╮\n│ Allow execution of [Shell]?   │\n│                               │\n│ ● 1. Allow once               │\n│   2. Allow for this session   │\n│   3. No, suggest changes (esc) │\n╰──────────────╯";
        assert_eq!(choices(gemini).unwrap().options[0], "Allow once");
        // Gemini CLI: /model, dengan catatan berawalan ">" di bawahnya.
        let gemini = "╭──────────────╮\n│ Select Model │\n│ │\n│   1. Auto │\n│      Let Gemini CLI decide the best model │\n│ ● 2. Manual │\n│      Manually select a model │\n│ │\n│ Remember model for future sessions: false (Press Tab to toggle) │\n│ > To use a specific Gemini model on startup, use the --model flag. │\n│ │\n│ (Press Esc to close) │\n╰──────────────╯";
        let choice = choices(gemini).unwrap();
        assert_eq!((choice.title.as_str(), choice.options.join(","), choice.selected), ("Select Model", "Auto,Manual".to_string(), 1));
    }

    #[test]
    fn chat_boxes_and_answers_are_not_lists() {
        // Jawaban dengan daftar bernomor, lalu kotak ketik kosong.
        let answer = format!(
            "❯ 1. perbaiki toko\n  2. tambah pet\n\n● 1. Toko diperbaiki\n  2. Pet ditambah\n\n{RULE}\n❯ \n{RULE}\n  ⏸ manual mode on · ? for shortcuts"
        );
        assert_eq!(choices(&answer), None);
        // Pesan bernomor yang sedang diketik di kotak.
        assert_eq!(choices(&format!("{RULE}\n❯ 1. perbaiki toko\n  2. tambah pet\n{RULE}\n  ? for shortcuts")), None);
        assert_eq!(choices(&format!("{RULE}\n› Ask Codex to do anything\n{RULE}\n  ← for agents · ? for shortcuts")), None);
        assert_eq!(choices("PS C:\\game> dir\n\n 1. satu\n 2. dua\nPS C:\\game> "), None);
        assert_eq!(choices(""), None);
    }

    #[test]
    fn prompts_questions_and_output_are_told_apart() {
        for prompt in ["terminal > ", "PS C:\\game> ", "C:\\game>", "root@vm:/tmp# ", "nesia@pc ~ % ", ">>> "] {
            assert!(prompt_like(prompt), "{prompt:?}");
        }
        for other in ["", "Mengunduh 45% ", "Mengunduh 45%", "Nama: ", "Lanjut? [y/N] ", "halo"] {
            assert!(!prompt_like(other), "{other:?}");
        }
        assert!(asks_input("Ok to proceed? (y) ") || asks_input("Lanjut? [y/N] "));
        assert!(asks_input("Password: ") && !asks_input("Selesai."));
        let all = "terminal > echo satu\nsatu\nterminal > npm test\n\n> game@1.0 test\nlulus\n\nterminal >";
        assert_eq!(shell_output(all, "terminal > ", "npm test").unwrap(), "> game@1.0 test\nlulus");
        assert_eq!(shell_output(all, "terminal > ", "echo satu").unwrap(), "satu\nterminal > npm test\n\n> game@1.0 test\nlulus");
        assert_eq!(shell_output("terminal > cls\nterminal >", "terminal > ", "cls").unwrap(), "");
        assert_eq!(shell_output(all, "terminal > ", "tidak ada"), None);
    }

    #[test]
    fn animation_never_counts_as_an_answer() {
        // Layar OpenCode seperti di HP Nesia, dan baris bergerak Claude Code dan Codex.
        let before = "┃ Build · RobloxGG 9router\n▀▀▀▀▀▀▀▀▀▀▀▀\n⠋⠋⠋ esc interrupt\n31.6K (16%)   ctrl+p commands    …/place_9/terminal";
        let after = "> buat part merah\n● Part merah sudah dibuat di Workspace.\n  Ukurannya 4x1x2.\n┃ Build · RobloxGG 9router\n▀▀▀▀▀▀▀▀▀▀▀▀\n32.0K (16%)   ctrl+p commands    …/place_9/terminal";
        let lines = new_lines(&clean_lines(before), &clean_lines(after), "buat part merah");
        assert_eq!(lines.join("\n"), "● Part merah sudah dibuat di Workspace.\nUkurannya 4x1x2.");
        for noise in [
            "· Synthesizing… (0s · ↓ 2 tokens)",
            "✽ Noodling…",
            "  ⎿  Tip: Drag and drop images into your terminal",
            "✻ Churned for 0s · done 9:45 AM",
            "◐ medium · /effort",
            "  Worked for 6s • 10:09 AM",
            "• Working (12s • esc to interrupt)",
        ] {
            assert!(clean_lines(noise).is_empty(), "{noise}");
        }
        // Kalimat jawaban yang mirip tetap ada.
        for text in ["Tekan ctrl+c untuk berhenti.", "● Pedang aktif for 5 detik", "• harga dihitung ulang", "Lanjutkan… nanti"] {
            assert_eq!(clean_lines(text).len(), 1, "{text}");
        }
        assert!(same_prompt("\n\n<pasted_content id=\"f6\">\nbaris satu\nbaris dua\n</pasted_content id=\"f6\">\n", "baris satu\nbaris  dua"));
        assert!(!same_prompt("Generate a concise title.\n\nUser prompt:\nHalo", "Halo") && !same_prompt("", ""));
        assert_eq!(new_lines(&[], &["Nama: Nesia".into(), "halo Nesia".into()], "Nesia"), vec!["halo Nesia".to_string()]);
    }

    #[test]
    fn screens_fit_a_phone() {
        let screen = "                    \n  ┃\n  ┃  Baris satu\n  ┃\n\n\n     Selesai.\n\n  ╹▀▀▀▀▀▀▀▀▀▀▀▀\n   /home/x    tab agents\n\n";
        assert_eq!(screen_text(screen), "┃  Baris satu\n\n   Selesai.\n\n /home/x    tab agents");
    }
}
