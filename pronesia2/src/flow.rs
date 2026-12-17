//! Flow: diagram alur/flowchart per place, port dari v1 (bridge/flow.mjs dan bridge/boards.mjs).
//! Format di state.json sama persis dengan v1 (`boards: [{ id, name, rev, by, updatedAt, flow }]`, flow versi 2),
//! jadi papan yang digambar di v1 terbuka di v2 dan sebaliknya.
//!
//! Isinya: validasi, tata letak otomatis berlapis (gaya Sugiyama) dengan swimlane, menaruh node baru tanpa
//! mengacak susunan pengguna, edit seperti tool AI `draw_flow` (replace/merge), impor/ekspor Mermaid, dan templat.
use crate::store::Store;
use crate::util::*;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const KINDS: [&str; 10] = ["start", "end", "process", "decision", "screen", "system", "event", "data", "note", "lane"];
pub const COLORS: [&str; 8] = ["teal", "blue", "green", "red", "amber", "purple", "pink", "gray"];
pub const SIDES: [&str; 5] = ["auto", "top", "right", "bottom", "left"];
pub const MAX_NODES: usize = 300;
pub const MAX_EDGES: usize = 600;
const MAX_BOARDS: usize = 40;

const KIND_ALIAS: &[(&str, &str)] = &[
    ("action", "process"),
    ("step", "process"),
    ("task", "process"),
    ("io", "process"),
    ("input", "process"),
    ("output", "process"),
    ("activity", "process"),
    ("terminal", "start"),
    ("begin", "start"),
    ("entry", "start"),
    ("stop", "end"),
    ("finish", "end"),
    ("exit", "end"),
    ("condition", "decision"),
    ("choice", "decision"),
    ("branch", "decision"),
    ("check", "decision"),
    ("ui", "screen"),
    ("page", "screen"),
    ("menu", "screen"),
    ("gui", "screen"),
    ("service", "system"),
    ("module", "system"),
    ("server", "system"),
    ("manager", "system"),
    ("signal", "event"),
    ("remote", "event"),
    ("remoteevent", "event"),
    ("trigger", "event"),
    ("table", "data"),
    ("database", "data"),
    ("db", "data"),
    ("datastore", "data"),
    ("stats", "data"),
    ("comment", "note"),
    ("annotation", "note"),
    ("group", "lane"),
    ("swimlane", "lane"),
    ("subgraph", "lane"),
];

