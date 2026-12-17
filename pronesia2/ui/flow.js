// ProNesia CLI 2: tab Flow. Papan diagram per place (format sama dengan v1), digambar sebagai SVG.
// Seret node, hubungkan, ubah di panel kanan, rapikan otomatis, urungkan, Mermaid, ekspor/impor.
"use strict";
const F = { boards: [], templates: [], board: null, rev: 0, flow: null, sel: null, connectFrom: null, connecting: false,
  view: { x: 0, y: 0, k: 1 }, undo: [], redo: [], saveTimer: null, saving: false, dirty: false, loadedFor: "" };
const NS = "http://www.w3.org/2000/svg";
const FLOW_KINDS = [["process", "Langkah"], ["decision", "Keputusan"], ["start", "Mulai"], ["end", "Selesai"], ["screen", "Layar UI"],
  ["system", "Sistem server"], ["event", "Event / Remote"], ["data", "Tabel data"], ["note", "Catatan"], ["lane", "Jalur (lane)"]];
const FLOW_COLORS = { teal: "#2bb5a3", blue: "#4f8cff", green: "#38c172", red: "#ef5b5b", amber: "#f0b429", purple: "#9b6cff", pink: "#ec5fa8", gray: "#8a93ad" };
const KIND_COLOR = { start: "green", end: "red", process: "blue", decision: "amber", screen: "purple", system: "teal", event: "pink", data: "gray", note: "amber", lane: "gray" };
const DEFAULT_SIZE = { start: [168, 48], end: [168, 48], decision: [136, 136], event: [160, 52], data: [260, 64], note: [210, 96], lane: [520, 360], screen: [200, 112], system: [196, 76], process: [184, 64] };

function svg(tag, attrs, ...kids) {
  const e = document.createElementNS(NS, tag);
  for (const [k, v] of Object.entries(attrs || {})) if (v !== undefined && v !== null) e.setAttribute(k, v);
  for (const k of kids.flat()) if (k !== null && k !== undefined) e.append(k.nodeType ? k : document.createTextNode(String(k)));
  return e;
}
const nodeById = (id) => F.flow.nodes.find((n) => n.id === id);
const colorOf = (n) => FLOW_COLORS[n.color] || FLOW_COLORS[KIND_COLOR[n.kind]] || FLOW_COLORS.blue;

// ---------- memuat & menyimpan ----------
async function loadFlow(force) {
  const data = await api("/api/flow/boards?" + P());
  F.boards = data.boards; F.templates = data.templates;
  const sel = $("flow-board"); sel.textContent = "";
  for (const b of F.boards) sel.append(el("option", { value: b.id }, `${b.name} (${b.nodes})`));
  const tpl = $("flow-template");
  if (!tpl.options.length) for (const t of F.templates) tpl.append(el("option", { value: t.id }, t.name));
  const wanted = F.loadedFor === S.project && F.board && F.boards.some((b) => b.id === F.board) ? F.board : (localStorage.getItem("pn2.flow." + S.project) || "");
  const id = F.boards.some((b) => b.id === wanted) ? wanted : F.boards[0].id;
  sel.value = id;
  const meta = F.boards.find((b) => b.id === id);
  if (force || id !== F.board || F.loadedFor !== S.project || (meta.rev !== F.rev && !F.dirty && !F.saving)) await openBoard(id);
}

async function openBoard(id) {
  if (F.dirty) await saveFlow().catch(() => {});
  const b = await api("/api/flow/get", { project: S.project, board: id });
  F.project = S.project; F.board = b.id; F.rev = b.rev; F.flow = b.flow; F.sel = null; F.undo = []; F.redo = []; F.dirty = false; F.loadedFor = S.project;
  localStorage.setItem("pn2.flow." + S.project, b.id);
  $("flow-board").value = b.id; $("flow-dir").value = b.flow.direction;
  render(); fitView(); inspect();
  flowStatus(b.by === "ai" ? "Terakhir digambar oleh AI" : "");
}

// Hanya dipanggil dari onChange (long-poll): muat ulang kalau AI menggambar di papan ini.
async function flowChanged() {
  if (S.tab !== "flow" || F.dirty || F.saving || F.drag) return;
  const data = await api("/api/flow/boards?" + P());
  const meta = data.boards.find((b) => b.id === F.board);
  if (data.boards.length !== F.boards.length || !meta || meta.rev !== F.rev) await loadFlow();
}

