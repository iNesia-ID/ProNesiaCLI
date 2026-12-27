// node tests/ui/term_select.cjs ui (dari folder pronesia2; perlu jsdom: npm install --prefix tests/ui jsdom@24)
// Memblok dan menyalin di terminal saat CLI terus menggambar ulang layar: teks yang sedang diketik di prompt,
// keluaran di atasnya, baris yang dilipat, klik ganda, Ctrl+C, klik kanan, dan bahwa Ctrl+C tanpa blok tetap
// terkirim ke CLI.
const { JSDOM } = require("jsdom"); const fs = require("fs"); const path = require("path");
const ui = process.argv[2];
const html = fs.readFileSync(path.join(ui, "index.html"), "utf8").replace(/<script[^>]*><\/script>/g, "");
const dom = new JSDOM(html, { url: "http://127.0.0.1:38475/", runScripts: "outside-only", pretendToBeVisual: true });
const { window } = dom; const document = window.document;
const CW = 8, CH = 17;
// jsdom tidak mengukur teks: setiap karakter 8x17 piksel, layar mulai di (10, 100).
window.HTMLElement.prototype.getBoundingClientRect = function () {
  if (this.id === "term-screen") return { left: 10, top: 100, width: 80 * CW, height: 10 * CH, right: 10 + 80 * CW, bottom: 100 + 10 * CH };
  const n = (this.textContent || "").length; return { left: 0, top: 0, width: n * CW, height: CH, right: n * CW, bottom: CH };
};
let version = 1, spinner = 0, typed = "buat obby dengan 5 level", inputs = [], clipboard = "";
window.navigator.clipboard = { writeText: async (t) => { clipboard = t; }, readText: async () => "teks dari clipboard\nbaris dua" };
function screen() {
  const frames = "⠋⠙⠹⠸⠼⠴";
  const lines = [
    [["● Membuat script ObbyManager di ServerScriptService", -1, -1, 0]],
    [["  baris panjang sekali yang dilipat oleh terminal karena lebih dari delapan puluh ko", -1, -1, 0]],
    [["lom, ini sambungannya", -1, -1, 0]],
    [[frames[spinner % frames.length] + " Berpikir… (" + spinner + " detik)", 2, -1, 0]],
    [["──────────────────────────────", 8, -1, 0]],
    [["> ", -1, -1, 1], [typed + "   ", -1, -1, 0]],
    [["──────────────────────────────", 8, -1, 0]],
    [], [], [],
  ];
  return { version, rows: 10, cols: 80, lines, wrapped: [false, true, false, false, false, false, false, false, false, false], wide: [],
    cursor: { visible: true, row: 5, col: 2 + typed.length }, history: 0, scrollback: 0, title: "" };
}
window.fetch = (url, opts) => new Promise((resolve) => {
  const u = new URL(url, "http://127.0.0.1:38475");
  const body = opts && opts.body ? JSON.parse(opts.body) : {};
  const send = (data) => resolve({ ok: true, status: 200, json: async () => data });
  const st = { revision: version, places: [{ project: "place_1", name: "Obby", connectedAt: "1" }], connected: true, pending: 0, terminals: { t1: version },
    placeTabs: [{ project: "place_1", name: "Obby", connected: true, terminals: 1 }] };
  if (u.pathname === "/api/sync") return setTimeout(() => send(st), 15);
  if (u.pathname === "/api/state") return send({ version: "t", projects: ["place_1"], projectNames: {}, places: st.places, revision: version, status: st });
  if (u.pathname === "/api/terminal/list") return send({ terminals: [{ id: "t1", shell: "powershell", alive: true }] });
  if (u.pathname === "/api/terminal/screen") return send(screen());
  if (u.pathname === "/api/terminal/text") return send({ text: "seluruh isi terminal" });
  if (u.pathname === "/api/terminal/input") { inputs.push(body.data); return send({ ok: true }); }
  if (u.pathname.startsWith("/api/ai/chats")) return send({ chats: [] });
  send({});
});
window.localStorage.setItem("pn2.project", "place_1");
window.eval(fs.readFileSync(path.join(ui, "app.js"), "utf8"));
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
// CLI menggambar ulang terus (animasi "Berpikir"), seperti Claude Code saat bekerja.
setInterval(() => { spinner++; version++; }, 20);
const wrap = document.getElementById("term-wrap");
const at = (col, row) => ({ clientX: 10 + col * CW + 1, clientY: 100 + row * CH + 5, bubbles: true, button: 0 });
const mouse = (type, target, pos, extra) => target.dispatchEvent(new window.MouseEvent(type, Object.assign({}, pos, extra || {})));
async function drag(c1, r1, c2, r2, detail) {
  const scr = document.getElementById("term-screen");
  mouse("mousedown", scr, at(c1, r1), { detail: detail || 1 });
  for (let i = 1; i <= 5; i++) { await wait(30); mouse("mousemove", window, at(c1 + ((c2 - c1) * i) / 5, r1 + Math.round(((r2 - r1) * i) / 5))); }
  await wait(40); mouse("mouseup", window, at(c2, r2));
}
const key = (k, mods) => wrap.dispatchEvent(new window.KeyboardEvent("keydown", Object.assign({ key: k, bubbles: true, cancelable: true }, mods || {})));
const highlighted = () => [...document.querySelectorAll("#term-screen .sel")].map((n) => n.textContent).join("");
(async () => {
  let fails = 0; const ok = (cond, msg) => { console.log((cond ? "OK   " : "GAGAL") + " " + msg); if (!cond) fails++; };
  await wait(300);
  document.querySelector('#tabs button[data-tab="terminal"]').click(); await wait(200);
  ok(document.getElementById("term-screen").textContent.includes("> buat obby"), "terminal tampil dengan teks yang sedang diketik");
  // 1. Blok teks di prompt yang belum dikirim, sambil layar terus digambar ulang.
  await drag(2, 5, 2 + typed.length, 5);
  const before = spinner; await wait(250);
  ok(spinner - before > 5, "CLI menggambar ulang layar selama tes (" + (spinner - before) + " kali)");
  ok(highlighted() === typed, "blok tetap terlihat setelah layar digambar ulang: \"" + highlighted() + "\"");
  inputs = [];
  key("c", { ctrlKey: true }); await wait(30);
  ok(clipboard === typed, "Ctrl+C menyalin teks prompt: \"" + clipboard + "\"");
  ok(!inputs.join("").includes("\x03"), "Ctrl+C dengan blok tidak menghentikan CLI");
  ok(!highlighted(), "blok hilang setelah disalin");
  // 2. Tanpa blok, Ctrl+C tetap terkirim ke CLI.
  key("c", { ctrlKey: true }); await wait(60);
  ok(inputs.join("").includes("\x03"), "Ctrl+C tanpa blok tetap menghentikan CLI");
  // 3. Blok beberapa baris: spasi pengisi dibuang, baris yang dilipat digabung.
  await drag(0, 1, 30, 2);
  key("C", { ctrlKey: true, shiftKey: true }); await wait(30);
  ok(clipboard === "  baris panjang sekali yang dilipat oleh terminal karena lebih dari delapan puluh kolom, ini sambungannya", "baris yang dilipat digabung tanpa ganti baris: \"" + clipboard + "\"");
  await drag(0, 4, 40, 6);
  key("c", { ctrlKey: true }); await wait(30);
  ok(clipboard === "──────────────────────────────\n> " + typed + "\n──────────────────────────────", "beberapa baris tanpa spasi pengisi di ujung baris");
  // 4. Klik ganda memblok satu kata, klik tiga kali satu baris.
  mouse("mousedown", document.getElementById("term-screen"), at(20, 0), { detail: 2 }); mouse("mouseup", window, at(20, 0)); await wait(60);
  ok(highlighted() === "ObbyManager", "klik ganda memblok satu kata: \"" + highlighted() + "\"");
  mouse("mousedown", document.getElementById("term-screen"), at(5, 5), { detail: 3 }); mouse("mouseup", window, at(5, 5)); await wait(60);
  key("c", { ctrlKey: true }); await wait(30);
  ok(clipboard === "> " + typed, "klik tiga kali memblok satu baris: \"" + clipboard + "\"");
  // 5. Klik kanan: Salin, Tempel, Pilih semua, Salin semua isi.
  await drag(2, 5, 6, 5);
  wrap.dispatchEvent(new window.MouseEvent("contextmenu", at(4, 5)));
  const menu = document.querySelector(".ctxmenu");
  ok(menu && /Salin/.test(menu.textContent) && /Tempel/.test(menu.textContent), "klik kanan membuka menu Salin dan Tempel");
  [...menu.querySelectorAll("button")].find((b) => b.textContent.startsWith("Salin")).click(); await wait(40);
  ok(clipboard === "buat", "menu Salin menyalin blok: \"" + clipboard + "\"");
  ok(!document.querySelector(".ctxmenu"), "menu tertutup setelah dipilih");
  inputs = [];
  wrap.dispatchEvent(new window.MouseEvent("contextmenu", at(4, 5)));
  ok(document.querySelector(".ctxmenu button").disabled, "tanpa blok, Salin tidak bisa dipilih");
  [...document.querySelectorAll(".ctxmenu button")].find((b) => b.textContent.startsWith("Tempel")).click(); await wait(60);
  ok(inputs.join("") === "teks dari clipboard\rbaris dua", "menu Tempel mengetik isi clipboard ke terminal");
  wrap.dispatchEvent(new window.MouseEvent("contextmenu", at(4, 5)));
  [...document.querySelectorAll(".ctxmenu button")].find((b) => b.textContent.startsWith("Salin semua")).click(); await wait(60);
  ok(clipboard === "seluruh isi terminal", "Salin semua isi terminal");
  wrap.dispatchEvent(new window.MouseEvent("contextmenu", at(4, 5))); key("Escape");
  ok(!document.querySelector(".ctxmenu"), "Esc menutup menu");
  key("A", { ctrlKey: true, shiftKey: true }); await wait(20);
  key("c", { ctrlKey: true }); await wait(30);
  ok(clipboard.startsWith("● Membuat script") && clipboard.endsWith("──────────────────────────────") && !/ \n/.test(clipboard), "Ctrl+Shift+A memblok semua yang terlihat");
  // 6. Mengetik setelah memblok: blok hilang dan hurufnya terkirim. Klik biasa tidak membuat blok.
  await drag(2, 5, 8, 5); inputs = [];
  key("x"); await wait(60);
  ok(!highlighted() && inputs.join("") === "x", "mengetik membatalkan blok dan hurufnya terkirim");
  mouse("mousedown", document.getElementById("term-screen"), at(3, 5)); mouse("mouseup", window, at(3, 5)); await wait(40);
  ok(!highlighted() && document.activeElement === wrap, "klik biasa memfokuskan terminal tanpa blok");
  // 7. Esc membatalkan blok tanpa mengirim Esc ke CLI.
  await drag(2, 5, 8, 5); inputs = [];
  key("Escape"); await wait(40);
  ok(!highlighted() && !inputs.length, "Esc membatalkan blok tanpa terkirim ke CLI");
  console.log(fails ? fails + " gagal" : "semua lulus"); process.exit(fails ? 1 : 0);
})();