/// Angka JSON: bilangan bulat ditulis tanpa ".0" seperti JSON.stringify di v1.
fn number<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    if value.fract() == 0.0 && value.abs() < 9e15 {
        serializer.serialize_i64(*value as i64)
    } else {
        serializer.serialize_f64(*value)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Node {
    pub id: String,
    pub label: String,
    pub kind: String,
    #[serde(serialize_with = "number")]
    pub x: f64,
    #[serde(serialize_with = "number")]
    pub y: f64,
    #[serde(serialize_with = "number")]
    pub w: f64,
    #[serde(serialize_with = "number")]
    pub h: f64,
    pub color: String,
    pub detail: String,
    pub path: String,
    pub lane: String,
    pub rows: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Edge {
    pub id: String,
    pub from: String,
    pub to: String,
    pub label: String,
    pub style: String,
    pub route: String,
    pub arrow: String,
    pub from_side: String,
    pub to_side: String,
    #[serde(serialize_with = "number")]
    pub bend: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Flow {
    pub version: u32,
    pub direction: String,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

impl Flow {
    pub fn empty() -> Self {
        Flow { version: 2, direction: "TB".into(), nodes: vec![], edges: vec![] }
    }
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or_else(|_| json!({}))
    }
}

/// Math.round dari JavaScript (setengah dibulatkan ke atas).
fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

pub fn normalize_kind(kind: &Value) -> String {
    let raw = match kind {
        Value::Null => "process".to_string(),
        Value::String(s) if s.is_empty() => "process".to_string(),
        Value::String(s) => s.to_lowercase(),
        other => js_string(other).to_lowercase(),
    };
    let key: String = raw.chars().filter(|c| c.is_ascii_lowercase()).collect();
    let value = KIND_ALIAS.iter().find(|(alias, _)| *alias == key).map(|(_, kind)| kind.to_string()).unwrap_or(key);
    if KINDS.contains(&value.as_str()) {
        value
    } else {
        "process".into()
    }
}

pub fn default_size(kind: &str, rows: usize) -> (f64, f64) {
    match kind {
        "start" | "end" => (168.0, 48.0),
        "decision" => (136.0, 136.0),
        "event" => (160.0, 52.0),
        "data" => (260.0, 40.0 + rows.max(1) as f64 * 24.0),
        "note" => (210.0, 96.0),
        "lane" => (520.0, 360.0),
        "screen" => (200.0, 112.0),
        "system" => (196.0, 76.0),
        _ => (184.0, 64.0),
    }
}

fn num(value: &Value, low: f64, high: f64, fallback: f64) -> f64 {
    match value.as_f64() {
        Some(v) if v.is_finite() => js_round(v).clamp(low, high),
        _ => fallback,
    }
}

/// String(value) dari JavaScript untuk isi tabel.
fn js_string(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().map(js_string).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".into(),
        other => other.to_string(),
    }
}

/// text(value ?? '', max) dari v1: kosong boleh, selain teks ditolak.
fn text_or_empty(value: &Value, max: usize) -> R<String> {
    match value {
        Value::Null => Ok(String::new()),
        Value::String(s) if s.encode_utf16().count() <= max => Ok(s.clone()),
        _ => Err(ApiError::bad(format!("Expected text (max {max} characters)"))),
    }
}

fn pick<'a>(value: &Value, allowed: &[&'a str], fallback: &'a str) -> &'a str {
    value.as_str().and_then(|s| allowed.iter().find(|a| **a == s).copied()).unwrap_or(fallback)
}

fn edge_key_ok(value: &str) -> bool {
    !value.is_empty() && value.len() <= 64 && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

pub fn validate(flow: &Value) -> R<Flow> {
    let nodes_in = flow.get("nodes").and_then(|v| v.as_array());
    check(flow.is_object() && nodes_in.is_some(), "Flow must have nodes:[] and edges:[]")?;
    let nodes_in = nodes_in.unwrap();
    let empty = vec![];
    let edges_in = flow.get("edges").and_then(|v| v.as_array()).unwrap_or(&empty);
    check(nodes_in.len() <= MAX_NODES && edges_in.len() <= MAX_EDGES, &format!("Flow too large ({MAX_NODES} nodes / {MAX_EDGES} links maximum)"))?;
    let mut ids = HashSet::new();
    let mut nodes = Vec::with_capacity(nodes_in.len());
    for n in nodes_in {
        check(n.is_object(), "Each node must be an object")?;
        let id = safe_id(n["id"].as_str().unwrap_or(""))?;
        check(!ids.contains(&id), &format!("Duplicate node id \"{id}\""))?;
        ids.insert(id.clone());
        let kind = normalize_kind(&n["kind"]);
        let rows: Vec<String> = match (&kind[..], n["rows"].as_array()) {
            ("data", Some(rows)) => rows
                .iter()
                .take(40)
                .map(|r| {
                    let line = match r {
                        Value::Array(cells) => cells.iter().map(js_string).collect::<Vec<_>>().join(" | "),
                        other => js_string(other),
                    };
                    text_or_empty(&json!(line), 300)
                })
                .collect::<R<_>>()?,
            _ => vec![],
        };
        let (dw, dh) = default_size(&kind, rows.len());
        let mut w = num(&n["w"], 64.0, 4000.0, dw);
        let mut h = num(&n["h"], 32.0, 4000.0, dh);
        if kind == "decision" {
            w = w.max(h).min(400.0);
            h = w;
        }
        if kind == "data" {
            h = default_size("data", rows.len()).1;
        }
        let color = n["color"].as_str().filter(|c| COLORS.contains(c)).unwrap_or("").to_string();
        nodes.push(Node {
            id,
            label: text_or_empty(&n["label"], 300)?,
            kind,
            x: num(&n["x"], -20000.0, 20000.0, 0.0),
            y: num(&n["y"], -20000.0, 20000.0, 0.0),
            w,
            h,
            color,
            detail: text_or_empty(&n["detail"], 4000)?,
            path: text_or_empty(&n["path"], 1000)?,
            lane: n["lane"].as_str().unwrap_or("").to_string(),
            rows,
        });
    }
    let lanes: HashSet<String> = nodes.iter().filter(|n| n.kind == "lane").map(|n| n.id.clone()).collect();
    for n in nodes.iter_mut() {
        if !n.lane.is_empty() && (n.kind == "lane" || !lanes.contains(&n.lane)) {
            n.lane.clear();
        }
    }
    let mut edge_ids = HashSet::new();
    let mut edges = Vec::with_capacity(edges_in.len());
    for (index, e) in edges_in.iter().enumerate() {
        let from = e["from"].as_str().unwrap_or("");
        let to = e["to"].as_str().unwrap_or("");
        check(
            e.is_object() && ids.contains(from) && ids.contains(to),
            &format!("Link refers to a missing node ({} → {})", js_string(&e["from"]), js_string(&e["to"])),
        )?;
        let mut key = e["id"].as_str().filter(|k| edge_key_ok(k)).map(String::from).unwrap_or_else(|| format!("e{}", index + 1));
        let mut n = 2;
        while edge_ids.contains(&key) {
            key = format!("e{}_{n}", index + 1);
            n += 1;
        }
        edge_ids.insert(key.clone());
        edges.push(Edge {
            id: key,
            from: from.into(),
            to: to.into(),
            label: text_or_empty(&e["label"], 200)?,
            style: pick(&e["style"], &["solid", "dashed", "dotted"], "solid").into(),
            route: pick(&e["route"], &["ortho", "straight", "curve"], "ortho").into(),
            arrow: pick(&e["arrow"], &["end", "both", "none"], "end").into(),
            from_side: pick(&e["fromSide"], &SIDES, "auto").into(),
            to_side: pick(&e["toSide"], &SIDES, "auto").into(),
            bend: num(&e["bend"], -4000.0, 4000.0, 0.0),
        });
    }
    let direction = if flow["direction"] == "LR" { "LR" } else { "TB" };
    Ok(Flow { version: 2, direction: direction.into(), nodes, edges })
}

// ---------------------------------------------------------------------------------------------
// Tata letak berlapis: putus siklus, peringkat jalur terpanjang, urutkan lapisan dengan barycenter,
// sejajarkan node dengan induknya, lalu susun swimlane berdampingan.

const GAP_MAIN: f64 = 72.0;
const GAP_CROSS: f64 = 52.0;
const LANE_PAD: f64 = 32.0;
const LANE_HEAD: f64 = 64.0;
const LANE_GAP: f64 = 28.0;

fn avg(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        None
    } else {
        Some(values.iter().sum::<f64>() / values.len() as f64)
    }
}

fn max_of(values: impl Iterator<Item = f64>) -> f64 {
    values.fold(f64::NEG_INFINITY, f64::max)
}

fn min_of(values: impl Iterator<Item = f64>) -> f64 {
    values.fold(f64::INFINITY, f64::min)
}

pub fn layout(input: &Flow, direction: Option<&str>) -> Flow {
    let mut flow = input.clone();
    flow.direction = if direction.unwrap_or(&input.direction) == "LR" { "LR".into() } else { "TB".into() };
    let tb = flow.direction == "TB";
    let main = |n: &Node| if tb { n.h } else { n.w };
    let cross = |n: &Node| if tb { n.w } else { n.h };
    let linked: HashSet<&str> = flow.edges.iter().flat_map(|e| [e.from.as_str(), e.to.as_str()]).collect();
    // Node yang ikut graf (indeks ke flow.nodes).
    let graph: Vec<usize> = (0..flow.nodes.len())
        .filter(|&i| flow.nodes[i].kind != "lane" && (flow.nodes[i].kind != "note" || linked.contains(flow.nodes[i].id.as_str())))
        .collect();
    let by_id: HashMap<String, usize> = graph.iter().map(|&i| (flow.nodes[i].id.clone(), i)).collect();
    let links: Vec<(usize, usize)> = flow
        .edges
        .iter()
        .filter(|e| e.from != e.to && by_id.contains_key(&e.from) && by_id.contains_key(&e.to))
        .map(|e| (by_id[&e.from], by_id[&e.to]))
        .collect();
    let mut outs: HashMap<usize, Vec<usize>> = graph.iter().map(|&i| (i, vec![])).collect();
    for (k, &(from, _)) in links.iter().enumerate() {
        outs.get_mut(&from).unwrap().push(k);
    }

    // 1. Siklus: DFS dari node start / sumber dulu; tautan balik ke tumpukan DFS dibalik untuk peringkat.
    let mut indeg: HashMap<usize, usize> = graph.iter().map(|&i| (i, 0)).collect();
    for &(_, to) in &links {
        *indeg.get_mut(&to).unwrap() += 1;
    }
    let mut roots: Vec<usize> = graph.iter().copied().filter(|&i| flow.nodes[i].kind == "start").collect();
    roots.extend(graph.iter().copied().filter(|&i| flow.nodes[i].kind != "start" && indeg[&i] == 0));
    roots.extend(graph.iter().copied());
    let mut seen: HashMap<usize, u8> = HashMap::new();
    let mut back: HashSet<usize> = HashSet::new();
    let mut discovery: Vec<usize> = vec![];
    fn visit(
        id: usize,
        outs: &HashMap<usize, Vec<usize>>,
        links: &[(usize, usize)],
        seen: &mut HashMap<usize, u8>,
        back: &mut HashSet<usize>,
        discovery: &mut Vec<usize>,
    ) {
        seen.insert(id, 1);
        discovery.push(id);
        for &k in &outs[&id] {
            let to = links[k].1;
            match seen.get(&to) {
                Some(1) => {
                    back.insert(k);
                }
                None => visit(to, outs, links, seen, back, discovery),
                _ => {}
            }
        }
        seen.insert(id, 2);
    }
    for &root in &roots {
        if !seen.contains_key(&root) {
            visit(root, &outs, &links, &mut seen, &mut back, &mut discovery);
        }
    }
    let mut preds: HashMap<usize, Vec<usize>> = graph.iter().map(|&i| (i, vec![])).collect();
    let mut succs: HashMap<usize, Vec<usize>> = graph.iter().map(|&i| (i, vec![])).collect();
    for (k, &(from, to)) in links.iter().enumerate() {
        let (from, to) = if back.contains(&k) { (to, from) } else { (from, to) };
        preds.get_mut(&to).unwrap().push(from);
        succs.get_mut(&from).unwrap().push(to);
    }

    // 2. Peringkat (jalur terpanjang).
    let mut rank: HashMap<usize, usize> = HashMap::new();
    let mut remaining: HashMap<usize, usize> = graph.iter().map(|&i| (i, preds[&i].len())).collect();
    let mut queue: std::collections::VecDeque<usize> = graph.iter().copied().filter(|i| remaining[i] == 0).collect();
    for &i in &queue {
        rank.insert(i, 0);
    }
    while let Some(id) = queue.pop_front() {
        for &next in &succs[&id] {
            let r = rank.get(&next).copied().unwrap_or(0).max(rank[&id] + 1);
            rank.insert(next, r);
            let left = remaining.get_mut(&next).unwrap();
            *left -= 1;
            if *left == 0 {
                queue.push_back(next);
            }
        }
    }
    for &i in &graph {
        rank.entry(i).or_insert(0);
    }
    let layer_count = if graph.is_empty() { 0 } else { rank.values().max().unwrap() + 1 };

    // 3. Urutan dalam lapisan: urutan penemuan, lalu sapuan barycenter; lane menjaga urutan pitanya.
    let mut lane_order: Vec<String> = vec![String::new()];
    lane_order.extend(flow.nodes.iter().filter(|n| n.kind == "lane").map(|n| n.id.clone()));
    let band_of: HashMap<usize, usize> = graph.iter().map(|&i| (i, lane_order.iter().position(|l| *l == flow.nodes[i].lane).unwrap_or(0))).collect();
    let mut layers: Vec<Vec<usize>> = vec![vec![]; layer_count];
    for &id in &discovery {
        layers[rank[&id]].push(id);
    }
    let mut position: HashMap<usize, f64> = HashMap::new();
    let index = |layers: &Vec<Vec<usize>>, position: &mut HashMap<usize, f64>| {
        for layer in layers {
            for (i, &n) in layer.iter().enumerate() {
                position.insert(n, i as f64);
            }
        }
    };
    let sort_layer = |layer: &mut Vec<usize>, neighbours: &HashMap<usize, Vec<usize>>, position: &HashMap<usize, f64>| {
        let key: HashMap<usize, f64> = layer
            .iter()
            .enumerate()
            .map(|(i, &n)| {
                let list: Vec<f64> = neighbours[&n].iter().filter_map(|id| position.get(id).copied()).collect();
                (n, avg(&list).unwrap_or(i as f64))
            })
            .collect();
        layer.sort_by(|a, b| band_of[a].cmp(&band_of[b]).then(key[a].partial_cmp(&key[b]).unwrap_or(std::cmp::Ordering::Equal)));
    };
    index(&layers, &mut position);
    for _ in 0..6 {
        for r in 1..layer_count {
            sort_layer(&mut layers[r], &preds, &position);
            index(&layers, &mut position);
        }
        for r in (0..layer_count.saturating_sub(1)).rev() {
            sort_layer(&mut layers[r], &succs, &position);
            index(&layers, &mut position);
        }
    }
    for layer in layers.iter_mut() {
        layer.sort_by(|a, b| band_of[a].cmp(&band_of[b]).then(position[a].partial_cmp(&position[b]).unwrap_or(std::cmp::Ordering::Equal)));
    }

    // 4. Koordinat. Sumbu utama = arah lapisan (y untuk TB), sumbu silang = sepanjang lapisan.
    let lanes_used = lane_order.len() > 1 && graph.iter().any(|&i| !flow.nodes[i].lane.is_empty());
    let layer_main: Vec<f64> = layers
        .iter()
        .map(|layer| {
            let m = max_of(layer.iter().map(|&i| main(&flow.nodes[i])));
            if m.is_finite() {
                m
            } else {
                0.0
            }
        })
        .collect();
    let mut main_start = vec![];
    let mut cursor = if lanes_used && tb { LANE_HEAD } else { 0.0 };
    for size in &layer_main {
        main_start.push(cursor);
        cursor += size + GAP_MAIN;
    }
    let total_main = (cursor - GAP_MAIN).max(0.0);
    let mut cross_pos: HashMap<usize, f64> = HashMap::new();
    let mut bands: Vec<(usize, Vec<usize>)> = vec![];
    for &i in &graph {
        let b = band_of[&i];
        match bands.iter_mut().find(|(key, _)| *key == b) {
            Some((_, members)) => members.push(i),
            None => bands.push((b, vec![i])),
        }
    }
    for layer in &layers {
        let mut groups: Vec<(usize, Vec<usize>)> = vec![];
        for &i in layer {
            let b = band_of[&i];
            match groups.iter_mut().find(|(key, _)| *key == b) {
                Some((_, members)) => members.push(i),
                None => groups.push((b, vec![i])),
            }
        }
        for (b, group) in groups {
            let sizes: Vec<f64> = group.iter().map(|&i| cross(&flow.nodes[i])).collect();
            let total = sizes.iter().sum::<f64>() + GAP_CROSS * (group.len() as f64 - 1.0);
            let mut packed = -total / 2.0;
            let mut desired: Vec<Option<f64>> = vec![];
            let mut actual: Vec<f64> = vec![];
            for (i, &n) in group.iter().enumerate() {
                let parents: Vec<f64> =
                    preds[&n].iter().filter(|p| cross_pos.contains_key(p) && band_of[p] == b).map(|p| cross_pos[p] + cross(&flow.nodes[*p]) / 2.0).collect();
                let want = avg(&parents).map(|v| v - sizes[i] / 2.0);
                let min = if i == 0 { f64::NEG_INFINITY } else { actual[i - 1] + sizes[i - 1] + GAP_CROSS };
                let pos = min.max(want.unwrap_or(packed));
                desired.push(want);
                actual.push(pos);
                packed = pos + sizes[i] + GAP_CROSS;
            }
            let deltas: Vec<f64> = desired.iter().zip(&actual).filter_map(|(w, a)| w.map(|w| w - a)).collect();
            let shift = avg(&deltas).unwrap_or(0.0);
            for (i, &n) in group.iter().enumerate() {
                cross_pos.insert(n, actual[i] + shift);
            }
        }
    }
    // Pita (swimlane) disusun berdampingan di sumbu silang.
    let mut offset = 0.0;
    let mut lane_box: HashMap<String, (f64, f64)> = HashMap::new();
    let mut band_keys: Vec<usize> = bands.iter().map(|(b, _)| *b).collect();
    if lanes_used {
        band_keys.extend(1..lane_order.len());
    }
    band_keys.sort_unstable();
    band_keys.dedup();
    for b in band_keys {
        let members: Vec<usize> = bands.iter().find(|(key, _)| *key == b).map(|(_, m)| m.clone()).unwrap_or_default();
        let lo = if members.is_empty() { 0.0 } else { min_of(members.iter().map(|i| cross_pos[i])) };
        let hi = if members.is_empty() { 240.0 } else { max_of(members.iter().map(|i| cross_pos[i] + cross(&flow.nodes[*i]))) };
        let framed = lanes_used && b > 0;
        let pad_start = if framed {
            if tb {
                LANE_PAD
            } else {
                LANE_HEAD
            }
        } else {
            0.0
        };
        let pad_end = if framed { LANE_PAD } else { 0.0 };
        for i in &members {
            let v = cross_pos[i] - lo + offset + pad_start;
            cross_pos.insert(*i, v);
        }
        if framed {
            lane_box.insert(lane_order[b].clone(), (offset, hi - lo + pad_start + pad_end));
        }
        if !members.is_empty() || framed {
            offset += hi - lo + pad_start + pad_end + if framed { LANE_GAP } else { GAP_CROSS };
        }
    }
    for &i in &graph {
        let r = rank[&i];
        let m = main_start[r] + (layer_main[r] - main(&flow.nodes[i])) / 2.0;
        let c = cross_pos[&i];
        let n = &mut flow.nodes[i];
        if tb {
            n.x = c;
            n.y = m;
        } else {
            n.x = m;
            n.y = c;
        }
    }
    for n in flow.nodes.iter_mut().filter(|n| n.kind == "lane") {
        if let Some(&(start, size)) = lane_box.get(&n.id) {
            if tb {
                n.x = start;
                n.y = 0.0;
                n.w = size;
                n.h = total_main + LANE_PAD;
            } else {
                n.x = -LANE_PAD;
                n.y = start;
                n.w = total_main + LANE_PAD * 2.0;
                n.h = size;
            }
        }
    }
    // Lane kosong dan catatan lepas ditaruh setelah semuanya.
    let placed = |n: &Node| by_id.contains_key(&n.id) || lane_box.contains_key(&n.id);
    let any_placed = flow.nodes.iter().any(placed);
    let max_x = if any_placed { max_of(flow.nodes.iter().filter(|n| placed(n)).map(|n| n.x + n.w)) } else { 0.0 };
    let mut stack = if any_placed { min_of(flow.nodes.iter().filter(|n| placed(n)).map(|n| n.y)) } else { 0.0 };
    for n in flow.nodes.iter_mut() {
        if by_id.contains_key(&n.id) || lane_box.contains_key(&n.id) {
            continue;
        }
        n.x = max_x + 64.0;
        n.y = stack;
        stack += n.h + 24.0;
    }
    // Geser ke koordinat positif dengan margin.
    if !flow.nodes.is_empty() {
        let dx = 40.0 - min_of(flow.nodes.iter().map(|n| n.x));
        let dy = 40.0 - min_of(flow.nodes.iter().map(|n| n.y));
        for n in flow.nodes.iter_mut() {
            n.x = js_round(n.x + dx);
            n.y = js_round(n.y + dy);
            n.w = js_round(n.w);
            n.h = js_round(n.h);
        }
    }
    for e in flow.edges.iter_mut() {
        e.from_side = "auto".into();
        e.to_side = "auto".into();
        e.bend = 0.0;
    }
    flow
}

/// Hanya menaruh node baru (susunan pengguna tetap): tiap node baru menjaga jarak tata letaknya dari tetangga
/// yang sudah punya posisi, lalu digeser ke samping sampai tidak menimpa apa pun.
pub fn place_new(mut flow: Flow, fresh: &HashSet<String>) -> Flow {
    let laid = layout(&flow, None);
    let target: HashMap<&str, &Node> = laid.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut placed: Vec<usize> = (0..flow.nodes.len()).filter(|&i| !fresh.contains(&flow.nodes[i].id)).collect();
    let tb = flow.direction != "LR";
    let bottom = if placed.is_empty() { 0.0 } else { max_of(placed.iter().map(|&i| flow.nodes[i].y + flow.nodes[i].h)) };
    let left = if placed.is_empty() { 40.0 } else { min_of(placed.iter().map(|&i| flow.nodes[i].x)) };
    let mut anchor: Option<(f64, f64)> = None;
    for i in 0..flow.nodes.len() {
        if !fresh.contains(&flow.nodes[i].id) {
            continue;
        }
        let id = flow.nodes[i].id.clone();
        let neighbour = flow
            .edges
            .iter()
            .filter_map(|e| {
                if e.from == id {
                    Some(&e.to)
                } else if e.to == id {
                    Some(&e.from)
                } else {
                    None
                }
            })
            .find_map(|other| placed.iter().copied().find(|&p| flow.nodes[p].id == *other));
        let t = target[id.as_str()];
        if let Some(p) = neighbour {
            let tn = target[flow.nodes[p].id.as_str()];
            let (px, py) = (flow.nodes[p].x, flow.nodes[p].y);
            flow.nodes[i].x = px + (t.x - tn.x);
            flow.nodes[i].y = py + (t.y - tn.y);
        } else {
            let (ax, ay) = *anchor.get_or_insert((left - t.x, bottom + 96.0 - t.y));
            flow.nodes[i].x = t.x + ax;
            flow.nodes[i].y = t.y + ay;
            if flow.nodes[i].kind == "lane" {
                flow.nodes[i].w = t.w;
                flow.nodes[i].h = t.h;
            }
        }
        for _ in 0..60 {
            let n = &flow.nodes[i];
            let overlaps = placed.iter().any(|&p| {
                let o = &flow.nodes[p];
                o.kind != "lane" && n.kind != "lane" && n.x < o.x + o.w + 24.0 && o.x < n.x + n.w + 24.0 && n.y < o.y + o.h + 24.0 && o.y < n.y + n.h + 24.0
            });
            if !overlaps {
                break;
            }
            let n = &mut flow.nodes[i];
            if tb {
                n.x += n.w / 2.0 + 24.0;
            } else {
                n.y += n.h / 2.0 + 24.0;
            }
        }
        flow.nodes[i].x = js_round(flow.nodes[i].x);
        flow.nodes[i].y = js_round(flow.nodes[i].y);
        placed.push(i);
    }
    flow
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|v| v != 0.0 && !v.is_nan()).unwrap_or(true),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// Mengedit flow seperti tool AI: replace (diagram baru) atau merge (ubah/tambah per id, hapus id di remove).
pub fn apply_draw(current: &Flow, args: &Value) -> R<Flow> {
    let replace = args["mode"] != "merge";
    let mut base = if replace { json!({ "version": 2, "direction": current.direction, "nodes": [], "edges": [] }) } else { current.to_value() };
    let mut nodes_in: Vec<Value> = args["nodes"].as_array().cloned().unwrap_or_default();
    let mut edges_in: Vec<Value> = args["edges"].as_array().cloned().unwrap_or_default();
    if let Some(source) = args["mermaid"].as_str().filter(|s| !s.trim().is_empty()) {
        let parsed = parse_mermaid(source)?;
        let mut nodes = parsed.nodes;
        nodes.extend(nodes_in);
        nodes_in = nodes;
        let mut edges = parsed.edges;
        edges.extend(edges_in);
        edges_in = edges;
        if !truthy(&args["direction"]) {
            base["direction"] = json!(parsed.direction);
        }
    }
    if truthy(&args["direction"]) {
        base["direction"] = json!(if args["direction"] == "LR" { "LR" } else { "TB" });
    }
    let remove: HashSet<String> = args["remove"].as_array().map(|list| list.iter().map(js_string).collect()).unwrap_or_default();
    let mut nodes: Vec<Value> = base["nodes"].as_array().cloned().unwrap_or_default();
    nodes.retain(|n| !remove.contains(n["id"].as_str().unwrap_or("")));
    let mut edges: Vec<Value> = base["edges"].as_array().cloned().unwrap_or_default();
    edges.retain(|e| {
        let (id, from, to) = (js_string(&e["id"]), js_string(&e["from"]), js_string(&e["to"]));
        !remove.contains(&id) && !remove.contains(&from) && !remove.contains(&to) && !remove.contains(&format!("{from}->{to}"))
    });
    let mut fresh: HashSet<String> = HashSet::new();
    for raw in nodes_in {
        let id = raw.get("id").and_then(|v| v.as_str()).map(String::from);
        check(raw.is_object() && id.is_some(), "Each node needs an id")?;
        let id = id.unwrap();
        if let Some(old) = nodes.iter_mut().find(|n| n["id"] == id.as_str()) {
            if raw.get("kind").is_some() && normalize_kind(&raw["kind"]) != old["kind"].as_str().unwrap_or("") {
                if let Some(map) = old.as_object_mut() {
                    map.remove("w");
                    map.remove("h");
                }
            }
            for key in ["label", "kind", "detail", "path", "lane", "rows", "color", "x", "y", "w", "h"] {
                if let Some(value) = raw.get(key) {
                    old[key] = value.clone();
                }
            }
        } else {
            if !raw["x"].is_number() || !raw["y"].is_number() {
                fresh.insert(id);
            }
            nodes.push(raw);
        }
    }
    for raw in edges_in {
        check(raw.is_object() && truthy(&raw["from"]) && truthy(&raw["to"]), "Each link needs from and to")?;
        let found = edges.iter_mut().find(|e| {
            (truthy(&raw["id"]) && e["id"] == raw["id"])
                || (e["from"] == raw["from"] && e["to"] == raw["to"] && (!truthy(&raw["label"]) || !truthy(&e["label"]) || e["label"] == raw["label"]))
        });
        match found {
            Some(old) => {
                for (key, value) in raw.as_object().unwrap() {
                    old[key] = value.clone();
                }
            }
            None => edges.push(raw),
        }
    }
    base["nodes"] = Value::Array(nodes);
    base["edges"] = Value::Array(edges);
    let flow = validate(&base)?;
    let everything_new = fresh.len() == flow.nodes.len();
    Ok(if args["layout"] == "auto" || ((replace || everything_new) && args["layout"] != "keep") {
        layout(&flow, None)
    } else if !fresh.is_empty() {
        place_new(flow, &fresh)
    } else {
        flow
    })
}

// ---------------------------------------------------------------------------------------------
// Mermaid

const SHAPES: [(&str, &str, &str); 13] = [
    ("([", "])", "stadium"),
    ("[(", ")]", "data"),
    ("[[", "]]", "screen"),
    ("[/", "/]", "process"),
    ("[/", "\\]", "process"),
    ("[\\", "\\]", "process"),
    ("[\\", "/]", "process"),
    ("((", "))", "event"),
    ("{{", "}}", "system"),
    ("[", "]", "process"),
    ("(", ")", "process"),
    ("{", "}", "decision"),
    (">", "]", "note"),
];
const END_WORDS: [&str; 17] =
    ["end", "selesai", "finish", "done", "stop", "exit", "keluar", "tamat", "berhenti", "leave", "quit", "die", "mati", "kalah", "menang", "win", "lose"];

fn word_char(c: Option<char>) -> bool {
    c.map(|c| c.is_ascii_alphanumeric() || c == '_').unwrap_or(false)
}

/// Kata di awal teks (tanpa huruf besar/kecil), diikuti batas kata seperti `\b` di regex.
fn starts_word(text: &str, word: &str) -> Option<usize> {
    let head = text.get(..word.len())?;
    (head.eq_ignore_ascii_case(word) && !word_char(text[word.len()..].chars().next())).then_some(word.len())
}

fn ends_journey(label: &str) -> bool {
    if END_WORDS.iter().any(|w| starts_word(label, w).is_some()) {
        return true;
    }
    // game\s*over
    if label.get(..4).map(|h| h.eq_ignore_ascii_case("game")).unwrap_or(false) {
        return starts_word(label[4..].trim_start(), "over").is_some();
    }
    false
}

fn decode(s: &str) -> String {
    let s = s.replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    // <br>, <br/>, <br /> (huruf besar/kecil) jadi baris baru.
    let mut out = String::with_capacity(s.len());
    let mut rest = s.as_str();
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let tail = &rest[start + 1..];
        let matched = tail.get(..2).filter(|h| h.eq_ignore_ascii_case("br")).and_then(|_| {
            let after = tail[2..].trim_start();
            let after = after.strip_prefix('/').unwrap_or(after);
            after.strip_prefix('>')
        });
        match matched {
            Some(after) => {
                out.push('\n');
                rest = after;
            }
            None => {
                out.push('<');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

fn encode(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', "<br>")
}

/// Pisah satu baris pada ';' di luar tanda kutip dan kurung.
fn statements(line: &str) -> Vec<&str> {
    let mut out = vec![];
    let (mut depth, mut quoted, mut start) = (0usize, false, 0usize);
    for (i, c) in line.char_indices() {
        if c == '"' {
            quoted = !quoted;
        } else if !quoted && "[({".contains(c) {
            depth += 1;
        } else if !quoted && "])}".contains(c) {
            depth = depth.saturating_sub(1);
        } else if c == ';' && !quoted && depth == 0 {
            out.push(&line[start..i]);
            start = i + 1;
        }
    }
    out.push(&line[start..]);
    out
}

#[derive(Debug)]
pub struct Parsed {
    pub direction: String,
    pub nodes: Vec<Value>,
    pub edges: Vec<Value>,
}

struct Link<'a> {
    label: String,
    style: &'static str,
    arrow: &'static str,
    rest: &'a str,
}

fn id_prefix(value: &str) -> usize {
    value.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-')).unwrap_or(value.len())
}

/// Operator tautan tanpa label di awal teks (urutan alternatif sama dengan regex v1).
fn link_operator(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let run = |from: usize, ch: u8| b[from..].iter().take_while(|&&c| c == ch).count();
    // --o / --x diikuti spasi
    if b.len() >= 4 && b.starts_with(b"--") && (b[2] == b'o' || b[2] == b'x') && (b[3] as char).is_whitespace() {
        return Some(3);
    }
    if b.first() == Some(&b'-') {
        let dots = run(1, b'.');
        if dots > 0 {
            if b[1 + dots..].starts_with(b"->") {
                return Some(1 + dots + 2);
            }
            if b.get(1 + dots) == Some(&b'-') {
                return Some(1 + dots + 1);
            }
        }
    }
    let eq = run(0, b'=');
    if eq >= 2 && b.get(eq) == Some(&b'>') {
        return Some(eq + 1);
    }
    if eq >= 3 {
        return Some(eq);
    }
    let dash = run(0, b'-');
    if dash >= 2 && b.get(dash) == Some(&b'>') {
        return Some(dash + 1);
    }
    if dash >= 3 {
        return Some(dash);
    }
    None
}

/// `-- teks -->` (label di tengah operator).
fn text_link(s: &str) -> Option<(String, String, &str)> {
    let open = ["--", "==", "-."].into_iter().find(|o| s.starts_with(o))?;
    let after = &s[2..];
    let label_start = after.len() - after.trim_start().len();
    if label_start == 0 {
        return None;
    }
    let body = &after[label_start..];
    let first = body.chars().next()?;
    if "|>-".contains(first) {
        return None;
    }
    // Label sependek mungkin tanpa '|', lalu spasi dan operator penutup.
    for (j, c) in body.char_indices().skip(1) {
        if body[..j].contains('|') {
            break;
        }
        if !c.is_whitespace() {
            continue;
        }
        let tail = body[j..].trim_start();
        if let Some(close) = ["-->", "==>", ".->", "---", "===", ".-"].into_iter().find(|c| tail.starts_with(c)) {
            let consumed = s.len() - tail.len() + close.len();
            return Some((format!("{open}{close}"), body[..j].to_string(), &s[consumed..]));
        }
    }
    None
}

fn parse_link(value: &str) -> R<Option<Link<'_>>> {
    let (both, s) = match value.strip_prefix('<') {
        Some(rest) => (true, rest),
        None => (false, value),
    };
    let (op, mut label, rest) = if let Some((op, label, rest)) = text_link(s) {
        (op, label, rest)
    } else if let Some(len) = link_operator(s) {
        (s[..len].to_string(), String::new(), &s[len..])
    } else {
        return Ok(None);
    };
    let mut rest = rest.trim();
    if let Some(inner) = rest.strip_prefix('|') {
        let end = inner.find('|');
        check(end.is_some(), "Unclosed link label")?;
        let end = end.unwrap();
        label = inner[..end].to_string();
        rest = inner[end + 1..].trim();
    }
    let arrow = if op.ends_with(['>', 'o', 'x']) {
        if both {
            "both"
        } else {
            "end"
        }
    } else {
        "none"
    };
    let label = label.strip_prefix('"').unwrap_or(&label);
    let label = label.strip_suffix('"').unwrap_or(label);
    Ok(Some(Link { label: decode(label.trim()), style: if op.contains('.') { "dashed" } else { "solid" }, arrow, rest }))
}

struct MermaidNodes {
    list: Vec<Value>,
    index: HashMap<String, usize>,
    lanes: Vec<String>,
}

impl MermaidNodes {
    fn add(&mut self, key: &str, label: Option<String>, shape: Option<&str>) -> R<String> {
        safe_id(key)?;
        let i = match self.index.get(key) {
            Some(&i) => i,
            None => {
                self.list.push(json!({ "id": key, "label": key, "kind": "process", "lane": self.lanes.last().cloned().unwrap_or_default() }));
                self.index.insert(key.to_string(), self.list.len() - 1);
                self.list.len() - 1
            }
        };
        if let Some(label) = label {
            self.list[i]["label"] = json!(decode(&label));
        }
        if let Some(shape) = shape {
            self.list[i]["kind"] = json!(shape);
        }
        Ok(key.to_string())
    }

    fn set(&mut self, key: &str, value: Value) {
        match self.index.get(key) {
            Some(&i) => self.list[i] = value,
            None => {
                self.list.push(value);
                self.index.insert(key.to_string(), self.list.len() - 1);
            }
        }
    }

    fn parse_node<'a>(&mut self, value: &'a str) -> R<(String, &'a str)> {
        let len = id_prefix(value);
        check(len > 0, &format!("Expected a node id near \"{}\"", value.chars().take(40).collect::<String>()))?;
        let mut rest = &value[len..];
        let mut label = None;
        let mut shape = None;
        if let Some(&(open, close, kind)) = SHAPES.iter().find(|(open, close, _)| rest.starts_with(open) && rest[open.len()..].contains(close)) {
            let body = &rest[open.len()..];
            let (inner, after) = if let Some(quoted) = body.strip_prefix('"') {
                let q = quoted.find('"');
                check(q.is_some(), "Unclosed quote in a node label")?;
                let q = q.unwrap();
                let tail = &quoted[q + 1..];
                check(tail.starts_with(close), &format!("Expected {close} after a quoted label"))?;
                (quoted[..q].to_string(), &tail[close.len()..])
            } else {
                let end = body.find(close).unwrap();
                (body[..end].trim().to_string(), &body[end + close.len()..])
            };
            let inner = inner.strip_prefix('`').unwrap_or(&inner);
            let inner = inner.strip_suffix('`').unwrap_or(inner);
            label = Some(inner.to_string());
            shape = Some(kind);
            rest = after;
        }
        let id = self.add(&value[..len], label, shape)?;
        Ok((id, rest.trim()))
    }

    fn parse_list<'a>(&mut self, value: &'a str) -> R<(Vec<String>, &'a str)> {
        let (id, mut rest) = self.parse_node(value)?;
        let mut ids = vec![id];
        while let Some(next) = rest.strip_prefix('&') {
            let (id, after) = self.parse_node(next.trim())?;
            ids.push(id);
            rest = after;
        }
        Ok((ids, rest))
    }
}