function flowStatus(text) { $("flow-status").textContent = text || ""; }

function change(mutate) {
  F.undo.push(JSON.stringify(F.flow)); if (F.undo.length > 60) F.undo.shift(); F.redo = [];
  mutate(); render(); inspect(); scheduleSave();
}
function scheduleSave() {
  F.dirty = true; flowStatus("Belum disimpan…");
  clearTimeout(F.saveTimer); F.saveTimer = setTimeout(() => saveFlow().catch((e) => toast(e.message, true)), 600);
}
async function saveFlow() {
  if (!F.dirty || F.saving) return;
  F.saving = true;
  const flow = JSON.stringify(F.flow);
  try {
    const b = await api("/api/flow/save", { project: F.project, board: F.board, flow: F.flow, rev: F.rev });
    if (F.project !== S.project) { F.dirty = false; return; }
    F.rev = b.rev;
    if (JSON.stringify(F.flow) === flow) { F.flow = b.flow; F.dirty = false; flowStatus("Tersimpan"); render(); inspect(); }
  } catch (e) {
    if (/changed since/i.test(e.message)) {
      const mine = flow; F.dirty = false;
      await openBoard(F.board);
      F.undo.push(mine);
      toast("Papan ini baru diubah AI, jadi versi terbaru dimuat. Tekan Urungkan kalau mau kembali ke versimu.", true);
    } else throw e;
  } finally {
    F.saving = false;
    if (F.dirty) scheduleSave();
  }
}

// ---------- menggambar ----------
function wrapText(text, width, maxLines) {
  const per = Math.max(6, Math.floor(width / 7.4));
  const lines = [];
  for (const para of String(text || "").split("\n")) {
    let line = "";
    for (const word of para.split(/\s+/)) {
      if (!word) continue;
      if ((line + " " + word).trim().length > per && line) { lines.push(line); line = word; } else line = (line + " " + word).trim();
      while (line.length > per) { lines.push(line.slice(0, per)); line = line.slice(per); }
    }
    lines.push(line);
  }
  if (lines.length > maxLines) { lines.length = maxLines; lines[maxLines - 1] = lines[maxLines - 1].slice(0, per - 1) + "…"; }
  return lines;
}
function label(text, cx, cy, width, maxLines, cls) {
  const lines = wrapText(text, width, maxLines);
  const t = svg("text", { x: cx, y: cy - (lines.length - 1) * 8.5, class: cls || "fl-text", "text-anchor": "middle", "dominant-baseline": "middle" });
  lines.forEach((l, i) => t.append(svg("tspan", { x: cx, dy: i ? 17 : 0 }, l)));
  return t;
}

