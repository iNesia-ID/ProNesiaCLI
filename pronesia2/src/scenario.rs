//! Tes skenario: langkah-langkah yang dijalankan bot pemain selama playtest (jalan ke suatu tempat, tekan tombol,
//! jalankan kode di server atau client) dengan cek yang lulus atau gagal. Skenario bisa disimpan per place lalu
//! dijalankan ulang setelah perubahan, seperti tes otomatis.
//!
//! Semua langkah berjalan lewat server MCP bawaan Roblox Studio: execute_luau dengan datamodel Server atau Client,
//! dan beberapa tool input pemain (keyboard, mouse, navigasi karakter). Modul ini memegang bagian yang bisa dites
//! tanpa Studio: membaca langkah, membungkus kode, membaca hasilnya, dan menyimpan skenario.

use crate::store::Store;
use crate::util::*;
use serde_json::{json, Value};

const FILE: &str = "scenarios.json";
pub const MARK: &str = "PNX_SCENARIO";
pub const MAX_STEPS: usize = 40;
pub const MAX_SECONDS: u64 = 110;
/// Tool Studio yang boleh dipanggil dari langkah "studio": input pemain dan alat lihat saja, bukan yang mengubah place.
pub const STUDIO_TOOLS: &[&str] = &["user_keyboard_input", "user_mouse_input", "character_navigation", "screen_capture", "get_studio_state"];

#[derive(Debug, Clone, PartialEq)]
pub enum Side {
    Server,
    Client,
}

impl Side {
    pub fn name(&self) -> &'static str {
        match self {
            Side::Server => "Server",
            Side::Client => "Client",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Wait(f64),
    Run { side: Side, code: String },
    Expect { side: Side, code: String },
    WaitUntil { side: Side, code: String, timeout: f64 },
    WalkTo { target: Value, timeout: f64 },
    Studio { tool: String, args: Value },
    Screenshot,
}

fn side(value: &Value) -> R<Side> {
    match value.as_str().unwrap_or("server").to_ascii_lowercase().as_str() {
        "server" => Ok(Side::Server),
        "client" => Ok(Side::Client),
        other => Err(ApiError::bad(format!("on must be \"server\" or \"client\", not \"{other}\""))),
    }
}

fn code(step: &Value, index: usize) -> R<String> {
    let code = step["code"].as_str().unwrap_or("").trim();
    check(!code.is_empty(), &format!("Step {}: code is required", index + 1))?;
    Ok(code.to_string())
}

fn seconds(value: &Value, default: f64, max: f64) -> f64 {
    value.as_f64().unwrap_or(default).clamp(0.1, max)
}

/// Baca dan periksa langkah skenario. Pesan galat menyebut nomor langkah supaya AI bisa memperbaikinya.
pub fn parse(steps: &Value) -> R<Vec<Step>> {
    let list = steps.as_array().ok_or_else(|| ApiError::bad("steps must be a list"))?;
    check(!list.is_empty(), "steps is empty")?;
    check(list.len() <= MAX_STEPS, &format!("At most {MAX_STEPS} steps per scenario"))?;
    list.iter()
        .enumerate()
        .map(|(i, step)| {
            let kind = step["do"].as_str().unwrap_or("");
            Ok(match kind {
                "wait" => Step::Wait(seconds(&step["seconds"], 1.0, 30.0)),
                "server" => Step::Run { side: Side::Server, code: code(step, i)? },
                "client" => Step::Run { side: Side::Client, code: code(step, i)? },
                "expect" => Step::Expect { side: side(&step["on"])?, code: code(step, i)? },
                "wait_until" => Step::WaitUntil { side: side(&step["on"])?, code: code(step, i)?, timeout: seconds(&step["timeout"], 10.0, 60.0) },
                "walk_to" => {
                    let target = step["target"].clone();
                    let ok = target.as_str().map(|s| !s.trim().is_empty()).unwrap_or(false)
                        || target.as_array().map(|a| a.len() == 3 && a.iter().all(|n| n.is_number())).unwrap_or(false);
                    check(ok, &format!("Step {}: walk_to needs target = an instance path or [x, y, z]", i + 1))?;
                    Step::WalkTo { target, timeout: seconds(&step["timeout"], 15.0, 60.0) }
                }
                "studio" => {
                    let tool = step["tool"].as_str().unwrap_or("").trim().to_string();
                    check(STUDIO_TOOLS.contains(&tool.as_str()), &format!("Step {}: studio tool must be one of {}", i + 1, STUDIO_TOOLS.join(", ")))?;
                    let args = if step["args"].is_object() { step["args"].clone() } else { json!({}) };
                    Step::Studio { tool, args }
                }
                "screenshot" => Step::Screenshot,
                other => {
                    return Err(ApiError::bad(format!(
                        "Step {}: unknown do \"{other}\" (use wait, server, client, expect, wait_until, walk_to, studio or screenshot)",
                        i + 1
                    )))
                }
            })
        })
        .collect()
}

/// Kode yang dijalankan execute_luau: kode pengguna di dalam pcall, hasilnya satu baris JSON bertanda `nonce`.
/// Baris itu dikembalikan dan juga dicetak, karena tidak pasti execute_luau menampilkan nilai kembali.
pub fn wrap(code: &str, nonce: &str) -> String {
    format!(
        "local __pnxOk, __pnxValue = pcall(function()\n{code}\nend)\n\
         local __pnxText = if __pnxValue == nil then \"nil\" else tostring(__pnxValue)\n\
         local __pnxLine = \"{MARK} {nonce} \" .. game:GetService(\"HttpService\"):JSONEncode({{ ok = __pnxOk, truthy = __pnxOk and __pnxValue ~= nil and __pnxValue ~= false, value = string.sub(__pnxText, 1, 400) }})\n\
         print(__pnxLine)\n\
         return __pnxLine\n"
    )
}

#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub ok: bool,
    pub truthy: bool,
    pub value: String,
}