fn header_direction(s: &str) -> Option<&'static str> {
    let word = ["flowchart", "graph"].into_iter().find_map(|w| s.get(..w.len()).filter(|h| h.eq_ignore_ascii_case(w)).map(|_| w.len()))?;
    let after = &s[word..];
    let trimmed = after.trim_start();
    if trimmed.len() == after.len() {
        return None;
    }
    let dir = trimmed.get(..2)?;
    if word_char(trimmed[2..].chars().next()) {
        return None;
    }
    match dir.to_ascii_uppercase().as_str() {
        "LR" | "RL" => Some("LR"),
        "TD" | "TB" | "BT" => Some("TB"),
        _ => None,
    }
}

fn lane_slug(title: &str, max: usize) -> String {
    let mut out = String::new();
    for c in title.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_matches('_').chars().take(max).collect()
}

pub fn parse_mermaid(source: &str) -> R<Parsed> {
    check(source.encode_utf16().count() <= 200_000, "Expected text (max 200000 characters)")?;
    let mut direction = "TB";
    let mut nodes = MermaidNodes { list: vec![], index: HashMap::new(), lanes: vec![] };
    let mut edges: Vec<Value> = vec![];
    for raw in source.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        for piece in statements(raw) {
            let s = piece.trim();
            if s.is_empty() || s.starts_with("%%") {
                continue;
            }
            if let Some(dir) = header_direction(s) {
                direction = dir;
                continue;
            }
            if ["classDef", "class", "style", "linkStyle", "click", "direction"].iter().any(|w| s.starts_with(w) && !word_char(s[w.len()..].chars().next())) {
                continue;
            }
            if let Some(spec) = s.strip_prefix("subgraph").filter(|r| r.starts_with(char::is_whitespace)).map(str::trim).filter(|r| !r.is_empty()) {
                let len = id_prefix(spec);
                let with_id = (len > 0).then(|| spec[len..].trim_start()).and_then(|r| r.strip_prefix('[')).and_then(|r| r.strip_suffix(']')).map(|inner| {
                    let inner = inner.trim_start();
                    let inner = inner.strip_prefix('"').unwrap_or(inner);
                    let inner = inner.trim_end();
                    inner.strip_suffix('"').unwrap_or(inner).to_string()
                });
                let (mut key, title) = match with_id {
                    Some(title) => (spec[..len].to_string(), title),
                    None => {
                        let title = spec.strip_prefix('"').unwrap_or(spec);
                        let title = title.strip_suffix('"').unwrap_or(title).to_string();
                        let key = lane_slug(&title, 40);
                        (if key.is_empty() { format!("lane{}", nodes.lanes.len() + 1) } else { key }, title)
                    }
                };
                if nodes.index.get(&key).map(|&i| nodes.list[i]["kind"] != "lane").unwrap_or(false) {
                    key = format!("{key}_lane");
                }
                nodes.set(&key, json!({ "id": key, "label": decode(&title), "kind": "lane", "lane": "" }));
                nodes.lanes.push(key);
                continue;
            }
            if s == "end" {
                nodes.lanes.pop();
                continue;
            }
            let (mut ids, mut rest) = nodes.parse_list(s)?;
            while !rest.is_empty() {
                let link = parse_link(rest)?;
                check(link.is_some(), &format!("Unsupported Mermaid syntax: {}", s.chars().take(120).collect::<String>()))?;
                let link = link.unwrap();
                let (next, after) = nodes.parse_list(link.rest)?;
                for from in &ids {
                    for to in &next {
                        edges.push(json!({ "from": from, "to": to, "label": link.label, "style": link.style, "arrow": link.arrow }));
                    }
                }
                ids = next;
                rest = after;
            }
        }
    }
    // Ujung membulat: tanpa tautan masuk = start, tanpa tautan keluar = end, selain itu dinilai dari katanya.
    for node in nodes.list.iter_mut() {
        if node["kind"] != "stadium" {
            continue;
        }
        let id = node["id"].clone();
        let into = edges.iter().any(|e| e["to"] == id);
        let out = edges.iter().any(|e| e["from"] == id);
        let kind = if !into && out {
            "start"
        } else if (into && !out) || ends_journey(node["label"].as_str().unwrap_or("")) {
            "end"
        } else {
            "start"
        };
        node["kind"] = json!(kind);
    }
    Ok(Parsed { direction: direction.into(), nodes: nodes.list, edges })
}

