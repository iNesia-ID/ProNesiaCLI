//! Lampiran pengguna di tab AI: gambar (png/jpg/webp/gif), PDF dan berkas teks/kode, port dari attachments.mjs v1.
//! Berkas disimpan sama dengan v1 (`<place>/attachments/<id>.json|.txt|.pdf`, gambar di `screens/<id>.<ext>`), jadi chat
//! dengan lampiran bisa dibuka di kedua versi. Teks dimasukkan ke pesan (dibatasi), gambar dan PDF dikirim ke model.
use crate::store::Store;
use crate::util::*;
use base64::Engine;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const CHUNK: usize = 400_000;
const MAX_IMAGE: usize = 5 * 1024 * 1024;
const MAX_PDF: usize = 20 * 1024 * 1024;
const MAX_TEXT: usize = 4 * 1024 * 1024;
pub const INLINE_PER_FILE: usize = 20_000;
pub const INLINE_TOTAL: usize = 60_000;
pub const MAX_ATTACHMENTS: usize = 10;
/// Provider yang membaca PDF (sama dengan v1).
pub const PDF_PROVIDERS: [&str; 3] = ["anthropic", "openai", "openrouter"];

struct Upload {
    project: String,
    parts: Vec<Option<String>>,
    size: usize,
    at: Instant,
}

static UPLOADS: Mutex<Option<HashMap<String, Upload>>> = Mutex::new(None);

fn image_type(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0x89, 0x50, 0x4e, 0x47]) {
        Some("image/png")
    } else if b.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some("image/webp")
    } else if b.starts_with(b"GIF8") {
        Some("image/gif")
    } else {
        None
    }
}

/// Nama berkas yang aman ditampilkan (sama dengan cleanName v1).
pub fn clean_name(value: &str) -> String {
    let base = value.rsplit(['/', '\\']).next().unwrap_or("");
    let replaced: String = {
        let mut out = String::new();
        let mut bad = false;
        for c in base.chars() {
            if c.is_ascii_alphanumeric() || c == '_' || " .()-+@#&,'".contains(c) {
                out.push(c);
                bad = false;
            } else if !bad {
                out.push('_');
                bad = true;
            }
        }
        out
    };
    let name: String = replaced.trim_start_matches([' ', '.']).trim().chars().take(120).collect();
    if name.is_empty() {
        "file".into()
    } else {
        name
    }
}

pub fn size_label(bytes: usize) -> String {
    if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else {
        format!("{} KB", ((bytes as f64 / 1024.0).round() as u64).max(1))
    }
}

fn dir(store: &Store, project: &str) -> R<std::path::PathBuf> {
    let dir = store.project_dir(project)?.join("attachments");
    std::fs::create_dir_all(&dir).map_err(|e| ApiError::bad(format!("Cannot save the attachment: {e}")))?;
    Ok(dir)
}

/// Satu potongan unggahan (base64, maks. 400 KB per potongan) dari jendela.
pub fn chunk(project: &str, body: &Value) -> R<Value> {
    let upload = body["upload"].as_str().unwrap_or("");
    check((8..=64).contains(&upload.len()) && upload.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'), "Invalid upload id")?;
    let index = body["index"].as_u64().filter(|i| *i < 200).ok_or_else(|| ApiError::bad("Invalid chunk index"))? as usize;
    let data = body["data"].as_str().unwrap_or("");
    check(data.len() <= CHUNK + 1000, "Upload chunk too large")?;
    check(data.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'+' || c == b'/' || c == b'='), "Upload data must be base64")?;
    let mut guard = UPLOADS.lock().unwrap();
    let uploads = guard.get_or_insert_with(HashMap::new);
    uploads.retain(|_, old| old.at.elapsed() < Duration::from_secs(600));
    let row = uploads.entry(upload.to_string()).or_insert_with(|| Upload { project: project.to_string(), parts: Vec::new(), size: 0, at: Instant::now() });
    check(row.project == project, "Upload belongs to another project")?;
    if row.parts.len() <= index {
        row.parts.resize(index + 1, None);
    }
    // Potongan yang dikirim ulang menggantikan salinan lamanya, tidak dihitung dua kali.
    row.size = row.size - row.parts[index].as_ref().map(|p| p.len()).unwrap_or(0) + data.len();
    row.parts[index] = Some(data.to_string());
    if row.size > MAX_PDF.div_ceil(3) * 4 + 8 {
        uploads.remove(upload);
        return Err(ApiError::bad("File too large (max 20 MB)"));
    }
    Ok(json!({ "received": index }))
}