function shape(n) {
  const c = colorOf(n); const { x, y, w, h } = n;
  const g = svg("g", { class: "fl-node" + (F.sel && F.sel.node === n.id ? " sel" : "") + (F.connectFrom === n.id ? " from" : ""), "data-id": n.id });
  const fill = c + "22"; const stroke = c;
  switch (n.kind) {
    case "lane":
      g.append(svg("rect", { x, y, width: w, height: h, rx: 10, fill: c + "10", stroke, "stroke-dasharray": "6 4" }),
        svg("rect", { x, y, width: w, height: 30, rx: 10, fill: c + "33" }),
        svg("text", { x: x + 12, y: y + 20, class: "fl-lane" }, n.label || n.id));
      return g;
    case "start": case "end":
      g.append(svg("rect", { x, y, width: w, height: h, rx: h / 2, fill, stroke, "stroke-width": 2 })); break;
    case "decision":
      g.append(svg("polygon", { points: `${x + w / 2},${y} ${x + w},${y + h / 2} ${x + w / 2},${y + h} ${x},${y + h / 2}`, fill, stroke, "stroke-width": 2 })); break;
    case "system": {
      const d = 16;
      g.append(svg("polygon", { points: `${x + d},${y} ${x + w - d},${y} ${x + w},${y + h / 2} ${x + w - d},${y + h} ${x + d},${y + h} ${x},${y + h / 2}`, fill, stroke, "stroke-width": 2 })); break;
    }
    case "event":
      g.append(svg("ellipse", { cx: x + w / 2, cy: y + h / 2, rx: w / 2, ry: h / 2, fill, stroke, "stroke-width": 2 })); break;
    case "screen":
      g.append(svg("rect", { x, y, width: w, height: h, rx: 8, fill, stroke, "stroke-width": 2 }), svg("line", { x1: x, y1: y + 18, x2: x + w, y2: y + 18, stroke }),
        svg("circle", { cx: x + 10, cy: y + 9, r: 3, fill: stroke }), svg("circle", { cx: x + 20, cy: y + 9, r: 3, fill: stroke }));
      g.append(label(n.label || n.id, x + w / 2, y + 18 + (h - 18) / 2, w - 16, 4)); return g;
    case "note":
      g.append(svg("path", { d: `M${x},${y} H${x + w - 16} L${x + w},${y + 16} V${y + h} H${x} Z`, fill: c + "18", stroke, "stroke-dasharray": "4 3" }));
      g.append(label(n.label || n.id, x + w / 2, y + h / 2, w - 16, 5, "fl-text small")); return g;
    case "data": {
      g.append(svg("rect", { x, y, width: w, height: h, rx: 6, fill, stroke, "stroke-width": 2 }), svg("rect", { x, y, width: w, height: 32, rx: 6, fill: c + "40" }));
      g.append(svg("text", { x: x + w / 2, y: y + 20, class: "fl-text b", "text-anchor": "middle" }, n.label || n.id));
      (n.rows || []).forEach((r, i) => {
        g.append(svg("line", { x1: x, y1: y + 32 + i * 24, x2: x + w, y2: y + 32 + i * 24, stroke: c + "66" }));
        g.append(svg("text", { x: x + 10, y: y + 32 + i * 24 + 16, class: "fl-text small mono" }, r.length > w / 7 ? r.slice(0, Math.floor(w / 7) - 1) + "…" : r));
      });
      return g;
    }
    default:
      g.append(svg("rect", { x, y, width: w, height: h, rx: 8, fill, stroke, "stroke-width": 2 }));
  }
  g.append(label(n.label || n.id, x + w / 2, y + h / 2, n.kind === "decision" ? w * 0.62 : w - 16, n.kind === "decision" ? 3 : 3));
  if (n.detail) g.append(svg("circle", { cx: x + w - 8, cy: y + 8, r: 3.5, class: "fl-dot" }));
  return g;
}

function sideOf(a, b, preferred) {
  if (preferred && preferred !== "auto") return preferred;
  const dx = (b.x + b.w / 2) - (a.x + a.w / 2); const dy = (b.y + b.h / 2) - (a.y + a.h / 2);
  if (F.flow.direction === "LR") return Math.abs(dx) >= Math.abs(dy) * 0.5 ? (dx >= 0 ? "right" : "left") : (dy >= 0 ? "bottom" : "top");
  return Math.abs(dy) >= Math.abs(dx) * 0.5 ? (dy >= 0 ? "bottom" : "top") : (dx >= 0 ? "right" : "left");
}
function port(n, side) {
  if (side === "top") return [n.x + n.w / 2, n.y];
  if (side === "bottom") return [n.x + n.w / 2, n.y + n.h];
  if (side === "left") return [n.x, n.y + n.h / 2];
  return [n.x + n.w, n.y + n.h / 2];
}
const vertical = (s) => s === "top" || s === "bottom";
function edgePath(e) {
  const a = nodeById(e.from); const b = nodeById(e.to);
  if (!a || !b) return null;
  if (a === b) { const [x, y] = port(a, "right"); return { d: `M${x},${y - 12} h32 v24 h-32`, mid: [x + 32, y] }; }
  const fs = sideOf(a, b, e.fromSide); const ts = sideOf(b, a, e.toSide);
  const [x1, y1] = port(a, fs); const [x2, y2] = port(b, ts);
  if (e.route === "straight") return { d: `M${x1},${y1} L${x2},${y2}`, mid: [(x1 + x2) / 2, (y1 + y2) / 2] };
  if (e.route === "curve") {
    const k = Math.max(40, Math.hypot(x2 - x1, y2 - y1) / 3);
    const c1 = vertical(fs) ? [x1, y1 + (fs === "bottom" ? k : -k)] : [x1 + (fs === "right" ? k : -k), y1];
    const c2 = vertical(ts) ? [x2, y2 + (ts === "bottom" ? k : -k)] : [x2 + (ts === "right" ? k : -k), y2];
    return { d: `M${x1},${y1} C${c1} ${c2} ${x2},${y2}`, mid: [(x1 + x2) / 2, (y1 + y2) / 2] };
  }
  const bend = e.bend || 0;
  if (vertical(fs) && vertical(ts)) {
    const my = (y1 + y2) / 2 + bend;
    return { d: `M${x1},${y1} V${my} H${x2} V${y2}`, mid: [(x1 + x2) / 2, my] };
  }
  if (!vertical(fs) && !vertical(ts)) {
    const mx = (x1 + x2) / 2 + bend;
    return { d: `M${x1},${y1} H${mx} V${y2} H${x2}`, mid: [mx, (y1 + y2) / 2] };
  }
  return vertical(fs) ? { d: `M${x1},${y1} V${y2} H${x2}`, mid: [x1, y2] } : { d: `M${x1},${y1} H${x2} V${y2}`, mid: [x2, y1] };
}