pub fn from_mermaid(source: &str) -> R<Flow> {
    let parsed = parse_mermaid(source)?;
    let flow = validate(&json!({ "version": 2, "direction": parsed.direction, "nodes": parsed.nodes, "edges": parsed.edges }))?;
    Ok(layout(&flow, None))
}

pub fn to_mermaid(flow: &Flow) -> String {
    let shape = |kind: &str| match kind {
        "start" | "end" => ("([", "])"),
        "decision" => ("{", "}"),
        "event" => ("((", "))"),
        "system" => ("{{", "}}"),
        "data" => ("[(", ")]"),
        "screen" => ("[[", "]]"),
        "note" => (">", "]"),
        _ => ("[", "]"),
    };
    let define = |n: &Node| {
        let (a, b) = shape(&n.kind);
        format!("{}{a}\"{}\"{b}", n.id, encode(if n.label.is_empty() { &n.id } else { &n.label }))
    };
    let mut lines = vec![format!("flowchart {}", if flow.direction == "LR" { "LR" } else { "TD" })];
    for lane in flow.nodes.iter().filter(|n| n.kind == "lane") {
        lines.push(format!("  subgraph {}[\"{}\"]", lane.id, encode(if lane.label.is_empty() { &lane.id } else { &lane.label })));
        for n in flow.nodes.iter().filter(|m| m.lane == lane.id) {
            lines.push(format!("    {}", define(n)));
        }
        lines.push("  end".into());
    }
    for n in flow.nodes.iter().filter(|m| m.kind != "lane" && m.lane.is_empty()) {
        lines.push(format!("  {}", define(n)));
    }
    for e in &flow.edges {
        let op = if e.arrow == "none" {
            (if e.style == "solid" { "---" } else { "-.-" }).to_string()
        } else {
            format!("{}{}", if e.arrow == "both" { "<" } else { "" }, if e.style == "solid" { "-->" } else { "-.->" })
        };
        let label = if e.label.is_empty() { String::new() } else { format!("|\"{}\"|", encode(&e.label)) };
        lines.push(format!("  {} {op}{label} {}", e.from, e.to));
    }
    lines.join("\n")
}