/// Gabungkan potongan menjadi satu lampiran.
pub fn commit(store: &Store, project: &str, body: &Value) -> R<Value> {
    let bytes = assemble(project, body)?;
    let meta = add(store, project, &clean_name(body["name"].as_str().unwrap_or("file")), &bytes)?;
    Ok(json!({ "id": meta["id"], "name": meta["name"], "kind": meta["kind"], "sizeLabel": meta["sizeLabel"], "lines": meta["lines"] }))
}

/// Berkas yang diseret atau ditempel ke terminal: disimpan di folder terminal place ini (`dropped/`), supaya
/// CLI AI di terminal (claude, codex, gemini) bisa membacanya dari jalurnya. Nama dibersihkan dan tidak menimpa.
pub fn commit_for_terminal(store: &Store, project: &str, body: &Value) -> R<std::path::PathBuf> {
    let bytes = assemble(project, body)?;
    check(!bytes.is_empty(), "The file is empty")?;
    let dir = store.project_dir(project)?.join("terminal").join("dropped");
    std::fs::create_dir_all(&dir).map_err(|e| ApiError::bad(format!("Cannot save the file: {e}")))?;
    let name = clean_name(body["name"].as_str().unwrap_or("file"));
    let name = if name.is_empty() { "file".to_string() } else { name };
    let mut path = dir.join(&name);
    if path.exists() {
        path = dir.join(format!("{}-{name}", chrono::Local::now().format("%H%M%S")));
    }
    atomic_write(&path, &bytes).map_err(|e| ApiError::bad(format!("Cannot save the file: {e}")))?;
    Ok(path)
}

fn assemble(project: &str, body: &Value) -> R<Vec<u8>> {
    let upload = body["upload"].as_str().unwrap_or("");
    let row = {
        let mut guard = UPLOADS.lock().unwrap();
        let uploads = guard.get_or_insert_with(HashMap::new);
        check(uploads.get(upload).is_some_and(|r| r.project == project), "Upload not found")?;
        let total = body["total"].as_u64().unwrap_or(0) as usize;
        let row = uploads.get(upload).unwrap();
        check(total == row.parts.len() && row.parts.iter().all(|p| p.is_some()), "Upload incomplete")?;
        uploads.remove(upload).unwrap()
    };
    let data: String = row.parts.into_iter().flatten().collect();
    base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| ApiError::bad("Upload data must be base64"))
}

/// Simpan satu berkas dan kembalikan metadatanya ({ id, name, kind, mimeType, size, file, … }).
pub fn add(store: &Store, project: &str, name: &str, bytes: &[u8]) -> R<Value> {
    check(!bytes.is_empty(), "The file is empty")?;
    let key = new_id();
    let dir = dir(store, project)?;
    let write = |file: &std::path::Path, data: &[u8]| atomic_write(file, data).map_err(|e| ApiError::bad(format!("Cannot save the attachment: {e}")));
    let mut meta = if let Some(mime) = image_type(bytes) {
        check(bytes.len() <= MAX_IMAGE, &format!("Image too large ({}; max 5 MB). Save it smaller or as JPG.", size_label(bytes.len())))?;
        crate::screens::save_attached(store, project, &key, mime, bytes)?;
        let file = crate::screens::file_name(store, project, &key).map(|n| store.project_dir(project).unwrap_or_default().join("screens").join(n))?;
        json!({ "id": key, "kind": "image", "mimeType": mime, "file": file })
    } else if bytes.starts_with(b"%PDF-") {
        check(bytes.len() <= MAX_PDF, &format!("PDF too large ({}; max 20 MB)", size_label(bytes.len())))?;
        let file = dir.join(format!("{key}.pdf"));
        write(&file, bytes)?;
        json!({ "id": key, "kind": "pdf", "mimeType": "application/pdf", "file": file })
    } else {
        check(bytes.len() <= MAX_TEXT, &format!("Text file too large ({}; max 4 MB)", size_label(bytes.len())))?;
        let sample = &bytes[..bytes.len().min(65536)];
        check(
            !sample.contains(&0),
            &format!("\"{name}\" is not a text file. Attach images (png/jpg/webp/gif), PDF or text/code files (txt, md, lua, json, csv…)."),
        )?;
        let mut content = String::from_utf8_lossy(bytes).into_owned();
        if content.starts_with('\u{feff}') {
            content.remove(0);
        }
        let broken = content.matches('\u{fffd}').count();
        check(broken < 8usize.max(content.chars().count() / 200), &format!("\"{name}\" is not UTF-8 text. Save it as UTF-8, or attach it as an image/PDF."))?;
        let content = content.replace("\r\n", "\n").replace('\r', "\n");
        let file = dir.join(format!("{key}.txt"));
        write(&file, content.as_bytes())?;
        json!({ "id": key, "kind": "text", "mimeType": "text/plain", "file": file, "lines": content.split('\n').count(), "chars": content.chars().count() })
    };
    meta["name"] = json!(name);
    meta["size"] = json!(bytes.len());
    meta["sizeLabel"] = json!(size_label(bytes.len()));
    meta["at"] = json!(now_iso());
    write_json(&dir.join(format!("{key}.json")), &meta).map_err(|e| ApiError::bad(format!("Cannot save the attachment: {e}")))?;
    Ok(meta)
}

