//! Jawaban AI (Markdown) menjadi teks Telegram: tebal, miring, kode, kutipan dan daftar tampil seperti di chat,
//! bukan sebagai tanda bintang dan pagar. Hasilnya HTML Telegram (parse_mode HTML) yang sudah dipotong per pesan:
//! tiap potongan punya tag yang lengkap, dan blok kode yang panjang disambung di potongan berikutnya.
//! Tabel tidak ada di Telegram, jadi ditampilkan sebagai teks lebar tetap.

/// Batas aman satu pesan (Telegram menolak di atas 4096 karakter).
pub const PART_LIMIT: usize = 3800;

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

enum Block {
    /// Baris biasa (HTML jadi).
    Line(String),
    /// Blok kode: bahasa dan isinya (teks asli).
    Code(String, Vec<String>),
    /// Baris-baris kutipan (HTML jadi).
    Quote(Vec<String>),
}

fn count(text: &str) -> usize {
    text.chars().count()
}

/// Gaya di dalam satu baris: `kode`, **tebal**, *miring*, ~~coret~~ dan [teks](https://…).
/// Tanda yang tidak berpasangan dibiarkan apa adanya, dan garis bawah di tengah kata (nama_variabel) bukan gaya.
pub fn inline(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let find = |from: usize, mark: &[char]| -> Option<usize> { (from..chars.len().saturating_sub(mark.len() - 1)).find(|&k| chars[k..].starts_with(mark)) };
    let word = |k: Option<usize>| k.and_then(|k| chars.get(k)).is_some_and(|c| c.is_alphanumeric());
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && chars.get(i + 1).is_some_and(|n| "\\`*_~[]()#>-.!|".contains(*n)) {
            out.push_str(&escape(&chars[i + 1].to_string()));
            i += 2;
            continue;
        }
        if c == '`' {
            let ticks = chars[i..].iter().take_while(|c| **c == '`').count();
            let mark = vec!['`'; ticks];
            if let Some(end) = find(i + ticks, &mark) {
                let code: String = chars[i + ticks..end].iter().collect();
                if !code.trim().is_empty() {
                    out.push_str(&format!("<code>{}</code>", escape(code.trim())));
                    i = end + ticks;
                    continue;
                }
            }
        }
        if c == '[' {
            if let Some(close) = find(i + 1, &[']', '(']) {
                if let Some(end) = find(close + 2, &[')']) {
                    let label: String = chars[i + 1..close].iter().collect();
                    let url: String = chars[close + 2..end].iter().collect();
                    let url = url.split_whitespace().next().unwrap_or("").to_string();
                    if !label.trim().is_empty() && !label.contains('\n') {
                        // Hanya alamat web yang jadi tautan; jalur berkas (src/a.lua) tampil sebagai teks.
                        if url.starts_with("https://") || url.starts_with("http://") {
                            out.push_str(&format!("<a href=\"{}\">{}</a>", escape(&url).replace('"', "&quot;"), inline(&label)));
                        } else {
                            out.push_str(&inline(&label));
                        }
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        let styles: [(&[char], &str); 5] = [(&['*', '*'], "b"), (&['_', '_'], "b"), (&['~', '~'], "s"), (&['*'], "i"), (&['_'], "i")];
        let mut matched = false;
        for (mark, tag) in styles {
            if !chars[i..].starts_with(mark) {
                continue;
            }
            let start = i + mark.len();
            // Pembuka menempel ke kata, penutup juga. Tanda tunggal di tengah kata bukan gaya (2*3*4, nama_variabel).
            if chars.get(start).is_none_or(|c| c.is_whitespace()) || ((c == '_' || mark.len() == 1) && word(i.checked_sub(1))) {
                break;
            }
            let mut from = start;
            while let Some(end) = find(from, mark) {
                let good = end > start && !chars[end - 1].is_whitespace() && !(c == '_' && word(Some(end + mark.len())));
                // `*` tunggal tidak menutup di dalam `**`.
                let double = mark.len() == 1 && (chars.get(end + 1) == Some(&mark[0]) || chars.get(end.wrapping_sub(1)) == Some(&mark[0]));
                if good && !double {
                    let inner: String = chars[start..end].iter().collect();
                    out.push_str(&format!("<{tag}>{}</{tag}>", inline(&inner)));
                    i = end + mark.len();
                    matched = true;
                    break;
                }
                from = end + if double { 2 } else { 1 };
            }
            break;
        }
        if matched {
            continue;
        }
        out.push_str(&escape(&c.to_string()));
        i += 1;
    }
    out
}

fn table_cells(line: &str) -> Vec<String> {
    line.trim().trim_matches('|').split('|').map(|c| c.trim().replace("**", "").replace('`', "")).collect()
}

fn is_table_rule(line: &str) -> bool {
    let line = line.trim();
    line.contains('-') && line.contains('|') && line.chars().all(|c| "|-: ".contains(c))
}

fn table(rows: &[Vec<String>]) -> Vec<String> {
    let columns = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    let width = |c: usize| rows.iter().filter_map(|r| r.get(c)).map(|v| count(v)).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns).map(width).collect();
    rows.iter()
        .map(|row| {
            let cells: Vec<String> = (0..columns)
                .map(|c| row.get(c).map(String::as_str).unwrap_or(""))
                .zip(&widths)
                .map(|(v, w)| format!("{v}{}", " ".repeat(w - count(v))))
                .collect();
            cells.join("  ").trim_end().to_string()
        })
        .collect()
}

fn blocks(text: &str) -> Vec<Block> {
    let lines: Vec<&str> = text.trim().lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim_end();
        let bare = line.trim_start();
        let fence = if bare.starts_with("```") {
            "```"
        } else if bare.starts_with("~~~") {
            "~~~"
        } else {
            ""
        };
        if !fence.is_empty() {
            let language: String = bare[3..].trim().chars().take_while(|c| c.is_ascii_alphanumeric() || "+#-_".contains(*c)).collect();
            let mut code = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim_start().starts_with(fence) {
                code.push(lines[i].trim_end().to_string());
                i += 1;
            }
            i += 1;
            out.push(Block::Code(language, code));
            continue;
        }
        if line.contains('|') && lines.get(i + 1).is_some_and(|l| is_table_rule(l)) {
            let mut rows = vec![table_cells(line)];
            i += 2;
            while i < lines.len() && lines[i].contains('|') {
                rows.push(table_cells(lines[i]));
                i += 1;
            }
            out.push(Block::Code(String::new(), table(&rows)));
            continue;
        }
        if bare.starts_with('>') {
            let mut quote = Vec::new();
            while i < lines.len() && lines[i].trim_start().starts_with('>') {
                quote.push(inline(lines[i].trim_start().trim_start_matches('>').trim()));
                i += 1;
            }
            out.push(Block::Quote(quote));
            continue;
        }
        i += 1;
        let hashes = bare.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes) && bare.chars().nth(hashes) == Some(' ') {
            let title = bare[hashes..].trim().trim_end_matches('#').trim().replace("**", "");
            out.push(Block::Line(format!("<b>{}</b>", inline(&title))));
            continue;
        }
        if bare.len() >= 3 && ["-", "*", "_"].iter().any(|m| bare.replace(' ', "").chars().all(|c| m.starts_with(c))) {
            out.push(Block::Line(String::new()));
            continue;
        }
        let indent = " ".repeat((line.len() - bare.len()).min(8));
        let item = ["- [ ] ", "- [x] ", "- [X] ", "- ", "* ", "+ "].iter().find(|m| bare.starts_with(**m));
        out.push(Block::Line(match item {
            Some(mark) if mark.contains("[ ]") => format!("{indent}☐ {}", inline(&bare[mark.len()..])),
            Some(mark) if mark.len() > 2 => format!("{indent}☑ {}", inline(&bare[mark.len()..])),
            Some(mark) => format!("{indent}• {}", inline(bare[mark.len()..].trim_start())),
            None => format!("{indent}{}", inline(bare)),
        }));
    }
    out
}

