//! Screenshot model dari beberapa sudut (tambahan v2): kamera viewport Studio diarahkan ke model dari depan, samping,
//! atas atau miring, tiap sudut diambil gambarnya, lalu semuanya digabung menjadi satu lembar kisi supaya AI bisa
//! membandingkan model dengan referensi. Kamera dikembalikan ke posisi semula sesudahnya.
use crate::buildkit::luau_string;
use crate::studio_mcp::Image;
use crate::util::*;
use base64::Engine;
use serde_json::Value;

/// Sudut yang dikenal: arah kamera dari pusat model, dalam koordinat model (depan = sisi -Z, seperti muka depan part).
pub const VIEWS: &[&str] = &["front", "back", "left", "right", "top", "iso"];
/// "all" = empat sudut yang paling berguna untuk membandingkan bentuk.
const ALL: &[&str] = &["front", "right", "top", "iso"];
pub const MAX_VIEWS: usize = 6;
/// Lebar maksimal satu sel di lembar kisi (piksel).
const CELL_WIDTH: u32 = 800;

/// Daftar sudut dari argumen `views` (array atau teks "front,top" / "all"). Kosong = bukan permintaan multi-sudut.
pub fn parse_views(value: &Value) -> R<Vec<String>> {
    let raw: Vec<String> = match value {
        Value::Null => vec![],
        Value::String(s) => s.split([',', ' ']).map(|v| v.trim().to_lowercase()).filter(|v| !v.is_empty()).collect(),
        Value::Array(list) => list.iter().filter_map(|v| v.as_str()).map(|v| v.trim().to_lowercase()).filter(|v| !v.is_empty()).collect(),
        _ => return Err(ApiError::bad("views must be a list such as [\"front\", \"top\"] or \"all\"")),
    };
    let mut out: Vec<String> = Vec::new();
    for view in raw {
        let expanded: Vec<String> = if view == "all" { ALL.iter().map(|v| v.to_string()).collect() } else { vec![view] };
        for view in expanded {
            check(VIEWS.contains(&view.as_str()), &format!("Unknown view \"{view}\". Use {} or all.", VIEWS.join(", ")))?;
            if !out.contains(&view) {
                out.push(view);
            }
        }
    }
    check(out.len() <= MAX_VIEWS, &format!("At most {MAX_VIEWS} views per screenshot"))?;
    Ok(out)
}

/// Luau yang mencari model: path nama persis, atau yang dipilih di Studio.
fn find_target(path: &[String]) -> String {
    if path.is_empty() {
        "local target = game:GetService(\"Selection\"):Get()[1] or error(\"Select a model in Studio or pass model (its path)\")".to_string()
    } else {
        let names: Vec<String> = path.iter().map(|n| luau_string(n)).collect();
        format!(
            "local target = game for _, name in ipairs({{{}}}) do target = target:FindFirstChild(name) or error(\"Not found: \" .. name) end",
            names.join(", ")
        )
    }
}

/// Simpan posisi kamera: hasilnya 12 angka CFrame lalu 12 angka Focus, dipisah koma.
pub fn save_code() -> &'static str {
    "local cam = workspace.CurrentCamera local a = { cam.CFrame:GetComponents() } local b = { cam.Focus:GetComponents() } \
     local out = {} for _, v in ipairs(a) do table.insert(out, string.format(\"%.6f\", v)) end \
     for _, v in ipairs(b) do table.insert(out, string.format(\"%.6f\", v)) end return table.concat(out, \",\")"
}

/// Kembalikan kamera dari hasil `save_code`. Angka diperiksa di sini supaya tidak ada teks lain yang ikut ke Luau.
pub fn restore_code(saved: &str) -> Option<String> {
    let numbers: Vec<f64> = saved.split(',').map(|n| n.trim().parse::<f64>()).collect::<Result<_, _>>().ok()?;
    if numbers.len() != 24 || numbers.iter().any(|n| !n.is_finite()) {
        return None;
    }
    let list = |part: &[f64]| part.iter().map(|n| format!("{n}")).collect::<Vec<_>>().join(", ");
    Some(format!(
        "local cam = workspace.CurrentCamera cam.CFrame = CFrame.new({}) cam.Focus = CFrame.new({}) return true",
        list(&numbers[..12]),
        list(&numbers[12..])
    ))
}

/// Arahkan kamera ke model dari satu sudut, cukup jauh supaya seluruh model terlihat. Hasilnya ukuran model (W x H x D).
pub fn view_code(path: &[String], view: &str) -> String {
    let dir = match view {
        "back" => "Vector3.new(0, 0, 1)",
        "left" => "Vector3.new(-1, 0, 0)",
        "right" => "Vector3.new(1, 0, 0)",
        "top" => "Vector3.new(0, 1, 0)",
        "iso" => "Vector3.new(1, 0.8, -1).Unit",
        _ => "Vector3.new(0, 0, -1)",
    };
    // Dari atas: bagian belakang model di atas gambar, depan di bawah.
    let up = if view == "top" { "cf:VectorToWorldSpace(Vector3.new(0, 0, 1))" } else { "Vector3.yAxis" };
    format!(
        "{find} local cf, size \
         if target:IsA(\"Model\") then cf, size = target:GetBoundingBox() \
         elseif target:IsA(\"BasePart\") then cf, size = target.CFrame, target.Size \
         else error(\"Not a model or part: \" .. target:GetFullName()) end \
         local cam = workspace.CurrentCamera \
         local vp = cam.ViewportSize local vfov = math.rad(cam.FieldOfView) \
         local hfov = 2 * math.atan(math.tan(vfov / 2) * vp.X / math.max(vp.Y, 1)) \
         local dist = math.max(size.Magnitude / 2, 0.5) / math.sin(math.min(vfov, hfov) / 2) * 1.08 \
         local dir = cf:VectorToWorldSpace({dir}) \
         cam.CFrame = CFrame.lookAt(cf.Position + dir * dist, cf.Position, {up}) cam.Focus = cf \
         return string.format(\"%s: %.2f x %.2f x %.2f studs\", target.Name, size.X, size.Y, size.Z)",
        find = find_target(path)
    )
}

