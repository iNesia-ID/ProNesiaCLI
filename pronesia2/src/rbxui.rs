//! GUI lewat pipeline RbxUI Studio (port rbxui.mjs v1): dokumen rbxui = pohon JSON Instance Roblox asli.
//! Dicek terhadap API resmi Roblox (roblox-api.json dari vendor v1), dipasang lewat execute_luau, dan bisa ditarik
//! kembali dari StarterGui. Gambar lampiran diunggah sekali per place (`projects/<place>/rbxui-assets.json`, sama
//! dengan v1).
use crate::store::Store;
use crate::util::*;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::sync::OnceLock;

const API_JSON: &str = include_str!("../../bridge/vendor/rbxui/roblox-api.json");
const TEMPLATE: &str = include_str!("../../bridge/vendor/rbxui/build.luau");
const RUNTIME: &str = include_str!("../../bridge/vendor/rbxui/RbxUINative.client.luau");
const EXAMPLES_DIR: &str = "roblox-ui-studio/examples";
const IMAGE_KEYS: [&str; 3] = ["Image", "HoverImage", "PressedImage"];
const GUI: [&str; 10] =
    ["Frame", "TextLabel", "TextButton", "TextBox", "ImageLabel", "ImageButton", "ScrollingFrame", "CanvasGroup", "ViewportFrame", "VideoFrame"];
const DESIGN_KEYS: [&str; 5] = ["device", "width", "height", "autoScale", "background"];

fn api() -> &'static Value {
    static API: OnceLock<Value> = OnceLock::new();
    API.get_or_init(|| serde_json::from_str(API_JSON).unwrap_or_else(|_| json!({ "classes": {}, "enums": {} })))
}

/// Bawaan yang dipaksa builder RbxUI (rbxjson.js FORCED), sama dengan v1.
fn forced() -> Value {
    json!({
        "GuiObject": { "BorderSizePixel": 0 },
        "ImageButton": { "AutoButtonColor": false },
        "ScreenGui": { "ResetOnSpawn": false, "ZIndexBehavior": "Sibling", "ScreenInsets": "DeviceSafeInsets" },
        "TextLabel": { "FontFace": { "family": "BuilderSans", "weight": "Bold", "style": "Normal" } },
        "TextButton": { "AutoButtonColor": false, "FontFace": { "family": "BuilderSans", "weight": "Bold", "style": "Normal" } },
        "TextBox": { "FontFace": { "family": "BuilderSans", "weight": "Medium", "style": "Normal" } },
    })
}

fn is_gui(class: &str) -> bool {
    GUI.contains(&class)
}
fn is_modifier(class: &str) -> bool {
    class.starts_with("UI") && !is_gui(class)
}
fn is_remote_image(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.starts_with("rbxasset") || lower.starts_with("rbxthumb") || lower.starts_with("http:") || lower.starts_with("https:")
}

// ---------- JSON longgar (dokumen yang ditulis model) ----------

/// Pembaca JSON toleran seperti looseJSON v1: komentar, koma di akhir, string kutip tunggal, kunci tanpa kutip,
/// True/False/None, dan koma yang hilang di antara item. JSON yang benar terbaca sama persis.
pub fn loose_json(text: &str) -> R<Value> {
    let chars: Vec<char> = text.chars().collect();
    let mut parser = Loose { c: &chars, i: 0 };
    parser.value()
}

struct Loose<'a> {
    c: &'a [char],
    i: usize,
}