/// Cari baris hasil bertanda `nonce` di teks hasil execute_luau atau di Output.
pub fn read(text: &str, nonce: &str) -> Option<Outcome> {
    let key = format!("{MARK} {nonce} ");
    let start = text.find(&key)? + key.len();
    let rest = &text[start..];
    let end = rest.find('\n').unwrap_or(rest.len());
    let line = rest[..end].trim().trim_end_matches('"');
    let line = line.replace("\\\"", "\"");
    let v: Value = serde_json::from_str(line.trim()).ok()?;
    Some(Outcome { ok: v["ok"] == true, truthy: v["truthy"] == true, value: v["value"].as_str().unwrap_or("").to_string() })
}

/// Baris tanda hasil tidak perlu dilihat pengguna atau AI di Output.
pub fn is_marker(line: &str) -> bool {
    line.contains(MARK)
}

fn walk_target(target: &Value) -> String {
    match target.as_array() {
        Some(a) => format!("Vector3.new({}, {}, {})", a[0], a[1], a[2]),
        None => {
            let path = target.as_str().unwrap_or("").trim();
            let parts: Vec<String> = path.split('.').filter(|p| !p.is_empty()).map(|p| format!("{:?}", p)).collect();
            format!(
                "(function()\n\tlocal node: Instance? = game\n\tfor _, name in {{ {} }} do\n\t\tif node == game and name == \"game\" then continue end\n\t\tnode = (node :: Instance):FindFirstChild(name)\n\t\tif not node then error(\"Not found: \" .. {:?}) end\n\tend\n\tif (node :: Instance):IsA(\"BasePart\") then return (node :: BasePart).Position end\n\tif (node :: Instance):IsA(\"Model\") then return (node :: Model):GetPivot().Position end\n\terror({:?} .. \" is not a part or model\")\nend)()",
                parts.join(", "),
                path,
                path
            )
        }
    }
}

/// Satu langkah jalan (client): perintahkan Humanoid:MoveTo lagi dan kembalikan jarak datar ke tujuan.
/// Rust mengulanginya sampai dekat atau waktu habis, jadi kode ini tidak pernah menunggu lama.
pub fn walk_code(target: &Value) -> String {
    format!(
        "local player = game:GetService(\"Players\").LocalPlayer\n\
         local character = player and player.Character\n\
         local humanoid = character and character:FindFirstChildOfClass(\"Humanoid\")\n\
         local root = character and character:FindFirstChild(\"HumanoidRootPart\")\n\
         if not humanoid or not root then error(\"The player's character has not spawned\") end\n\
         local goal = {}\n\
         humanoid:MoveTo(goal)\n\
         local offset = goal - (root :: BasePart).Position\n\
         return math.floor(Vector3.new(offset.X, 0, offset.Z).Magnitude * 10) / 10",
        walk_target(target)
    )
}

pub const CHARACTER_READY: &str = "local player = game:GetService(\"Players\").LocalPlayer\n\
return player ~= nil and player.Character ~= nil and player.Character:FindFirstChildOfClass(\"Humanoid\") ~= nil and player.Character:FindFirstChild(\"HumanoidRootPart\") ~= nil";

