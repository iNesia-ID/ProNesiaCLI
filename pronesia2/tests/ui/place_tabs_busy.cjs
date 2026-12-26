// node tests/ui/place_tabs_busy.cjs ui (dari folder pronesia2; perlu jsdom: npm install --prefix tests/ui jsdom@24)
// Pindah tab place dari tab Terminal saat CLI di dua place menulis terus (status datang tiap beberapa milidetik):
// klik tab, Ctrl+angka dengan terminal yang sedang difokus, dan memilih place yang tidak tersambung lewat Place lain.
const { JSDOM } = require("jsdom"); const fs = require("fs"); const path = require("path");
const ui = process.argv[2];
const html = fs.readFileSync(path.join(ui, "index.html"), "utf8").replace(/<script[^>]*><\/script>/g, "");
const dom = new JSDOM(html, { url: "http://127.0.0.1:38475/", runScripts: "outside-only", pretendToBeVisual: true });
const { window } = dom; const document = window.document;
let revision = 1; let version = 0; const served = { place_1: 0, place_2: 0, local_old: 0 };
const places = [{ project: "place_1", name: "Obby Nesia", connectedAt: "1" }, { project: "place_2", name: "Kota Lama", connectedAt: "2" }];
function status(project) {
  version++;
  const known = places.some((p) => p.project === project) ? places : [...places, { project, name: "Peta Lama", connectedAt: "9" }];
  return { revision: ++revision, places, connected: project !== "local_old", pending: 0, pluginOutdated: false,
    terminals: { ["t_" + project]: version },
    placeTabs: known.map((p) => ({ ...p, connected: p.project !== "local_old", placeId: 0, aiRunning: 0, approvals: 0, pending: 0, terminals: 1 })) };
}
const lines = Array.from({ length: 40 }, (_, i) => [["baris keluaran CLI " + i, -1, -1, 0]]);
window.fetch = (url, opts) => new Promise((resolve, reject) => {
  const u = new URL(url, "http://127.0.0.1:38475");
  const project = u.searchParams.get("project") || (opts && opts.body && JSON.parse(opts.body).project) || "place_1";
  const signal = opts && opts.signal;
  const send = (data) => resolve({ ok: true, status: 200, json: async () => data });
  if (u.pathname === "/api/sync") {
    // CLI di place_1 dan place_2 menulis terus, jadi status berubah tiap 3 ms; place tanpa CLI menunggu lama.
    // Seperti server: permintaan dengan revisi lama (misalnya 0 setelah pindah place) dijawab langsung.
    const delay = Number(u.searchParams.get("revision")) !== revision ? 0 : project === "local_old" ? 5000 : 3;
    const timer = setTimeout(() => { served[project]++; send(status(project)); }, delay);
    if (signal) signal.addEventListener("abort", () => { clearTimeout(timer); reject(new window.DOMException("aborted", "AbortError")); });
    return;
  }
  if (u.pathname === "/api/state") return send({ version: "t", projects: ["place_1", "place_2", "local_old"], projectNames: { local_old: "Peta Lama" }, places, revision, status: status(project) });
  if (u.pathname === "/api/terminal/list") return send({ terminals: [{ id: "t_" + project, shell: "powershell", alive: true }] });
  if (u.pathname === "/api/terminal/screen") return setTimeout(() => send({ version, lines, cursor: { visible: true, row: 0, col: 0 }, history: 0, scrollback: 0 }), 4);
  if (u.pathname.startsWith("/api/ai/chats")) return send({ chats: [] });
  send({});
});
window.localStorage.setItem("pn2.project", "place_1");
window.eval(fs.readFileSync(path.join(ui, "app.js"), "utf8"));
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const active = () => { const a = document.querySelector(".ptab.active .ptab-name"); return a ? a.textContent : "(tidak ada tab aktif)"; };
const tabButton = (name) => [...document.querySelectorAll(".ptab-main")].find((b) => b.textContent.includes(name));
async function samples(expect, ms) { const seen = new Set(); for (let t = 0; t < ms; t += 25) { await wait(25); seen.add(active()); } return [...seen].every((v) => v === expect) ? null : [...seen].join(", "); }
(async () => {
  let fails = 0; const ok = (cond, msg) => { console.log((cond ? "OK   " : "GAGAL") + " " + msg); if (!cond) fails++; };
  await wait(300);
  document.querySelector('#tabs button[data-tab="terminal"]').click(); await wait(150);
  ok(active() === "Obby Nesia", "mulai di Obby Nesia, tab Terminal");
  // Klik tab Kota Lama saat kedua CLI menulis terus: harus pindah dan tetap di sana.
  for (let i = 0; i < 4; i++) {
    const target = i % 2 === 0 ? "Kota Lama" : "Obby Nesia";
    const b = tabButton(target);
    b.dispatchEvent(new window.MouseEvent("pointerdown", { bubbles: true })); await wait(80);
    ok(b.isConnected, "klik " + (i + 1) + ": tombol " + target + " tetap ada selama ditekan");
    window.dispatchEvent(new window.MouseEvent("pointerup", { bubbles: true })); b.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
    const bad = await samples(target, 300);
    ok(!bad, "klik " + (i + 1) + ": pindah ke " + target + " dan tetap di sana" + (bad ? " (terlihat: " + bad + ")" : ""));
  }
  // Ctrl+2 saat terminal sedang difokus.
  const wrap = document.getElementById("term-wrap"); wrap.focus();
  wrap.dispatchEvent(new window.KeyboardEvent("keydown", { key: "2", ctrlKey: true, bubbles: true }));
  let bad = await samples("Kota Lama", 300);
  ok(!bad, "Ctrl+2 dari terminal yang difokus pindah ke Kota Lama" + (bad ? " (terlihat: " + bad + ")" : ""));
  // Place lain (tidak tersambung): jawaban place lama yang terus datang tidak boleh menimpa tab yang baru dipilih.
  const pick = document.querySelector(".ptab-more");
  pick.focus(); await wait(120);
  ok(pick.isConnected, "daftar Place lain tetap ada selama dibuka");
  pick.value = "local_old"; pick.dispatchEvent(new window.Event("change", { bubbles: true }));
  bad = await samples("Peta Lama", 400);
  ok(!bad, "Place lain: Peta Lama terbuka dan tetap aktif" + (bad ? " (terlihat: " + bad + ")" : ""));
  const termTab = document.querySelector("#term-list button.active");
  ok(termTab && document.getElementById("term-screen").textContent.includes("baris keluaran CLI"), "terminal place yang dipilih tampil");
  console.log(fails ? fails + " gagal" : "semua lulus"); process.exit(fails ? 1 : 0);
})();