function render() {
  const root = $("flow-svg"); root.textContent = "";
  if (!F.flow) return;
  root.append(svg("defs", {},
    svg("marker", { id: "fl-arrow", viewBox: "0 0 10 10", refX: 9, refY: 5, markerWidth: 8, markerHeight: 8, orient: "auto-start-reverse" }, svg("path", { d: "M0,0 L10,5 L0,10 z", class: "fl-head" })),
    svg("pattern", { id: "fl-grid", width: 24, height: 24, patternUnits: "userSpaceOnUse" }, svg("circle", { cx: 1, cy: 1, r: 1, class: "fl-grid" }))));
  const world = svg("g", { id: "flow-world", transform: `translate(${F.view.x},${F.view.y}) scale(${F.view.k})` });
  world.append(svg("rect", { x: -20000, y: -20000, width: 40000, height: 40000, fill: "url(#fl-grid)", class: "fl-bg" }));
  for (const n of F.flow.nodes.filter((n) => n.kind === "lane")) world.append(shape(n));
  for (const e of F.flow.edges) {
    const p = edgePath(e); if (!p) continue;
    const g = svg("g", { class: "fl-edge" + (F.sel && F.sel.edge === e.id ? " sel" : ""), "data-edge": e.id });
    g.append(svg("path", { d: p.d, class: "fl-hit" }));
    g.append(svg("path", { d: p.d, class: "fl-line " + e.style, "marker-end": e.arrow === "none" ? null : "url(#fl-arrow)", "marker-start": e.arrow === "both" ? "url(#fl-arrow)" : null }));
    if (e.label) {
      const w = Math.min(180, e.label.length * 7 + 14);
      g.append(svg("rect", { x: p.mid[0] - w / 2, y: p.mid[1] - 11, width: w, height: 22, rx: 6, class: "fl-tag" }),
        svg("text", { x: p.mid[0], y: p.mid[1] + 1, class: "fl-text small", "text-anchor": "middle", "dominant-baseline": "middle" }, e.label.length > 24 ? e.label.slice(0, 23) + "…" : e.label));
    }
    world.append(g);
  }
  for (const n of F.flow.nodes.filter((n) => n.kind !== "lane")) world.append(shape(n));
  root.append(world);
  $("flow-empty").classList.toggle("hidden", F.flow.nodes.length > 0);
  $("flow-connect").classList.toggle("active", F.connecting);
}

function fitView() {
  const box = $("flow-canvas").getBoundingClientRect();
  if (!F.flow || !F.flow.nodes.length || !box.width) { F.view = { x: 0, y: 0, k: 1 }; return applyView(); }
  const minX = Math.min(...F.flow.nodes.map((n) => n.x)); const minY = Math.min(...F.flow.nodes.map((n) => n.y));
  const maxX = Math.max(...F.flow.nodes.map((n) => n.x + n.w)); const maxY = Math.max(...F.flow.nodes.map((n) => n.y + n.h));
  const k = Math.min(1.25, (box.width - 40) / (maxX - minX || 1), (box.height - 40) / (maxY - minY || 1));
  F.view = { k, x: (box.width - (maxX - minX) * k) / 2 - minX * k, y: (box.height - (maxY - minY) * k) / 2 - minY * k };
  applyView();
}
function applyView() { const w = $("flow-world"); if (w) w.setAttribute("transform", `translate(${F.view.x},${F.view.y}) scale(${F.view.k})`); }
function toWorld(ev) {
  const box = $("flow-canvas").getBoundingClientRect();
  return [(ev.clientX - box.left - F.view.x) / F.view.k, (ev.clientY - box.top - F.view.y) / F.view.k];
}

