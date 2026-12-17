//! Tool GUI (ui_check, ui_install, ui_pull, ui_list, ui_examples): dokumen dicek dulu, gambar lampiran diunggah
//! sekali lewat connector (`upload_image` meminta /screens/pixels), lalu GUI dibangun dengan execute_luau.
use pronesia2::tools::{self, ToolCtx};
use pronesia2::{app::App, store::Store};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const P: &str = "place_gui";

async fn start() -> (Arc<App>, String) {
    let root = std::env::temp_dir().join(format!("pn2-rbxui-{}", pronesia2::util::new_id()));
    let app = App::new(Store::open(root.join("data")).unwrap());
    let (port, _) = pronesia2::serve(app.clone(), 0).await.unwrap();
    (app, format!("http://127.0.0.1:{port}"))
}

/// Studio tiruan. upload_image meminta piksel ke aplikasi seperti plugin asli dan mencatat ukurannya.
fn fake_studio(app: &Arc<App>, base: &str) -> Arc<Mutex<Vec<Value>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let (base, token, log) = (base.to_string(), app.store.token.clone(), seen.clone());
    tokio::spawn(async move {
        let post = |path: &str, body: Value| http.post(format!("{base}{path}")).bearer_auth(&token).json(&body).send();
        post("/connect", json!({ "project": P, "session": "s1", "label": "GUI" })).await.unwrap();
        loop {
            let Ok(r) = post("/sync", json!({ "project": P, "session": "s1", "wait": 1000 })).await else { break };
            let Ok(body) = r.json::<Value>().await else { break };
            for command in body["commands"].as_array().cloned().unwrap_or_default() {
                let mut entry = command.clone();
                let (ok, data) = if command["name"] == "upload_image" {
                    let pixels: Value = post("/screens/pixels", json!({ "project": P, "session": "s1", "id": command["args"]["id"], "width": 512 }))
                        .await
                        .unwrap()
                        .json()
                        .await
                        .unwrap();
                    entry["pixels"] = json!({ "width": pixels["width"], "height": pixels["height"], "bytes": pixels["data"].as_str().map(|d| d.len()) });
                    (true, json!({ "assetId": "777" }))
                } else {
                    let code = command["args"]["code"].as_str().unwrap_or("");
                    let returned = if code.contains("local DOC = HttpService:JSONDecode") {
                        json!("RbxUI: 3 instances in ShopGui")
                    } else if code.contains("RbxUI_DesignW or 1280") {
                        json!("{\"format\":\"rbxui\",\"version\":1,\"name\":\"ShopGui\",\"screens\":[]}")
                    } else if code.contains("StarterGui has no ScreenGuis") {
                        json!("ShopGui (3 instances, rbxui)")
                    } else {
                        Value::Null
                    };
                    (true, json!({ "output": "", "returned": returned }))
                };
                log.lock().unwrap().push(entry);
                post("/results", json!({ "project": P, "session": "s1", "id": command["id"], "ok": ok, "data": data })).await.unwrap();
            }
        }
    });
    seen
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let image = image::RgbaImage::from_pixel(width, height, image::Rgba([10, 200, 30, 255]));
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(image).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}

fn shop(image: &str) -> Value {
    json!({ "format": "rbxui", "version": 1, "screens": [{ "ClassName": "ScreenGui", "Name": "ShopGui", "children": [
        { "ClassName": "ImageLabel", "Name": "Logo", "props": { "Size": [0, 64, 0, 64], "Image": image } },
        { "ClassName": "ImageLabel", "Name": "Banner", "props": { "Size": [0, 64, 0, 64], "Image": "C:\\gambar\\tidak-ada.png" } }
    ] }] })
}

