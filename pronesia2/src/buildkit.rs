//! Build kit 3D, sama dengan bridge/buildkit.mjs v1: pustaka Luau `Build` (bridge/buildkit.luau) yang dimuat di depan
//! kode run_luau kalau kode memakai `Build.`, laporan mutu model (inspect_build) dan aturan membangun untuk prompt.
use std::sync::OnceLock;

const SOURCE: &str = include_str!("../../bridge/buildkit.luau");

/// Satu baris Luau tanpa komentar, sama dengan packLuau v1 (komentar `--` dibuang per baris, baris kosong dilewati).
pub fn pack_luau(source: &str) -> String {
    source
        .lines()
        .map(|line| match line.find("--") {
            Some(at) => line[..at].trim(),
            None => line.trim(),
        })
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn kit() -> &'static str {
    static KIT: OnceLock<String> = OnceLock::new();
    KIT.get_or_init(|| pack_luau(SOURCE))
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Posisi kata utuh `word` (batas kata di depan) di `code`, diikuti spasi lalu salah satu `next`.
fn has_word_then(code: &str, word: &str, next: &[char], before: Option<&str>) -> bool {
    let mut from = 0;
    while let Some(found) = code[from..].find(word) {
        let at = from + found;
        from = at + word.len();
        if code[..at].chars().next_back().is_some_and(word_char) {
            continue;
        }
        if let Some(prefix) = before {
            // `local` + spasi (minimal satu) tepat sebelum kata ini, juga dengan batas kata.
            let head = code[..at].trim_end_matches(char::is_whitespace);
            if head.len() == at || !head.ends_with(prefix) || head[..head.len() - prefix.len()].chars().next_back().is_some_and(word_char) {
                continue;
            }
        }
        let rest = code[from..].trim_start_matches(char::is_whitespace);
        if rest.starts_with(next) {
            return true;
        }
    }
    false
}

/// Sama dengan usesBuildKit v1: `\bBuild\s*[.:]` dan bukan `\blocal\s+Build\s*=`.
pub fn uses_build_kit(code: &str) -> bool {
    has_word_then(code, "Build", &['.', ':'], None) && !has_word_then(code, "Build", &['='], Some("local"))
}

/// Kode dengan Build kit di depannya kalau kode memakai `Build.` (withBuildKit v1).
pub fn with_build_kit(code: &str) -> String {
    if uses_build_kit(code) {
        format!("{} {code}", kit())
    } else {
        code.to_string()
    }
}

/// String Luau dengan escape desimal saja (aman untuk nama instance apa pun), sama dengan luauString v1.
pub fn luau_string(value: &str) -> String {
    let mut out = String::from("\"");
    for b in value.bytes() {
        if (32..127).contains(&b) && b != b'"' && b != b'\\' {
            out.push(b as char);
        } else {
            out.push_str(&format!("\\{b:03}"));
        }
    }
    out.push('"');
    out
}

/// Kode laporan mutu model (hanya membaca): path nama persis, atau seleksi Studio kalau path kosong. Sama dengan inspectCode v1.
pub fn inspect_code(path: &[String]) -> String {
    let find = if path.is_empty() {
        "local target = game:GetService(\"Selection\"):Get()[1] or error(\"Select a model in Studio or pass path\")".to_string()
    } else {
        find_by_path(path)
    };
    format!("{} {find} return Build.report(target)", kit())
}

/// `Nama[n]` = instance ke-n bernama "Nama" di antara saudaranya (path dari project_tree untuk instance kembar).
fn numbered(segment: &str) -> bool {
    segment
        .strip_suffix(']')
        .and_then(|s| s.rsplit_once('['))
        .map(|(base, n)| !base.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .unwrap_or(false)
}

/// Luau yang mengisi `target` dari path nama (mulai dari game). Path dengan nomor kembar (`Pohon[2]`) dicari seperti
/// modul Paths di plugin; path biasa memakai kode v1 apa adanya.
pub fn find_by_path(path: &[String]) -> String {
    let names: Vec<String> = path.iter().map(|n| luau_string(n)).collect();
    if path.iter().any(|segment| numbered(segment)) {
        return format!(
            "local target = game for _, name in ipairs({{{}}}) do local found = target:FindFirstChild(name) \
             if not found then local base, n = string.match(name, \"^(.-)%[(%d+)%]$\") if base and base ~= \"\" then local want, k = tonumber(n), 0 \
             for _, c in ipairs(target:GetChildren()) do if c.Name == base then k += 1 if k == want then found = c break end end end end end \
             target = found or error(\"Not found: \" .. name) end",
            names.join(", ")
        );
    }
    format!("local target = game for _, name in ipairs({{{}}}) do target = target:FindFirstChild(name) or error(\"Not found: \" .. name) end", names.join(", "))
}

/// Cara semua agen (AI bawaan dan CLI) membangun model 3D, sama dengan BUILD_RULES v1. `tool` = nama tool Luau-nya.
pub fn rules(tool: &str) -> String {
    [
        "3D modeling — build like a professional Roblox modeler. Work from the real object (or the reference image), not from templates or typical sizes:".to_string(),
        "(1) Before code, picture the object: its parts, their proportions to each other, colours and materials. Sizes follow the object; 1 stud ≈ 28 cm and a player is about 5 studs tall when you need a scale.".to_string(),
        format!("(2) Build with {tool}. The Build kit is preloaded whenever the code uses Build. (no require); read_skill(\"roblox-3d-modeling\") once per chat for its API. Mix in plain Luau wherever that gives a more faithful shape. Big builds go in stages (main structure, then details on the same model with Build.get) so no call is cut off."),
        "(3) Basic rules: walls are always 0.5 studs thick. Everything precise: parts meet exactly with no gaps, nothing floating, no overlapping faces that flicker; doors and windows are openings cut in the wall and filled to the exact size of the hole. Buildings in order: foundation, walls, floors, roof, then doors/windows and accessories.".to_string(),
        "(4) Per part: every part sits in a named group by its role (group option), so the Explorer shows the model part by part. Static multi-part details may share a union key to cut the part count; never union glass, lights, doors, wheels or moving parts.".to_string(),
        "(5) End with return Build.finish(m) and fix every Issue in its report before you answer.".to_string(),
    ]
    .join(" ")
}

#[cfg(test)]
mod tests {
    #[test]
    fn numbered_paths_get_the_numbered_lookup() {
        assert!(super::numbered("Pohon[2]") && !super::numbered("Pohon") && !super::numbered("[2]") && !super::numbered("Pohon[x]"));
        let plain = super::find_by_path(&["Workspace".into(), "Map".into()]);
        assert!(!plain.contains("GetChildren"), "plain paths keep the v1 code");
        let code = super::find_by_path(&["Workspace".into(), "Pohon[2]".into()]);
        assert!(code.contains("GetChildren") && code.contains("\"Pohon[2]\""));
    }

    use super::*;

    #[test]
    fn detects_build_usage_like_v1() {
        assert!(uses_build_kit("local m = Build.model(\"Kursi\")"));
        assert!(uses_build_kit("return Build:finish(m)"));
        assert!(uses_build_kit("x = Build . part(m, {})"));
        assert!(!uses_build_kit("local x = MyBuild.part()"));
        assert!(!uses_build_kit("print('hi')"));
        assert!(!uses_build_kit("local Build = require(x) Build.part()"));
        assert!(!uses_build_kit("local   Build= {} Build.x = 1"));
        assert!(uses_build_kit("notlocal Build = 1 Build.part()"));
    }

    #[test]
    fn kit_is_one_line_without_comments() {
        let kit = kit();
        assert!(!kit.contains('\n'));
        assert!(kit.contains("Build"));
        assert!(kit.contains("report"));
        assert!(with_build_kit("return Build.finish(m)").starts_with(kit));
        assert_eq!(with_build_kit("print(1)"), "print(1)");
        assert_eq!(pack_luau("a = 1 -- note\n\n  -- only\n b = 2"), "a = 1 b = 2");
    }

    #[test]
    fn inspect_code_quotes_names() {
        assert_eq!(luau_string("Rumah \"A\"\\é"), "\"Rumah \\034A\\034\\092\\195\\169\"");
        let code = inspect_code(&["Workspace".into(), "Rumah".into()]);
        assert!(code.ends_with(
            "ipairs({\"Workspace\", \"Rumah\"}) do target = target:FindFirstChild(name) or error(\"Not found: \" .. name) end return Build.report(target)"
        ));
        assert!(inspect_code(&[]).contains("Selection"));
    }

    #[test]
    fn rules_name_the_tool() {
        let text = rules("pronesia run_luau");
        assert!(text.contains("Build with pronesia run_luau."));
        assert!(text.contains("Build.finish"));
    }
}