impl Loose<'_> {
    fn at(&self, i: usize) -> Option<char> {
        self.c.get(i).copied()
    }
    fn cur(&self) -> Option<char> {
        self.at(self.i)
    }
    fn done(&self) -> bool {
        self.i >= self.c.len()
    }
    fn fail(&self, message: &str) -> ApiError {
        let before: String = self.c[..self.i.min(self.c.len())].iter().collect();
        let line = before.split('\n').count();
        let column = self.i as i64 - before.rfind('\n').map(|p| before[..p].chars().count() as i64).unwrap_or(-1);
        let from = self.i.saturating_sub(40);
        let to = (self.i + 40).min(self.c.len());
        let left: String = self.c[from..self.i.min(self.c.len())].iter().collect();
        let right: String = self.c[self.i.min(self.c.len())..to].iter().collect();
        ApiError::bad(format!("{message} at line {line}, column {column}: …{left}⟨here⟩{right}…"))
    }
    fn space(&mut self) {
        loop {
            while self.cur().map(|c| c.is_whitespace()).unwrap_or(false) {
                self.i += 1;
            }
            if self.cur() == Some('/') && self.at(self.i + 1) == Some('/') {
                while !self.done() && self.cur() != Some('\n') {
                    self.i += 1;
                }
                continue;
            }
            if self.cur() == Some('/') && self.at(self.i + 1) == Some('*') {
                let mut j = self.i + 2;
                while j + 1 < self.c.len() && !(self.c[j] == '*' && self.c[j + 1] == '/') {
                    j += 1;
                }
                self.i = if j + 1 < self.c.len() { j + 2 } else { self.c.len() };
                continue;
            }
            return;
        }
    }
    fn string(&mut self) -> R<String> {
        let quote = self.c[self.i];
        self.i += 1;
        let mut out = String::new();
        while !self.done() && self.cur() != Some(quote) {
            if self.cur() == Some('\\') {
                let c = self.at(self.i + 1);
                self.i += 2;
                match c {
                    Some('u') => {
                        let end = (self.i + 4).min(self.c.len());
                        let hex: String = self.c[self.i.min(end)..end].iter().collect();
                        out.extend(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32));
                        self.i += 4;
                    }
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some('b') => out.push('\u{8}'),
                    Some('f') => out.push('\u{c}'),
                    Some(other) => out.push(other),
                    None => {}
                }
            } else {
                out.push(self.c[self.i]);
                self.i += 1;
            }
        }
        if self.done() {
            return Err(self.fail("Unclosed string"));
        }
        self.i += 1;
        Ok(out)
    }
    fn ident(&self) -> Option<String> {
        let first = self.cur()?;
        if !(first.is_ascii_alphabetic() || first == '_' || first == '$') {
            return None;
        }
        let mut j = self.i;
        while j < self.c.len() && j - self.i < 200 && (self.c[j].is_ascii_alphanumeric() || "_$-".contains(self.c[j])) {
            j += 1;
        }
        Some(self.c[self.i..j].iter().collect())
    }
    fn number(&mut self) -> Option<Value> {
        let start = self.i;
        let mut j = self.i;
        if self.at(j) == Some('-') {
            j += 1;
        }
        let digits = |j: &mut usize| {
            let from = *j;
            while self.at(*j).map(|c| c.is_ascii_digit()).unwrap_or(false) {
                *j += 1;
            }
            *j > from
        };
        let whole = digits(&mut j);
        if whole {
            if self.at(j) == Some('.') {
                j += 1;
                digits(&mut j);
            }
        } else if self.at(j) == Some('.') {
            j += 1;
            if !digits(&mut j) {
                return None;
            }
        } else {
            return None;
        }
        if matches!(self.at(j), Some('e') | Some('E')) {
            let mut k = j + 1;
            if matches!(self.at(k), Some('+') | Some('-')) {
                k += 1;
            }
            if digits(&mut k) {
                j = k;
            }
        }
        let raw: String = self.c[start..j].iter().collect();
        let n: f64 = raw.parse().ok()?;
        self.i = j;
        Some(if n.fract() == 0.0 && n.abs() < 9e15 && !raw.contains(['.', 'e', 'E']) { json!(n as i64) } else { json!(n) })
    }
    fn value(&mut self) -> R<Value> {
        self.space();
        match self.cur() {
            Some('{') => {
                self.i += 1;
                let mut obj = Map::new();
                loop {
                    self.space();
                    if self.cur() == Some('}') {
                        self.i += 1;
                        return Ok(Value::Object(obj));
                    }
                    if self.done() {
                        return Ok(Value::Object(obj));
                    }
                    let key = if matches!(self.cur(), Some('"') | Some('\'')) {
                        self.string()?
                    } else {
                        let key = self.ident().ok_or_else(|| self.fail("Expected a property name"))?;
                        self.i += key.chars().count();
                        key
                    };
                    self.space();
                    if self.cur() != Some(':') {
                        return Err(self.fail(&format!("Expected \":\" after \"{key}\"")));
                    }
                    self.i += 1;
                    let value = self.value()?;
                    obj.insert(key, value);
                    self.space();
                    match self.cur() {
                        Some(',') => self.i += 1,
                        Some('}') => {
                            self.i += 1;
                            return Ok(Value::Object(obj));
                        }
                        Some(c) if c == '"' || c == '\'' || c.is_ascii_alphabetic() || c == '_' || c == '$' => {}
                        Some(']') | None => return Ok(Value::Object(obj)),
                        _ => return Err(self.fail("Expected \",\" or \"}\"")),
                    }
                }
            }
            Some('[') => {
                self.i += 1;
                let mut list = Vec::new();
                loop {
                    self.space();
                    if self.cur() == Some(']') {
                        self.i += 1;
                        return Ok(Value::Array(list));
                    }
                    if self.done() {
                        return Ok(Value::Array(list));
                    }
                    list.push(self.value()?);
                    self.space();
                    match self.cur() {
                        Some(',') => self.i += 1,
                        Some(']') => {
                            self.i += 1;
                            return Ok(Value::Array(list));
                        }
                        Some(c) if "\"'{[-tfn".contains(c) || c.is_ascii_digit() => {}
                        Some('}') | None => return Ok(Value::Array(list)),
                        _ => return Err(self.fail("Expected \",\" or \"]\"")),
                    }
                }
            }
            Some('"') | Some('\'') => Ok(Value::String(self.string()?)),
            _ => {
                if let Some(n) = self.number() {
                    return Ok(n);
                }
                for (word, result) in [
                    ("true", json!(true)),
                    ("false", json!(false)),
                    ("null", Value::Null),
                    ("True", json!(true)),
                    ("False", json!(false)),
                    ("None", Value::Null),
                ] {
                    let w: Vec<char> = word.chars().collect();
                    if self.c[self.i.min(self.c.len())..].starts_with(&w) {
                        self.i += w.len();
                        return Ok(result);
                    }
                }
                Err(self.fail("Unexpected character"))
            }
        }
    }
}

// ---------- dokumen ----------

fn name_of(node: &Value) -> String {
    node["Name"].as_str().or(node["ClassName"].as_str()).unwrap_or("").to_string()
}
fn children(node: &Value) -> Vec<Value> {
    node["children"].as_array().cloned().unwrap_or_default()
}
fn valid_screen_name(name: &str) -> bool {
    let count = name.chars().count();
    (1..=60).contains(&count) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ' ' || c == '-')
}

/// Terima dokumen, ScreenGui tunggal, atau daftar ScreenGui (objek atau teks JSON). Hasil: (doc, peringatan).
pub fn parse_doc(input: &Value) -> R<(Value, Vec<String>)> {
    let mut doc = input.clone();
    if let Some(text) = input.as_str() {
        let mut raw = text.trim();
        for fence in ["```json", "```JSON", "```"] {
            if let Some(rest) = raw.strip_prefix(fence) {
                raw = rest.trim_start();
                break;
            }
        }
        let raw = raw.strip_suffix("```").map(str::trim_end).unwrap_or(raw);
        doc = match serde_json::from_str(raw) {
            Ok(v) => v,
            Err(_) => loose_json(raw)
                .map_err(|e| ApiError::bad(format!("rbxui is not valid JSON — {}. Send valid JSON (double quotes, commas between items).", e.message)))?,
        };
    }
    check(doc.is_object() || doc.is_array(), "rbxui document required")?;
    if doc["ClassName"] == "ScreenGui" {
        doc = json!({ "format": "rbxui", "version": 1, "name": doc["Name"], "screens": [doc] });
    }
    if doc.is_array() {
        doc = json!({ "format": "rbxui", "version": 1, "screens": doc });
    }
    let screens = doc["screens"].as_array().cloned().unwrap_or_default();
    check(!screens.is_empty(), "rbxui: \"screens\" must be a list of ScreenGui nodes")?;
    check(screens.len() <= 20, "rbxui: up to 20 ScreenGuis per install")?;
    let mut warnings = Vec::new();
    let mut count = 0usize;
    fn walk(node: &Value, at: &str, depth: usize, count: &mut usize, warnings: &mut Vec<String>) -> R<()> {
        check(depth < 60, &format!("{at}: the tree is too deep"))?;
        *count += 1;
        check(*count <= 6000, "rbxui: more than 6000 instances")?;
        if node["ClassName"].as_str().unwrap_or("").is_empty() {
            warnings.push(format!("{at}: missing ClassName"));
        }
        let mut names = HashSet::new();
        for child in children(node) {
            let name = name_of(&child);
            if names.contains(&name) && !is_modifier(child["ClassName"].as_str().unwrap_or("")) {
                warnings.push(format!("{at}.{name}: duplicate name among siblings (scripts and interactions find objects by name)"));
            }
            names.insert(name.clone());
            walk(&child, &format!("{at}.{name}"), depth + 1, count, warnings)?;
        }
        Ok(())
    }
    for screen in &screens {
        if screen["ClassName"] != "ScreenGui" {
            warnings.push(format!("{}: the root must be a ScreenGui", screen["Name"].as_str().unwrap_or("?")));
        }
        let name = screen["Name"].as_str().unwrap_or("");
        check(valid_screen_name(name), "Every ScreenGui needs a Name (letters, digits, _ or -)")?;
        walk(screen, name, 0, &mut count, &mut warnings)?;
    }
    if doc["name"].as_str().map(str::is_empty).unwrap_or(true) || doc["name"].is_null() {
        doc["name"] = screens[0]["Name"].clone();
    }
    Ok((doc, warnings))
}