fn pre(language: &str, lines: &[String]) -> String {
    let body = escape(&lines.join("\n"));
    if language.is_empty() {
        format!("<pre>{body}</pre>")
    } else {
        format!("<pre><code class=\"language-{language}\">{body}</code></pre>")
    }
}

/// Potong teks polos per baris atau spasi supaya tiap potongan paling panjang `limit`.
pub fn split_plain(text: &str, limit: usize) -> Vec<String> {
    let mut parts = Vec::new();
    let mut rest: Vec<char> = text.trim().chars().collect();
    while rest.len() > limit {
        let cut = (limit / 2..limit).rev().find(|&k| rest[k] == '\n').or_else(|| (limit / 2..limit).rev().find(|&k| rest[k] == ' ')).unwrap_or(limit);
        parts.push(rest[..cut].iter().collect::<String>().trim_end().to_string());
        rest.drain(..cut);
        while rest.first().is_some_and(|c| c.is_whitespace()) {
            rest.remove(0);
        }
    }
    if !rest.is_empty() {
        parts.push(rest.into_iter().collect());
    }
    parts
}

/// Markdown menjadi beberapa pesan HTML Telegram, masing-masing paling panjang `limit` karakter.
pub fn to_html(text: &str, limit: usize) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut now = String::new();
    let push = |piece: String, parts: &mut Vec<String>, now: &mut String| {
        if !now.is_empty() && count(now) + 1 + count(&piece) > limit {
            parts.push(std::mem::take(now).trim().to_string());
        }
        if !now.is_empty() {
            now.push('\n');
        }
        now.push_str(&piece);
    };
    for block in blocks(text) {
        match block {
            Block::Line(html) if count(&html) <= limit => push(html, &mut parts, &mut now),
            // Satu baris lebih panjang dari satu pesan: gayanya dilepas supaya tidak ada tag yang terpotong.
            Block::Line(html) => {
                for piece in split_plain(&strip_tags(&html), limit / 2) {
                    push(escape(&piece), &mut parts, &mut now);
                }
            }
            Block::Quote(lines) => {
                let html = format!("<blockquote>{}</blockquote>", lines.join("\n"));
                if count(&html) <= limit {
                    push(html, &mut parts, &mut now);
                } else {
                    for line in lines {
                        for piece in split_plain(&strip_tags(&line), limit / 2) {
                            push(escape(&piece), &mut parts, &mut now);
                        }
                    }
                }
            }
            Block::Code(language, lines) => {
                let mut chunk: Vec<String> = Vec::new();
                let mut size = 0;
                let lines: Vec<String> = lines.into_iter().flat_map(|l| if count(&l) > limit / 2 { split_plain(&l, limit / 2) } else { vec![l] }).collect();
                for line in lines {
                    let length = count(&escape(&line)) + 1;
                    if size + length > limit - 80 && !chunk.is_empty() {
                        push(pre(&language, &chunk), &mut parts, &mut now);
                        chunk.clear();
                        size = 0;
                    }
                    size += length;
                    chunk.push(line);
                }
                if !chunk.is_empty() {
                    push(pre(&language, &chunk), &mut parts, &mut now);
                }
            }
        }
    }
    if !now.trim().is_empty() {
        parts.push(now.trim().to_string());
    }
    parts.into_iter().map(|p| squeeze(&p)).filter(|p| !p.is_empty()).collect()
}