// ---------- panel kanan ----------
function field(labelText, input) { return el("label", { class: "fl-field" }, labelText, input); }
function inspect() {
  const box = $("flow-inspect"); box.textContent = "";
  if (!F.flow) return;
  const n = F.sel && F.sel.node && nodeById(F.sel.node);
  const e = F.sel && F.sel.edge && F.flow.edges.find((x) => x.id === F.sel.edge);
  if (n) {
    const set = (key, parse) => (ev) => { const v = parse ? parse(ev.target.value) : ev.target.value; if (n[key] !== v) change(() => { n[key] = v; if (key === "kind") resize(n); }); };
    const kind = el("select", { onchange: set("kind") }); for (const [k, t] of FLOW_KINDS) kind.append(el("option", { value: k }, t)); kind.value = n.kind;
    const color = el("select", { onchange: set("color") }, el("option", { value: "" }, "Bawaan")); for (const c of Object.keys(FLOW_COLORS)) color.append(el("option", { value: c }, c)); color.value = n.color || "";
    const lane = el("select", { onchange: set("lane") }, el("option", { value: "" }, "Tanpa lane"));
    for (const l of F.flow.nodes.filter((x) => x.kind === "lane" && x.id !== n.id)) lane.append(el("option", { value: l.id }, l.label || l.id));
    lane.value = n.lane || "";
    const labelInput = el("textarea", { rows: 2, id: "fl-label", onchange: set("label") }); labelInput.value = n.label;
    const detail = el("textarea", { rows: 5, onchange: set("detail") }); detail.value = n.detail || "";
    box.append(el("b", {}, "Node ", el("span", { class: "muted mono" }, n.id)), field("Teks", labelInput), field("Jenis", kind), field("Warna", color));
    if (n.kind !== "lane") box.append(field("Lane", lane));
    if (n.kind === "data") {
      const rows = el("textarea", { rows: 5, class: "mono", onchange: set("rows", (v) => v.split("\n").map((r) => r.trim()).filter(Boolean).slice(0, 40)) });
      rows.value = (n.rows || []).join("\n");
      box.append(field("Baris tabel (kolom dipisah |)", rows));
    }
    const path = el("input", { onchange: set("path") }); path.value = n.path || "";
    box.append(field("Penjelasan", detail), field("Script terkait (opsional)", path),
      el("div", { class: "row" }, el("button", { onclick: () => startConnect(n.id) }, "Hubungkan dari sini"), el("button", { class: "danger", onclick: removeSelected }, "Hapus")));
  } else if (e) {
    const set = (key) => (ev) => { const v = ev.target.value; if (e[key] !== v) change(() => { e[key] = v; }); };
    const pick = (key, options) => { const s = el("select", { onchange: set(key) }); for (const [v, t] of options) s.append(el("option", { value: v }, t)); s.value = e[key]; return s; };
    const text = el("input", { onchange: set("label") }); text.value = e.label;
    const a = nodeById(e.from); const b = nodeById(e.to);
    box.append(el("b", {}, "Tautan"), el("div", { class: "muted small" }, `${a ? a.label || a.id : e.from} → ${b ? b.label || b.id : e.to}`),
      field("Label (mis. Ya / Tidak)", text),
      field("Garis", pick("style", [["solid", "Penuh"], ["dashed", "Putus-putus (async/opsional)"], ["dotted", "Titik-titik"]])),
      field("Panah", pick("arrow", [["end", "Di ujung"], ["both", "Dua arah"], ["none", "Tanpa panah"]])),
      field("Rute", pick("route", [["ortho", "Siku"], ["straight", "Lurus"], ["curve", "Lengkung"]])),
      el("div", { class: "row" }, el("button", { onclick: () => change(() => { [e.from, e.to] = [e.to, e.from]; }) }, "Balik arah"), el("button", { class: "danger", onclick: removeSelected }, "Hapus")));
  } else {
    const counts = `${F.flow.nodes.length} node, ${F.flow.edges.length} tautan`;
    box.append(el("b", {}, "Papan"), el("div", { class: "muted small" }, counts),
      el("p", { class: "muted small" }, "Klik node atau tautan untuk mengubahnya. Seret node untuk memindah, seret latar untuk menggeser, roda mouse untuk zoom. ",
        "Hubungkan: klik node asal lalu node tujuan. Delete menghapus pilihan, Ctrl+Z mengurungkan."),
      el("p", { class: "muted small" }, "Minta AI: \"buatkan flow core loop game ini\" dan AI menggambarnya di papan ini."));
  }
}
function resize(n) {
  const [w, h] = DEFAULT_SIZE[n.kind] || DEFAULT_SIZE.process;
  n.w = w; n.h = n.kind === "data" ? 40 + Math.max(1, (n.rows || []).length) * 24 : h;
}