fn screens_of(doc: &Value) -> Vec<Value> {
    doc["screens"].as_array().cloned().unwrap_or_default()
}

/// Nilai gambar yang bukan aset Roblox (lampiran, berkas lokal).
pub fn image_refs(doc: &Value) -> Vec<String> {
    let mut refs: Vec<String> = Vec::new();
    fn walk(node: &Value, refs: &mut Vec<String>) {
        for key in IMAGE_KEYS {
            if let Some(value) = node["props"][key].as_str() {
                if !value.is_empty() && !is_remote_image(value) && !refs.iter().any(|r| r == value) {
                    refs.push(value.to_string());
                }
            }
        }
        for child in children(node) {
            walk(&child, refs);
        }
    }
    for screen in screens_of(doc) {
        walk(&screen, &mut refs);
    }
    refs
}

fn is_uuid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    parts.len() == 5 && parts.iter().zip([8, 4, 4, 4, 12]).all(|(p, n)| p.len() == n && p.chars().all(|c| c.is_ascii_hexdigit()))
}

/// attachment:<id>, id polos (uuid), atau path berkas …\screens\<id>.png yang diketik Attach di Terminal.
/// Id screenshot v2 berisi ekstensi (mis. 1734400000000-abcd1234.png), jadi titik ikut diterima.
pub fn attachment_id_of(reference: &str) -> Option<String> {
    let lower = reference.to_ascii_lowercase();
    for prefix in ["attachment:", "att:", "image:"] {
        if lower.starts_with(prefix) {
            let id = &reference[prefix.len()..];
            let ok = (8..=80).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c)) && !id.contains("..");
            return ok.then(|| id.to_string());
        }
    }
    if is_uuid(reference) {
        return Some(reference.to_string());
    }
    let file = reference.rsplit(['\\', '/']).next().unwrap_or("");
    let parent = reference[..reference.len() - file.len()].trim_end_matches(['\\', '/']);
    if parent.to_ascii_lowercase().ends_with("screens") {
        if let Some((stem, ext)) = file.rsplit_once('.') {
            if is_uuid(stem) && !ext.is_empty() && ext.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return Some(stem.to_string());
            }
        }
    }
    None
}

/// Ganti rujukan gambar dengan aset yang sudah diunggah; yang tidak dikenal dikosongkan. Hasil: yang hilang.
pub fn resolve_images(doc: &mut Value, map: &Value) -> Vec<String> {
    let mut missing: Vec<String> = Vec::new();
    fn walk(node: &mut Value, map: &Value, missing: &mut Vec<String>) {
        for key in IMAGE_KEYS {
            let Some(value) = node["props"][key].as_str().map(String::from) else { continue };
            if value.is_empty() || is_remote_image(&value) {
                continue;
            }
            if let Some(asset) = map[&value].as_str().filter(|a| !a.is_empty()) {
                node["props"][key] = json!(asset);
            } else {
                if !missing.contains(&value) {
                    missing.push(value);
                }
                node["props"][key] = json!("");
            }
        }
        if let Some(list) = node.get_mut("children").and_then(|c| c.as_array_mut()) {
            for child in list {
                walk(child, map, missing);
            }
        }
    }
    if let Some(list) = doc.get_mut("screens").and_then(|s| s.as_array_mut()) {
        for screen in list {
            walk(screen, map, &mut missing);
        }
    }
    missing
}

// ---------- pemeriksaan (rbxcheck + aturan checklist) ----------

fn props_of(class: &str) -> Map<String, Value> {
    let classes = &api()["classes"];
    let mut out = Map::new();
    let mut current = class.to_string();
    let mut guard = 0;
    while let Some(entry) = classes.get(&current).filter(|c| c.is_object()) {
        if let Some(props) = entry["props"].as_object() {
            for (k, t) in props {
                out.entry(k.clone()).or_insert_with(|| t.clone());
            }
        }
        guard += 1;
        match entry["inherits"][0].as_str() {
            Some(parent) if guard < 50 => current = parent.to_string(),
            _ => break,
        }
    }
    out
}

fn num(v: &Value) -> bool {
    v.as_f64().map(f64::is_finite).unwrap_or(false)
}
fn nums(v: &Value, n: usize) -> bool {
    v.as_array().map(|a| a.len() == n && a.iter().all(num)).unwrap_or(false)
}
fn hex(v: &Value) -> bool {
    v.as_str().map(|s| s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())).unwrap_or(false)
}
fn keys_span(list: &[Value]) -> bool {
    !list.is_empty() && list[0][0].as_f64() == Some(0.0) && list[list.len() - 1][0].as_f64() == Some(1.0)
}

