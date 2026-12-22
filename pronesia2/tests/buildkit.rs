//! Build kit v2 harus sama persis dengan bridge/buildkit.mjs v1 (fixture dibuat dengan node dari v1).
use pronesia2::buildkit;
use serde_json::Value;

#[test]
fn same_as_v1() {
    let v1: Value = serde_json::from_str(include_str!("fixtures/v1_buildkit.json")).unwrap();
    assert_eq!(buildkit::kit(), v1["kit"].as_str().unwrap());
    let kit = format!("{} ", buildkit::kit());
    // Fixture menyimpan kode inspect tanpa kit di depannya (kit sudah dibandingkan di atas).
    assert_eq!(buildkit::inspect_code(&["Workspace".into(), "Rumah \"A\"\\é".into()]), format!("{kit}{}", v1["inspect"].as_str().unwrap()));
    assert_eq!(buildkit::inspect_code(&[]), format!("{kit}{}", v1["inspectSel"].as_str().unwrap()));
    assert_eq!(buildkit::rules("run_luau"), v1["rules"].as_str().unwrap());
    for case in v1["uses"].as_array().unwrap() {
        let code = case[0].as_str().unwrap();
        assert_eq!(buildkit::uses_build_kit(code), case[1].as_bool().unwrap(), "{code:?}");
    }
}
