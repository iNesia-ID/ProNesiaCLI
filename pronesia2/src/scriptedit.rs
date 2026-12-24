//! edit_script: ubah sebagian script dengan mengganti teks persis, tanpa mengirim seluruh script. Isi script dibaca
//! dari Studio, suntingan diterapkan di sini, lalu hasilnya lewat alur usulan yang sama dengan propose_change
//! (expectedSource diisi otomatis, jadi deteksi bentrok tetap berlaku).
use crate::util::*;
use serde_json::Value;

/// Batas satu script yang boleh diusulkan (sama dengan update_script di changes.rs).
pub const SOURCE_MAX: usize = 100_000;
pub const EDITS_MAX: usize = 50;

/// Satu baris ringkasan per suntingan, untuk model dan tab Perubahan.
#[derive(Debug, PartialEq)]
pub struct Applied {
    pub source: String,
    pub summary: Vec<String>,
}

fn text_of<'a>(edit: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| edit[*k].as_str())
}

/// Nomor baris (mulai 1) dari posisi byte.
fn line_at(text: &str, byte: usize) -> usize {
    text[..byte].matches('\n').count() + 1
}

fn positions(haystack: &str, needle: &str) -> Vec<usize> {
    haystack.match_indices(needle).map(|(i, _)| i).collect()
}

/// Baris-baris oldText tanpa spasi di awal/akhir dicari baris demi baris, supaya pesan galat bisa menunjuk tempat
/// yang hampir sama (biasanya beda indentasi atau spasi di ujung baris).
fn loose_match(source: &str, old: &str) -> Option<usize> {
    let wanted: Vec<&str> = old.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if wanted.is_empty() {
        return None;
    }
    let lines: Vec<&str> = source.lines().collect();
    'outer: for start in 0..lines.len() {
        let mut index = start;
        for want in &wanted {
            while index < lines.len() && lines[index].trim().is_empty() {
                index += 1;
            }
            if index >= lines.len() || lines[index].trim() != *want {
                continue 'outer;
            }
            index += 1;
        }
        return Some(start + 1);
    }
    None
}

/// Terapkan suntingan berurutan. Setiap oldText harus cocok tepat satu tempat (kecuali replaceAll).
pub fn apply_edits(source: &str, edits: &Value) -> R<Applied> {
    let list = edits.as_array().ok_or_else(|| ApiError::bad("edits must be a list of {oldText, newText}"))?;
    check(!list.is_empty(), "edits is empty: give at least one {oldText, newText}")?;
    check(list.len() <= EDITS_MAX, &format!("Too many edits (max {EDITS_MAX}); rewrite the script with propose_change instead"))?;
    let crlf = source.contains("\r\n");
    let mut text = source.to_string();
    let mut summary = Vec::new();
    for (index, edit) in list.iter().enumerate() {
        let number = index + 1;
        let raw_old = text_of(edit, &["oldText", "old_string", "old", "find"]).ok_or_else(|| ApiError::bad(format!("Edit {number}: oldText is missing")))?;
        let raw_new = text_of(edit, &["newText", "new_string", "new", "replace"])
            .ok_or_else(|| ApiError::bad(format!("Edit {number}: newText is missing (use \"\" to delete)")))?;
        let replace_all = edit["replaceAll"].as_bool().or(edit["replace_all"].as_bool()).unwrap_or(false);
        check(!raw_old.is_empty(), &format!("Edit {number}: oldText is empty; copy the exact lines to replace from read_script"))?;
        check(raw_old != raw_new, &format!("Edit {number}: oldText and newText are the same"))?;
        // Script Studio bisa memakai CRLF; model hampir selalu menulis LF. Teks apa adanya dicari dulu (script dengan
        // akhir baris campuran), versi CRLF hanya kalau yang apa adanya tidak ketemu.
        let mut old = raw_old.to_string();
        let mut new = raw_new.to_string();
        let mut found = positions(&text, &old);
        if found.is_empty() && crlf && raw_old.contains('\n') && !raw_old.contains('\r') {
            let crlf_old = raw_old.replace('\n', "\r\n");
            let crlf_found = positions(&text, &crlf_old);
            if !crlf_found.is_empty() {
                old = crlf_old;
                new = raw_new.replace('\n', "\r\n");
                found = crlf_found;
            }
        }
        if found.is_empty() {
            let hint = match loose_match(&text, &old) {
                Some(line) => format!(" Similar text starts at line {line} but the spaces, tabs or line breaks differ: copy it exactly from read_script."),
                None => " Re-read the script with read_script and copy the text exactly, including indentation.".to_string(),
            };
            return Err(ApiError::bad(format!("Edit {number}: oldText was not found in the current script.{hint} No edit was applied.")));
        }
        if found.len() > 1 && !replace_all {
            let lines: Vec<String> = found.iter().take(8).map(|&p| line_at(&text, p).to_string()).collect();
            return Err(ApiError::bad(format!(
                "Edit {number}: oldText matches {} places (lines {}). Include more surrounding lines so it matches one place, or set replaceAll true. No edit was applied.",
                found.len(),
                lines.join(", ")
            )));
        }
        let line = line_at(&text, found[0]);
        let removed = old.matches('\n').count() + 1;
        let added = if new.is_empty() { 0 } else { new.matches('\n').count() + 1 };
        text = if replace_all { text.replace(&old, &new) } else { text.replacen(&old, &new, 1) };
        let places = if found.len() > 1 { format!(" ({} places)", found.len()) } else { String::new() };
        summary.push(format!("edit {number}: line {line}, {removed} line(s) replaced by {added}{places}"));
    }
    check(text.chars().count() <= SOURCE_MAX, &format!("The edited script is larger than {SOURCE_MAX} characters"))?;
    Ok(Applied { source: text, summary })
}