/// Argumen execute_luau untuk datamodel tertentu: nama dan nilai diambil dari skema tool Studio kalau ada.
pub fn luau_args(schema: Option<&Value>, code: &str, side: &Side) -> Value {
    let props = schema.and_then(|s| s["properties"].as_object().cloned()).unwrap_or_default();
    let mut args = json!({ "code": code });
    let mut key = "datamodel_type".to_string();
    let mut value = json!(side.name());
    for (name, prop) in &props {
        if let Some(options) = prop["enum"].as_array() {
            if let Some(found) = options.iter().find(|o| o.as_str().map(|s| s.eq_ignore_ascii_case(side.name())).unwrap_or(false)) {
                key = name.clone();
                value = found.clone();
            }
        }
    }
    if !props.is_empty() && !props.contains_key("code") {
        if let Some((name, _)) = props.iter().find(|(n, p)| p["type"] == "string" && n.to_lowercase().contains("code") || n.as_str() == "source") {
            args = json!({ name.clone(): code });
        }
    }
    args[key] = value;
    args
}

pub fn summary_line(name: &str, results: &[Value]) -> String {
    let passed = results.iter().filter(|r| r["status"] == "pass").count();
    let failed = results.iter().filter(|r| r["status"] == "fail" || r["status"] == "error").count();
    let skipped = results.iter().filter(|r| r["status"] == "skipped").count();
    let label = if name.is_empty() { "Scenario".to_string() } else { format!("Scenario \"{name}\"") };
    let mut line = format!("{label}: {} ({passed} passed, {failed} failed", if failed == 0 { "PASSED" } else { "FAILED" });
    if skipped > 0 {
        line.push_str(&format!(", {skipped} skipped"));
    }
    line.push(')');
    line
}

fn file(store: &Store, project: &str) -> R<std::path::PathBuf> {
    Ok(store.project_dir(project)?.join(FILE))
}

pub fn all(store: &Store, project: &str) -> R<Value> {
    let value = read_json(&file(store, project)?, json!({}));
    Ok(if value.is_object() { value } else { json!({}) })
}

fn write(store: &Store, project: &str, value: &Value) -> R<()> {
    Ok(write_json(&file(store, project)?, value)?)
}

pub fn valid_name(name: &str) -> R<String> {
    let name = name.trim();
    check(!name.is_empty() && name.chars().count() <= 60, "Scenario name must be 1 to 60 characters")?;
    check(!name.chars().any(|c| c.is_control()), "Scenario name has invalid characters")?;
    Ok(name.to_string())
}

pub fn save(store: &Store, project: &str, name: &str, description: &str, steps: &Value) -> R<()> {
    let name = valid_name(name)?;
    parse(steps)?;
    let mut list = all(store, project)?;
    let last = list[&name]["lastRun"].clone();
    list[&name] = json!({ "description": description, "steps": steps, "lastRun": last });
    write(store, project, &list)
}

pub fn get(store: &Store, project: &str, name: &str) -> R<Value> {
    let list = all(store, project)?;
    let found = list.get(name.trim()).cloned().filter(|v| v.is_object());
    found.ok_or_else(|| {
        let names: Vec<&String> = list.as_object().map(|m| m.keys().collect()).unwrap_or_default();
        ApiError::bad(if names.is_empty() {
            format!("No saved scenario \"{name}\" (none saved yet)")
        } else {
            format!("No saved scenario \"{name}\". Saved: {}", names.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", "))
        })
    })
}

pub fn record(store: &Store, project: &str, name: &str, passed: usize, failed: usize, at: i64) -> R<()> {
    let mut list = all(store, project)?;
    if list[name].is_object() {
        list[name]["lastRun"] = json!({ "at": at, "passed": passed, "failed": failed });
        write(store, project, &list)?;
    }
    Ok(())
}

pub fn remove(store: &Store, project: &str, name: &str) -> R<bool> {
    let mut list = all(store, project)?;
    let removed = list.as_object_mut().map(|m| m.remove(name.trim()).is_some()).unwrap_or(false);
    if removed {
        write(store, project, &list)?;
    }
    Ok(removed)
}

