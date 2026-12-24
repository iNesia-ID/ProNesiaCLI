//! Spesifikasi sebelum membangun: AI menulis ukuran yang direncanakan (W x H x D studs, jumlah part, letak dasar),
//! lalu inspect_build membandingkannya dengan laporan Build.report dan menyebut selisih yang perlu diperbaiki.
//! Laporan dibaca dari teksnya ("size 12 x 9 x 10 studs", "37 parts", "bottom at y=0"), jadi Build kit v1 tetap sama.
use crate::util::*;
use serde_json::{json, Value};

/// Angka dari laporan Build.report.
#[derive(Debug, PartialEq)]
pub struct Measured {
    pub size: [f64; 3],
    pub parts: u64,
    pub bottom: f64,
}

fn number_after<'a>(text: &'a str, marker: &str) -> Option<&'a str> {
    text.find(marker).map(|i| &text[i + marker.len()..])
}

fn leading_number(text: &str) -> Option<f64> {
    let end = text.char_indices().find(|(i, c)| !(c.is_ascii_digit() || *c == '.' || (*i == 0 && *c == '-'))).map(|(i, _)| i).unwrap_or(text.len());
    // "0.5. Groups": titik akhir kalimat bukan bagian angka.
    text[..end].trim_end_matches('.').parse().ok()
}

/// Baca ukuran, jumlah part dan letak dasar dari laporan. None kalau laporannya tidak berbentuk Build.report.
pub fn measure(report: &str) -> Option<Measured> {
    let size_text = number_after(report, " parts, size ")?;
    let dims: Vec<f64> = size_text.split(" studs").next()?.split(" x ").filter_map(|n| n.trim().parse().ok()).collect();
    if dims.len() != 3 {
        return None;
    }
    let before = &report[..report.find(" parts, size ")?];
    let parts = before.rsplit(' ').next()?.parse().ok()?;
    let bottom = number_after(report, "bottom at y=").and_then(leading_number)?;
    Some(Measured { size: [dims[0], dims[1], dims[2]], parts, bottom })
}

fn three(value: &Value) -> R<Option<[f64; 3]>> {
    if value.is_null() {
        return Ok(None);
    }
    let list: Vec<f64> = match value {
        Value::Array(items) => items.iter().filter_map(Value::as_f64).collect(),
        Value::String(text) => text.split(|c: char| c == 'x' || c == 'X' || c == ',' || c.is_whitespace()).filter_map(|n| n.trim().parse().ok()).collect(),
        _ => vec![],
    };
    check(list.len() == 3 && list.iter().all(|n| *n > 0.0 && n.is_finite()), "expect.size must be [width, height, depth] in studs, e.g. [12, 9, 10]")?;
    Ok(Some([list[0], list[1], list[2]]))
}