// ---------- aksi ----------
function freeId(base) { let i = 1; while (F.flow.nodes.some((n) => n.id === base + i)) i++; return base + i; }
function addNode() {
  const kind = $("flow-kind").value; const box = $("flow-canvas").getBoundingClientRect();
  const [w, h] = DEFAULT_SIZE[kind];
  const cx = (box.width / 2 - F.view.x) / F.view.k; const cy = (box.height / 2 - F.view.y) / F.view.k;
  const n = { id: freeId(kind === "lane" ? "lane" : "n"), label: FLOW_KINDS.find((k) => k[0] === kind)[1], kind, x: Math.round(cx - w / 2), y: Math.round(cy - h / 2), w, h,
    color: "", detail: "", path: "", lane: "", rows: kind === "data" ? ["Kolom | Nilai"] : [] };
  while (F.flow.nodes.some((o) => o.kind !== "lane" && Math.abs(o.x - n.x) < 30 && Math.abs(o.y - n.y) < 30)) { n.x += 32; n.y += 32; }
  change(() => { F.flow.nodes.push(n); F.sel = { node: n.id }; });
  setTimeout(() => { const l = $("fl-label"); if (l) { l.focus(); l.select(); } }, 0);
}
function startConnect(from) { F.connecting = true; F.connectFrom = from || null; render(); flowStatus(from ? "Klik node tujuan…" : "Klik node asal…"); }
function stopConnect() { F.connecting = false; F.connectFrom = null; render(); flowStatus(""); }
function connectTo(id) {
  if (!F.connectFrom) { F.connectFrom = id; render(); flowStatus("Klik node tujuan…"); return; }
  const from = F.connectFrom; stopConnect();
  if (from === id) return;
  if (F.flow.edges.some((e) => e.from === from && e.to === id)) return;
  let i = F.flow.edges.length + 1; while (F.flow.edges.some((e) => e.id === "e" + i)) i++;
  const edge = { id: "e" + i, from, to: id, label: "", style: "solid", route: "ortho", arrow: "end", fromSide: "auto", toSide: "auto", bend: 0 };
  change(() => { F.flow.edges.push(edge); F.sel = { edge: edge.id }; });
}
function removeSelected() {
  if (!F.sel) return;
  change(() => {
    if (F.sel.node) {
      const id = F.sel.node;
      F.flow.nodes = F.flow.nodes.filter((n) => n.id !== id);
      for (const n of F.flow.nodes) if (n.lane === id) n.lane = "";
      F.flow.edges = F.flow.edges.filter((e) => e.from !== id && e.to !== id);
    } else F.flow.edges = F.flow.edges.filter((e) => e.id !== F.sel.edge);
    F.sel = null;
  });
}
function undoFlow(redo) {
  const [from, to] = redo ? [F.redo, F.undo] : [F.undo, F.redo];
  if (!from.length) return;
  to.push(JSON.stringify(F.flow)); F.flow = JSON.parse(from.pop()); F.sel = null;
  render(); inspect(); scheduleSave();
}
// Node yang ditaruh di dalam kotak lane ikut lane itu.
function laneAt(n) {
  const cx = n.x + n.w / 2; const cy = n.y + n.h / 2;
  const lane = F.flow.nodes.find((l) => l.kind === "lane" && cx > l.x && cx < l.x + l.w && cy > l.y && cy < l.y + l.h);
  return lane ? lane.id : "";
}

