//! Konteks chat AI, port dari bridge/context.mjs v1: ukuran konteks per model, perkiraan token riwayat, ringkasan
//! (compact), statistik, cabang, ekspor ke dokumen dan pencarian. Semua fungsi di sini murni supaya mudah dites dan
//! hasilnya sama persis dengan v1 (lihat tests/chatctx.rs).
use serde_json::{json, Map, Value};

/// Bagian jendela konteks tempat jawaban mulai dengan meringkas pesan lama.
pub const AUTO_COMPACT_AT: f64 = 0.8;
pub const WARN_AT: f64 = 0.6;
pub const IMAGE_TOKENS: u64 = 1600;
pub const PDF_TOKENS: u64 = 3000;
/// Prompt sistem dan daftar tool ikut dikirim tiap permintaan tetapi tidak ada di riwayat; sebelum jawaban pertama
/// ukurannya hanya ditebak.
pub const OVERHEAD_GUESS: i64 = 12000;
/// Batas freezeHistory v1: hasil tool lama baru dipendekkan kalau totalnya sebesar ini.
pub const COMPACT_AT: usize = 40000;
const LOCAL_DEFAULT: u64 = 32768;
const DEFAULT_WINDOW: u64 = 128000;

// ---------- Panjang teks seperti JavaScript (unit UTF-16) ----------

pub fn js_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// `s.slice(start, end)` JavaScript (indeks UTF-16; pasangan surrogate yang terbelah diganti seperti from_utf16_lossy).
pub fn js_slice(s: &str, start: usize, end: Option<usize>) -> String {
    let units: Vec<u16> = s.encode_utf16().collect();
    let end = end.unwrap_or(units.len()).min(units.len());
    if start >= end {
        return String::new();
    }
    String::from_utf16_lossy(&units[start..end])
}