/// Paling banyak satu baris kosong berurutan (di luar blok kode).
fn squeeze(html: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in html.split('\n') {
        if line.trim().is_empty() && !inside && out.last().is_none_or(|l| l.trim().is_empty()) {
            continue;
        }
        if line.contains("<pre>") {
            inside = true;
        }
        if line.contains("</pre>") {
            inside = false;
        }
        out.push(line);
    }
    out.join("\n").trim().to_string()
}

/// Teks tanpa tag (untuk kirim ulang sebagai teks polos kalau Telegram menolak HTML-nya).
pub fn strip_tags(html: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in html.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_look_like_chat() {
        let text = "## Hasil\n\nScript **Toko** sudah *diperbaiki*:\n\n- harga `a<b` dihitung ulang\n* lihat [panduan](https://x.id/a?b=1&c=2)\n- [x] tombol_beli_besar aktif\n\n> catatan\n> penting\n\n```lua\nif a < b then\n  print(\"halo\")\nend\n```\n\n---\nSelesai 2*3*4";
        let html = to_html(text, PART_LIMIT);
        assert_eq!(html.len(), 1);
        assert_eq!(
            html[0],
            "<b>Hasil</b>\n\nScript <b>Toko</b> sudah <i>diperbaiki</i>:\n\n• harga <code>a&lt;b</code> dihitung ulang\n• lihat <a href=\"https://x.id/a?b=1&amp;c=2\">panduan</a>\n☑ tombol_beli_besar aktif\n\n<blockquote>catatan\npenting</blockquote>\n\n<pre><code class=\"language-lua\">if a &lt; b then\n  print(\"halo\")\nend</code></pre>\n\nSelesai 2*3*4"
        );
        assert_eq!(strip_tags(&html[0]).lines().next(), Some("Hasil"));
        // Tanda yang tidak berpasangan dan nama berkas tetap apa adanya.
        assert_eq!(inline("a * b dan snake_case_name, 5 > 3 & __init__"), "a * b dan snake_case_name, 5 &gt; 3 &amp; <b>init</b>");
        assert_eq!(inline("lihat [Toko.lua](src/Toko.lua:12)"), "lihat Toko.lua");
        assert_eq!(inline("**belum ditutup"), "**belum ditutup");
        assert_eq!(inline("\\*bukan miring\\*"), "*bukan miring*");
    }

    #[test]
    fn tables_become_fixed_width_text() {
        let html = to_html("| Nama | Harga |\n|---|---:|\n| Pedang | 10 |\n| Perisai besar | 250 |", PART_LIMIT);
        assert_eq!(html, vec!["<pre>Nama           Harga\nPedang         10\nPerisai besar  250</pre>".to_string()]);
    }

    #[test]
    fn long_answers_are_cut_with_complete_tags() {
        let code: String = (0..400).map(|i| format!("local nilai_{i} = {i} < 5\n")).collect();
        let text = format!("Awal\n\n```lua\n{code}```\n\n{}", "kata ".repeat(2000));
        let parts = to_html(&text, PART_LIMIT);
        assert!(parts.len() > 3);
        for part in &parts {
            assert!(count(part) <= 4096, "{}", count(part));
            assert_eq!(part.matches("<pre>").count(), part.matches("</pre>").count());
            assert_eq!(part.matches("<code").count(), part.matches("</code>").count());
        }
        let all = parts.iter().map(|p| strip_tags(p)).collect::<Vec<_>>().join("\n");
        assert!(all.contains("local nilai_0 = 0 < 5") && all.contains("local nilai_399 = 399 < 5"), "tidak ada baris yang hilang");
        assert_eq!(split_plain(&"x".repeat(9000), 4000).len(), 3);
        assert!(to_html("   ", PART_LIMIT).is_empty());
    }
}