/// Ringkasan untuk daftar: nama, keterangan, jumlah langkah, hasil terakhir.
pub fn listing(store: &Store, project: &str) -> R<Vec<Value>> {
    let list = all(store, project)?;
    let mut out: Vec<Value> = list
        .as_object()
        .map(|m| {
            m.iter()
                .map(|(name, s)| {
                    json!({ "name": name, "description": s["description"], "steps": s["steps"].as_array().map_or(0, |a| a.len()), "lastRun": s["lastRun"] })
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_steps_and_reports_the_bad_one() {
        let steps = json!([
            { "do": "wait", "seconds": 2 },
            { "do": "walk_to", "target": "Workspace.Shop.Door" },
            { "do": "walk_to", "target": [10, 3, -4] },
            { "do": "studio", "tool": "user_keyboard_input", "args": { "actions": [] } },
            { "do": "expect", "on": "client", "code": "return true" },
            { "do": "wait_until", "code": "return workspace:GetAttribute('Ready')", "timeout": 5 },
            { "do": "screenshot" }
        ]);
        let parsed = parse(&steps).unwrap();
        assert_eq!(parsed.len(), 7);
        assert_eq!(parsed[0], Step::Wait(2.0));
        assert!(matches!(&parsed[4], Step::Expect { side: Side::Client, .. }));
        assert!(matches!(&parsed[5], Step::WaitUntil { side: Side::Server, timeout, .. } if *timeout == 5.0));

        let e = parse(&json!([{ "do": "wait" }, { "do": "expect" }])).unwrap_err();
        assert!(e.message.contains("Step 2"), "{}", e.message);
        let e = parse(&json!([{ "do": "studio", "tool": "insert_asset" }])).unwrap_err();
        assert!(e.message.contains("user_keyboard_input"), "{}", e.message);
        let e = parse(&json!([{ "do": "walk_to", "target": [1, 2] }])).unwrap_err();
        assert!(e.message.contains("walk_to"), "{}", e.message);
        assert!(parse(&json!([{ "do": "fly" }])).unwrap_err().message.contains("unknown do"));
    }

    #[test]
    fn reads_the_marked_result_from_text_or_console() {
        let nonce = "n1";
        let text = format!("{MARK} n1 {{\"ok\":true,\"truthy\":false,\"value\":\"3\"}}");
        assert_eq!(read(&text, nonce), Some(Outcome { ok: true, truthy: false, value: "3".into() }));
        // Dicetak di Output dengan awalan, atau dikembalikan sebagai string berkutip.
        let console = format!("12:00:01 hello\n12:00:02 {MARK} n1 {{\"ok\":false,\"truthy\":false,\"value\":\"Script:2: boom\"}}\nnext");
        assert_eq!(read(&console, nonce).unwrap().value, "Script:2: boom");
        let quoted = format!("\"{MARK} n1 {{\\\"ok\\\":true,\\\"truthy\\\":true,\\\"value\\\":\\\"true\\\"}}\"");
        assert!(read(&quoted, nonce).unwrap().truthy);
        assert_eq!(read(&text, "other"), None);
    }

    #[test]
    fn wrapped_code_keeps_the_user_code_and_marks_the_line() {
        let code = wrap("return workspace.Coins.Value > 0", "abc");
        assert!(code.contains("return workspace.Coins.Value > 0\nend)"));
        assert!(code.contains(&format!("\"{MARK} abc \"")));
        let walk = walk_code(&json!("Workspace.Shop.Door"));
        assert!(walk.contains("\"Workspace\", \"Shop\", \"Door\""));
        assert!(walk_code(&json!([1, 2.5, 3])).contains("Vector3.new(1, 2.5, 3)"));
    }

    #[test]
    fn execute_luau_args_follow_the_studio_schema() {
        let schema = json!({ "properties": { "code": { "type": "string" }, "datamodel_type": { "type": "string", "enum": ["Edit", "Client", "Server"] }, "studio_id": { "type": "string" } } });
        assert_eq!(luau_args(Some(&schema), "x", &Side::Client), json!({ "code": "x", "datamodel_type": "Client" }));
        let other = json!({ "properties": { "source": { "type": "string" }, "context": { "type": "string", "enum": ["edit", "server", "client"] } } });
        assert_eq!(luau_args(Some(&other), "x", &Side::Server), json!({ "source": "x", "context": "server" }));
        assert_eq!(luau_args(None, "x", &Side::Server), json!({ "code": "x", "datamodel_type": "Server" }));
    }

    #[test]
    fn saves_lists_records_and_removes() {
        let dir = std::env::temp_dir().join(format!("pnx-scenario-{}", std::process::id()));
        let store = Store::open(&dir).unwrap();
        let steps = json!([{ "do": "expect", "code": "return true" }]);
        save(&store, "place_1", "Beli pedang", "Toko", &steps).unwrap();
        record(&store, "place_1", "Beli pedang", 1, 0, 5).unwrap();
        save(&store, "place_1", "Beli pedang", "Toko baru", &steps).unwrap();
        let list = listing(&store, "place_1").unwrap();
        assert_eq!(list[0]["description"], "Toko baru");
        assert_eq!(list[0]["lastRun"]["passed"], 1);
        assert!(get(&store, "place_1", "Tidak ada").unwrap_err().message.contains("Beli pedang"));
        assert!(remove(&store, "place_1", "Beli pedang").unwrap());
        assert!(listing(&store, "place_1").unwrap().is_empty());
        assert!(save(&store, "place_1", "x", "", &json!([{ "do": "nope" }])).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn summary_counts() {
        let r = vec![json!({ "status": "pass" }), json!({ "status": "fail" }), json!({ "status": "skipped" })];
        assert_eq!(summary_line("Toko", &r), "Scenario \"Toko\": FAILED (1 passed, 1 failed, 1 skipped)");
        assert_eq!(summary_line("", &r[..1]), "Scenario: PASSED (1 passed, 0 failed)");
    }
}