/// Titik awal papan baru (sekaligus contoh gaya yang diminta dari AI).
pub const TEMPLATES: [(&str, &str, &str); 5] = [
    ("blank", "Blank", ""),
    (
        "core_loop",
        "Core game loop",
        r#"flowchart TD
  join(["Player joins"]) --> lobby[["Lobby"]]
  lobby --> round["Start round"]
  round --> play["Play: collect / fight / build"]
  play --> win{"Round won?"}
  win -->|Yes| reward["Earn coins & XP"]
  win -->|No| respawn["Respawn"]
  respawn --> play
  reward --> shop[["Shop"]]
  shop --> upgrade["Buy upgrade"]
  upgrade --> round
  reward -.-> save[("Save profile (DataStore)")]
  shop --> leave(["Leave game"])"#,
    ),
    (
        "onboarding",
        "Player onboarding",
        r#"flowchart TD
  first(["First join"]) --> load["Load profile"]
  load --> isNew{"New player?"}
  isNew -->|Yes| tutorial[["Tutorial screen"]]
  isNew -->|No| hub[["Main hub"]]
  tutorial --> task1["Task 1: move & jump"]
  task1 --> task2["Task 2: first collectible"]
  task2 --> gift["Starter reward"]
  gift --> hub
  hub --> quests["Daily quests"]
  hub --> play(["Play"])"#,
    ),
    (
        "client_server",
        "Client / Server purchase",
        r#"flowchart LR
  subgraph client["Client"]
    press["Player presses Buy"] --> fire(("BuyItem RemoteEvent"))
    ui[["Update shop UI"]]
  end
  subgraph server["Server"]
    check{"Enough coins?"}
    deduct["Deduct coins"] --> grant["Give item"]
    grant --> save[("Save profile")]
    deny["Send error message"]
  end
  fire --> check
  check -->|Yes| deduct
  check -->|No| deny
  save --> ui
  deny -.-> ui"#,
    ),
    (
        "npc_states",
        "NPC state machine",
        r#"flowchart TD
  spawn(["Spawn"]) --> idle["Idle"]
  idle -->|"timer"| patrol["Patrol waypoints"]
  patrol --> sees{"Player in range?"}
  sees -->|No| patrol
  sees -->|Yes| chase["Chase player"]
  chase --> close{"Within 5 studs?"}
  close -->|Yes| attack["Attack"]
  close -->|No| lost{"Lost sight?"}
  lost -->|Yes| idle
  lost -->|No| chase
  attack --> dead{"NPC health 0?"}
  dead -->|No| chase
  dead -->|Yes| die(["Die & drop loot"])"#,
    ),
];