fn check_value(kind: &str, v: &Value) -> Option<String> {
    let t = kind.strip_suffix(" (deprecated)").unwrap_or(kind);
    if let Some(items) = api()["enums"][t].as_array() {
        let ok = v.as_str().map(|s| items.iter().any(|i| i == s)).unwrap_or(false);
        let preview: Vec<&str> = items.iter().take(6).filter_map(|i| i.as_str()).collect();
        return (!ok).then(|| format!("expected Enum.{t} item ({}…)", preview.join(", ")));
    }
    let (ok, message) = match t {
        "Color3" => (hex(v), "expected \"#RRGGBB\""),
        "UDim2" => (nums(v, 4), "expected UDim2 [xScale, xOffset, yScale, yOffset]"),
        "UDim" => (nums(v, 2), "expected UDim [scale, offset]"),
        "Vector2" => (nums(v, 2), "expected Vector2 [x, y]"),
        "Rect" => (nums(v, 4), "expected Rect [minX, minY, maxX, maxY]"),
        "ColorSequence" => (
            hex(v) || v.as_array().map(|a| a.iter().all(|k| k.is_array() && num(&k[0]) && hex(&k[1])) && keys_span(a)).unwrap_or(false),
            "expected \"#hex\" or [[0,\"#hex\"],…,[1,\"#hex\"]] (first t=0, last t=1)",
        ),
        "NumberSequence" => (
            num(v) || v.as_array().map(|a| a.iter().all(|k| k.is_array() && num(&k[0]) && num(&k[1])) && keys_span(a)).unwrap_or(false),
            "expected number or [[0,v],…,[1,v]]",
        ),
        "NumberRange" => (num(v) || nums(v, 2), "expected number or [min, max]"),
        "Font" => (v.is_object() && v["family"].is_string(), "expected { family, weight, style }"),
        "bool" | "boolean" => (v.is_boolean(), "expected boolean"),
        "float" | "double" | "int" | "int64" | "number" => (num(v), "expected number"),
        "string" | "ContentId" | "Content" => (v.is_string(), "expected string"),
        _ => (true, ""),
    };
    (!ok).then(|| message.to_string())
}

