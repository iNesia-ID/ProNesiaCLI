//! Audit keamanan dan performa sekali klik: `assets/audit.luau` memeriksa semua script di Studio (hanya membaca)
//! dengan pola yang sering menjadi lubang keamanan (remote tanpa validasi, client mengirim harga, backdoor model
//! gratis), kehilangan data (DataStore tanpa pcall atau BindToClose) atau lag (kerja tiap frame, loop wait()).
//! Di sini temuan diurutkan dan disusun menjadi laporan per script dan baris.
use serde_json::{json, Value};

pub const CODE: &str = include_str!("assets/audit.luau");

fn rank(severity: &str) -> u8 {
    match severity {
        "high" => 0,
        "medium" => 1,
        _ => 2,
    }
}

/// Laporan dari hasil audit di Studio: {text, findings (urut tingkat), counts}.
pub fn report(data: &Value) -> Value {
    let mut findings: Vec<Value> = data["findings"].as_array().cloned().unwrap_or_default();
    findings.sort_by_key(|f| (rank(f["severity"].as_str().unwrap_or("")), f["path"].to_string(), f["line"].as_u64().unwrap_or(0)));
    let count = |level: &str| findings.iter().filter(|f| f["severity"] == level).count();
    let (high, medium, low) = (count("high"), count("medium"), count("low"));
    let scanned = data["scanned"].as_u64().unwrap_or(0);
    let mut lines = vec![if findings.is_empty() {
        format!("Audit of {scanned} scripts: nothing found by the security, data and performance checks.")
    } else {
        format!(
            "Audit of {scanned} scripts: {high} high, {medium} medium, {low} low. These are patterns to check, not proof: read each script at its line, fix real problems at the root, and say which ones are not real."
        )
    }];
    for (title, level) in [("High (security, exploits, backdoors)", "high"), ("Medium (data loss, lag)", "medium"), ("Low", "low")] {
        let group: Vec<&Value> = findings.iter().filter(|f| f["severity"] == level).collect();
        if group.is_empty() {
            continue;
        }
        lines.push(format!("\n{title}:"));
        for f in group {
            let path: Vec<&str> = f["path"].as_array().map(|p| p.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            lines.push(format!("- {} line {} [{}]: {}", path.join("/"), f["line"], f["rule"].as_str().unwrap_or(""), f["message"].as_str().unwrap_or("")));
        }
    }
    if data["truncated"] == true {
        lines.push("\n(The audit stopped early: too many scripts or findings.)".into());
    }
    json!({ "text": lines.join("\n"), "findings": findings, "counts": { "high": high, "medium": medium, "low": low }, "scanned": scanned })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn findings_are_sorted_and_grouped() {
        let data = json!({ "scanned": 3, "truncated": false, "findings": [
            { "path": ["Workspace", "Lava"], "line": 1, "severity": "low", "rule": "touched-debounce", "message": "Touched fires many times" },
            { "path": ["ServerScriptService", "Shop"], "line": 1, "severity": "high", "rule": "remote-validation", "message": "never checks the arguments" },
            { "path": ["ServerScriptService", "Data"], "line": 2, "severity": "medium", "rule": "datastore-pcall", "message": "GetAsync is not inside pcall" }
        ] });
        let out = report(&data);
        assert_eq!(out["counts"], json!({ "high": 1, "medium": 1, "low": 1 }));
        assert_eq!(out["findings"][0]["rule"], "remote-validation");
        let text = out["text"].as_str().unwrap();
        assert!(text.starts_with("Audit of 3 scripts: 1 high, 1 medium, 1 low."));
        assert!(text.contains("- ServerScriptService/Shop line 1 [remote-validation]: never checks the arguments"));
        assert!(text.find("High").unwrap() < text.find("Medium").unwrap());
        assert!(report(&json!({ "scanned": 5, "findings": [] }))["text"].as_str().unwrap().contains("nothing found"));
    }
}