/// Bandingkan laporan dengan rencana. Mengembalikan {matches, checks: [..], fix: [..]}.
/// expect = { size: [W,H,D], tolerance: 0.15 (bagian dari ukuran), parts: [min,max] atau angka, bottom: y }
pub fn compare(report: &str, expect: &Value) -> R<Value> {
    check(expect.is_object(), "expect must be an object, e.g. {\"size\": [12, 9, 10]}")?;
    let measured = measure(report).ok_or_else(|| ApiError::bad("The model report has no size to compare (empty model?)"))?;
    let tolerance = expect["tolerance"].as_f64().unwrap_or(0.15).clamp(0.01, 1.0);
    let mut checks = Vec::new();
    let mut fix = Vec::new();
    if let Some(size) = three(&expect["size"])? {
        for (axis, (got, want)) in ["width (X)", "height (Y)", "depth (Z)"].iter().zip(measured.size.iter().zip(size.iter())) {
            let off = (got - want) / want;
            let line = format!("{axis}: {got} studs, planned {want} ({:+.0}%)", off * 100.0);
            if off.abs() > tolerance {
                fix.push(format!("{axis} is {got} studs but should be about {want}: {}", if off > 0.0 { "too big" } else { "too small" }));
            }
            checks.push(line);
        }
        // Ukuran tertukar (misalnya lebar dan dalam) sering terjadi saat model diputar.
        let mut got_sorted = measured.size;
        let mut want_sorted = size;
        got_sorted.sort_by(f64::total_cmp);
        want_sorted.sort_by(f64::total_cmp);
        let swapped = !fix.is_empty() && got_sorted.iter().zip(want_sorted.iter()).all(|(g, w)| ((g - w) / w).abs() <= tolerance);
        if swapped {
            fix.push(
                "The sizes match in another order: the model is probably rotated (width and depth swapped). Turn it, or check which side is the front (-Z)."
                    .into(),
            );
        }
    }
    let range = match &expect["parts"] {
        Value::Number(n) => n.as_u64().map(|n| (n, n)),
        Value::Array(pair) if pair.len() == 2 => match (pair[0].as_u64(), pair[1].as_u64()) {
            (Some(a), Some(b)) => Some((a.min(b), a.max(b))),
            _ => None,
        },
        Value::Null => None,
        _ => return Err(ApiError::bad("expect.parts must be a number or [min, max]")),
    };
    if let Some((low, high)) = range {
        checks.push(format!("parts: {} (planned {})", measured.parts, if low == high { low.to_string() } else { format!("{low}-{high}") }));
        if measured.parts < low {
            fix.push(format!("Only {} parts, fewer than the {low} planned: details are missing.", measured.parts));
        } else if measured.parts > high {
            fix.push(format!("{} parts, more than the {high} planned: merge or remove details.", measured.parts));
        }
    }
    if let Some(bottom) = expect["bottom"].as_f64() {
        checks.push(format!("bottom: y={} (planned y={bottom})", measured.bottom));
        if (measured.bottom - bottom).abs() > 0.25 {
            fix.push(format!(
                "The bottom is at y={} but should be at y={bottom}: move the model {} by {:.2} studs so it {}.",
                measured.bottom,
                if measured.bottom > bottom { "down" } else { "up" },
                (measured.bottom - bottom).abs(),
                if measured.bottom > bottom { "does not float" } else { "is not sunk into the ground" }
            ));
        }
    }
    check(!checks.is_empty(), "expect needs size, parts or bottom")?;
    Ok(json!({ "matches": fix.is_empty(), "checks": checks, "fix": fix }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPORT: &str = "Model 'Rumah': 37 parts, size 12.5 x 9 x 10 studs (W x H x D; a player is 5 tall), bottom at y=0.5. Groups: Walls 4, Roof 6; loose parts: 0. Materials: Brick 30, Wood 7. Colors: 4. Issues: none";

    #[test]
    fn reads_the_build_report() {
        assert_eq!(measure(REPORT), Some(Measured { size: [12.5, 9.0, 10.0], parts: 37, bottom: 0.5 }));
        assert_eq!(measure("Model 'X' has no parts. Issues: EMPTY"), None);
        let negative = REPORT.replace("bottom at y=0.5", "bottom at y=-2.3");
        assert_eq!(measure(&negative).unwrap().bottom, -2.3);
    }

    #[test]
    fn a_build_within_tolerance_matches() {
        let out = compare(REPORT, &json!({ "size": [12, 9, 10], "parts": [20, 60] })).unwrap();
        assert_eq!(out["matches"], true, "{out}");
        assert_eq!(out["checks"][0], "width (X): 12.5 studs, planned 12 (+4%)");
    }

    #[test]
    fn differences_are_listed_as_fixes() {
        let out = compare(REPORT, &json!({ "size": "20x9x10", "parts": 80, "bottom": 0 })).unwrap();
        assert_eq!(out["matches"], false);
        let fix = out["fix"].to_string();
        assert!(fix.contains("width (X) is 12.5 studs but should be about 20: too small"), "{fix}");
        assert!(fix.contains("fewer than the 80 planned"), "{fix}");
        assert!(fix.contains("move the model down by 0.50 studs"), "{fix}");
    }

    #[test]
    fn swapped_width_and_depth_is_recognised() {
        let out = compare(REPORT, &json!({ "size": [10, 9, 12.5] })).unwrap();
        assert!(out["fix"].to_string().contains("probably rotated"), "{out}");
    }

    #[test]
    fn bad_expectations_are_refused() {
        assert!(compare(REPORT, &json!({ "size": [12, 9] })).is_err());
        assert!(compare(REPORT, &json!({})).is_err());
        assert!(compare(REPORT, &json!("big")).is_err());
        assert!(compare("Model 'X' has no parts. Issues: EMPTY", &json!({ "size": [1, 1, 1] })).is_err());
    }
}
