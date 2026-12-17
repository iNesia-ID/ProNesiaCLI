// node tests/ui/flow_smoke.cjs ui tests/fixtures/v1_flow.json (dari folder pronesia2)
// Uji asap flow.js dengan DOM tiruan: render, inspect, tambah node, hubungkan, hapus, urungkan, rapikan.
const fs = require("fs"); const vm = require("vm");
const [uiDir, fixture] = process.argv.slice(2);
class Elem {
  constructor(tag) { this.tag = tag; this.children = []; this.attrs = {}; this.listeners = {}; this.value = ""; this.options = []; this._text = ""; this.dataset = {}; this.parent = null;
    this.classList = { set: new Set(), add: (c) => this.classList.set.add(c), remove: (c) => this.classList.set.delete(c), toggle: (c, on) => (on ?? !this.classList.set.has(c)) ? this.classList.set.add(c) : this.classList.set.delete(c), contains: (c) => this.classList.set.has(c) }; }
  set textContent(v) { this.children = []; this._text = v; } get textContent() { return this._text + this.children.map((c) => c.textContent || "").join(""); }
  append(...kids) { for (const k of kids) { if (typeof k === "string") { const t = new Elem("#text"); t._text = k; this.children.push(t); } else { k.parent = this; this.children.push(k); if (k.tag === "option") this.options.push(k); } } }
  setAttribute(k, v) { this.attrs[k] = String(v); if (k.startsWith("data-")) this.dataset[k.slice(5).replace(/-(\w)/g, (_, c) => c.toUpperCase())] = String(v); if (k === "value") this.value = String(v); }
  getAttribute(k) { return this.attrs[k]; }
  addEventListener(t, f) { (this.listeners[t] ||= []).push(f); }
  fire(t, ev = {}) { for (const f of this.listeners[t] || []) f(Object.assign({ target: this, preventDefault() {}, button: 0, clientX: 0, clientY: 0 }, ev)); }
  closest(sel) { let e = this; const cls = sel.slice(1); while (e) { if ((e.attrs.class || "").split(" ").includes(cls)) return e; e = e.parent; } return null; }
  getBoundingClientRect() { return { left: 0, top: 0, width: 1000, height: 700 }; }
  setPointerCapture() {} focus() {} select() {} click() { this.fire("click"); }
  find(pred) { if (pred(this)) return this; for (const c of this.children) { const f = c.find && c.find(pred); if (f) return f; } return null; }
  all(pred, out = []) { if (pred(this)) out.push(this); for (const c of this.children) c.all && c.all(pred, out); return out; }
}
const html = fs.readFileSync(uiDir + "/index.html", "utf8");
const byId = {};
for (const m of html.matchAll(/<(\w+)[^>]*\sid="([^"]+)"/g)) { const e = new Elem(m[1]); e.attrs.id = m[2]; byId[m[2]] = e; }
for (const m of html.matchAll(/<option value="([^"]+)">/g)) {} 
byId["flow-dir"].value = "TB";
const all = () => Object.values(byId);
const document = { getElementById: (id) => byId[id] || Object.values(byId).map((e) => e.find((x) => x.attrs.id === id)).find(Boolean) || null,
  createElement: (t) => new Elem(t), createElementNS: (_, t) => new Elem(t), createTextNode: (t) => { const e = new Elem("#text"); e._text = t; return e; },
  addEventListener: (t, f) => (document.listeners[t] ||= []).push(f), listeners: {}, activeElement: { tagName: "BODY" } };
const data = JSON.parse(fs.readFileSync(fixture, "utf8"));
let board = { id: "core_loop", name: "Core loop", rev: 1, by: "panel", flow: data.templates.core_loop };
const calls = [];
async function api(path, body) {
  calls.push(path);
  if (path.startsWith("/api/flow/boards")) return { boards: [{ id: board.id, name: board.name, rev: board.rev, nodes: board.flow.nodes.length }], templates: [{ id: "blank", name: "Blank" }] };
  if (path === "/api/flow/get") return board;
  if (path === "/api/flow/save") { board = { ...board, rev: board.rev + 1, flow: body.flow }; return board; }
  if (path === "/api/flow/layout") return { flow: data.templates.npc_states };
  throw new Error("unexpected " + path);
}
const ctx = { document, window: { addEventListener() {} }, localStorage: { getItem: () => null, setItem() {} }, navigator: {}, console, setTimeout: (f) => { ctx.pending.push(f); return 0; }, clearTimeout() {}, pending: [],
  confirm: () => true, prompt: () => "x", Promise, JSON, Math, Object, String, Array, Set, Map, Number, RegExp, Error };