pub fn meta(store: &Store, project: &str, key: &str) -> R<Value> {
    let key = safe_id(key)?;
    let text = std::fs::read_to_string(dir(store, project)?.join(format!("{key}.json"))).map_err(|_| ApiError::bad("Attachment not found"))?;
    serde_json::from_str(&text).map_err(|_| ApiError::bad("Attachment not found"))
}

pub fn text_of(store: &Store, project: &str, meta: &Value) -> R<String> {
    check(meta["kind"] == "text", "Not a text attachment")?;
    let key = safe_id(meta["id"].as_str().unwrap_or(""))?;
    std::fs::read_to_string(dir(store, project)?.join(format!("{key}.txt"))).map_err(|_| ApiError::bad("Attachment not found"))
}

/// PDF untuk model: base64.
pub fn pdf_data(store: &Store, project: &str, key: &str) -> R<String> {
    let meta = meta(store, project, key)?;
    check(meta["kind"] == "pdf", "Not a PDF attachment")?;
    let bytes = std::fs::read(dir(store, project)?.join(format!("{}.pdf", safe_id(key)?))).map_err(|_| ApiError::bad("Attachment not found"))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// Isi berkas untuk dibuka dari jendela: (bytes, mime, nama).
pub fn file(store: &Store, project: &str, key: &str) -> R<(Vec<u8>, String, String)> {
    let meta = meta(store, project, key)?;
    let name = meta["name"].as_str().unwrap_or("file").to_string();
    match meta["kind"].as_str().unwrap_or("") {
        "image" => {
            let file = crate::screens::file_name(store, project, key)?;
            Ok((crate::screens::read(store, project, &file)?, crate::screens::mime_of(&file).to_string(), name))
        }
        "pdf" => Ok((
            std::fs::read(dir(store, project)?.join(format!("{}.pdf", safe_id(key)?))).map_err(|_| ApiError::bad("Attachment not found"))?,
            "application/pdf".into(),
            name,
        )),
        _ => Ok((text_of(store, project, &meta)?.into_bytes(), "text/plain; charset=utf-8".into(), name)),
    }
}

/// Tool read_attachment: baris dari berkas teks yang dilampirkan.
pub fn read(store: &Store, project: &str, key: &str, start_line: Option<u64>, line_count: Option<u64>) -> R<String> {
    let meta = meta(store, project, key)?;
    let name = meta["name"].as_str().unwrap_or("file");
    match meta["kind"].as_str().unwrap_or("") {
        "image" => return Ok(format!("\"{name}\" is an image; it is shown with the user's message.")),
        "pdf" => return Ok(format!("\"{name}\" is a PDF; it is shown with the user's message when the provider can read PDFs.")),
        _ => {}
    }
    let content = text_of(store, project, &meta)?;
    let lines: Vec<&str> = content.split('\n').collect();
    let start = start_line.unwrap_or(1).max(1) as usize;
    let count = line_count.unwrap_or(300).clamp(1, 600) as usize;
    let slice: Vec<&str> = lines.iter().skip(start - 1).take(count).copied().collect();
    let end = start + slice.len() - 1;
    let mut out = format!("{name} lines {start}-{end} of {}:\n{}", lines.len(), slice.join("\n"));
    if end < lines.len() {
        out.push_str(&format!("\n…(more: read_attachment id \"{}\" startLine {})", meta["id"].as_str().unwrap_or(""), end + 1));
    }
    Ok(out)
}

/// Pesan pengguna dari id lampiran: teks dimasukkan (dibatasi), gambar dan PDF dirujuk (sama dengan compose v1).
pub fn compose(store: &Store, project: &str, ids: &[String], message: &str) -> R<Value> {
    check(ids.len() <= MAX_ATTACHMENTS, &format!("Up to {MAX_ATTACHMENTS} attachments per message"))?;
    let metas = ids.iter().map(|key| meta(store, project, key)).collect::<R<Vec<_>>>()?;
    let mut budget = INLINE_TOTAL;
    let trimmed = message.trim();
    let mut content = if trimmed.is_empty() { "Use the attached reference files.".to_string() } else { trimmed.to_string() };
    let (mut images, mut docs, mut notes) = (Vec::new(), Vec::new(), Vec::new());
    for meta in &metas {
        let (id, name) = (meta["id"].as_str().unwrap_or(""), meta["name"].as_str().unwrap_or("file"));
        match meta["kind"].as_str().unwrap_or("") {
            "image" => {
                images.push(json!({ "id": id, "mimeType": meta["mimeType"] }));
                notes.push(format!("image \"{name}\" (use attachment:{id} as an Image in GUIs)"));
            }
            "pdf" => {
                docs.push(json!({ "id": id, "name": name, "mimeType": "application/pdf" }));
                notes.push(format!("PDF \"{name}\""));
            }
            _ => {
                let text = text_of(store, project, meta)?;
                let take = INLINE_PER_FILE.min(budget);
                budget -= take;
                // v1 memotong per unit UTF-16; di sini per karakter.
                let shown: String = text.chars().take(take).collect();
                let shown_lines = if shown.is_empty() { 0 } else { shown.split('\n').count() };
                content.push_str(&format!("\n\n<attached_file name=\"{name}\" id=\"{id}\" lines=\"{}\">\n{shown}", meta["lines"]));
                if shown.chars().count() < text.chars().count() {
                    content.push_str(&format!(
                        "\n…(only lines 1-{shown_lines} shown — call read_attachment with id \"{id}\" and startLine {} for the rest)",
                        shown_lines + 1
                    ));
                }
                content.push_str("\n</attached_file>");
            }
        }
    }
    if !images.is_empty() || !docs.is_empty() {
        content.push_str(&format!("\n\n(Attached for reference: {} — shown with this message.)", notes.join(", ")));
    }
    if !images.is_empty() {
        content.push_str("\n(If this is a build request: analyse the image first, make the task list with update_tasks, build it part by part as a faithful replica, then compare a screenshot with the image and fix the differences.)");
    }
    let attachments: Vec<Value> = metas.iter().map(|m| json!({ "id": m["id"], "name": m["name"], "kind": m["kind"], "sizeLabel": m["sizeLabel"] })).collect();
    Ok(json!({ "content": content, "display": trimmed, "images": images, "docs": docs, "attachments": attachments }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        Store::open(std::env::temp_dir().join(format!("pn2-attach-{}", new_id()))).unwrap()
    }

    #[test]
    fn names_and_sizes_match_v1() {
        assert_eq!(clean_name("C:\\Users\\nesia\\Desktop\\gambar lobi (1).png"), "gambar lobi (1).png");
        assert_eq!(clean_name("../../etc/passwd"), "passwd");
        assert_eq!(clean_name("a<b>:c?.lua"), "a_b_c_.lua");
        assert_eq!(clean_name("..."), "file");
        assert_eq!(size_label(10), "1 KB");
        assert_eq!(size_label(2_621_440), "2.5 MB");
    }

    #[test]
    fn stores_kinds_and_composes_the_message() {
        let store = store();
        let png = add(&store, "place_1", "lobi.png", b"\x89PNG\r\n\x1a\nxxxx").unwrap();
        assert_eq!(png["kind"], "image");
        assert_eq!(crate::screens::read(&store, "place_1", png["id"].as_str().unwrap()).unwrap(), b"\x89PNG\r\n\x1a\nxxxx");
        let pdf = add(&store, "place_1", "gdd.pdf", b"%PDF-1.4 hello").unwrap();
        assert_eq!(pdf["kind"], "pdf");
        let lua = add(&store, "place_1", "main.lua", "\u{feff}print(1)\r\nprint(2)".as_bytes()).unwrap();
        assert_eq!(lua["lines"], 2);
        assert!(add(&store, "place_1", "x.bin", b"ab\0cd").unwrap_err().message.contains("is not a text file"));
        assert!(add(&store, "place_1", "kosong.txt", b"").is_err());

        let ids: Vec<String> = [&png, &pdf, &lua].iter().map(|m| m["id"].as_str().unwrap().to_string()).collect();
        let composed = compose(&store, "place_1", &ids, "  buat seperti ini  ").unwrap();
        let content = composed["content"].as_str().unwrap();
        assert!(content.starts_with("buat seperti ini\n\n<attached_file name=\"main.lua\""), "{content}");
        assert!(content.contains("print(1)\nprint(2)\n</attached_file>"));
        assert!(content.contains(&format!("image \"lobi.png\" (use attachment:{} as an Image in GUIs), PDF \"gdd.pdf\"", ids[0])));
        assert_eq!(composed["display"], "buat seperti ini");
        assert_eq!(composed["images"][0]["mimeType"], "image/png");
        assert_eq!(composed["docs"][0]["name"], "gdd.pdf");
        assert_eq!(composed["attachments"].as_array().unwrap().len(), 3);
        assert_eq!(compose(&store, "place_1", &[], "").unwrap()["content"], "Use the attached reference files.");
        assert!(compose(&store, "place_1", &vec![ids[2].clone(); 11], "x").is_err());

        // Berkas panjang: dipotong, sisanya lewat read_attachment.
        let long: String = (1..=5000).map(|i| format!("baris {i}\n")).collect();
        let big = add(&store, "place_1", "panjang.txt", long.as_bytes()).unwrap();
        let id = big["id"].as_str().unwrap().to_string();
        let content = compose(&store, "place_1", std::slice::from_ref(&id), "baca").unwrap()["content"].as_str().unwrap().to_string();
        assert!(content.contains(&format!("call read_attachment with id \"{id}\" and startLine")));
        let part = read(&store, "place_1", &id, Some(4999), Some(10)).unwrap();
        assert_eq!(part, "panjang.txt lines 4999-5001 of 5001:\nbaris 4999\nbaris 5000\n");
        assert!(read(&store, "place_1", &id, None, None).unwrap().ends_with(&format!("(more: read_attachment id \"{id}\" startLine 301)")));
        assert!(read(&store, "place_1", &ids[0], None, None).unwrap().contains("is an image"));
        assert!(read(&store, "place_1", "../x", None, None).is_err());
    }

    #[test]
    fn uploads_in_chunks() {
        let store = store();
        let data = base64::engine::general_purpose::STANDARD.encode("halo dunia\n");
        let (a, b) = data.split_at(8);
        chunk("place_1", &json!({ "upload": "up-12345678", "index": 1, "data": b })).unwrap();
        assert!(commit(&store, "place_1", &json!({ "upload": "up-12345678", "total": 2, "name": "x.txt" })).is_err());
        chunk("place_1", &json!({ "upload": "up-12345678", "index": 0, "data": a })).unwrap();
        assert!(chunk("place_2", &json!({ "upload": "up-12345678", "index": 0, "data": a })).is_err());
        let meta = commit(&store, "place_1", &json!({ "upload": "up-12345678", "total": 2, "name": "C:\\tmp\\catatan.txt" })).unwrap();
        assert_eq!(meta["name"], "catatan.txt");
        assert_eq!(meta["kind"], "text");
        assert!(chunk("place_1", &json!({ "upload": "x", "index": 0, "data": a })).is_err());
        assert!(chunk("place_1", &json!({ "upload": "up-12345678", "index": 0, "data": "!!" })).is_err());
    }
}