pub fn templates() -> Value {
    json!(TEMPLATES.iter().map(|(id, name, _)| json!({ "id": id, "name": name })).collect::<Vec<_>>())
}

pub fn template_flow(id: &str) -> R<Flow> {
    let template = TEMPLATES.iter().find(|t| t.0 == id);
    check(template.is_some(), "Unknown template")?;
    let source = template.unwrap().2;
    if source.is_empty() {
        Ok(Flow::empty())
    } else {
        from_mermaid(source)
    }
}

// ---------------------------------------------------------------------------------------------
// Papan (boards) di state.json, sama dengan bridge/boards.mjs.

fn legacy(flow: &Value) -> Value {
    let has_nodes = flow["nodes"].as_array().map(|n| !n.is_empty()).unwrap_or(false);
    if has_nodes {
        validate(flow).unwrap_or_else(|_| Flow::empty()).to_value()
    } else {
        Flow::empty().to_value()
    }
}

/// Proyek lama menyimpan satu diagram di state.flow; itu menjadi papan "Main".
fn ensure(state: &mut Value) -> &mut Vec<Value> {
    let empty = state["boards"].as_array().map(|b| b.is_empty()).unwrap_or(true);
    if empty {
        let flow = legacy(&state["flow"]);
        state["boards"] = json!([{ "id": "main", "name": "Main", "rev": 1, "by": "panel", "updatedAt": now_iso(), "flow": flow }]);
    }
    if let Some(map) = state.as_object_mut() {
        map.remove("flow");
    }
    state["boards"].as_array_mut().unwrap()
}

fn needs_ensure(state: &Value) -> bool {
    state["boards"].as_array().map(|b| b.is_empty()).unwrap_or(true) || state.get("flow").is_some()
}

fn meta(board: &Value) -> Value {
    json!({
        "id": board["id"], "name": board["name"], "rev": board["rev"], "by": board["by"], "updatedAt": board["updatedAt"],
        "nodes": board["flow"]["nodes"].as_array().map(|n| n.len()).unwrap_or(0),
        "links": board["flow"]["edges"].as_array().map(|n| n.len()).unwrap_or(0),
    })
}

fn find(boards: &[Value], reference: &str) -> Option<usize> {
    if reference.is_empty() {
        return None;
    }
    let key = reference.trim().to_lowercase();
    boards
        .iter()
        .position(|b| b["id"] == reference)
        .or_else(|| boards.iter().position(|b| b["name"].as_str().map(|n| n.to_lowercase() == key).unwrap_or(false)))
}

fn clean_name(value: &Value) -> R<String> {
    let raw = text_or_empty(value, 200)?;
    let mut flat = String::new();
    for c in raw.chars() {
        if matches!(c, '\r' | '\n' | '\t') {
            if !flat.ends_with(' ') || flat.is_empty() {
                flat.push(' ');
            }
        } else {
            flat.push(c);
        }
    }
    let name: String = flat.trim().chars().take(60).collect();
    check(!name.is_empty(), "Board name required")?;
    Ok(name)
}

fn unique_id(boards: &[Value], name: &str) -> String {
    let base = lane_slug(name, 32);
    let base = if base.is_empty() { "board".to_string() } else { base };
    let mut key = base.clone();
    let mut n = 2;
    while boards.iter().any(|b| b["id"] == key.as_str()) {
        key = format!("{base}_{n}");
        n += 1;
    }
    key
}

fn tombstone(state: &mut Value, name: &Value) {
    if !state["tombstones"].is_object() {
        state["tombstones"] = json!({ "docs": {}, "boards": {} });
    }
    if !state["tombstones"]["boards"].is_object() {
        state["tombstones"]["boards"] = json!({});
    }
    if let Some(name) = name.as_str() {
        state["tombstones"]["boards"][name] = json!(now_iso());
    }
}

pub fn list_boards(store: &Store, project: &str) -> R<Vec<Value>> {
    if needs_ensure(&store.state(project)?) {
        store.update(project, |s| {
            ensure(s);
        })?;
    }
    let mut state = store.state(project)?;
    Ok(ensure(&mut state).iter().map(meta).collect())
}

pub fn get_board(store: &Store, project: &str, reference: &str) -> R<Value> {
    let mut state = store.state(project)?;
    let boards = ensure(&mut state);
    let index = if reference.is_empty() { Some(0) } else { find(boards, reference) };
    index.map(|i| boards[i].clone()).ok_or_else(|| ApiError::bad(format!("Flow board \"{reference}\" not found")))
}

pub fn save_board(store: &Store, project: &str, reference: &str, flow: &Flow, by: &str) -> R<Value> {
    let clean = flow.to_value();
    store.update(project, |s| {
        let boards = ensure(s);
        let index = if reference.is_empty() { Some(0) } else { find(boards, reference) };
        let i = index.ok_or_else(|| ApiError::bad(format!("Flow board \"{reference}\" not found")))?;
        let board = &mut boards[i];
        board["flow"] = clean;
        board["rev"] = json!(board["rev"].as_i64().unwrap_or(0) + 1);
        board["by"] = json!(by);
        board["updatedAt"] = json!(now_iso());
        Ok(board.clone())
    })?
}

pub fn create_board(store: &Store, project: &str, name: &Value, template: &str, by: &str) -> R<Value> {
    let flow = template_flow(template)?.to_value();
    store.update(project, |s| {
        let boards = ensure(s);
        check(boards.len() < MAX_BOARDS, &format!("Maximum {MAX_BOARDS} boards"))?;
        let base = clean_name(name)?;
        let mut clean = base.clone();
        let mut n = 2;
        while find(boards, &clean).is_some() {
            clean = format!("{base} {n}");
            n += 1;
        }
        let created = json!({ "id": unique_id(boards, &clean), "name": clean, "rev": 1, "by": by, "updatedAt": now_iso(), "flow": flow });
        boards.push(created.clone());
        Ok(created)
    })?
}

pub fn rename_board(store: &Store, project: &str, reference: &str, name: &Value) -> R<Value> {
    store.update(project, |s| {
        let boards = ensure(s);
        let i = find(boards, reference).ok_or_else(|| ApiError::bad("Board not found"))?;
        let clean = clean_name(name)?;
        check(find(boards, &clean).map(|o| o == i).unwrap_or(true), "Another board already has that name")?;
        let old = boards[i]["name"].clone();
        let board = &mut boards[i];
        board["name"] = json!(clean);
        board["rev"] = json!(board["rev"].as_i64().unwrap_or(0) + 1);
        board["updatedAt"] = json!(now_iso());
        let renamed = board.clone();
        tombstone(s, &old);
        Ok(renamed)
    })?
}

pub fn delete_board(store: &Store, project: &str, reference: &str) -> R<Vec<Value>> {
    store.update(project, |s| {
        let boards = ensure(s);
        let i = find(boards, reference).ok_or_else(|| ApiError::bad("Board not found"))?;
        check(boards.len() > 1, "Keep at least one board")?;
        let removed = boards.remove(i);
        tombstone(s, &removed["name"]);
        Ok::<(), ApiError>(())
    })??;
    list_boards(store, project)
}

/// Tool AI: menggambar di papan (dibuat kalau belum ada).
pub fn draw_on_board(store: &Store, project: &str, args: &Value) -> R<Value> {
    let name = if truthy(&args["board"]) { Some(clean_name(&args["board"])?) } else { None };
    store.update(project, |s| {
        let boards = ensure(s);
        let index = match &name {
            Some(name) => find(boards, name),
            None => Some(0),
        };
        let i = match index {
            Some(i) => i,
            None => {
                check(boards.len() < MAX_BOARDS, &format!("Maximum {MAX_BOARDS} boards"))?;
                let name = name.clone().unwrap();
                boards.push(json!({ "id": unique_id(boards, &name), "name": name, "rev": 0, "by": "ai", "updatedAt": "", "flow": Flow::empty().to_value() }));
                boards.len() - 1
            }
        };
        let current = validate(&boards[i]["flow"]).unwrap_or_else(|_| Flow::empty());
        let flow = apply_draw(&current, args)?;
        let board = &mut boards[i];
        board["flow"] = flow.to_value();
        board["rev"] = json!(board["rev"].as_i64().unwrap_or(0) + 1);
        board["by"] = json!("ai");
        board["updatedAt"] = json!(now_iso());
        Ok(board.clone())
    })?
}

/// Papan ringkas untuk AI (read_flow).
pub fn compact_board(board: &Value) -> Value {
    let flow = &board["flow"];
    let nodes: Vec<Value> = flow["nodes"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|n| {
                    let mut out = json!({ "id": n["id"], "label": n["label"], "kind": n["kind"] });
                    if truthy(&n["lane"]) {
                        out["lane"] = n["lane"].clone();
                    }
                    if let Some(detail) = n["detail"].as_str().filter(|d| !d.is_empty()) {
                        out["detail"] = json!(clip(detail, 300));
                    }
                    if n["rows"].as_array().map(|r| !r.is_empty()).unwrap_or(false) {
                        out["rows"] = n["rows"].clone();
                    }
                    if truthy(&n["path"]) {
                        out["path"] = n["path"].clone();
                    }
                    out
                })
                .collect()
        })
        .unwrap_or_default();
    let edges: Vec<Value> = flow["edges"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|e| {
                    let mut out = json!({ "id": e["id"], "from": e["from"], "to": e["to"] });
                    if truthy(&e["label"]) {
                        out["label"] = e["label"].clone();
                    }
                    if e["style"] != "solid" {
                        out["style"] = e["style"].clone();
                    }
                    out
                })
                .collect()
        })
        .unwrap_or_default();
    json!({ "board": board["name"], "direction": flow["direction"], "nodes": nodes, "edges": edges })
}

// ---------------------------------------------------------------------------------------------
// Ekspor / impor file, sama dengan v1: satu papan -> "<nama>.flow.json", semua -> "<label>.flows.json".

pub fn default_folder() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    home.join("Documents").join("ProNesiaCLI Flows")
}