// ---------- mouse ----------
$("flow-canvas").addEventListener("pointerdown", (ev) => {
  if (!F.flow || ev.button !== 0) return;
  const nodeEl = ev.target.closest(".fl-node"); const edgeEl = ev.target.closest(".fl-edge");
  const [wx, wy] = toWorld(ev);
  if (nodeEl) {
    const n = nodeById(nodeEl.dataset.id);
    if (F.connecting) { connectTo(n.id); return; }
    F.sel = { node: n.id }; inspect();
    const members = n.kind === "lane" ? F.flow.nodes.filter((m) => m.lane === n.id) : [];
    F.drag = { kind: "node", n, members: members.map((m) => [m, m.x, m.y]), sx: wx, sy: wy, x: n.x, y: n.y, before: JSON.stringify(F.flow), moved: false };
  } else if (edgeEl) {
    F.sel = { edge: edgeEl.dataset.edge }; render(); inspect(); return;
  } else {
    if (F.connecting) { stopConnect(); return; }
    if (F.sel) { F.sel = null; inspect(); }
    F.drag = { kind: "pan", sx: ev.clientX, sy: ev.clientY, x: F.view.x, y: F.view.y };
  }
  $("flow-canvas").setPointerCapture(ev.pointerId);
  render();
});
$("flow-canvas").addEventListener("pointermove", (ev) => {
  const d = F.drag; if (!d) return;
  if (d.kind === "pan") { F.view.x = d.x + ev.clientX - d.sx; F.view.y = d.y + ev.clientY - d.sy; applyView(); return; }
  const [wx, wy] = toWorld(ev);
  const dx = Math.round((wx - d.sx) / 4) * 4; const dy = Math.round((wy - d.sy) / 4) * 4;
  if (!d.moved && Math.abs(dx) < 3 && Math.abs(dy) < 3) return;
  d.moved = true; d.n.x = d.x + dx; d.n.y = d.y + dy;
  for (const [m, x, y] of d.members) { m.x = x + dx; m.y = y + dy; }
  render();
});
function endDrag() {
  const d = F.drag; F.drag = null;
  if (!d || d.kind !== "node" || !d.moved) return;
  F.undo.push(d.before); F.redo = [];
  if (d.n.kind !== "lane") d.n.lane = laneAt(d.n);
  render(); inspect(); scheduleSave();
}
$("flow-canvas").addEventListener("pointerup", endDrag);
$("flow-canvas").addEventListener("pointercancel", endDrag);
$("flow-canvas").addEventListener("dblclick", (ev) => { if (ev.target.closest(".fl-node")) { const l = $("fl-label"); if (l) { l.focus(); l.select(); } } });
$("flow-canvas").addEventListener("wheel", (ev) => {
  ev.preventDefault();
  const box = $("flow-canvas").getBoundingClientRect(); const px = ev.clientX - box.left; const py = ev.clientY - box.top;
  const k = Math.min(3, Math.max(0.15, F.view.k * (ev.deltaY < 0 ? 1.12 : 1 / 1.12)));
  F.view.x = px - (px - F.view.x) * (k / F.view.k); F.view.y = py - (py - F.view.y) * (k / F.view.k); F.view.k = k; applyView();
}, { passive: false });
document.addEventListener("keydown", (ev) => {
  if (S.tab !== "flow" || /INPUT|TEXTAREA|SELECT/.test(document.activeElement.tagName)) return;
  if ((ev.key === "Delete" || ev.key === "Backspace") && F.sel) { ev.preventDefault(); removeSelected(); }
  else if ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === "z") { ev.preventDefault(); undoFlow(ev.shiftKey); }
  else if ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === "y") { ev.preventDefault(); undoFlow(true); }
  else if (ev.key === "Escape") { stopConnect(); F.sel = null; render(); inspect(); }
});

