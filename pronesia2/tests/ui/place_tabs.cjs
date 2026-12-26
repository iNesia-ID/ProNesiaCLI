// node tests/ui/place_tabs.cjs ui (dari folder pronesia2; perlu jsdom: npm install --prefix tests/ui jsdom@24)
// Uji tab place dari sisi pengguna di DOM jsdom, dengan status yang datang terus-menerus seperti saat Studio menulis Output.
const { JSDOM } = require("jsdom"); const fs = require("fs"); const path = require("path");
const ui = process.argv[2];
const html = fs.readFileSync(path.join(ui, "index.html"), "utf8").replace(/<script[^>]*><\/script>/g, "");
const dom = new JSDOM(html, { url: "http://127.0.0.1:38475/", runScripts: "outside-only", pretendToBeVisual: true });
const { window } = dom; const document = window.document;
let revision = 1; let tick = 0;
const places = [{ project: "place_1", name: "Obby Nesia", connectedAt: "1" }, { project: "place_2", name: "Kota Lama", connectedAt: "2" }];
function status(project) {
  tick++;
  return { revision: ++revision, places, connected: true, pending: 0, terminals: {}, pluginOutdated: false,
    placeTabs: (places.some((p) => p.project === project) ? places : [...places, { project, name: "Peta Lama", connectedAt: "9" }]).map((p) => ({ ...p, connected: p.project !== "local_old", placeId: p.project === "place_1" ? 111 : 0, aiRunning: p.project === "place_1" ? 1 : 0, approvals: 0, pending: 0, terminals: tick % 2 })) };
}
window.fetch = async (url, opts) => {
  const u = new URL(url, "http://127.0.0.1:38475");
  const project = u.searchParams.get("project") || (opts && opts.body && JSON.parse(opts.body).project) || "place_1";
  let data = {};
  if (u.pathname === "/api/state") data = { version: "t", projects: ["place_1", "place_2", "local_old"], projectNames: { local_old: "Peta Lama" }, places, revision, status: status(project) };
  else if (u.pathname === "/api/sync") { await new Promise((r) => setTimeout(r, 15)); data = status(project); }
  else if (u.pathname.startsWith("/api/terminal/list")) data = { terminals: [] };
  else if (u.pathname.startsWith("/api/ai/chats")) data = { chats: [] };
  else if (u.pathname.startsWith("/api/logs")) data = { logs: [], entries: [] };
  return { ok: true, status: 200, json: async () => data };
};
window.localStorage.setItem("pn2.project", "place_1");
for (const src of ["app.js"]) window.eval(fs.readFileSync(path.join(ui, src), "utf8"));
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const active = () => { const a = document.querySelector(".ptab.active .ptab-name"); return a && a.textContent; };
const tabButton = (name) => [...document.querySelectorAll(".ptab-main")].find((b) => b.textContent.includes(name));
function press(target) {
  target.dispatchEvent(new window.MouseEvent("pointerdown", { bubbles: true }));
}
function release(target) {
  window.dispatchEvent(new window.MouseEvent("pointerup", { bubbles: true }));
  target.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
}
(async () => {
  let fails = 0; const ok = (cond, msg) => { console.log((cond ? "OK   " : "GAGAL") + " " + msg); if (!cond) fails++; };
  await wait(300);
  ok(active() === "Obby Nesia", "tab awal: Obby Nesia aktif (" + active() + ")");
  // Klik pelan: tombol ditekan, status datang beberapa kali, baru dilepas. Tombol yang ditekan harus tetap sama.
  for (let i = 0; i < 5; i++) {
    const target = i % 2 === 0 ? "Kota Lama" : "Obby Nesia";
    const b = tabButton(target); press(b); await wait(120);
    ok(b.isConnected, "klik " + (i + 1) + ": tombol " + target + " tidak dibuang selama ditekan");
    release(b); await wait(60);
    ok(active() === target, "klik " + (i + 1) + ": pindah ke " + target + " (" + active() + ")");
  }
  // Tanpa perubahan isi, status yang terus datang tidak membangun ulang tab.
  const before = tabButton("Kota Lama"); await wait(200);
  ok(tabButton("Kota Lama") === before || before.isConnected === false, "status yang sama tidak membangun ulang tab");
  // Daftar Place lain: selama dipakai tidak dibangun ulang, dan memilihnya membuka place itu.
  const pick = document.querySelector(".ptab-more");
  ok(!!pick && [...pick.options].some((o) => o.textContent.startsWith("Peta Lama")), "Place lain berisi Peta Lama");
  pick.focus(); await wait(200);
  ok(pick.isConnected, "daftar Place lain tetap ada selama dibuka, walau status terus datang");
  pick.value = "local_old"; pick.dispatchEvent(new window.Event("change", { bubbles: true })); await wait(80);
  ok(document.querySelector(".ptab-now b").textContent === "Peta Lama", "memilih Peta Lama membuka place itu (" + document.querySelector(".ptab-now b").textContent + ")");
  ok(document.querySelectorAll(".ptab").length === 3 && active() === "Peta Lama", "Peta Lama tampil sebagai tab aktif");
  // Ctrl+1 kembali ke tab pertama (di luar tab Terminal).
  document.querySelector('#tabs button[data-tab="ai"]').click(); await wait(30); document.dispatchEvent(new window.KeyboardEvent("keydown", { key: "1", ctrlKey: true, bubbles: true })); await wait(60);
  ok(active() === "Obby Nesia", "Ctrl+1 pindah ke tab pertama (" + active() + ")");
  console.log(fails ? fails + " gagal" : "semua lulus"); process.exit(fails ? 1 : 0);
})();