vm.createContext(ctx);
vm.runInContext(`"use strict"; const $ = (id) => document.getElementById(id); const S = { project: "p", tab: "flow" };
  const el = (tag, attrs, ...kids) => { const e = document.createElement(tag); for (const [k, v] of Object.entries(attrs || {})) { if (k.startsWith("on")) e.addEventListener(k.slice(2), v); else if (k === "class") e.setAttribute("class", v); else if (v != null) e.setAttribute(k, v); } for (const k of kids.flat()) if (k != null) e.append(k.tag ? k : String(k)); return e; };
  const P = () => "project=p"; let toasts = []; const toast = (t) => toasts.push(t); const guard = (fn) => async (...a) => { try { await fn(...a); } catch (e) { toast(e.message); throw e; } };`, ctx);
ctx.api = api;
vm.runInContext(fs.readFileSync(uiDir + "/flow.js", "utf8") + "\n;globalThis.F = F; globalThis.loadFlow = loadFlow; globalThis.addNode = addNode; globalThis.removeSelected = removeSelected; globalThis.undoFlow = undoFlow; globalThis.saveFlow = saveFlow; globalThis.toastsRef = () => toasts;", ctx);
(async () => {
  const assert = (c, m) => { if (!c) { console.error("GAGAL: " + m); process.exit(1); } };
  await ctx.loadFlow();
  const F = ctx.F; const svg = byId["flow-svg"];
  const nodes = svg.all((e) => (e.attrs.class || "").startsWith("fl-node"));
  assert(nodes.length === board.flow.nodes.length, "semua node digambar " + nodes.length);
  assert(svg.all((e) => (e.attrs.class || "").startsWith("fl-edge")).length === board.flow.edges.length, "semua tautan digambar");
  assert(svg.all((e) => (e.attrs.class || "") === "fl-line solid" || (e.attrs.class || "") === "fl-line dashed").every((p) => !/NaN|undefined/.test(p.attrs.d)), "path tautan valid");
  // Pilih node lewat pointerdown, panel kanan menampilkan field.
  const canvas = byId["flow-canvas"];
  canvas.fire("pointerdown", { target: nodes[1].children[0] });
  assert(F.sel && F.sel.node === nodes[1].attrs["data-id"], "node terpilih");
  assert(byId["flow-inspect"].all((e) => e.tag === "label").length >= 5, "inspektor node");
  // Seret node.
  canvas.fire("pointermove", { clientX: 80, clientY: 40 }); canvas.fire("pointerup", {});
  assert(F.dirty && F.undo.length === 1, "seret tercatat dan akan disimpan");
  await ctx.saveFlow(); assert(!F.dirty && board.rev === 2, "tersimpan dengan rev");
  // Tambah node, hubungkan, hapus, urungkan.
  byId["flow-kind"].value = "decision"; ctx.addNode();
  const added = F.flow.nodes[F.flow.nodes.length - 1]; assert(added.kind === "decision" && added.w === 136, "node baru");
  byId["flow-connect"].fire("click");
  const fresh = byId["flow-svg"].all((e) => (e.attrs.class || "").startsWith("fl-node"));
  canvas.fire("pointerdown", { target: fresh.find((n) => n.attrs["data-id"] === "join").children[0] });
  const edge = F.flow.edges[F.flow.edges.length - 1]; assert(edge.from === added.id && edge.to === "join", "tautan baru");
  const count = F.flow.nodes.length; F.sel = { node: added.id }; ctx.removeSelected();
  assert(F.flow.nodes.length === count - 1 && !F.flow.edges.some((e) => e.from === added.id), "hapus node dan tautannya");
  ctx.undoFlow(false); assert(F.flow.nodes.length === count, "urungkan");
  ctx.undoFlow(true); assert(F.flow.nodes.length === count - 1, "ulangi");
  // Rapikan, lane dan tabel.
  await byId["flow-layout"].listeners.click[0]();
  F.flow = JSON.parse(JSON.stringify(data.templates.client_server)); F.flow.nodes.push({ id: "t", label: "Tabel", kind: "data", x: 0, y: 0, w: 260, h: 88, color: "", detail: "x", path: "", lane: "", rows: ["a | 1", "b | 2"] });
  F.flow.edges.push({ id: "self", from: "t", to: "t", label: "loop", style: "dotted", route: "curve", arrow: "both", fromSide: "auto", toSide: "auto", bend: 0 });
  F.sel = { edge: "self" };
  ctx.undoFlow; vm.runInContext("render(); inspect();", ctx);
  assert(byId["flow-svg"].all((e) => (e.attrs.class || "").startsWith("fl-node")).length === F.flow.nodes.length, "lane dan tabel digambar");
  assert(byId["flow-inspect"].all((e) => e.tag === "select").length === 3, "inspektor tautan");
  console.log("OK: " + calls.join(", "));
})().catch((e) => { console.error(e); process.exit(1); });