#[tokio::test]
async fn ui_tools_check_upload_and_install() {
    let (app, base) = start().await;
    let ctx = |mode: &str| ToolCtx { app: app.clone(), project: P.into(), mode: mode.into(), chat: None };
    let defs = tools::definitions();
    for name in ["ui_install", "ui_check", "ui_pull", "ui_list", "ui_examples"] {
        assert!(defs.iter().any(|d| d["name"] == name), "{name}");
    }
    assert!(tools::needs_approval("ui_install", &defs) && !tools::needs_approval("ui_check", &defs));
    let plan = ctx("plan").execute("ui_install", &json!({ "rbxui": shop("rbxassetid://1") })).await.unwrap_err();
    assert!(plan.message.starts_with("Plan mode is read-only"));

    // Contoh dan cek tidak butuh Studio.
    let examples = ctx("review").execute("ui_examples", &json!({})).await.unwrap();
    assert!(examples["examples"].as_array().unwrap().iter().any(|e| e == "inventory"));
    let inventory = ctx("review").execute("ui_examples", &json!({ "id": "inventory" })).await.unwrap();
    assert!(inventory.as_str().unwrap().starts_with('{'));
    let bad = json!("{ClassName: 'ScreenGui', Name: 'ShopGui', children: [{ClassName: 'Frame', Name: 'A', props: {Size: [0, 10]}}]}");
    let checked = ctx("review").execute("ui_check", &json!({ "rbxui": bad })).await.unwrap();
    assert_eq!(checked["errors"][0], "ShopGui.A: Size = [0,10]: expected UDim2 [xScale, xOffset, yScale, yOffset]");
    assert_eq!(checked["message"], "Fix the errors before ui_install.");

    // Dokumen yang salah tidak sampai ke Studio.
    let refused = ctx("direct").execute("ui_install", &json!({ "rbxui": bad })).await.unwrap();
    assert_eq!(refused["installed"], false);
    assert_eq!(refused["message"], "Not installed: fix these errors and call ui_install again.");

    let seen = fake_studio(&app, &base);
    for _ in 0..100 {
        if app.hub.is_connected(P) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let attached = pronesia2::attachments::add(&app.store, P, "logo toko.png", &png(1200, 600)).unwrap();
    let id = attached["id"].as_str().unwrap().to_string();
    let image = format!("attachment:{id}");

    let installed = ctx("direct").execute("ui_install", &json!({ "rbxui": shop(&image).to_string() })).await.unwrap();
    assert_eq!(installed["installed"], true, "{installed}");
    assert_eq!(installed["result"], "RbxUI: 3 instances in ShopGui");
    assert_eq!(installed["uploaded"][0], "logo toko.png → rbxassetid://777");
    assert_eq!(installed["imagesLeftEmpty"][0], "C:\\gambar\\tidak-ada.png");
    let commands = seen.lock().unwrap().clone();
    let upload = commands.iter().find(|c| c["name"] == "upload_image").unwrap();
    assert_eq!(upload["args"], json!({ "id": id, "name": "logo toko" }));
    assert_eq!(upload["pixels"], json!({ "width": 512, "height": 256, "bytes": (512 * 256 * 4 + 2) / 3 * 4 }));
    let code = commands.iter().rev().find(|c| c["name"] == "execute_luau").unwrap()["args"]["code"].as_str().unwrap().to_string();
    assert!(code.contains("\"Image\":\"rbxassetid://777\"") && code.contains("\"Image\":\"\""), "gambar diganti aset, yang tak dikenal dikosongkan");
    let map: Value = serde_json::from_str(&std::fs::read_to_string(app.store.project_dir(P).unwrap().join("rbxui-assets.json")).unwrap()).unwrap();
    assert_eq!(map[&image], "rbxassetid://777");
    assert!(app.store.history(P, 50).unwrap().iter().any(|e| e["summary"] == "Installed GUI ShopGui"));

    // Pasang lagi: gambar yang sama tidak diunggah ulang.
    let again = ctx("direct").execute("ui_install", &json!({ "rbxui": shop(&image) })).await.unwrap();
    assert!(again["uploaded"].is_null());
    assert_eq!(seen.lock().unwrap().iter().filter(|c| c["name"] == "upload_image").count(), 1);

    let listed = ctx("review").execute("ui_list", &json!({})).await.unwrap();
    assert_eq!(listed, "ShopGui (3 instances, rbxui)");
    let pulled = ctx("review").execute("ui_pull", &json!({ "names": ["ShopGui"] })).await.unwrap();
    assert!(pulled.as_str().unwrap().starts_with("{\"format\":\"rbxui\""));
    let pull_code = seen.lock().unwrap().iter().rev().find(|c| c["name"] == "execute_luau").unwrap()["args"].clone();
    assert!(pull_code["code"].as_str().unwrap().contains("local names = { \"ShopGui\" }") && pull_code["noUndo"] == true);
    // Hasil dokumen GUI utuh boleh panjang (160.000 karakter), sama dengan v1.
    assert_eq!(tools::result_limit("ui_pull"), 160_000);
    assert_eq!(tools::result_limit("list_docs"), 20_000);
}