fn file_safe(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        let bad = "<>:\"/\\|?*".contains(c) || (c as u32) < 0x20;
        if bad {
            if !out.ends_with('-') {
                out.push('-');
            }
        } else if c.is_whitespace() {
            if !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
    }
    let out: String = out.trim().chars().take(80).collect();
    if out.is_empty() {
        "board".into()
    } else {
        out
    }
}

fn clean_folder(folder: &Value) -> R<PathBuf> {
    match folder.as_str().map(str::trim).filter(|f| !f.is_empty()) {
        Some(raw) => {
            check(raw.chars().count() <= 1000, "Expected text (max 1000 characters)")?;
            let raw = raw.strip_prefix('"').unwrap_or(raw);
            let raw = raw.strip_suffix('"').unwrap_or(raw);
            Ok(PathBuf::from(raw))
        }
        None => Ok(default_folder()),
    }
}

pub fn export_boards(store: &Store, project: &str, body: &Value) -> R<Value> {
    let target = clean_folder(&body["folder"])?;
    std::fs::create_dir_all(&target)?;
    let mut state = store.state(project)?;
    let boards = ensure(&mut state);
    if body["all"] == true {
        let label = body["label"].as_str().filter(|l| !l.is_empty()).unwrap_or("Flow boards");
        let file = target.join(format!("{}.flows.json", file_safe(label)));
        let list: Vec<Value> = boards.iter().map(|b| json!({ "name": b["name"], "flow": b["flow"] })).collect();
        atomic_write(&file, serde_json::to_string_pretty(&json!({ "pronesiaFlows": 1, "boards": list }))?.as_bytes())?;
        return Ok(json!({ "file": file, "count": boards.len() }));
    }
    let reference = body["board"].as_str().unwrap_or("");
    let index = if reference.is_empty() { Some(0) } else { find(boards, reference) };
    let board = &boards[index.ok_or_else(|| ApiError::bad("Board not found"))?];
    let file = target.join(format!("{}.flow.json", file_safe(board["name"].as_str().unwrap_or(""))));
    atomic_write(&file, serde_json::to_string_pretty(&json!({ "pronesiaFlow": 1, "name": board["name"], "flow": board["flow"] }))?.as_bytes())?;
    Ok(json!({ "file": file, "count": 1 }))
}

fn strip_flow_ext(name: &str) -> String {
    let lower = name.to_lowercase();
    for ext in [".flows.json", ".flow.json", ".json", ".mmd", ".mermaid", ".md", ".txt"] {
        if lower.ends_with(ext) {
            return name[..name.len() - ext.len()].to_string();
        }
    }
    name.to_string()
}