// ---------- tombol ----------
for (const [k, t] of FLOW_KINDS) $("flow-kind").append(el("option", { value: k }, t));
$("flow-board").addEventListener("change", guard(async () => { await saveFlow(); await openBoard($("flow-board").value); }));
$("flow-new").addEventListener("click", guard(async () => {
  const template = $("flow-template").value; const t = F.templates.find((x) => x.id === template);
  const name = prompt("Nama papan baru", template === "blank" ? "Papan baru" : t.name); if (!name) return;
  await saveFlow();
  const b = await api("/api/flow/create", { project: S.project, name, template });
  F.board = b.id; await loadFlow(true);
}));
$("flow-rename").addEventListener("click", guard(async () => {
  const cur = F.boards.find((b) => b.id === F.board); const name = prompt("Nama papan", cur ? cur.name : ""); if (!name) return;
  await api("/api/flow/rename", { project: S.project, board: F.board, name }); await loadFlow();
}));
$("flow-delete").addEventListener("click", guard(async () => {
  const cur = F.boards.find((b) => b.id === F.board);
  if (!confirm("Hapus papan " + (cur ? cur.name : F.board) + "?")) return;
  clearTimeout(F.saveTimer); F.dirty = false;
  await api("/api/flow/delete", { project: S.project, board: F.board }); F.board = null; await loadFlow(true);
}));
$("flow-add").addEventListener("click", addNode);
$("flow-connect").addEventListener("click", () => (F.connecting ? stopConnect() : startConnect(F.sel && F.sel.node)));
$("flow-remove").addEventListener("click", removeSelected);
$("flow-undo").addEventListener("click", () => undoFlow(false));
$("flow-redo").addEventListener("click", () => undoFlow(true));
$("flow-fit").addEventListener("click", fitView);
$("flow-layout").addEventListener("click", guard(async () => {
  const r = await api("/api/flow/layout", { project: S.project, flow: F.flow, direction: $("flow-dir").value });
  change(() => { F.flow = r.flow; }); fitView();
}));
$("flow-dir").addEventListener("change", () => $("flow-layout").click());
$("flow-mermaid").addEventListener("click", guard(async () => {
  await saveFlow();
  const r = await api("/api/flow/export", { project: S.project, board: F.board, format: "mermaid" });
  $("flow-mermaid-text").value = r.content; $("flow-mermaid-box").classList.remove("hidden");
}));
$("flow-mermaid-close").addEventListener("click", () => $("flow-mermaid-box").classList.add("hidden"));
$("flow-mermaid-copy").addEventListener("click", guard(async () => { await navigator.clipboard.writeText($("flow-mermaid-text").value); toast("Mermaid disalin"); }));
$("flow-mermaid-apply").addEventListener("click", guard(async () => {
  if (!confirm("Ganti isi papan ini dengan Mermaid di atas? Kamu bisa mengurungkannya.")) return;
  const before = JSON.stringify(F.flow);
  const b = await api("/api/flow/save", { project: S.project, board: F.board, format: "mermaid", content: $("flow-mermaid-text").value, rev: F.rev });
  F.rev = b.rev; F.undo.push(before); F.redo = []; F.flow = b.flow; F.sel = null; F.dirty = false;
  render(); fitView(); inspect(); $("flow-mermaid-box").classList.add("hidden"); flowStatus("Tersimpan");
}));
async function exportFile(all) {
  await saveFlow();
  const r = await api("/api/flow/export-file", { project: S.project, board: F.board, all, reveal: true, label: S.project + " flows" });
  toast((all ? r.count + " papan diekspor ke " : "Diekspor ke ") + r.file);
}
$("flow-export").addEventListener("click", guard(() => exportFile(false)));
$("flow-export-all").addEventListener("click", guard(() => exportFile(true)));
$("flow-import").addEventListener("click", () => $("flow-file").click());
$("flow-file").addEventListener("change", guard(async () => {
  const files = await Promise.all([...$("flow-file").files].map(async (f) => ({ name: f.name, content: await f.text() })));
  $("flow-file").value = "";
  if (!files.length) return;
  const r = await api("/api/flow/import", { project: S.project, files });
  toast("Diimpor: " + r.imported.join(", ") + (r.failed.length ? ". Gagal: " + r.failed.join("; ") : ""), r.failed.length > 0);
  const first = r.boards.find((b) => b.name === r.imported[0]);
  if (first) F.board = first.id;
  await loadFlow(true);
}));
window.addEventListener("resize", () => { if (S.tab === "flow") applyView(); });