fn content(m: &Value) -> String {
    match &m["content"] {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn is_word(c: Option<char>) -> bool {
    c.map(|c| c.is_ascii_alphanumeric() || c == '_').unwrap_or(false)
}

/// Kemunculan `needle` yang diikuti batas kata (`needle\b` di regex v1).
fn has_word_end(name: &str, needle: &str) -> bool {
    name.match_indices(needle).any(|(at, _)| !is_word(name[at + needle.len()..].chars().next()))
}

/// `(^|[/:-])o[134](-|$|\b)`: nama model OpenAI seri o.
fn openai_o_series(name: &str) -> bool {
    let bytes = name.as_bytes();
    (0..bytes.len()).any(|i| {
        bytes[i] == b'o'
            && (i == 0 || matches!(bytes[i - 1], b'/' | b':' | b'-'))
            && matches!(bytes.get(i + 1), Some(b'1' | b'3' | b'4'))
            && !is_word(name[i + 2..].chars().next())
    })
}

/// Ukuran jendela konteks (token) dari nama model. Gateway (9Router "cc/claude-…", OpenRouter "anthropic/…") memuat
/// nama keluarganya, jadi aturan yang sama berlaku. `estimated` = perkiraan, kecuali ukuran yang diketik pengguna.
pub fn context_window(provider: &str, model: &str, overrides: &Value) -> Value {
    let set = overrides[format!("{provider}|{model}")].as_f64().unwrap_or(0.0);
    if set.fract() == 0.0 && (1000.0..=9_007_199_254_740_991.0).contains(&set) {
        return json!({ "window": set as u64, "estimated": false });
    }
    let name = model.to_lowercase();
    let any = |words: &[&str]| words.iter().any(|w| name.contains(w));
    let window = if name.contains("[1m]") || name.contains("1m-context") || has_word_end(&name, "-1m") {
        1_000_000
    } else if any(&["claude"]) {
        200_000
    } else if any(&["gemini"]) {
        1_048_576
    } else if any(&["gpt-4.1"]) {
        1_047_576
    } else if any(&["gpt-5"]) {
        400_000
    } else if openai_o_series(&name) {
        200_000
    } else if any(&["gpt-4o", "gpt-4-turbo", "chatgpt-4o"]) {
        128_000
    } else if has_word_end(&name, "gpt-4") {
        8192
    } else if any(&["gpt-3.5"]) {
        16385
    } else if any(&["grok-4"]) {
        256_000
    } else if any(&["grok"]) {
        131_072
    } else if any(&["deepseek"]) {
        128_000
    } else if any(&["codestral"]) {
        256_000
    } else if any(&["llama", "qwen", "mistral", "mixtral", "ministral", "kimi", "glm", "gemma", "phi"]) {
        128_000
    } else if ["ollama", "lmstudio"].contains(&provider) {
        LOCAL_DEFAULT
    } else {
        DEFAULT_WINDOW
    };
    json!({ "window": window, "estimated": true })
}

/// Hitungan kasar: ~3,6 karakter per token untuk campuran kode/teks, ditambah biaya tetap per gambar atau PDF.
pub fn estimate_tokens(messages: &[Value]) -> u64 {
    let mut chars = 0usize;
    let mut extra = 0u64;
    for m in messages {
        chars += js_len(&content(m)) + 12;
        for call in m["toolCalls"].as_array().into_iter().flatten() {
            let args = if call["args"].is_null() { "{}".to_string() } else { call["args"].to_string() };
            chars += js_len(call["name"].as_str().unwrap_or("")) + js_len(&args);
        }
        let count = |key: &str| m[key].as_array().map_or(0, |a| a.len()) as u64;
        extra += count("images") * IMAGE_TOKENS + count("docs") * PDF_TOKENS;
    }
    (chars as f64 / 3.6).ceil() as u64 + extra
}

/// Konteks yang terpakai: ukuran prompt yang dilaporkan provider untuk permintaan terakhir, ditambah perkiraan untuk
/// pesan sesudahnya. Tanpa laporan (atau setelah riwayat diringkas/dipendekkan) seluruh riwayat diperkirakan.
pub fn context_status(chat: &Value, info: &Value) -> Value {
    let empty = vec![];
    let messages = chat["messages"].as_array().unwrap_or(&empty);
    let ctx = &chat["context"];
    let counted = (ctx["messages"].as_f64().unwrap_or(0.0).max(0.0) as usize).min(messages.len());
    let input = ctx["input"].as_f64().unwrap_or(0.0);
    let reported = input > 0.0 && !truthy(&ctx["stale"]);
    let overhead = ctx["overhead"].as_f64().unwrap_or(OVERHEAD_GUESS as f64);
    let used = if reported {
        input + estimate_tokens(&messages[counted..]) as f64
    } else if messages.is_empty() {
        0.0
    } else {
        estimate_tokens(messages) as f64 + overhead
    };
    let window = info["window"].as_f64().unwrap_or(0.0);
    let percent = if window > 0.0 { (used / window * 100.0).round().min(100.0) } else { 0.0 };
    let level = if percent >= AUTO_COMPACT_AT * 100.0 {
        "full"
    } else if percent >= WARN_AT * 100.0 {
        "high"
    } else {
        "ok"
    };
    json!({ "used": number(used), "window": number(window), "percent": number(percent),
        "estimated": truthy(&info["estimated"]) || !reported, "level": level })
}

/// Dipanggil setelah tiap permintaan model: `input` = token prompt + balasan yang dihitung provider.
pub fn measure_context(messages: &[Value], input: u64) -> Value {
    json!({ "input": input, "messages": messages.len(), "overhead": input.saturating_sub(estimate_tokens(messages)) })
}

/// Indeks pesan pertama yang dipertahankan kalau `keep_turns` giliran pengguna terakhir tetap utuh (0 = tidak ada yang
/// lebih tua). Potongan selalu di pesan pengguna, jadi tidak ada hasil tool yang kehilangan panggilannya.
pub fn turn_cut(messages: &[Value], keep_turns: usize) -> usize {
    let mut seen = 0;
    for index in (0..messages.len()).rev() {
        if messages[index]["role"] == "user" && !truthy(&messages[index]["compact"]) {
            seen += 1;
            if seen == keep_turns {
                return index;
            }
        }
    }
    0
}

/// Transkrip teks untuk peringkas. Hasil tool dipotong; riwayat yang sangat panjang menyimpan bagian terbarunya.
pub fn transcript(messages: &[Value], limit: usize) -> String {
    let mut lines: Vec<String> = Vec::new();
    for m in messages {
        match m["role"].as_str().unwrap_or("") {
            "user" => lines.push(format!("{}: {}", if truthy(&m["compact"]) { "Earlier summary" } else { "User" }, content(m))),
            "assistant" => {
                if truthy(&m["compact"]) {
                    continue;
                }
                let text = content(m);
                if !text.is_empty() {
                    lines.push(format!("Assistant: {text}"));
                }
                for call in m["toolCalls"].as_array().into_iter().flatten() {
                    let args = if call["args"].is_null() { "{}".to_string() } else { call["args"].to_string() };
                    lines.push(format!("Assistant called {}({})", call["name"].as_str().unwrap_or(""), js_slice(&args, 0, Some(600))));
                }
            }
            "tool" => lines.push(format!("Result of {}: {}", m["name"].as_str().unwrap_or(""), js_slice(&content(m), 0, Some(1500)))),
            _ => {}
        }
    }
    let out = lines.join("\n\n");
    let length = js_len(&out);
    if length > limit {
        return format!("(the oldest part of the conversation is left out)\n…{}", js_slice(&out, length - limit, None));
    }
    out
}

pub const COMPACT_SYSTEM: &str = "You write a hand-off summary of the earlier part of a conversation between a Roblox Studio user and an AI agent that works inside their place. The agent will continue the conversation from your summary alone, so keep every fact it needs and drop everything else. Write in the language the user writes in. Use these Markdown headings: Goals, Done so far, Decisions and preferences, Problems, Open items. Keep exact names: instance and script paths, model names, document names, settings, numbers and error messages. Say what was built or changed and where, what failed and why, and what is still to do. Leave out greetings, repeated attempts that led nowhere and long code (name the script instead). At most about 800 words. Reply with the summary only.";

pub fn compact_request(messages: &[Value], instructions: &str) -> Vec<Value> {
    let focus = instructions.trim();
    let focus = if focus.is_empty() { String::new() } else { format!("\nThe user asks you to keep in particular: {}", js_slice(focus, 0, Some(1000))) };
    vec![json!({ "role": "user", "content": format!(
        "Summarise this conversation for the agent that continues it.{focus}\n\n<conversation>\n{}\n</conversation>",
        transcript(messages, 300_000)
    ) })]
}

/// Ganti messages[0..cut) dengan ringkasan (pesan pengguna plus balasan pendek, supaya peran tetap bergantian).
/// Mengembalikan pesan yang diganti dan jumlah pesan asli di dalamnya.
pub fn apply_summary(messages: &mut Vec<Value>, cut: usize, summary: &str, at: &str) -> (Vec<Value>, usize) {
    let removed: Vec<Value> = messages.drain(0..cut.min(messages.len())).collect();
    let count = removed.iter().filter(|m| !truthy(&m["compact"])).count();
    let summary = summary.trim();
    let head = [
        json!({ "role": "user", "compact": { "count": count, "at": at },
            "content": format!("<summary_of_earlier_conversation>\n{summary}\n</summary_of_earlier_conversation>\nContinue from this summary. Older tool results are gone: read scripts or the place again when you need exact contents."),
            "display": format!("Summary of {count} earlier message{}\n\n{summary}", if count == 1 { "" } else { "s" }) }),
        json!({ "role": "assistant", "compact": { "count": count, "at": at }, "content": "Understood. I will continue from this summary.", "toolCalls": [] }),
    ];
    messages.splice(0..0, head);
    (removed, count)
}

/// Hasil tool panjang dari jawaban yang sedang berjalan (kecuali beberapa terbaru) dipendekkan saat konteks hampir penuh.
pub fn shorten_current(messages: &mut [Value], keep: usize) -> usize {
    let start = turn_cut(messages, 1);
    let tools: Vec<usize> = (start..messages.len()).filter(|&i| messages[i]["role"] == "tool").collect();
    let mut changed = 0;
    for &i in &tools[..tools.len().saturating_sub(keep)] {
        let text = content(&messages[i]);
        if truthy(&messages[i]["compacted"]) || js_len(&text) <= 1500 {
            continue;
        }
        messages[i]["content"] = json!(format!(
            "{}\n…(tool output shortened because the context was nearly full — call the tool again if you need it)",
            js_slice(&text, 0, Some(600))
        ));
        messages[i]["compacted"] = json!(true);
        changed += 1;
    }
    changed
}

/// freezeHistory v1: hasil tool panjang yang lebih tua dari `keep_turns` giliran terakhir dipendekkan bila totalnya
/// paling sedikit `threshold` karakter.
pub fn freeze_history(messages: &mut [Value], keep_turns: usize, threshold: usize) -> bool {
    let mut seen = 0;
    let mut cutoff = 0;
    for index in (0..messages.len()).rev() {
        if messages[index]["role"] == "user" {
            seen += 1;
            if seen == keep_turns {
                cutoff = index;
                break;
            }
        }
    }
    let old: Vec<usize> =
        (0..cutoff).filter(|&i| messages[i]["role"] == "tool" && !truthy(&messages[i]["compacted"]) && js_len(&content(&messages[i])) > 1500).collect();
    let total: usize = old.iter().map(|&i| js_len(&content(&messages[i]))).sum();
    if old.is_empty() || total < threshold {
        return false;
    }
    for i in old {
        let text = content(&messages[i]);
        messages[i]["content"] =
            json!(format!("{}\n…(older tool output shortened to save tokens — call the tool again if you need it)", js_slice(&text, 0, Some(600))));
        messages[i]["compacted"] = json!(true);
    }
    true
}

const USAGE_KEYS: [&str; 5] = ["input", "cached", "written", "output", "steps"];

/// Total token untuk Statistik. v1 menyimpan pemakaian sekali per jawaban; v2 per langkah. Keduanya dijumlah sama.
pub fn chat_stats(chat: &Value, archived: &[Value]) -> Value {
    let empty = vec![];
    let all: Vec<&Value> = archived.iter().chain(chat["messages"].as_array().unwrap_or(&empty)).collect();
    let mut usage = [0f64; 5];
    let (mut answers, mut tools, mut users) = (0, 0, 0);
    for m in &all {
        if truthy(&m["compact"]) {
            continue;
        }
        match m["role"].as_str().unwrap_or("") {
            "user" => users += 1,
            "tool" => tools += 1,
            "assistant" if truthy(&m["usage"]) => {
                answers += 1;
                for (slot, key) in usage.iter_mut().zip(USAGE_KEYS) {
                    *slot += js_number(&m["usage"][key]);
                }
            }
            _ => {}
        }
    }
    let compact_usage = if truthy(&chat["compactUsage"]) { chat["compactUsage"].clone() } else { Value::Null };
    if !compact_usage.is_null() {
        for (slot, key) in usage.iter_mut().zip(USAGE_KEYS) {
            *slot += js_number(&compact_usage[key]);
        }
    }
    let mut usage_map = Map::new();
    for (value, key) in usage.iter().zip(USAGE_KEYS) {
        usage_map.insert(key.into(), number(*value));
    }
    json!({ "messages": all.iter().filter(|m| !truthy(&m["compact"])).count(), "userMessages": users, "answers": answers, "toolCalls": tools,
        "usage": usage_map, "compactions": js_number(&chat["compactions"]) as u64, "compactUsage": compact_usage, "archived": archived.len() })
}

/// Cabang: semua pesan sampai akhir jawaban yang memuat pesan `index` (dipotong di pesan pengguna berikutnya).
pub fn branch_messages(messages: &[Value], index: i64) -> Option<Vec<Value>> {
    if index < 0 || index as usize >= messages.len() {
        return None;
    }
    let mut end = index as usize + 1;
    while end < messages.len() && messages[end]["role"] != "user" {
        end += 1;
    }
    Some(
        messages[..end]
            .iter()
            .map(|m| {
                let mut copy = m.clone();
                if let Some(object) = copy.as_object_mut() {
                    for key in ["undo", "undone", "run", "thinking", "undoSummary"] {
                        object.remove(key);
                    }
                }
                copy
            })
            .collect(),
    )
}

fn display(m: &Value) -> String {
    match &m["display"] {
        Value::String(s) => s.clone(),
        Value::Null => content(m),
        other => other.to_string(),
    }
}

/// Salinan Markdown chat untuk tab Dokumen. Hasil tool hanya ringkasan satu barisnya.
pub fn chat_markdown(chat: &Value, archived: &[Value], when: &str) -> String {
    let or = |v: &Value, fallback: &str| v.as_str().filter(|s| !s.is_empty()).unwrap_or(fallback).to_string();
    let mut parts = vec![
        format!("# {}", or(&chat["title"], "AI chat")),
        String::new(),
        format!("_Exported from the ProNesia AI tab on {} · {} / {}_", js_slice(when, 0, Some(10)), or(&chat["provider"], "?"), or(&chat["model"], "?")),
    ];
    let mut tools: Vec<String> = Vec::new();
    let flush = |parts: &mut Vec<String>, tools: &mut Vec<String>| {
        if !tools.is_empty() {
            parts.push(String::new());
            parts.append(tools);
        }
    };
    let empty = vec![];
    for m in archived.iter().chain(chat["messages"].as_array().unwrap_or(&empty)) {
        let role = m["role"].as_str().unwrap_or("");
        if role == "tool" {
            tools.push(format!("- `{}` {}", m["name"].as_str().unwrap_or(""), m["summary"].as_str().unwrap_or("")).trim_end().to_string());
            continue;
        }
        flush(&mut parts, &mut tools);
        if role == "user" {
            let compact = truthy(&m["compact"]);
            let text = if compact {
                let shown = display(m);
                if shown.is_empty() {
                    content(m)
                } else {
                    shown
                }
            } else {
                display(m)
            };
            parts.extend([String::new(), (if compact { "## Summary of earlier messages" } else { "## You" }).into(), String::new(), text.trim().to_string()]);
        } else if role == "assistant" && !truthy(&m["compact"]) && !content(m).trim().is_empty() {
            parts.extend([String::new(), "## AI".into(), String::new(), content(m).trim().to_string()]);
        }
    }
    flush(&mut parts, &mut tools);
    let mut out = parts.join("\n");
    while out.contains("\n\n\n") {
        out = out.replace("\n\n\n", "\n\n");
    }
    out + "\n"
}

fn doc_ext(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown") || lower.ends_with(".txt")
}

/// sanitizeDocName v1: nama berkas apa pun menjadi nama dokumen yang sah.
pub fn sanitize_doc_name(value: &str) -> String {
    let mut name = String::new();
    let mut bad = false;
    for c in value.chars() {
        if c.is_ascii_alphanumeric() || " _.-".contains(c) {
            name.push(c);
            bad = false;
        } else if !bad {
            name.push('-');
            bad = true;
        }
    }
    while name.contains("..") {
        name = name.replace("..", ".");
    }
    let name = name.trim_start_matches([' ', '.', '-']).trim();
    let name: String = name.chars().take(80).collect();
    if doc_ext(&name) {
        return name;
    }
    let base = if name.is_empty() { "document".to_string() } else { name };
    base.chars().take(77).collect::<String>() + ".md"
}

pub fn export_name(title: &str, wanted: &str) -> String {
    let wanted = wanted.trim();
    if !wanted.is_empty() {
        return sanitize_doc_name(wanted);
    }
    let title = if title.is_empty() { "AI chat" } else { title };
    sanitize_doc_name(&format!("Chat - {}", js_slice(title, 0, Some(60))))
}

fn collapse_spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Cari di judul dan teks pesan (tanpa beda huruf besar/kecil); mengembalikan cuplikan pendek di sekitar temuan pertama.
pub fn search_chat(chat: &Value, query: &str) -> Option<Value> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    let title = chat["title"].as_str().unwrap_or("");
    let mut hits = 0;
    let mut snippet = String::new();
    if title.to_lowercase().contains(&q) {
        hits += 1;
        snippet = title.to_string();
    }
    let empty = vec![];
    for m in chat["messages"].as_array().unwrap_or(&empty) {
        if m["role"] == "tool" || truthy(&m["compact"]) {
            continue;
        }
        let body = if m["role"] == "user" { display(m) } else { content(m) };
        let lower = body.to_lowercase();
        let Some(byte) = lower.find(&q) else { continue };
        let at = js_len(&lower[..byte]);
        hits += 1;
        if snippet.is_empty() || snippet == title {
            let prefix = if at > 40 { "…" } else { "" };
            snippet = format!("{prefix}{}", collapse_spaces(&js_slice(&body, at.saturating_sub(40), Some(at + js_len(&q) + 60))));
        }
    }
    (hits > 0).then(|| json!({ "hits": hits, "snippet": snippet }))
}

// ---------- bantuan ----------

/// Nilai "truthy" JavaScript untuk JSON.
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0 && !f.is_nan()).unwrap_or(true),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// `Number(v) || 0` JavaScript.
fn js_number(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.trim().parse().unwrap_or(0.0),
        Value::Bool(true) => 1.0,
        _ => 0.0,
    }
}

/// Angka bulat ditulis sebagai bilangan bulat, seperti JSON dari JavaScript.
pub fn number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() < 9e15 {
        json!(value as i64)
    } else {
        json!(value)
    }
}