/// .flow.json (satu papan), .flows.json (banyak), JSON flow biasa, dan Mermaid (.mmd/.md/.txt).
fn parse_flow_file(name: &str, content: &str) -> R<Vec<(String, Flow)>> {
    let base = strip_flow_ext(name);
    let trimmed = content.strip_prefix('\u{feff}').unwrap_or(content).trim();
    if trimmed.starts_with('{') {
        let data: Value = serde_json::from_str(trimmed)?;
        if let Some(list) = data["boards"].as_array() {
            // Bundel melewati papan kosong (tiap peta punya "Main" kosong bawaan).
            return list
                .iter()
                .filter(|b| b["flow"]["nodes"].as_array().map(|n| !n.is_empty()).unwrap_or(false))
                .map(|b| Ok((b["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(&base).to_string(), validate(&b["flow"])?)))
                .collect();
        }
        if truthy(&data["flow"]) {
            return Ok(vec![(data["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(&base).to_string(), validate(&data["flow"])?)]);
        }
        return Ok(vec![(base, validate(&data)?)]);
    }
    let source = trimmed.find("```mermaid").and_then(|start| {
        let body = &trimmed[start + "```mermaid".len()..];
        body.find("```").map(|end| body[..end].to_string())
    });
    Ok(vec![(base, from_mermaid(source.as_deref().unwrap_or(trimmed))?)])
}

pub fn import_files(store: &Store, project: &str, files: &[Value]) -> R<Value> {
    check(!files.is_empty() && files.len() <= 50, "Give 1-50 files")?;
    let mut imported = vec![];
    let mut failed = vec![];
    for file in files {
        let name = file["name"].as_str().unwrap_or("").to_string();
        let result = (|| -> R<Vec<String>> {
            let content = file["content"].as_str().ok_or_else(|| ApiError::bad("Expected text (max 5000000 characters)"))?;
            check(content.encode_utf16().count() <= 5_000_000, "Expected text (max 5000000 characters)")?;
            let mut names = vec![];
            for (board_name, flow) in parse_flow_file(&name, content)? {
                let label = if board_name.is_empty() { "Imported".to_string() } else { board_name };
                let created = create_board(store, project, &json!(label), "blank", "panel")?;
                save_board(store, project, created["id"].as_str().unwrap_or(""), &flow, "panel")?;
                names.push(created["name"].as_str().unwrap_or("").to_string());
            }
            Ok(names)
        })();
        match result {
            Ok(names) => imported.extend(names),
            Err(error) => failed.push(format!("{name}: {}", error.message)),
        }
    }
    check(!imported.is_empty(), &if failed.is_empty() { "Nothing imported".to_string() } else { failed.join("; ") })?;
    Ok(json!({ "imported": imported, "failed": failed, "boards": list_boards(store, project)? }))
}

pub fn read_paths(paths: &[Value]) -> R<Vec<Value>> {
    check(!paths.is_empty() && paths.len() <= 20, "Give 1-20 file or folder paths")?;
    let wanted = |name: &str| {
        let lower = name.to_lowercase();
        [".flows.json", ".flow.json", ".json", ".mmd", ".mermaid"].iter().any(|e| lower.ends_with(e))
    };
    let mut files = vec![];
    for raw in paths {
        let raw = raw.as_str().unwrap_or("").trim();
        let raw = raw.strip_prefix('"').unwrap_or(raw);
        let raw = raw.strip_suffix('"').unwrap_or(raw);
        let resolved = Path::new(raw);
        check(!raw.is_empty() && resolved.exists(), &format!("Not found: {raw}"))?;
        let list: Vec<PathBuf> = if resolved.is_dir() {
            let mut list: Vec<PathBuf> = std::fs::read_dir(resolved)?
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.is_file() && wanted(&p.file_name().unwrap_or_default().to_string_lossy()))
                .collect();
            list.sort();
            list
        } else {
            vec![resolved.to_path_buf()]
        };
        for file in list {
            let name = file.file_name().unwrap_or_default().to_string_lossy().to_string();
            check(std::fs::metadata(&file)?.len() <= 5_000_000, &format!("{name} is too large"))?;
            files.push(json!({ "name": name, "content": std::fs::read_to_string(&file)? }));
        }
    }
    check(!files.is_empty(), "No .flow.json, .flows.json, .json or .mmd files found")?;
    Ok(files)
}

/// Ekspor satu papan sebagai teks (Mermaid atau JSON), disimpan juga di folder exports proyek.
pub fn export_text(store: &Store, project: &str, reference: &str, mermaid: bool) -> R<Value> {
    let board = get_board(store, project, reference)?;
    let flow = validate(&board["flow"])?;
    let content = if mermaid { to_mermaid(&flow) } else { serde_json::to_string_pretty(&flow)? };
    let mut base: String = String::new();
    for c in board["name"].as_str().unwrap_or("").chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            base.push(c);
        } else if !base.ends_with('_') {
            base.push('_');
        }
    }
    let base: String = base.chars().take(40).collect();
    let base = if base.is_empty() { "flow".to_string() } else { base };
    let file = store.project_dir(project)?.join("exports").join(format!("{base}.{}", if mermaid { "mmd" } else { "json" }));
    atomic_write(&file, content.as_bytes())?;
    Ok(json!({ "content": content, "file": file }))
}

pub fn summary(store: &Store, project: &str) -> R<String> {
    let mut state = store.state(project)?;
    Ok(ensure(&mut state)
        .iter()
        .map(|b| format!("{} ({} nodes)", b["name"].as_str().unwrap_or(""), b["flow"]["nodes"].as_array().map(|n| n.len()).unwrap_or(0)))
        .collect::<Vec<_>>()
        .join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(flow: &Flow) -> Vec<&str> {
        flow.nodes.iter().map(|n| n.id.as_str()).collect()
    }

    #[test]
    fn validates_like_v1() {
        let flow = validate(&json!({
            "direction": "LR",
            "nodes": [
                { "id": "a", "label": "Mulai", "kind": "Begin", "x": 10.4, "y": "7" },
                { "id": "b", "label": "Pilih?", "kind": "condition", "w": 100, "h": 180 },
                { "id": "t", "label": "Item", "kind": "datastore", "rows": [["Sword", 25, 100], "Shield | 10"] },
                { "id": "lane1", "label": "Server", "kind": "group" },
                { "id": "c", "kind": "weird", "lane": "lane1", "color": "neon" },
                { "id": "d", "lane": "missing" },
            ],
            "edges": [{ "from": "a", "to": "b", "id": "x" }, { "from": "b", "to": "c", "id": "x", "style": "dashed", "route": "zig" }],
        }))
        .unwrap();
        assert_eq!(flow.direction, "LR");
        assert_eq!(flow.nodes[0].kind, "start");
        assert_eq!((flow.nodes[0].x, flow.nodes[0].y, flow.nodes[0].w), (10.0, 0.0, 168.0));
        assert_eq!((flow.nodes[1].kind.as_str(), flow.nodes[1].w, flow.nodes[1].h), ("decision", 180.0, 180.0));
        assert_eq!(flow.nodes[2].rows, vec!["Sword | 25 | 100", "Shield | 10"]);
        assert_eq!(flow.nodes[2].h, 88.0);
        assert_eq!(flow.nodes[3].kind, "lane");
        assert_eq!((flow.nodes[4].kind.as_str(), flow.nodes[4].lane.as_str(), flow.nodes[4].color.as_str()), ("process", "lane1", ""));
        assert_eq!(flow.nodes[5].lane, "");
        assert_eq!(flow.edges[0].id, "x");
        assert_eq!(flow.edges[1].id, "e2_2");
        assert_eq!((flow.edges[1].style.as_str(), flow.edges[1].route.as_str()), ("dashed", "ortho"));
        // Bilangan bulat ditulis tanpa ".0" (seperti JSON.stringify di v1).
        let text = serde_json::to_string(&flow).unwrap();
        assert!(text.contains("\"x\":10,"), "{text}");
        assert!(text.contains("\"fromSide\":\"auto\""));
        assert!(validate(&json!({ "nodes": [{ "id": "a" }, { "id": "a" }] })).unwrap_err().message.contains("Duplicate"));
        assert!(validate(&json!({ "nodes": [{ "id": "a" }], "edges": [{ "from": "a", "to": "z" }] })).unwrap_err().message.contains("missing node"));
        assert!(validate(&json!({ "nodes": [{ "id": "a b" }] })).is_err());
    }

    #[test]
    fn mermaid_round_trip() {
        let parsed = parse_mermaid(
            "flowchart LR\n  a([\"Mulai\"]) -- Ya --> b{Cek?}; b -->|\"Tidak\"| c[[Layar]] & d((Sinyal))\n  subgraph srv[\"Server &amp; DB\"]\n    e[(Data)] -.-> f{{Modul}}\n  end\n  f <--> g([Game over])\n  %% komentar\n  classDef x fill:#fff\n  g --- a",
        )
        .unwrap();
        assert_eq!(parsed.direction, "LR");
        let kinds: Vec<(&str, &str)> = parsed.nodes.iter().map(|n| (n["id"].as_str().unwrap(), n["kind"].as_str().unwrap())).collect();
        assert_eq!(
            kinds,
            vec![("a", "start"), ("b", "decision"), ("c", "screen"), ("d", "event"), ("srv", "lane"), ("e", "data"), ("f", "system"), ("g", "end")]
        );
        assert_eq!(parsed.nodes[4]["label"], "Server & DB");
        assert_eq!(parsed.nodes[5]["lane"], "srv");
        assert_eq!(parsed.edges.len(), 6);
        assert_eq!(parsed.edges[0]["label"], "Ya");
        assert_eq!(parsed.edges[1]["label"], "Tidak");
        assert_eq!((parsed.edges[1]["to"].as_str(), parsed.edges[2]["to"].as_str()), (Some("c"), Some("d")));
        assert_eq!(parsed.edges[3]["style"], "dashed");
        assert_eq!(parsed.edges[4]["arrow"], "both");
        assert_eq!(parsed.edges[5]["arrow"], "none");
        let flow = from_mermaid("graph TD\nA[\"Halo <br> dunia\"] --> B").unwrap();
        assert_eq!(flow.nodes[0].label, "Halo \n dunia");
        let text = to_mermaid(&flow);
        assert_eq!(text, "flowchart TD\n  A[\"Halo <br> dunia\"]\n  B[\"B\"]\n  A --> B");
        let again = from_mermaid(&text).unwrap();
        assert_eq!(ids(&again), vec!["A", "B"]);
        assert!(parse_mermaid("a --> ").is_err());
        assert!(parse_mermaid("a ~~> b").unwrap_err().message.contains("Unsupported Mermaid syntax"));
    }

    #[test]
    fn templates_layout_without_overlap() {
        for (id, _, _) in TEMPLATES {
            let flow = template_flow(id).unwrap();
            if id == "blank" {
                assert!(flow.nodes.is_empty());
                continue;
            }
            assert!(flow.nodes.iter().all(|n| n.x >= 40.0 && n.y >= 40.0), "{id}");
            assert_eq!(flow.nodes.iter().map(|n| n.x).fold(f64::INFINITY, f64::min), 40.0);
            let boxes: Vec<&Node> = flow.nodes.iter().filter(|n| n.kind != "lane").collect();
            for (i, a) in boxes.iter().enumerate() {
                for b in &boxes[i + 1..] {
                    let overlap = a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
                    assert!(!overlap, "{id}: {} overlaps {}", a.id, b.id);
                }
            }
        }
        // Core loop TB: "Player joins" di atas, tiap tautan maju turun ke lapisan berikutnya.
        let flow = template_flow("core_loop").unwrap();
        let y = |id: &str| flow.nodes.iter().find(|n| n.id == id).unwrap().y;
        assert!(y("join") < y("lobby") && y("lobby") < y("round") && y("round") < y("play") && y("play") < y("win"));
        assert_eq!(flow.nodes.iter().find(|n| n.id == "join").unwrap().kind, "start");
        assert_eq!(flow.nodes.iter().find(|n| n.id == "leave").unwrap().kind, "end");
        // Swimlane LR: node di dalam kotak lane-nya.
        let flow = template_flow("client_server").unwrap();
        for n in flow.nodes.iter().filter(|n| !n.lane.is_empty()) {
            let lane = flow.nodes.iter().find(|l| l.id == n.lane).unwrap();
            assert!(n.x >= lane.x && n.y >= lane.y && n.x + n.w <= lane.x + lane.w && n.y + n.h <= lane.y + lane.h, "{} outside {}", n.id, lane.id);
        }
    }

    #[test]
    fn draw_merge_keeps_positions() {
        let first = apply_draw(
            &Flow::empty(),
            &json!({ "nodes": [{ "id": "a", "label": "A", "kind": "start" }, { "id": "b", "label": "B" }], "edges": [{ "from": "a", "to": "b" }] }),
        )
        .unwrap();
        assert_eq!(first.nodes[0].y, 40.0);
        let mut moved = first.clone();
        moved.nodes[1].x = 900.0;
        let merged = apply_draw(
            &moved,
            &json!({ "mode": "merge", "nodes": [{ "id": "b", "label": "B2" }, { "id": "c", "label": "C" }], "edges": [{ "from": "b", "to": "c", "label": "lanjut" }], "remove": ["a"] }),
        )
        .unwrap();
        assert_eq!(ids(&merged), vec!["b", "c"]);
        let b = &merged.nodes[0];
        assert_eq!((b.label.as_str(), b.x), ("B2", 900.0));
        let c = &merged.nodes[1];
        assert!(c.y > b.y, "c ditaruh di bawah b");
        assert_eq!(merged.edges.len(), 1);
        assert_eq!(merged.edges[0].label, "lanjut");
        // Ubah jenis: ukuran kembali ke bawaan jenis baru.
        let changed = apply_draw(&merged, &json!({ "mode": "merge", "nodes": [{ "id": "c", "kind": "decision" }] })).unwrap();
        assert_eq!((changed.nodes[1].w, changed.nodes[1].h), (136.0, 136.0));
        // Mermaid lewat draw_flow.
        let drawn = apply_draw(&Flow::empty(), &json!({ "mermaid": "flowchart LR\n x --> y" })).unwrap();
        assert_eq!(drawn.direction, "LR");
        assert!(drawn.nodes[1].x > drawn.nodes[0].x);
    }

    #[test]
    fn boards_like_v1() {
        let dir = std::env::temp_dir().join(format!("pn2-flow-{}", new_id()));
        let store = Store::open(&dir).unwrap();
        // Proyek lama: satu diagram di state.flow jadi papan "Main".
        store.update("p", |s| s["flow"] = json!({ "nodes": [{ "id": "old", "label": "Lama" }], "edges": [] })).unwrap();
        let boards = list_boards(&store, "p").unwrap();
        assert_eq!(boards.len(), 1);
        assert_eq!((boards[0]["id"].as_str(), boards[0]["nodes"].as_i64()), (Some("main"), Some(1)));
        assert!(store.state("p").unwrap().get("flow").is_none(), "state.flow dipindahkan ke boards");
        let created = create_board(&store, "p", &json!("Core loop"), "core_loop", "panel").unwrap();
        assert_eq!(created["id"], "core_loop");
        let twin = create_board(&store, "p", &json!("core loop"), "blank", "panel").unwrap();
        assert_eq!((twin["name"].as_str(), twin["id"].as_str()), (Some("core loop 2"), Some("core_loop_2")));
        let renamed = rename_board(&store, "p", "core_loop_2", &json!("Toko\nitem")).unwrap();
        assert_eq!(renamed["name"], "Toko item");
        assert!(rename_board(&store, "p", "core_loop_2", &json!("Main")).is_err());
        assert_eq!(delete_board(&store, "p", "Toko item").unwrap().len(), 2);
        assert!(store.state("p").unwrap()["tombstones"]["boards"]["Toko item"].is_string());
        let drawn = draw_on_board(&store, "p", &json!({ "board": "Shop purchase", "nodes": [{ "id": "a", "label": "Buy" }] })).unwrap();
        assert_eq!((drawn["id"].as_str(), drawn["rev"].as_i64(), drawn["by"].as_str()), (Some("shop_purchase"), Some(1), Some("ai")));
        let compact = compact_board(&get_board(&store, "p", "shop purchase").unwrap());
        assert_eq!(compact["nodes"][0], json!({ "id": "a", "label": "Buy", "kind": "process" }));
        // Ekspor lalu impor kembali.
        let out = dir.join("out");
        let all = export_boards(&store, "p", &json!({ "all": true, "folder": out.to_string_lossy() })).unwrap();
        assert_eq!(all["count"], 3);
        let files = read_paths(&[json!(out.to_string_lossy())]).unwrap();
        let result = import_files(&store, "p", &files).unwrap();
        // Papan "Main" lama punya 1 node, jadi ikut; bundel melewati papan kosong saja.
        assert_eq!(result["imported"], json!(["Main 2", "Core loop 2", "Shop purchase 2"]));
        let mermaid = import_files(&store, "p", &[json!({ "name": "alur.md", "content": "Catatan\n```mermaid\nflowchart TD\n a --> b\n```" })]).unwrap();
        assert_eq!(mermaid["imported"], json!(["alur"]));
        assert!(import_files(&store, "p", &[json!({ "name": "rusak.json", "content": "{" })]).unwrap_err().message.contains("rusak.json"));
        let text = export_text(&store, "p", "alur", true).unwrap();
        assert!(text["content"].as_str().unwrap().starts_with("flowchart TD"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