pub struct Checked {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

/// Cek API resmi (rbxcheck RbxUI) ditambah aturan desain checklist yang bisa dilihat mesin.
pub fn check_doc(doc: &Value) -> Checked {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut names: HashSet<String> = HashSet::new();
    let mut targets: Vec<(String, String)> = Vec::new();
    fn walk(
        n: &Value,
        p: &str,
        parent: Option<&Value>,
        errors: &mut Vec<String>,
        warnings: &mut Vec<String>,
        names: &mut HashSet<String>,
        targets: &mut Vec<(String, String)>,
    ) {
        let label = n["Name"].as_str().or(n["ClassName"].as_str()).map(String::from).unwrap_or_else(|| "undefined".into());
        let at = if p.is_empty() { label } else { format!("{p}.{label}") };
        let Some(class) = n["ClassName"].as_str().filter(|c| !c.is_empty()) else {
            errors.push(format!("{at}: missing ClassName"));
            return;
        };
        let known = api()["classes"].get(class).map(Value::is_object).unwrap_or(false);
        if !known {
            warnings.push(format!("{at}: class {class} not in the UI API subset (check spelling)"));
        }
        if let Some(name) = n["Name"].as_str() {
            names.insert(name.to_string());
        }
        let props = props_of(class);
        if let Some(own) = n["props"].as_object() {
            for (k, v) in own {
                let Some(kind) = props.get(k).and_then(Value::as_str) else {
                    if known {
                        errors.push(format!("{at}: {k}: not a writable property of {class}"));
                    }
                    continue;
                };
                if kind.contains("deprecated") {
                    warnings.push(format!("{at}: {k}: deprecated (use the modern property)"));
                }
                if let Some(e) = check_value(kind, v) {
                    errors.push(format!("{at}: {k} = {}: {e}", serde_json::to_string(v).unwrap_or_default()));
                }
            }
        }
        if let Some(parent_class) = parent.and_then(|p| p["ClassName"].as_str()) {
            if class.starts_with("UI") && parent_class.starts_with("UI") && !(parent_class == "UIStroke" && class == "UIGradient") {
                warnings.push(format!("{at}: modifier inside another modifier"));
            }
        }
        if class == "ScreenGui" {
            if let Some(design) = n["design"].as_object() {
                for k in design.keys() {
                    if !DESIGN_KEYS.contains(&k.as_str()) {
                        warnings.push(format!("{at}: design.{k}: unknown design key"));
                    }
                }
            }
        }
        for it in n["interactions"].as_array().cloned().unwrap_or_default() {
            let action = it["action"].as_str().unwrap_or("");
            if !["open", "close", "toggle"].contains(&action) {
                let shown = it["action"].as_str().map(String::from).unwrap_or_else(|| "undefined".into());
                errors.push(format!("{at}: interaction action \"{shown}\" (open|close|toggle)"));
            }
            if let Some(target) = it["target"].as_str().filter(|t| !t.is_empty()) {
                targets.push((at.clone(), target.to_string()));
            }
        }
        let mut seen = HashSet::new();
        for c in children(n) {
            let nm = c["Name"].as_str().or(c["ClassName"].as_str()).map(String::from).unwrap_or_else(|| "undefined".into());
            if !seen.insert(nm.clone()) {
                errors.push(format!("{at}.{nm}: duplicate sibling name"));
            }
            walk(&c, &at, Some(n), errors, warnings, names, targets);
        }
    }
    let screens = screens_of(doc);
    if screens.is_empty() {
        errors.push(": no \"screens\"".into());
    }
    for s in &screens {
        if s["ClassName"] != "ScreenGui" {
            errors.push(format!("{}: root must be ScreenGui", s["Name"].as_str().unwrap_or("")));
        }
        walk(s, "", None, &mut errors, &mut warnings, &mut names, &mut targets);
    }
    for (at, target) in targets {
        if !names.contains(&target) {
            errors.push(format!("{at}: interaction target \"{target}\" not found"));
        }
    }
    // Aturan desain dari checklist RbxUI.
    let anchor_ok = |v: &Value| matches!(v.as_f64(), Some(x) if x == 0.0 || x == 0.5 || x == 1.0);
    let f = |v: &Value, i: usize| v[i].as_f64();
    fn design(
        node: &Value,
        at: &str,
        top: bool,
        auto_scale: bool,
        warnings: &mut Vec<String>,
        anchor_ok: &dyn Fn(&Value) -> bool,
        f: &dyn Fn(&Value, usize) -> Option<f64>,
    ) {
        let p = &node["props"];
        let class = node["ClassName"].as_str().unwrap_or("");
        let gt = |v: Option<f64>, x: f64| v.map(|v| v > x).unwrap_or(false);
        let ge = |v: Option<f64>, x: f64| v.map(|v| v >= x).unwrap_or(false);
        let lt = |v: Option<f64>, x: f64| v.map(|v| v < x).unwrap_or(false);
        if is_gui(class) {
            if let Some(a) = p["AnchorPoint"].as_array() {
                if !(a.first().map(anchor_ok).unwrap_or(false) && a.get(1).map(anchor_ok).unwrap_or(false)) {
                    warnings.push(format!("{at}: AnchorPoint should be 0, 0.5 or 1 on each axis"));
                }
            }
            let pos = &p["Position"];
            if top && auto_scale && pos.is_array() && f(pos, 0) == Some(0.0) && f(pos, 2) == Some(0.0) && (gt(f(pos, 1), 300.0) || gt(f(pos, 3), 200.0)) {
                warnings.push(format!(
                    "{at}: top-level position uses Offset only; with autoScale use Scale + AnchorPoint (e.g. Position [1,-16,0,16], AnchorPoint [1,0])"
                ));
            }
            if let Some(size) = p["TextSize"].as_f64() {
                if size < 9.0 && p["TextScaled"] != true {
                    warnings.push(format!("{at}: TextSize {} is too small to read (min 9)", fmt_num(size)));
                }
            }
            let size = &p["Size"];
            if (class == "TextButton" || class == "ImageButton")
                && size.is_array()
                && f(size, 0) == Some(0.0)
                && f(size, 2) == Some(0.0)
                && (lt(f(size, 1), 36.0) || lt(f(size, 3), 36.0))
            {
                warnings.push(format!("{at}: button {}x{} px is a small touch target (aim for 44+ on the 1280x720 canvas)", js(&size[1]), js(&size[3])));
            }
            if p["TextScaled"] == true && !children(node).iter().any(|c| c["ClassName"] == "UITextSizeConstraint") {
                warnings.push(format!("{at}: TextScaled without UITextSizeConstraint (text can grow huge or tiny)"));
            }
        }
        let size = &p["Size"];
        if top
            && ["Frame", "ScrollingFrame", "CanvasGroup", "ImageLabel"].contains(&class)
            && size.is_array()
            && ((ge(f(size, 1), 400.0) && ge(f(size, 3), 260.0)) || (ge(f(size, 0), 0.4) && ge(f(size, 2), 0.4) && lt(f(size, 0), 1.0)))
        {
            let content = children(node).iter().filter(|c| is_gui(c["ClassName"].as_str().unwrap_or(""))).count();
            let descendants = serde_json::to_string(node).unwrap_or_default().matches("\"ClassName\"").count();
            if content == 0 || descendants < 12 {
                warnings.push(format!(
                    "{at}: large panel with almost no content ({} items) — fill it like a finished game screen (header, tabs, cards/grid, prices, icons)",
                    descendants as i64 - 1
                ));
            }
        }
        for child in children(node) {
            design(&child, &format!("{at}.{}", name_of(&child)), false, auto_scale, warnings, anchor_ok, f);
        }
    }
    let mut extra = Vec::new();
    for screen in &screens {
        let auto_scale = screen["design"]["autoScale"] != false;
        let screen_name = screen["Name"].as_str().unwrap_or("");
        for child in children(screen) {
            design(&child, &format!("{screen_name}.{}", name_of(&child)), true, auto_scale, &mut extra, &anchor_ok, &f);
        }
    }
    warnings.extend(extra);
    warnings.truncate(80);
    Checked { errors, warnings }
}

fn fmt_num(n: f64) -> String {
    if n.fract() == 0.0 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}
fn js(v: &Value) -> String {
    v.as_f64().map(fmt_num).unwrap_or_else(|| serde_json::to_string(v).unwrap_or_default())
}

// ---------- kode Luau ----------

fn long_string(text: &str) -> R<String> {
    for level in 2..10 {
        let eq = "=".repeat(level);
        if !text.contains(&format!("]{eq}]")) {
            return Ok(format!("[{eq}[{text}]{eq}]"));
        }
    }
    Err(ApiError::bad("Text cannot be embedded"))
}

fn lua_list(list: &[String]) -> String {
    format!("{{ {} }}", list.iter().map(|v| serde_json::to_string(v).unwrap_or_default()).collect::<Vec<_>>().join(", "))
}

/// Luau (lewat execute_luau, satu langkah Undo) yang membangun layar di StarterGui dan memasang atau memperbarui
/// LocalScript RbxUINative di StarterPlayerScripts. ScreenGui lama bernama sama pindah ke ServerStorage.RbxUI_Backup.
pub fn install_code(doc: &Value) -> R<String> {
    let doc_json = serde_json::to_string(doc)?;
    check(!doc_json.contains("]==]"), "rbxui text cannot contain \"]==]\"")?;
    let builder = TEMPLATE.replacen("__DOC__", &doc_json, 1).replacen("__FORCED__", &forced().to_string(), 1);
    let names: Vec<String> = screens_of(doc).iter().map(|s| s["Name"].as_str().unwrap_or("").to_string()).collect();
    Ok([
        "local build = (function()".to_string(),
        builder,
        "end)()".into(),
        "local message = build({})".into(),
        "local StarterPlayer = game:GetService(\"StarterPlayer\")".into(),
        "local scripts = StarterPlayer:FindFirstChildOfClass(\"StarterPlayerScripts\")".into(),
        "local runtime = scripts:FindFirstChild(\"RbxUINative\")".into(),
        "if not runtime then runtime = Instance.new(\"LocalScript\"); runtime.Name = \"RbxUINative\"; runtime.Parent = scripts end".into(),
        format!("local source = {}", long_string(RUNTIME)?),
        "local ok = pcall(function() game:GetService(\"ScriptEditorService\"):UpdateSourceAsync(runtime, function() return source end) end)".into(),
        "if not ok then runtime.Source = source end".into(),
        "local picked = {}".into(),
        format!(
            "for _, name in ipairs({}) do local gui = game:GetService(\"StarterGui\"):FindFirstChild(name); if gui then table.insert(picked, gui) end end",
            lua_list(&names)
        ),
        "pcall(function() game:GetService(\"Selection\"):Set(picked) end)".into(),
        "return message".into(),
    ]
    .join("\n"))
}

/// Luau yang mengubah ScreenGui yang ada kembali menjadi dokumen rbxui. names kosong = pilihan di Studio.
pub fn pull_code(names: &[String]) -> String {
    PULL_TEMPLATE.replacen("__NAMES__", &lua_list(names), 1)
}

const PULL_TEMPLATE: &str = r##"local HttpService = game:GetService("HttpService")
local StarterGui = game:GetService("StarterGui")
local GUI = { Frame = true, TextLabel = true, TextButton = true, TextBox = true, ImageLabel = true, ImageButton = true, ScrollingFrame = true, CanvasGroup = true, ViewportFrame = true, VideoFrame = true }
local function concat(...) local out = {} for _, t in { ... } do for _, v in t do table.insert(out, v) end end return out end
local COMMON = { "AnchorPoint", "AutomaticSize", "BackgroundColor3", "BackgroundTransparency", "BorderColor3", "BorderSizePixel", "ClipsDescendants", "LayoutOrder", "Position", "Rotation", "Size", "SizeConstraint", "Visible", "ZIndex", "Active", "Selectable" }
local TEXT = { "Text", "TextColor3", "TextSize", "FontFace", "TextScaled", "TextWrapped", "TextXAlignment", "TextYAlignment", "TextTransparency", "TextStrokeColor3", "TextStrokeTransparency", "RichText", "LineHeight", "TextTruncate", "MaxVisibleGraphemes" }
local IMAGE = { "Image", "ImageColor3", "ImageTransparency", "ScaleType", "SliceCenter", "SliceScale", "TileSize", "ImageRectOffset", "ImageRectSize", "ResampleMode" }
local PROPS = {
	Frame = COMMON, ViewportFrame = COMMON, VideoFrame = COMMON,
	CanvasGroup = concat(COMMON, { "GroupTransparency", "GroupColor3" }),
	ScrollingFrame = concat(COMMON, { "CanvasSize", "AutomaticCanvasSize", "ScrollingDirection", "ScrollBarThickness", "ScrollBarImageColor3", "ScrollBarImageTransparency", "ElasticBehavior", "ScrollingEnabled", "VerticalScrollBarInset", "HorizontalScrollBarInset" }),
	TextLabel = concat(COMMON, TEXT),
	TextButton = concat(COMMON, TEXT, { "AutoButtonColor", "Modal" }),
	TextBox = concat(COMMON, TEXT, { "PlaceholderText", "PlaceholderColor3", "ClearTextOnFocus", "MultiLine", "TextEditable" }),
	ImageLabel = concat(COMMON, IMAGE),
	ImageButton = concat(COMMON, IMAGE, { "AutoButtonColor", "HoverImage", "PressedImage", "Modal" }),
	UICorner = { "CornerRadius" },
	UIStroke = { "Color", "Thickness", "Transparency", "ApplyStrokeMode", "LineJoinMode", "Enabled", "BorderStrokePosition" },
	UIGradient = { "Color", "Transparency", "Rotation", "Offset", "Enabled" },
	UIPadding = { "PaddingTop", "PaddingBottom", "PaddingLeft", "PaddingRight" },
	UIListLayout = { "FillDirection", "Padding", "HorizontalAlignment", "VerticalAlignment", "SortOrder", "Wraps", "HorizontalFlex", "VerticalFlex", "ItemLineAlignment" },
	UIGridLayout = { "CellSize", "CellPadding", "FillDirection", "FillDirectionMaxCells", "SortOrder", "StartCorner", "HorizontalAlignment", "VerticalAlignment" },
	UIScale = { "Scale" },
	UIAspectRatioConstraint = { "AspectRatio", "AspectType", "DominantAxis" },
	UISizeConstraint = { "MinSize", "MaxSize" },
	UITextSizeConstraint = { "MinTextSize", "MaxTextSize" },
	UIFlexItem = { "FlexMode", "GrowRatio", "ShrinkRatio", "ItemLineAlignment" },
	ScreenGui = { "DisplayOrder", "Enabled", "IgnoreGuiInset", "ResetOnSpawn", "ZIndexBehavior", "ScreenInsets" },
}
local ALWAYS = { BorderSizePixel = true, AutoButtonColor = true, ResetOnSpawn = true, ZIndexBehavior = true, ScreenInsets = true }
local function r4(x) return math.round(x * 10000) / 10000 end
local function encode(v)
	local t = typeof(v)
	if t == "Color3" then return "#" .. string.upper(v:ToHex())
	elseif t == "UDim2" then return { r4(v.X.Scale), v.X.Offset, r4(v.Y.Scale), v.Y.Offset }
	elseif t == "UDim" then return { r4(v.Scale), v.Offset }
	elseif t == "Vector2" then return { r4(v.X), r4(v.Y) }
	elseif t == "Rect" then return { v.Min.X, v.Min.Y, v.Max.X, v.Max.Y }
	elseif t == "NumberRange" then return { v.Min, v.Max }
	elseif t == "EnumItem" then return v.Name
	elseif t == "ColorSequence" then
		local out = {}
		for _, k in v.Keypoints do table.insert(out, { r4(k.Time), "#" .. string.upper(k.Value:ToHex()) }) end
		return out
	elseif t == "NumberSequence" then
		local kp = v.Keypoints
		if #kp == 2 and kp[1].Value == kp[2].Value and kp[1].Envelope == 0 then return r4(kp[1].Value) end
		local out = {}
		for _, k in kp do table.insert(out, if k.Envelope ~= 0 then { r4(k.Time), r4(k.Value), r4(k.Envelope) } else { r4(k.Time), r4(k.Value) }) end
		return out
	elseif t == "Font" then
		local short = string.match(v.Family, "^rbxasset://fonts/families/(.+)%.json$")
		return { family = short or v.Family, weight = v.Weight.Name, style = v.Style.Name }
	elseif t == "number" then return r4(v)
	elseif t == "boolean" or t == "string" then return v
	end
	return nil
end
local defaults = {}
local function defaultOf(cls)
	if defaults[cls] == nil then local ok, inst = pcall(Instance.new, cls); defaults[cls] = if ok then inst else false end
	return defaults[cls] or nil
end
local count = 0
local function serialize(inst)
	local cls = inst.ClassName
	local list = PROPS[cls]
	if not list then return nil end
	if cls == "UIScale" and inst.Name == "FxScale" then return nil end
	count += 1
	assert(count <= 6000, "ScreenGui too large to pull (over 6000 instances)")
	local def = defaultOf(cls)
	local props = {}
	for _, k in list do
		local ok, v = pcall(function() return inst[k] end)
		if ok and v ~= nil then
			local e = encode(v)
			if e ~= nil then
				local same = false
				if def and not ALWAYS[k] then
					local ok2, dv = pcall(function() return def[k] end)
					if ok2 then same = HttpService:JSONEncode(encode(dv)) == HttpService:JSONEncode(e) end
				end
				if not same then props[k] = e end
			end
		end
	end
	local node = { ClassName = cls, Name = inst.Name, props = props }
	local attrs = {}
	for k, v in inst:GetAttributes() do
		if k == "RbxUI_Interactions" and type(v) == "string" then pcall(function() node.interactions = HttpService:JSONDecode(v) end)
		elseif k == "RbxUI_Hover" then node.buttonFx = node.buttonFx or {}; node.buttonFx.hover = v
		elseif k == "RbxUI_Press" then node.buttonFx = node.buttonFx or {}; node.buttonFx.press = v
		elseif not string.match(k, "^RbxUI_") and (type(v) == "string" or type(v) == "number" or type(v) == "boolean") then attrs[k] = v end
	end
	if next(attrs) then node.attributes = attrs end
	local kids = {}
	for _, c in inst:GetChildren() do local s = serialize(c); if s then table.insert(kids, s) end end
	if #kids > 0 then node.children = kids end
	return node
end
local guis, seen = {}, {}
local function add(g) if g and g:IsA("ScreenGui") and not seen[g] then seen[g] = true; table.insert(guis, g) end end
local names = __NAMES__
if #names == 0 then
	for _, item in game:GetService("Selection"):Get() do add(if item:IsA("ScreenGui") then item else item:FindFirstAncestorWhichIsA("ScreenGui")) end
	assert(#guis > 0, "Select a ScreenGui (or something inside one) in the Explorer, or pass names")
else
	for _, name in names do
		local g = StarterGui:FindFirstChild(name)
		assert(g, "No ScreenGui named " .. name .. " in StarterGui")
		add(g)
	end
end
local screens = {}
for _, g in guis do
	local s = serialize(g)
	if s then
		s.props.Enabled = nil
		local a = g:GetAttributes()
		s.design = { width = a.RbxUI_DesignW or 1280, height = a.RbxUI_DesignH or 720, autoScale = a.RbxUI_AutoScale == true }
		table.insert(screens, s)
	end
end
return HttpService:JSONEncode({ format = "rbxui", version = 1, name = guis[1].Name, screens = screens })"##;

pub const LIST_CODE: &str = r##"local out = {}
for _, g in game:GetService("StarterGui"):GetChildren() do
	if g:IsA("ScreenGui") then table.insert(out, string.format("%s (%d instances%s%s)", g.Name, #g:GetDescendants(), if g:GetAttribute("RbxUI_Native") then ", rbxui" else "", if g.Enabled then "" else ", disabled")) end
end
return if #out > 0 then table.concat(out, "\n") else "StarterGui has no ScreenGuis""##;

// ---------- contoh dan peta aset ----------

/// Contoh GUI yang dibundel bersama skill roblox-ui-studio.
pub fn list_examples() -> Vec<String> {
    crate::skills::bundled_names(EXAMPLES_DIR).into_iter().filter_map(|n| n.strip_suffix(".rbxui.json").map(String::from)).collect()
}

pub fn read_example(id: &str) -> R<String> {
    let lower = id.to_lowercase();
    let name = lower.strip_suffix(".rbxui.json").unwrap_or(&lower);
    let list = list_examples();
    check(list.iter().any(|n| n == name), &format!("Unknown example. Available: {}", list.join(", ")))?;
    let text = crate::skills::bundled_text(&format!("{EXAMPLES_DIR}/{name}.rbxui.json")).unwrap_or("{}");
    let doc: Value = serde_json::from_str(text)?;
    Ok(doc.to_string())
}

fn asset_file(store: &Store, project: &str) -> R<std::path::PathBuf> {
    Ok(store.project_dir(project)?.join("rbxui-assets.json"))
}

/// Gambar yang sudah diunggah per place: id lampiran -> rbxassetid (gambar yang sama cukup diunggah sekali).
pub fn asset_map(store: &Store, project: &str) -> R<Value> {
    let map = read_json(&asset_file(store, project)?, json!({}));
    Ok(if map.is_object() { map } else { json!({}) })
}

pub fn save_asset_map(store: &Store, project: &str, map: &Value) -> R<()> {
    atomic_write(&asset_file(store, project)?, map.to_string().as_bytes()).map_err(|e| ApiError::bad(format!("Cannot save rbxui-assets.json: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loose_json_reads_model_text_like_v1() {
        let v = loose_json("{ // c\n name: 'Shop', 'a': [1, 2 3,], b: True, c: None, d: -1.5e2, /* x */ e: {f: \"x\\ny\"} g: .5, }").unwrap();
        assert_eq!(v["name"], "Shop");
        assert_eq!(v["a"], json!([1, 2, 3]));
        assert_eq!((v["b"].clone(), v["c"].clone()), (json!(true), Value::Null));
        assert_eq!(v["d"].as_f64(), Some(-150.0));
        assert_eq!(v["e"]["f"], "x\ny");
        assert_eq!(v["g"].as_f64(), Some(0.5));
        let error = loose_json("{\"a\": 1 ; }").unwrap_err().message;
        assert!(error.starts_with("Expected \",\" or \"}\" at line 1, column 9"), "{error}");
        assert!(loose_json("{\"a\": \"open").unwrap_err().message.starts_with("Unclosed string"));
    }

    fn sample() -> Value {
        json!({ "ClassName": "ScreenGui", "Name": "ShopGui", "children": [
            { "ClassName": "Frame", "Name": "Window", "props": { "Size": [0, 500, 0, 300], "AnchorPoint": [0.3, 0.5], "BackgroundColor3": "red", "Bogus": 1 },
              "children": [
                { "ClassName": "UICorner", "Name": "UICorner", "props": { "CornerRadius": [0, 12] } },
                { "ClassName": "TextButton", "Name": "Close", "props": { "Size": [0, 30, 0, 30], "TextSize": 7, "Image": "x" },
                  "interactions": [{ "action": "close", "target": "Window" }, { "action": "spin", "target": "Nope" }] },
                { "ClassName": "ImageLabel", "Name": "Icon", "props": { "Image": "attachment:abcdef12-0000-4000-8000-000000000000", "ScaleType": "Fit" } },
                { "ClassName": "ImageLabel", "Name": "Icon", "props": { "Image": "rbxassetid://1" } }
              ] }
        ] })
    }

    #[test]
    fn parses_and_checks_documents_like_v1() {
        let (doc, warnings) = parse_doc(&json!(format!("```json\n{}\n```", sample()))).unwrap();
        assert_eq!(doc["name"], "ShopGui");
        assert_eq!(doc["screens"][0]["Name"], "ShopGui");
        assert!(
            warnings.iter().any(|w| w == "ShopGui.Window.Icon: duplicate name among siblings (scripts and interactions find objects by name)"),
            "{warnings:?}"
        );
        let checked = check_doc(&doc);
        let has = |list: &[String], text: &str| list.iter().any(|e| e == text);
        assert!(has(&checked.errors, "ShopGui.Window: Bogus: not a writable property of Frame"), "{:?}", checked.errors);
        assert!(has(&checked.errors, "ShopGui.Window: BackgroundColor3 = \"red\": expected \"#RRGGBB\""), "{:?}", checked.errors);
        assert!(has(&checked.errors, "ShopGui.Window.Close: Image: not a writable property of TextButton"), "{:?}", checked.errors);
        assert!(has(&checked.errors, "ShopGui.Window.Close: interaction action \"spin\" (open|close|toggle)"));
        assert!(has(&checked.errors, "ShopGui.Window.Close: interaction target \"Nope\" not found"));
        assert!(has(&checked.errors, "ShopGui.Window.Icon: duplicate sibling name"));
        assert!(!checked.errors.iter().any(|e| e.contains("target \"Window\"")));
        assert!(has(&checked.warnings, "ShopGui.Window: AnchorPoint should be 0, 0.5 or 1 on each axis"), "{:?}", checked.warnings);
        assert!(has(&checked.warnings, "ShopGui.Window.Close: TextSize 7 is too small to read (min 9)"));
        assert!(has(&checked.warnings, "ShopGui.Window.Close: button 30x30 px is a small touch target (aim for 44+ on the 1280x720 canvas)"));
        assert!(has(
            &checked.warnings,
            "ShopGui.Window: large panel with almost no content (4 items) — fill it like a finished game screen (header, tabs, cards/grid, prices, icons)"
        ));
        // Daftar ScreenGui dan nama yang tidak sah.
        assert_eq!(parse_doc(&json!([sample()])).unwrap().0["screens"].as_array().unwrap().len(), 1);
        assert!(parse_doc(&json!({ "ClassName": "ScreenGui", "Name": "bad/name" })).is_err());
        assert!(parse_doc(&json!("not json at all")).unwrap_err().message.starts_with("rbxui is not valid JSON"));
    }

    #[test]
    fn images_resolve_through_the_asset_map() {
        let (mut doc, _) = parse_doc(&sample()).unwrap();
        let refs = image_refs(&doc);
        assert_eq!(refs, vec!["x".to_string(), "attachment:abcdef12-0000-4000-8000-000000000000".to_string()]);
        assert_eq!(attachment_id_of(&refs[1]).as_deref(), Some("abcdef12-0000-4000-8000-000000000000"));
        assert_eq!(attachment_id_of("attachment:1734400000000-abcd1234.png").as_deref(), Some("1734400000000-abcd1234.png"));
        assert_eq!(
            attachment_id_of("C:\\Users\\a\\screens\\abcdef12-0000-4000-8000-000000000000.png").as_deref(),
            Some("abcdef12-0000-4000-8000-000000000000")
        );
        assert_eq!(attachment_id_of("x"), None);
        assert_eq!(attachment_id_of("attachment:../../x.png"), None);
        let map = json!({ "attachment:abcdef12-0000-4000-8000-000000000000": "rbxassetid://99" });
        assert_eq!(resolve_images(&mut doc, &map), vec!["x".to_string()]);
        assert_eq!(doc["screens"][0]["children"][0]["children"][2]["props"]["Image"], "rbxassetid://99");
        assert_eq!(doc["screens"][0]["children"][0]["children"][1]["props"]["Image"], "");
        assert_eq!(doc["screens"][0]["children"][0]["children"][3]["props"]["Image"], "rbxassetid://1");
    }

    #[test]
    fn luau_and_examples() {
        let (doc, _) = parse_doc(&sample()).unwrap();
        let code = install_code(&doc).unwrap();
        assert!(code.contains("local DOC = HttpService:JSONDecode([==[{"));
        assert!(code.contains("\"ScreenInsets\":\"DeviceSafeInsets\""));
        assert!(code.contains("for _, name in ipairs({ \"ShopGui\" })"));
        assert!(code.contains("RbxUINative") && code.ends_with("return message"));
        assert!(!code.contains("__DOC__") && !code.contains("__FORCED__"));
        let mut bad = doc.clone();
        bad["screens"][0]["children"][0]["props"]["Name"] = json!("]==]");
        assert!(install_code(&bad).is_err());
        assert!(pull_code(&["A".into(), "B".into()]).contains("local names = { \"A\", \"B\" }"));
        assert!(pull_code(&[]).contains("local names = {  }"));
        assert!(LIST_CODE.contains("table.concat(out, \"\\n\")"));
        let examples = list_examples();
        assert!(examples.contains(&"shop".to_string()) && examples.len() >= 10, "{examples:?}");
        let shop: Value = serde_json::from_str(&read_example("Shop.rbxui.json").unwrap()).unwrap();
        assert!(shop["screens"].is_array());
        assert!(read_example("nope").unwrap_err().message.starts_with("Unknown example. Available: "));
        // Semua contoh bawaan lolos pemeriksaan tanpa error.
        for id in examples {
            let (doc, _) = parse_doc(&json!(read_example(&id).unwrap())).unwrap();
            let checked = check_doc(&doc);
            assert!(checked.errors.is_empty(), "{id}: {:?}", checked.errors);
        }
    }

    /// Hasil cek harus sama persis dengan rbxui.mjs v1 (fixture dibuat dengan node dari v1).
    #[test]
    fn check_matches_v1_output() {
        let fixture: Value = serde_json::from_str(include_str!("../tests/fixtures/v1_rbxui_check.json")).unwrap();
        let sorted = |v: &Value| {
            let mut list: Vec<String> = v.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect();
            list.sort();
            list
        };
        for (file, expected) in fixture.as_object().unwrap() {
            let input = if file == "sample" { sample() } else { json!(crate::skills::bundled_text(&format!("{EXAMPLES_DIR}/{file}")).unwrap()) };
            let (doc, mut warnings) = parse_doc(&input).unwrap();
            let checked = check_doc(&doc);
            warnings.extend(checked.warnings);
            let mut errors = checked.errors;
            errors.sort();
            warnings.sort();
            assert_eq!(errors, sorted(&expected["errors"]), "{file}");
            assert_eq!(warnings, sorted(&expected["warnings"]), "{file}");
            assert_eq!(json!(image_refs(&doc)), expected["refs"], "{file}");
        }
    }
}