/// Gabungkan potongan hasil read_script (masing-masing maksimal 200 baris) menjadi isi script utuh.
/// `read(start)` mengembalikan satu potongan: {source, startLine, endLine, totalLines}.
pub async fn read_full<F, Fut>(mut read: F) -> R<String>
where
    F: FnMut(usize) -> Fut,
    Fut: std::future::Future<Output = R<Value>>,
{
    let mut parts: Vec<String> = Vec::new();
    let mut start = 1usize;
    let mut size = 0usize;
    for _ in 0..2000 {
        let chunk = read(start).await?;
        let total = chunk["totalLines"].as_u64().ok_or_else(|| ApiError::bad("read_script returned no totalLines"))? as usize;
        let end = chunk["endLine"].as_u64().unwrap_or(0) as usize;
        check(end >= start || total == 0, "A line of this script is too long to read; edit it with propose_change after read_script")?;
        let source = chunk["source"].as_str().unwrap_or("").to_string();
        size += source.len() + 1;
        check(size <= SOURCE_MAX * 4 + 1, "This script is too large to edit with edit_script")?;
        parts.push(source);
        if end >= total {
            return Ok(parts.join("\n"));
        }
        start = end + 1;
    }
    Err(ApiError::bad("This script is too long to read in full"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SRC: &str = "local Players = game:GetService(\"Players\")\n\nlocal function onJoin(player)\n\tprint(\"hi\", player.Name)\nend\n\nPlayers.PlayerAdded:Connect(onJoin)\n";

    #[test]
    fn replaces_one_exact_place() {
        let out = apply_edits(
            SRC,
            &json!([{ "oldText": "\tprint(\"hi\", player.Name)", "newText": "\tprint(\"welcome\", player.Name)\n\tplayer:SetAttribute(\"Joined\", true)" }]),
        )
        .unwrap();
        assert!(out.source.contains("welcome"));
        assert!(out.source.contains("SetAttribute"));
        assert_eq!(out.summary, vec!["edit 1: line 4, 1 line(s) replaced by 2"]);
        assert!(out.source.ends_with("Connect(onJoin)\n"), "the rest stays byte for byte");
    }

    #[test]
    fn edits_apply_in_order_and_accept_other_key_names() {
        let out = apply_edits(
            SRC,
            &json!([
                { "old_string": "onJoin(player)", "new_string": "onJoin(player: Player)" },
                { "old": "Connect(onJoin)", "new": "Connect(function(p) onJoin(p) end)" },
            ]),
        )
        .unwrap();
        assert!(out.source.contains("onJoin(player: Player)"));
        assert!(out.source.contains("function(p) onJoin(p) end"));
    }

    #[test]
    fn missing_text_is_explained_with_the_nearby_line() {
        let error = apply_edits(SRC, &json!([{ "oldText": "    print(\"hi\", player.Name)", "newText": "x" }])).unwrap_err();
        assert!(error.message.contains("not found"), "{}", error.message);
        assert!(error.message.contains("line 4"), "points at the line with other indentation: {}", error.message);
    }

    #[test]
    fn ambiguous_text_lists_lines_unless_replace_all() {
        let src = "local a = 1\nprint(a)\nlocal b = 2\nprint(a)\n";
        let error = apply_edits(src, &json!([{ "oldText": "print(a)", "newText": "print(b)" }])).unwrap_err();
        assert!(error.message.contains("2 places (lines 2, 4)"), "{}", error.message);
        let out = apply_edits(src, &json!([{ "oldText": "print(a)", "newText": "print(b)", "replaceAll": true }])).unwrap();
        assert_eq!(out.source, "local a = 1\nprint(b)\nlocal b = 2\nprint(b)\n");
    }

    #[test]
    fn a_failing_edit_applies_nothing() {
        let result = apply_edits(SRC, &json!([{ "oldText": "Players", "newText": "P", "replaceAll": true }, { "oldText": "nope", "newText": "x" }]));
        assert!(result.is_err(), "the caller keeps the original source");
    }

    #[test]
    fn crlf_scripts_take_lf_edits() {
        let src = "local a = 1\r\nlocal b = 2\r\nreturn a + b\r\n";
        let out = apply_edits(src, &json!([{ "oldText": "local a = 1\nlocal b = 2", "newText": "local a = 10\nlocal b = 20" }])).unwrap();
        assert_eq!(out.source, "local a = 10\r\nlocal b = 20\r\nreturn a + b\r\n");
    }

    #[test]
    fn mixed_line_endings_match_as_written() {
        let out = apply_edits("x\r\ny\nz\n", &json!([{ "oldText": "y\nz", "newText": "Y\nZ" }])).unwrap();
        assert_eq!(out.source, "x\r\nY\nZ\n");
    }

    #[test]
    fn bad_input_is_refused() {
        assert!(apply_edits(SRC, &json!([])).is_err());
        assert!(apply_edits(SRC, &json!({ "oldText": "a" })).is_err());
        assert!(apply_edits(SRC, &json!([{ "oldText": "", "newText": "x" }])).is_err());
        assert!(apply_edits(SRC, &json!([{ "oldText": "end", "newText": "end" }])).is_err());
        assert!(apply_edits(SRC, &json!([{ "oldText": "onJoin" }])).is_err(), "newText missing");
        let deleted = apply_edits(SRC, &json!([{ "oldText": "\n\nPlayers.PlayerAdded:Connect(onJoin)", "newText": "" }])).unwrap();
        assert!(!deleted.source.contains("PlayerAdded"));
        assert_eq!(deleted.summary[0], "edit 1: line 5, 3 line(s) replaced by 0");
    }

    /// Meniru read_script plugin (StudioTools v1): string.split(source, "\n"), potongan 200 baris.
    fn fake_read(source: &str, start: usize) -> Value {
        let lines: Vec<&str> = source.split('\n').collect();
        let first = start.max(1);
        let last = (first + 199).min(lines.len());
        let picked = if first <= last { lines[first - 1..last].join("\n") } else { String::new() };
        json!({ "source": picked, "startLine": first, "endLine": last, "totalLines": lines.len() })
    }

    #[tokio::test]
    async fn full_read_rebuilds_the_exact_source() {
        let long: String = (1..=455).map(|i| format!("print({i})\n")).collect();
        for source in ["", "x", "a\n", SRC, long.as_str(), "a\r\nb\r\n"] {
            let mut calls = 0;
            let text = read_full(|start| {
                calls += 1;
                let chunk = fake_read(source, start);
                async move { Ok(chunk) }
            })
            .await
            .unwrap();
            assert_eq!(text, source);
            if source == long {
                assert_eq!(calls, 3, "456 lines = 3 reads of 200");
            }
        }
    }
}
