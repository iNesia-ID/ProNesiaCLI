//! Hasil chatctx.rs dibandingkan persis dengan bridge/context.mjs v1 (tests/fixtures/v1_chatctx.json, dibuat oleh
//! gen_v1_chatctx.mjs dari kode v1 asli).
use pronesia2::chatctx::*;
use serde_json::{json, Value};

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/v1_chatctx.json")).unwrap()
}

fn list(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

#[test]
fn windows_and_status_match_v1() {
    let f = fixture();
    let overrides = json!({ "custom|my-model": 64000, "custom|bad": 500, "openai|gpt-4": 12345.5 });
    for case in list(&f["windows"]) {
        let got = context_window(case["provider"].as_str().unwrap(), case["model"].as_str().unwrap(), &overrides);
        assert_eq!(got, case["result"], "window for {}", case["model"]);
    }
    for case in list(&f["statusCases"]) {
        assert_eq!(context_status(&case["chat"], &case["info"]), case["result"], "status for {}", case["chat"]["context"]);
    }
    let messages = list(&f["messages"]);
    assert_eq!(json!(estimate_tokens(&messages)), f["estimate"]);
    assert_eq!(measure_context(&messages, 42000), f["measure"]);
    assert_eq!(measure_context(&messages, 10), f["measureSmall"]);
}

#[test]
fn compact_matches_v1() {
    let f = fixture();
    let messages = list(&f["messages"]);
    let mut summarised = messages.clone();
    let cut = turn_cut(&summarised, 1);
    let mut cuts: Vec<usize> = [1, 2, 3, 9].iter().map(|&k| turn_cut(&messages, k)).collect();
    assert_eq!(transcript(&messages, 300_000), f["transcript"].as_str().unwrap());
    assert_eq!(transcript(&messages, 500), f["transcriptShort"].as_str().unwrap());
    assert_eq!(json!(compact_request(&messages[..cut], "  keep the bridge names  ")), f["compactRequest"]);
    assert_eq!(json!(compact_request(&messages[..3], "")), f["compactRequestPlain"]);
    let (removed, count) = apply_summary(&mut summarised, cut, "  ## Goals\nJembatan.  ", "2026-12-17T00:00:00.000Z");
    assert_eq!(json!({ "count": count, "removed": removed.len() }), f["applied"]);
    assert_eq!(json!(summarised), f["summarised"]);
    cuts.push(turn_cut(&summarised, 1));
    assert_eq!(json!(cuts), f["turnCuts"]);

    let mut shortened: Vec<Value> = messages[..5].to_vec();
    assert_eq!(json!(shorten_current(&mut shortened, 1)), f["shortenCount"]);
    assert_eq!(json!(shortened), f["shortened"]);

    let mut frozen = messages.clone();
    frozen.extend([json!({ "role": "user", "content": "lagi" }), json!({ "role": "assistant", "content": "ok", "toolCalls": [] })]);
    assert_eq!(json!(freeze_history(&mut frozen.clone(), 2, 999_999_999)), f["frozeLow"]);
    assert_eq!(json!(freeze_history(&mut frozen, 2, 1000)), f["frozenResult"]);
    assert_eq!(json!(frozen), f["frozen"]);
}

#[test]
fn sessions_match_v1() {
    let f = fixture();
    let messages = list(&f["messages"]);
    let chat = &f["chat"];
    assert_eq!(chat_stats(chat, &messages[..3]), f["stats"]);
    let mut summarised_chat = chat.clone();
    summarised_chat["messages"] = f["summarised"].clone();
    summarised_chat["compactUsage"] = Value::Null;
    assert_eq!(chat_stats(&summarised_chat, &[]), f["statsSummarised"]);

    let branches: Vec<Value> = [-1, 0, 1, 3, 5, 11, 12].iter().map(|&i| branch_messages(&messages, i).map_or(Value::Null, |b| json!(b))).collect();
    assert_eq!(json!(branches), f["branches"]);

    assert_eq!(chat_markdown(chat, &messages[..2], "2026-12-17T10:00:00.000Z"), f["markdown"].as_str().unwrap());
    summarised_chat["title"] = json!("");
    summarised_chat["provider"] = json!("");
    assert_eq!(chat_markdown(&summarised_chat, &[], "2026-12-17T10:00:00.000Z"), f["markdownSummarised"].as_str().unwrap());

    let names: Vec<String> = [
        ("Jembatan kayu", ""),
        ("Bangun /\\ tower: \"besar\"!!", ""),
        ("", ""),
        ("x", "  Catatan.. saya  "),
        ("x", "../rahasia.txt"),
        ("x", "***"),
        (&"T".repeat(90), ""),
    ]
    .iter()
    .map(|(t, w)| export_name(t, w))
    .collect();
    assert_eq!(json!(names), f["exportNames"]);

    let searches: Vec<Value> =
        ["jembatan", "PAGAR dan", "lampu", "tidak ada", "", "spawn", "kode lokal"].iter().map(|q| search_chat(chat, q).unwrap_or(Value::Null)).collect();
    assert_eq!(json!(searches), f["searches"]);
}