/// Gabungkan gambar menjadi satu lembar kisi (kiri ke kanan, atas ke bawah): 1 = apa adanya, 2 = 2x1, 3-4 = 2x2, 5-6 = 3x2.
pub fn stitch(images: &[Image]) -> R<Image> {
    check(!images.is_empty(), "No images to combine")?;
    let engine = base64::engine::general_purpose::STANDARD;
    let mut cells = Vec::new();
    for image in images {
        let bytes = engine.decode(&image.data).map_err(|_| ApiError::bad("Screenshot data is not base64"))?;
        let decoded = image::load_from_memory(&bytes).map_err(|e| ApiError::bad(format!("Screenshot could not be read: {e}")))?.to_rgb8();
        let cell = if decoded.width() > CELL_WIDTH {
            let height = (decoded.height() as u64 * CELL_WIDTH as u64 / decoded.width() as u64).max(1) as u32;
            image::imageops::resize(&decoded, CELL_WIDTH, height, image::imageops::FilterType::Triangle)
        } else {
            decoded
        };
        cells.push(cell);
    }
    let columns = match cells.len() {
        1 => 1,
        2..=4 => 2,
        _ => 3,
    };
    let rows = cells.len().div_ceil(columns);
    let (cell_w, cell_h) = (cells.iter().map(|c| c.width()).max().unwrap(), cells.iter().map(|c| c.height()).max().unwrap());
    let gap = 4;
    let width = cell_w * columns as u32 + gap * (columns as u32 - 1);
    let height = cell_h * rows as u32 + gap * (rows as u32 - 1);
    let mut sheet = image::RgbImage::from_pixel(width, height, image::Rgb([40, 40, 40]));
    for (i, cell) in cells.iter().enumerate() {
        let (col, row) = ((i % columns) as u32, (i / columns) as u32);
        image::imageops::overlay(&mut sheet, cell, (col * (cell_w + gap)) as i64, (row * (cell_h + gap)) as i64);
    }
    let mut out = std::io::Cursor::new(Vec::new());
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88)
        .encode_image(&sheet)
        .map_err(|e| ApiError::bad(format!("Could not encode the screenshot sheet: {e}")))?;
    Ok(Image { mime: "image/jpeg".into(), data: engine.encode(out.into_inner()) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn png(w: u32, h: u32, color: [u8; 3]) -> Image {
        let img = image::RgbImage::from_pixel(w, h, image::Rgb(color));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        Image { mime: "image/png".into(), data: base64::engine::general_purpose::STANDARD.encode(out.into_inner()) }
    }

    #[test]
    fn parses_views() {
        assert_eq!(parse_views(&json!(null)).unwrap(), Vec::<String>::new());
        assert_eq!(parse_views(&json!("all")).unwrap(), ["front", "right", "top", "iso"]);
        assert_eq!(parse_views(&json!(["Top", "front", "top"])).unwrap(), ["top", "front"]);
        assert_eq!(parse_views(&json!("front, back")).unwrap(), ["front", "back"]);
        assert!(parse_views(&json!(["side"])).is_err());
        assert!(parse_views(&json!(["all", "back", "left"])).is_ok());
    }

    #[test]
    fn camera_code_is_safe() {
        let code = view_code(&["Workspace".into(), "Rumah \"x\"".into()], "top");
        assert!(code.contains("\"Rumah \\034x\\034\""));
        assert!(code.contains("Vector3.new(0, 1, 0)") && code.contains("cf:VectorToWorldSpace(Vector3.new(0, 0, 1))"));
        assert!(view_code(&[], "front").contains("Selection"));
        let saved = (1..=24).map(|n| format!("{n}.5")).collect::<Vec<_>>().join(",");
        let restore = restore_code(&saved).unwrap();
        assert!(restore.starts_with("local cam = workspace.CurrentCamera cam.CFrame = CFrame.new(1.5, 2.5,"));
        assert!(restore.contains("cam.Focus = CFrame.new(13.5,"));
        assert!(restore_code("1,2,3").is_none());
        assert!(restore_code(&format!("{saved}) error(\"x\")")).is_none());
    }

    #[test]
    fn stitches_a_grid() {
        let images = vec![png(1600, 900, [255, 0, 0]), png(800, 450, [0, 255, 0]), png(800, 450, [0, 0, 255])];
        let sheet = stitch(&images).unwrap();
        assert_eq!(sheet.mime, "image/jpeg");
        let bytes = base64::engine::general_purpose::STANDARD.decode(sheet.data).unwrap();
        let decoded = image::load_from_memory(&bytes).unwrap().to_rgb8();
        assert_eq!((decoded.width(), decoded.height()), (800 * 2 + 4, 450 * 2 + 4));
        let red = decoded.get_pixel(100, 100);
        assert!(red[0] > 200 && red[1] < 60, "sel pertama di kiri atas");
        let blue = decoded.get_pixel(100, 450 + 4 + 100);
        assert!(blue[2] > 200 && blue[0] < 60, "sel ketiga di kiri bawah");
        assert_eq!(stitch(&images[..1]).map(|i| i.mime).unwrap(), "image/jpeg");
    }
}
