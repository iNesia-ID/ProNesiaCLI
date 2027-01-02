// ProNesia CLI 2: jendela aplikasi. Semua data lewat /api (cookie HttpOnly dari /open).
"use strict";
const $ = (id) => document.getElementById(id);
const S = { project: "", revision: 0, status: {}, tab: "terminal", term: null, termVersions: {}, chat: null, run: null, runAfter: 0,
  providers: [], defaults: {}, doc: null, exPath: null, logsAfter: 0, changesShown: "", skillEditing: null };

// ---------- util ----------
async function api(path, body, signal) {
  const opts = body === undefined ? {} : { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) };
  if (signal) opts.signal = signal;
  const res = await fetch(path, opts);
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(data.error || ("HTTP " + res.status));
  return data;
}
const qs = (o) => Object.entries(o).map(([k, v]) => encodeURIComponent(k) + "=" + encodeURIComponent(v)).join("&");
const P = (extra) => qs(Object.assign({ project: S.project }, extra || {}));
function el(tag, attrs, ...kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (k === "class") e.className = v; else if (k.startsWith("on")) e.addEventListener(k.slice(2), v); else if (v !== undefined && v !== null) e.setAttribute(k, v);
  }
  for (const k of kids.flat()) if (k !== null && k !== undefined) e.append(k.nodeType ? k : String(k));
  return e;
}
let toastTimer;
function toast(text, bad) {
  const t = $("toast"); t.textContent = text; t.className = "toast" + (bad ? " bad" : "");
  clearTimeout(toastTimer); toastTimer = setTimeout(() => t.classList.add("hidden"), bad ? 7000 : 3500);
}
const guard = (fn) => async (...a) => { try { await fn(...a); } catch (e) { toast(e.message, true); } };
const fmtTime = (iso) => { const d = new Date(iso); return isNaN(d) ? "" : d.toLocaleString("id-ID", { dateStyle: "short", timeStyle: "short" }); };
const pathText = (p) => Array.isArray(p) ? p.join("/") : String(p || "");

// ---------- tab & place ----------
for (const b of document.querySelectorAll("#tabs button")) b.addEventListener("click", () => showTab(b.dataset.tab));
function showTab(name) {
  closeTermMenu();
  S.tab = name;
  for (const b of document.querySelectorAll("#tabs button")) b.classList.toggle("active", b.dataset.tab === name);
  for (const s of document.querySelectorAll(".tab")) s.classList.toggle("active", s.id === "tab-" + name);
  refreshTab().catch((e) => toast(e.message, true));
  if (name === "terminal") { fitTerminal(); $("term-wrap").focus(); }
}
$("pending").addEventListener("click", () => showTab("changes"));
// Tiap jendela memegang place-nya sendiri (sessionStorage per jendela); localStorage hanya pilihan awal jendela baru.
function rememberProject() { sessionStorage.setItem("pn2.window.project", S.project); localStorage.setItem("pn2.project", S.project); updateTitle(); }
// Nama place seperti di tab Studio: dari Studio yang tersambung, atau nama terakhir yang diingat aplikasi.
function placeName(project) {
  const live = ((S.status && S.status.placeTabs) || []).find((x) => x.project === project && x.name);
  if (live) return live.name;
  const p = ((S.status && S.status.places) || []).find((x) => x.project === project && x.name);
  if (p) return p.name;
  return (S.projectNames && S.projectNames[project]) || (project === "default" ? "Tanpa place" : "Place belum dikenal");
}
function updateTitle() {
  const parts = [S.termTitle, placeName(S.project), "ProNesia CLI 2"].filter(Boolean);
  document.title = parts.join(" · ");
  $("ai-input").placeholder = "Minta sesuatu untuk " + placeName(S.project) + "… (Enter kirim, Shift+Enter baris baru, tempel atau seret gambar untuk melampirkan)";
}
// Pindah place (tab, daftar Place, atau otomatis). AI dan terminal place lain tetap berjalan di server; yang
// diingat per place hanya tampilannya (tab, chat, terminal), supaya kembali ke tab itu persis seperti ditinggal.
S.placeUi = {};
function switchPlace(project, quiet) {
  if (!project || project === S.project) return;
  S.placeUi[S.project] = { tab: S.tab, chat: S.chat, term: S.term };
  S.project = project; S.termTitle = ""; rememberProject();
  if (S.syncAbort) S.syncAbort.abort();
  const sel = $("place");
  if (![...sel.options].some((o) => o.value === project)) sel.append(el("option", { value: project }, placeName(project)));
  sel.value = project;
  resetProject(S.placeUi[project]);
  renderPlaceTabs(S.status);
  if (!quiet) toast("Sekarang mengerjakan: " + placeName(project));
}
$("place").addEventListener("change", () => switchPlace($("place").value));
async function openWindow(project) {
  const r = await api("/api/window/new", { project });
  if (r.opened) toast(placeName(project) + " dibuka di jendela baru.");
  else if (r.url) window.open(r.url, "_blank");
}
// Ctrl+1 … Ctrl+9: pindah ke tab place ke-n, juga di tab Terminal (terminal tidak memakai Ctrl+angka).
document.addEventListener("keydown", (e) => {
  if (!e.ctrlKey || e.altKey || e.shiftKey || !/^[1-9]$/.test(e.key)) return;
  const tabs = (S.status && S.status.placeTabs) || [];
  const t = tabs[Number(e.key) - 1];
  if (t && tabs.length > 1) { e.preventDefault(); switchPlace(t.project); }
});
// Tab place: satu per Studio yang tersambung. Yang aktif disorot dan disebut di kanan, karena semua menu di bawah
// (AI, Terminal, Output, Perubahan, …) mengikuti tab ini. Nama kembar diberi nomor supaya bisa dibedakan.
//
// Status datang berkali-kali per detik saat Studio menulis Output atau AI bekerja. Kalau tab dibangun ulang setiap
// kali, tombol yang sedang diklik hilang di antara tekan dan lepas (klik tidak jalan), dan daftar "Place lain" yang
// sedang terbuka tertutup lagi. Jadi tab hanya dibangun ulang kalau isinya berubah, tidak pernah saat tombol mouse
// sedang ditekan di atasnya atau daftar "Place lain" sedang dipakai, dan kliknya ditangani sekali di bilah tab.
let tabsKey = "", tabsHeld = false, tabsWaiting = null;
const tabsNav = $("place-tabs");
tabsNav.addEventListener("pointerdown", () => { tabsHeld = true; });
window.addEventListener("pointerup", () => { if (!tabsHeld) return; tabsHeld = false; setTimeout(flushPlaceTabs, 0); });
tabsNav.addEventListener("click", (e) => {
  const pop = e.target.closest && e.target.closest("[data-pop]");
  if (pop) { guard(() => openWindow(pop.dataset.pop))(); return; }
  const tab = e.target.closest && e.target.closest("[data-project]");
  if (tab) switchPlace(tab.dataset.project);
});
function flushPlaceTabs() { if (tabsWaiting) { const st = tabsWaiting; tabsWaiting = null; renderPlaceTabs(st); } }
function renderPlaceTabs(st) {
  const tabs = ((st && st.placeTabs) || []).slice();
  // Place yang baru dipilih selalu punya tab, juga sebelum status pertamanya datang.
  if (tabs.length && !tabs.some((t) => t.project === S.project)) tabs.push({ project: S.project, name: placeName(S.project), connected: false });
  const others = (S.allProjects || []).filter((p) => !tabs.some((t) => t.project === p));
  const key = JSON.stringify([S.project, tabs.map((t) => [t.project, t.name, t.connected, t.placeId, t.aiRunning, t.approvals, t.pending, t.terminals]), others.map((p) => [p, placeName(p)])]);
  if (key === tabsKey) return;
  const picking = document.activeElement && document.activeElement.classList && document.activeElement.classList.contains("ptab-more");
  if (tabsHeld || picking) { tabsWaiting = st; return; }
  tabsKey = key;
  const show = tabs.length > 1;
  tabsNav.classList.toggle("hidden", !show);
  document.querySelector("label.place").classList.toggle("hidden", show);
  tabsNav.textContent = "";
  if (!show) return;
  const count = {}; const seen = {};
  for (const t of tabs) { const n = t.name || placeName(t.project); count[n] = (count[n] || 0) + 1; }
  tabs.forEach((t, i) => {
    const name = t.name || placeName(t.project);
    seen[name] = (seen[name] || 0) + 1;
    const label = count[name] > 1 ? name + " (" + seen[name] + ")" : name;
    const active = t.project === S.project;
    const hint = [t.connected ? "Studio tersambung" : "Studio tidak tersambung", t.placeId ? "PlaceId " + t.placeId : "belum dipublikasikan", "Ctrl+" + (i + 1)].join(" · ");
    const tab = el("div", { class: "ptab" + (active ? " active" : ""), title: hint });
    const main = el("button", { class: "ptab-main", "data-project": t.project },
      el("span", { class: "dot" + (t.connected ? " on" : "") }), el("span", { class: "ptab-name" }, label));
    if (t.approvals) main.append(el("span", { class: "tag need", title: "AI menunggu persetujuanmu di place ini" }, "perlu kamu"));
    else if (t.aiRunning) main.append(el("span", { class: "tag busy", title: "AI sedang bekerja di place ini" }, "AI bekerja"));
    if (t.pending) main.append(el("span", { class: "tag need", title: "Usulan perubahan menunggu di tab Perubahan" }, t.pending + " usulan"));
    if (t.terminals) main.append(el("span", { class: "tag", title: "Terminal yang terbuka di place ini" }, t.terminals + " terminal"));
    tab.append(main, el("button", { class: "ptab-pop", "data-pop": t.project, title: "Buka " + label + " di jendela baru" }, "⧉"));
    tabsNav.append(tab);
  });
  if (others.length) {
    const pick = el("select", { class: "ptab-more", title: "Buka place yang Studio-nya sedang tidak tersambung" }, el("option", { value: "" }, "Place lain…"));
    for (const p of others) pick.append(el("option", { value: p }, placeName(p) + " (tidak tersambung)"));
    pick.addEventListener("change", () => { const v = pick.value; pick.blur(); if (v) switchPlace(v); });
    pick.addEventListener("blur", () => setTimeout(flushPlaceTabs, 0));
    tabsNav.append(pick);
  }
  tabsNav.append(el("span", { class: "ptab-now" }, "Semua menu di bawah untuk: ", el("b", {}, placeName(S.project))));
}
function resetProject(restore) {
  S.term = null; S.chat = null; S.run = null; S.doc = null; S.attached = []; showAttached(); S.exPath = null; S.logsAfter = 0; $("logs").textContent = ""; S.changesShown = "";
  $("ai-log").textContent = ""; S.revision = 0;
  if (restore) { S.chat = restore.chat || null; S.term = restore.term || null; }
  if (restore && restore.tab && restore.tab !== S.tab) showTab(restore.tab); else refreshTab().catch(() => {});
}

async function loadState() {
  const st = await api("/api/state");
  $("version").textContent = "v" + st.version;
  if (st.nativeWindow) $("about-note").textContent = "ProNesia CLI 2 berjalan di jendela sendiri. Menutup jendela ini menghentikan aplikasi dan memutus Studio; buka lagi dengan klik dua kali pronesia2.exe.";
  if (st.notice && localStorage.getItem("pn2.notice") !== st.notice) {
    $("notice-text").textContent = st.notice;
    $("notice").classList.toggle("err", /gagal|tidak ditemukan/i.test(st.notice));
    $("notice").classList.remove("hidden");
  }
  const connected = new Map(st.places.map((p) => [p.project, p.name]));
  S.seenPlaces = S.seenPlaces || new Set(st.places.map((p) => p.project));
  const all = [...new Set([...st.places.map((p) => p.project), ...st.projects])];
  const fromUrl = new URLSearchParams(location.search).get("project");
  const saved = sessionStorage.getItem("pn2.window.project") || localStorage.getItem("pn2.project");
  if (!S.project && fromUrl) { S.project = fromUrl; sessionStorage.setItem("pn2.window.project", fromUrl); history.replaceState(null, "", "/"); }
  if (!S.project && sessionStorage.getItem("pn2.window.project")) S.project = sessionStorage.getItem("pn2.window.project");
  if (!S.project) S.project = (st.places[0] && st.places[0].project) || (all.includes(saved) ? saved : all[0]) || "default";
  if (!all.includes(S.project)) all.unshift(S.project);
  S.projectNames = st.projectNames || {}; S.allProjects = all;
  const sel = $("place"); sel.textContent = "";
  for (const p of all) sel.append(el("option", { value: p }, connected.has(p) ? "● " + (connected.get(p) || placeName(p)) : placeName(p) + " (tidak tersambung)"));
  sel.value = S.project;
  updateTitle();
}

function applyStatus(st) {
  S.status = st;
  const conn = $("conn");
  const reloadOff = st.studioReloadsPlugins === false;
  conn.textContent = st.connected ? (st.pluginOutdated ? (reloadOff ? "Studio terhubung (plugin lama: buka lagi place)" : "Studio terhubung (plugin versi lama)") : "Studio terhubung")
    : st.places.length ? "Studio place ini tidak tersambung (place lain tersambung)" : "Studio belum terhubung";
  conn.title = st.connected && st.pluginOutdated
    ? (st.studioReloadsPlugins === true
      ? "Studio sedang memuat plugin penghubung yang baru sendiri (setelan Reload plugin on file changes menyala). Semuanya tetap berfungsi sementara itu."
      : "Studio masih menjalankan plugin penghubung yang lama. Semuanya tetap berfungsi; versi baru dipakai saat place dibuka lagi. Supaya pembaruan berikutnya langsung dipakai tanpa menutup Studio: File > Studio Settings, tab Studio, nyalakan \"Reload plugin on file changes\".")
    : "Plugin di Studio mencari aplikasi ini terus-menerus dan menyambung sendiri.";
  conn.className = "badge " + (st.connected ? "on" : "off");
  const pend = $("pending");
  pend.textContent = st.pending + " usulan menunggu"; pend.classList.toggle("hidden", !st.pending);
  const names = new Set([...$("place").options].map((o) => o.value));
  // Studio baru tersambung ke place lain sementara place yang dipilih tidak tersambung (misalnya aplikasi dibuka
  // sebelum Studio, atau map yang belum disimpan mendapat kunci baru): pindah ke place itu, kecuali AI sedang berjalan.
  const seen = S.seenPlaces || new Set();
  const fresh = st.places.filter((p) => !seen.has(p.project));
  S.seenPlaces = new Set(st.places.map((p) => p.project));
  if (!st.connected && fresh.length && !S.run) {
    const place = fresh[0];
    toast("Studio tersambung: pindah ke " + (place.name || place.project) + ".");
    loadState().then(() => switchPlace(place.project)).catch(() => {});
    return;
  }
  // Studio kedua tersambung sementara place jendela ini juga tersambung: tawarkan jendela sendiri untuknya.
  const other = fresh.find((p) => p.project !== S.project);
  if (st.connected && other && seen.size) toast("Studio lain tersambung: " + (other.name || placeName(other.project)) + ". Klik tabnya di atas untuk pindah, atau ⧉ untuk jendela sendiri.");
  renderPlaceTabs(st);
  if (st.conflict && S.conflictShown !== st.conflict.project) {
    S.conflictShown = st.conflict.project;
    toast("\"" + (st.conflict.name || placeName(st.conflict.project)) + "\" terbuka di dua Studio. Hanya Studio pertama yang tersambung; tutup salah satunya, atau simpan salinannya sebagai place lain.", true);
  } else if (!st.conflict) S.conflictShown = null;
  updateTitle();
  if (st.places.some((p) => !names.has(p.project))) loadState().catch(() => {});
}

// Status place yang dipilih. Saat pindah tab, permintaan yang sedang menunggu untuk place lama dibatalkan dan
// jawabannya tidak dipakai: dulu jawaban place lama (yang datang terus saat CLI di sana menulis banyak) bisa
// menimpa tampilan place baru, sehingga tab terlihat tidak pindah dan daftar terminal dimuat ulang terus.
async function syncLoop() {
  for (;;) {
    const project = S.project;
    const abort = new AbortController(); S.syncAbort = abort;
    try {
      const st = await api("/api/sync?" + P({ revision: S.revision, wait: 20000 }), undefined, abort.signal);
      if (project !== S.project) continue;
      const changed = st.revision !== S.revision;
      S.revision = st.revision;
      const pendingChanged = S.status.pending !== st.pending;
      applyStatus(st);
      if (changed) await onChange(st, pendingChanged);
      // Saat Studio atau CLI menulis terus, beri jendela waktu bernapas di antara pembaruan supaya klik dan
      // ketikan tetap langsung terasa.
      if (changed) await new Promise((r) => setTimeout(r, 40));
    } catch (e) {
      if (abort.signal.aborted || project !== S.project) continue;
      $("conn").textContent = "Aplikasi tidak menjawab"; $("conn").className = "badge off";
      await new Promise((r) => setTimeout(r, 2000));
    }
  }
}

async function onChange(st, pendingChanged) {
  if (S.tab === "terminal") await terminalTick(st);
  if (S.run) await pollRun();
  if (S.tab === "changes" && pendingChanged) await loadChanges();
  if (S.tab === "logs") await loadLogs();
  if (S.tab === "flow") await flowChanged();
}

async function refreshTab() {
  if (!S.project) return;
  switch (S.tab) {
    case "terminal": return loadTerminals();
    case "ai": return loadAi();
    case "changes": return loadChanges();
    case "docs": return loadDocs();
    case "flow": return loadFlow();
    case "explorer": return S.exLoaded ? null : loadExplorer();
    case "logs": return loadLogs();
    case "skills": return Promise.all([loadSkills(), loadAgents(), loadHooks()]);
    case "plugins": return Promise.all([loadHosted(), loadCustom()]);
    case "settings": return Promise.all([loadSettings(), loadTelegram(), loadRules()]);
  }
}

// ---------- Terminal ----------
const isWin = navigator.userAgent.includes("Windows");
for (const [v, label] of (isWin ? [["powershell", "PowerShell"], ["pwsh", "PowerShell 7"], ["cmd", "Command Prompt"]] : [["", "Shell bawaan"], ["bash", "bash"], ["zsh", "zsh"], ["sh", "sh"]]))
  $("term-shell").append(el("option", { value: v }, label));

async function loadTerminals() {
  const { terminals } = await api("/api/terminal/list?" + P());
  const list = $("term-list"); list.textContent = "";
  if (S.term && !terminals.some((t) => t.id === S.term)) S.term = null;
  if (!S.term && terminals.length) S.term = terminals[terminals.length - 1].id;
  terminals.forEach((t, i) => list.append(el("button", { class: t.id === S.term ? "active" : "", title: t.locked ? "Terkunci: dibuka lagi saat ProNesia dinyalakan" : "", onclick: () => { S.term = t.id; loadTerminals(); } },
    `${t.locked ? "🔒 " : ""}${i + 1}. ${t.shell || "shell"}${t.alive ? "" : " (selesai)"}`)));
  $("term-empty").classList.toggle("hidden", !!S.term);
  $("term-screen").classList.toggle("hidden", !S.term);
  const current = terminals.find((t) => t.id === S.term);
  S.termLocked = !!(current && current.locked);
  $("term-lock").classList.toggle("hidden", !current);
  $("term-lock").classList.toggle("on", S.termLocked);
  $("term-lock").textContent = S.termLocked ? "🔒 Terkunci" : "Kunci";
  showRestore(current);
  if (S.term) { S.termVersions[S.term] = -1; await renderScreen(); fitTerminal(); }
}

// Terminal terkunci yang dibuka lagi: tawarkan melanjutkan sesi CLI terakhirnya. Tidak ada perintah yang
// dijalankan sebelum tombol ditekan.
function showRestore(t) {
  const box = $("term-restore"); box.textContent = "";
  box.classList.toggle("hidden", !(t && t.restored));
  if (!t || !t.restored) return;
  const when = t.restored.closedAt ? fmtTime(t.restored.closedAt) : "";
  const r = t.resume;
  const act = (action) => guard(async () => {
    const res = await api("/api/terminal/resume", { id: t.id, action });
    if (res.command) toast("Menjalankan: " + res.command);
    await loadTerminals(); $("term-wrap").focus();
  });
  let text = "Terminal terkunci ini dibuka lagi" + (when ? " (layar terakhir " + when + ")" : "") + ". ";
  if (!r) text += "Belum ada sesi claude, codex, gemini atau opencode yang tercatat di terminal ini.";
  else if (!r.command) text += r.note;
  else text += (r.exact ? "Sesi " + r.label + " terakhir di terminal ini bisa dilanjutkan." : r.note) + " Perintahnya: " + r.command;
  box.append(el("span", { class: "grow" }, text));
  if (r && r.command) box.append(el("button", { class: "primary", onclick: act("resume") }, r.exact || r.cli === "opencode" ? "Lanjutkan sesi " + r.label : "Pilih sesi " + r.label));
  if (r) box.append(el("button", { onclick: act("fresh"), title: "Lupakan sesi ini; terminal tetap terbuka dan terkunci" }, "Mulai baru"));
  else box.append(el("button", { onclick: act("dismiss") }, "Tutup pesan"));
}
$("term-lock").addEventListener("click", guard(async () => {
  if (!S.term) return;
  const locked = !S.termLocked;
  await api("/api/terminal/lock", { id: S.term, locked });
  toast(locked ? "Terminal dikunci. Terminal ini dan sesi CLI-nya akan dibuka lagi saat ProNesia dinyalakan." : "Kunci dilepas. Terminal ini hilang saat ProNesia ditutup.");
  await loadTerminals();
}));

async function terminalTick(st) {
  const ids = Object.keys(st.terminals || {});
  const known = [...$("term-list").children].length;
  if (ids.length !== known) return loadTerminals();
  if (S.term && st.terminals[S.term] !== S.termVersions[S.term]) await renderScreen();
}

$("term-new").addEventListener("click", guard(async () => {
  const size = termSize();
  const { id } = await api("/api/terminal/start", { project: S.project, shell: $("term-shell").value, cols: size.cols, rows: size.rows });
  S.term = id; await loadTerminals(); $("term-wrap").focus();
}));
$("term-close").addEventListener("click", guard(async () => {
  if (!S.term) return;
  const ask = S.termLocked
    ? "Terminal ini terkunci. Menutupnya juga melepas kunci, jadi terminal ini tidak dibuka lagi saat ProNesia dinyalakan. Sesi CLI-nya tetap tersimpan di CLI itu sendiri. Tutup?"
    : "Tutup terminal ini? Program yang berjalan di dalamnya ikut berhenti.";
  if (!confirm(ask)) return;
  await api("/api/terminal/close", { id: S.term }); S.term = null; await loadTerminals();
}));

const BASE16 = ["#1b1e28", "#ef5b5b", "#38c172", "#f0b429", "#4f8cff", "#c678dd", "#3bc6d6", "#d7dbe6", "#5c6370", "#ff7b7b", "#5fe39a", "#ffd166", "#7fb0ff", "#e19cff", "#6ee7f5", "#ffffff"];
function color(c) {
  if (c < 0) return null;
  if (c >= 0x1000000) { const v = c - 0x1000000; return "#" + v.toString(16).padStart(6, "0"); }
  if (c < 16) return BASE16[c];
  if (c < 232) { const n = c - 16, s = [0, 95, 135, 175, 215, 255]; return `rgb(${s[Math.floor(n / 36)]},${s[Math.floor(n / 6) % 6]},${s[n % 6]})`; }
  const g = 8 + (c - 232) * 10; return `rgb(${g},${g},${g})`;
}
let termScroll = 0, rendering = false, renderAgain = false, termInfo = {};
async function renderScreen() {
  if (!S.term) return;
  if (rendering) { renderAgain = true; return; }
  rendering = true; renderAgain = false;
  try {
    const id = S.term;
    const scr = await api("/api/terminal/screen?" + qs({ id, scroll: termScroll }));
    if (id !== S.term) return;
    S.termVersions[id] = scr.version;
    termInfo = scr;
    // Riwayat bisa lebih pendek dari yang diminta: jangan menggulir melewati baris pertama.
    if (termScroll > (scr.history || 0)) termScroll = scr.history || 0;
    const badge = $("term-scrolled");
    badge.classList.toggle("hidden", !scr.scrollback);
    badge.textContent = "↑ " + scr.scrollback + " baris ke atas · gulir ke bawah atau ketik untuk kembali";
    termRows = screenRows(scr);
    if (termSel && termSel.term !== id) termSel = null;
    if (termSel) { termRows.forEach((r) => lineCache.set(r.line, r)); followSelection(); }
    paintScreen();
    S.termTitle = scr.title || ""; updateTitle();
  } catch (e) { /* terminal mungkin sudah ditutup */ } finally { rendering = false; if (renderAgain) renderScreen(); }
}

// ---------- Blok dan salin di terminal ----------
// Layar terminal digambar ulang setiap kali CLI menulis (kursor, animasi, setiap huruf yang diketik). Blok bawaan
// browser menempel pada elemen halaman, jadi ikut hilang setiap kali layar digambar ulang, dan Ctrl+C lalu terkirim
// ke CLI sebagai "hentikan". Karena itu blok disimpan sendiri sebagai baris dan kolom, digambar ulang bersama layar,
// dan teksnya diambil dari isi terminal: spasi pengisi di ujung baris dibuang, baris yang dilipat digabung lagi.
// Nomor baris dihitung dari baris atas layar (riwayat bernomor negatif), jadi blok tetap di teksnya saat digulir.
let termRows = [], termSel = null, termDrag = null;
const lineCache = new Map();
function screenRows(scr) {
  const wide = new Set((scr.wide || []).map(([r, c]) => r + ":" + c));
  return scr.lines.map((runs, row) => {
    const cells = []; let col = 0;
    for (const [text, fg, bg, flags] of runs) {
      const inv = flags & 8;
      let f = color(inv ? bg : fg), b = color(inv ? fg : bg);
      if (inv) { f = f || "#0b0e17"; b = b || "#d7dbe6"; }
      const cls = [flags & 1 ? "b" : "", flags & 2 ? "i" : "", flags & 4 ? "u" : ""].filter(Boolean).join(" ");
      const style = (f ? "color:" + f + ";" : "") + (b ? "background:" + b + ";" : "");
      for (const ch of text) { const w = wide.has(row + ":" + col) ? 2 : 1; cells.push({ ch, w, col, style, cls }); col += w; }
    }
    return { line: row - (scr.scrollback || 0), cells, wrapped: !!(scr.wrapped || [])[row] };
  });
}
function paintScreen() {
  const scr = termInfo; if (!scr || !scr.lines) return;
  const cols = scr.cols || 80, bounds = selBounds();
  const pre = $("term-screen"); const frag = document.createDocumentFragment();
  termRows.forEach((r, row) => {
    const cur = scr.cursor && scr.cursor.visible && scr.cursor.row === row ? scr.cursor.col : -1;
    const range = rangeOn(bounds, r.line, cols);
    const cells = r.cells.slice();
    let end = cells.length ? cells[cells.length - 1].col + cells[cells.length - 1].w : 0;
    const want = Math.max(cur + 1, range ? Math.min(range[1], cols) : 0);
    for (; end < want; end++) cells.push({ ch: " ", w: 1, col: end, style: "", cls: "" });
    let run = null;
    const flush = () => { if (!run) return; frag.append(run.cls || run.style ? el("span", { class: run.cls, style: run.style }, run.text) : document.createTextNode(run.text)); run = null; };
    for (const c of cells) {
      const sel = range && c.col < range[1] && c.col + c.w > range[0];
      const cls = c.col === cur ? "cur" + (sel ? " sel" : "") : [c.cls, sel ? "sel" : ""].filter(Boolean).join(" ");
      const style = c.col === cur ? "" : c.style;
      if (run && run.cls === cls && run.style === style) run.text += c.ch;
      else { flush(); run = { cls, style, text: c.ch }; }
    }
    flush(); frag.append("\n");
  });
  pre.textContent = ""; pre.append(frag);
}
function rowAt(line) { return lineCache.get(line) || termRows.find((r) => r.line === line) || null; }
const WORD_BREAK = /[\s()"'`,;<>!#$%^&*|+=\[\]{}?│┃─━┌┐└┘├┤┬┴┼╭╮╯╰]/;
function wordEdge(line, col, dir) {
  const r = rowAt(line); if (!r) return dir < 0 ? col : col + 1;
  let i = r.cells.findIndex((c) => col >= c.col && col < c.col + c.w);
  if (i < 0) return dir < 0 ? col : col + 1;
  if (WORD_BREAK.test(r.cells[i].ch)) return dir < 0 ? r.cells[i].col : r.cells[i].col + r.cells[i].w;
  while (r.cells[i + dir] && !WORD_BREAK.test(r.cells[i + dir].ch)) i += dir;
  return dir < 0 ? r.cells[i].col : r.cells[i].col + r.cells[i].w;
}
function selBounds() {
  if (!termSel) return null;
  let a = termSel.anchor, b = termSel.head;
  if (b.line < a.line || (b.line === a.line && b.col < a.col)) [a, b] = [b, a];
  if (termSel.mode === "line") return { s: { line: a.line, col: 0 }, e: { line: b.line, col: Infinity } };
  if (termSel.mode === "word") return { s: { line: a.line, col: wordEdge(a.line, a.cell, -1) }, e: { line: b.line, col: wordEdge(b.line, b.cell, 1) } };
  return { s: { line: a.line, col: a.col }, e: { line: b.line, col: b.col } };
}
function rangeOn(bounds, line, cols) {
  if (!bounds || line < bounds.s.line || line > bounds.e.line) return null;
  const from = line === bounds.s.line ? bounds.s.col : 0, to = line === bounds.e.line ? bounds.e.col : Infinity;
  return to > from ? [from, Math.min(to, Infinity)] : null;
}
function textOf(bounds, rowFor) {
  if (!bounds) return "";
  let out = "";
  for (let line = bounds.s.line; line <= bounds.e.line; line++) {
    const r = rowFor(line); const range = rangeOn(bounds, line, Infinity);
    let text = r && range ? r.cells.filter((c) => c.col < range[1] && c.col + c.w > range[0]).map((c) => c.ch).join("") : "";
    const last = line === bounds.e.line;
    // Baris yang dilipat karena terlalu panjang bersambung ke baris berikutnya tanpa ganti baris.
    if (!last && r && r.wrapped && range && range[1] === Infinity) out += text;
    else out += text.replace(/\s+$/, "") + (last ? "" : "\n");
  }
  return out.replace(/\n+$/, "");
}
function selectionText() { return textOf(selBounds(), rowAt); }
// Saat CLI menulis, isi layar bergeser ke atas. Blok yang sudah selesai dibuat mengikuti teksnya: cari geseran yang
// membuat teks di bawah blok sama lagi dengan yang diblok. Kalau teksnya sendiri berubah, yang disalin tetap teks
// saat diblok.
function followSelection() {
  if (!termSel || termDrag || !termSel.text) return;
  const visible = (line) => termRows.find((r) => r.line === line) || null;
  const b = selBounds();
  if (textOf(b, visible) === termSel.text) return;
  for (let k = 1; k <= termRows.length * 2; k++) {
    const moved = { s: { line: b.s.line - k, col: b.s.col }, e: { line: b.e.line - k, col: b.e.col } };
    if (!visible(moved.s.line) || !visible(moved.e.line)) break;
    if (textOf(moved, visible) === termSel.text) {
      for (const p of [termSel.anchor, termSel.head]) p.line -= k;
      return;
    }
  }
}
let cellSize = null;
window.addEventListener("resize", () => { cellSize = null; });
function termPos(e) {
  if (!cellSize) {
    const probe = el("span", { class: "term", style: "position:absolute;visibility:hidden" }, "MMMMMMMMMM");
    $("term-wrap").append(probe); const r = probe.getBoundingClientRect(); probe.remove();
    cellSize = { w: r.width / 10 || 8, h: r.height || 17 };
  }
  const box = $("term-screen").getBoundingClientRect();
  const cols = termInfo.cols || 80, rows = Math.max(1, termRows.length);
  const y = Math.floor((e.clientY - box.top) / cellSize.h), x = (e.clientX - box.left) / cellSize.w;
  const row = Math.max(0, Math.min(rows - 1, y));
  return {
    line: termRows[row] ? termRows[row].line : row,
    col: Math.max(0, Math.min(cols, Math.round(x))), cell: Math.max(0, Math.min(cols - 1, Math.floor(x))),
    edge: y < 0 ? -1 : y >= rows ? 1 : 0,
  };
}
function clearSelection() { if (!termSel) return; termSel = null; termDrag = null; paintScreen(); }
async function copyText(text) {
  try { await navigator.clipboard.writeText(text); } catch (e) {
    const ta = el("textarea", { style: "position:fixed;left:-9999px;top:0" }); ta.value = text; document.body.append(ta); ta.select();
    try { document.execCommand("copy"); } finally { ta.remove(); $("term-wrap").focus(); }
  }
  const lines = text.split("\n").length;
  toast(lines > 1 ? "Disalin (" + lines + " baris)." : "Disalin.");
}
function copySelection() {
  const text = termSel ? (termSel.text || selectionText()) : "";
  if (!text) return false;
  copyText(text); clearSelection(); return true;
}
function selectAllVisible() {
  if (!termRows.length) return;
  let last = termRows.length - 1;
  while (last > 0 && !termRows[last].cells.some((c) => c.ch.trim())) last--;
  termSel = { term: S.term, anchor: { line: termRows[0].line, col: 0, cell: 0 }, head: { line: termRows[last].line, col: Infinity, cell: Infinity }, mode: "char" };
  termRows.forEach((r) => lineCache.set(r.line, r));
  termSel.text = selectionText(); paintScreen();
}
$("term-wrap").addEventListener("mousedown", (e) => {
  if (e.button !== 0 || !S.term || !termRows.length) return;
  if (!e.target.closest || !e.target.closest("#term-screen, #term-wrap")) return;
  e.preventDefault(); $("term-wrap").focus(); closeTermMenu();
  const p = termPos(e);
  if (e.shiftKey && termSel) { termSel.head = p; termSel.text = ""; }
  else {
    lineCache.clear();
    termSel = { term: S.term, anchor: p, head: p, mode: e.detail >= 3 ? "line" : e.detail === 2 ? "word" : "char" };
  }
  termRows.forEach((r) => lineCache.set(r.line, r));
  termDrag = { edge: 0, timer: null };
  paintScreen();
});
window.addEventListener("mousemove", (e) => {
  if (!termDrag || !termSel) return;
  const p = termPos(e);
  termSel.head = p;
  // Menyeret melewati tepi atas atau bawah menggulir riwayat, seperti terminal lain.
  termDrag.edge = termInfo.altScreen ? 0 : p.edge;
  if (termDrag.edge && !termDrag.timer) termDrag.timer = setInterval(() => {
    if (!termDrag || !termDrag.edge) return;
    scrollTerm(-termDrag.edge);
    const r = termDrag.edge < 0 ? termRows[0] : termRows[termRows.length - 1];
    if (r && termSel) termSel.head = { line: r.line, col: termDrag.edge < 0 ? 0 : termInfo.cols || 80, cell: termDrag.edge < 0 ? 0 : (termInfo.cols || 80) - 1 };
  }, 60);
  if (!termDrag.edge && termDrag.timer) { clearInterval(termDrag.timer); termDrag.timer = null; }
  paintScreen();
});
window.addEventListener("mouseup", () => {
  if (!termDrag) return;
  if (termDrag.timer) clearInterval(termDrag.timer);
  termDrag = null;
  if (!termSel) return;
  const a = termSel.anchor, b = termSel.head;
  if (termSel.mode === "char" && a.line === b.line && a.col === b.col) { clearSelection(); return; }
  termSel.text = selectionText();
  if (!termSel.text) { clearSelection(); return; }
  paintScreen();
  if (!localStorage.getItem("pn2.copyHint")) { localStorage.setItem("pn2.copyHint", "1"); toast("Teks diblok. Tekan Ctrl+C atau klik kanan untuk menyalin."); }
});
// Klik kanan: menu Salin, Tempel, Pilih semua, Salin semua isi terminal.
var termMenu = null;
function closeTermMenu() { if (termMenu) { termMenu.remove(); termMenu = null; } }
function pasteText(text) { if (text) sendInput(text.replace(/\r?\n/g, "\r")); }
$("term-wrap").addEventListener("contextmenu", (e) => {
  if (!S.term) return;
  e.preventDefault(); closeTermMenu(); $("term-wrap").focus();
  const item = (label, key, fn, disabled) => el("button", { disabled: disabled ? "" : null, onclick: guard(async () => { closeTermMenu(); await fn(); $("term-wrap").focus(); }) }, label, el("span", { class: "key" }, key));
  termMenu = el("div", { class: "ctxmenu", role: "menu" },
    item("Salin", "Ctrl+C", () => copySelection(), !termSel),
    item("Tempel", "Ctrl+V", async () => {
      try { pasteText(await navigator.clipboard.readText()); } catch (err) { toast("Tekan Ctrl+V untuk menempel di terminal.", true); }
    }),
    item("Pilih semua yang terlihat", "Ctrl+Shift+A", () => selectAllVisible()),
    item("Salin semua isi terminal", "", async () => { const r = await api("/api/terminal/text?" + qs({ id: S.term })); if (r.text) copyText(r.text); }));
  document.body.append(termMenu);
  const w = termMenu.offsetWidth || 240, h = termMenu.offsetHeight || 150;
  termMenu.style.left = Math.max(4, Math.min(e.clientX, window.innerWidth - w - 4)) + "px";
  termMenu.style.top = Math.max(4, Math.min(e.clientY, window.innerHeight - h - 4)) + "px";
});
window.addEventListener("mousedown", (e) => { if (termMenu && !termMenu.contains(e.target)) closeTermMenu(); }, true);
window.addEventListener("blur", closeTermMenu);
window.addEventListener("keydown", (e) => { if (termMenu && e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closeTermMenu(); } }, true);

function termSize() {
  const wrap = $("term-wrap");
  const probe = el("span", { class: "term", style: "position:absolute;visibility:hidden" }, "MMMMMMMMMM");
  wrap.append(probe); const r = probe.getBoundingClientRect(); probe.remove();
  const cw = r.width / 10 || 8, ch = r.height || 17;
  return { cols: Math.max(20, Math.floor((wrap.clientWidth - 18) / cw)), rows: Math.max(5, Math.floor((wrap.clientHeight - 14) / ch)) };
}
let fitTimer, lastSize = "";
function fitTerminal() {
  clearTimeout(fitTimer);
  fitTimer = setTimeout(async () => {
    if (!S.term || S.tab !== "terminal") return;
    const s = termSize(), key = S.term + ":" + s.cols + "x" + s.rows;
    if (key === lastSize) return; lastSize = key;
    try { await api("/api/terminal/resize", { id: S.term, cols: s.cols, rows: s.rows }); } catch (e) { /* abaikan */ }
  }, 120);
}
window.addEventListener("resize", fitTerminal);

let inputQueue = "", sending = false;
function sendInput(data) {
  if (!S.term || !data) return;
  if (termScroll) { termScroll = 0; renderScreen(); }
  inputQueue += data; flushInput();
}
async function flushInput() {
  if (sending || !inputQueue) return;
  sending = true; const data = inputQueue; inputQueue = "";
  try { await api("/api/terminal/input", { id: S.term, data }); } catch (e) { toast(e.message, true); }
  sending = false; if (inputQueue) flushInput();
}
const KEYS = { Enter: "\r", Backspace: "\x7f", Tab: "\t", Escape: "\x1b", ArrowUp: "\x1b[A", ArrowDown: "\x1b[B", ArrowRight: "\x1b[C", ArrowLeft: "\x1b[D",
  Home: "\x1b[H", End: "\x1b[F", Delete: "\x1b[3~", Insert: "\x1b[2~", PageUp: "\x1b[5~", PageDown: "\x1b[6~",
  F1: "\x1bOP", F2: "\x1bOQ", F3: "\x1bOR", F4: "\x1bOS", F5: "\x1b[15~", F6: "\x1b[17~", F7: "\x1b[18~", F8: "\x1b[19~", F9: "\x1b[20~", F10: "\x1b[21~", F11: "\x1b[23~", F12: "\x1b[24~" };
$("term-wrap").addEventListener("keydown", (e) => {
  if (!S.term) return;
  const k = e.key;
  // Menyalin: Ctrl+C saat ada blok (tanpa blok, Ctrl+C tetap "hentikan" untuk CLI), Ctrl+Shift+C, Ctrl+Insert.
  // Ctrl+Shift+A memblok semua yang terlihat (Ctrl+A tetap milik CLI). Esc membatalkan blok.
  if (e.ctrlKey && !e.altKey && (k === "c" || k === "C") && (e.shiftKey || termSel)) { e.preventDefault(); copySelection(); return; }
  if (e.ctrlKey && !e.altKey && !e.shiftKey && k === "Insert" && termSel) { e.preventDefault(); copySelection(); return; }
  if (e.ctrlKey && e.shiftKey && !e.altKey && (k === "a" || k === "A")) { e.preventDefault(); selectAllVisible(); return; }
  if (k === "Escape" && termSel) { e.preventDefault(); clearSelection(); return; }
  if (e.ctrlKey && !e.altKey && (k === "v" || k === "V")) return; // biarkan event paste
  if (e.shiftKey && !e.ctrlKey && !e.altKey && k === "Insert") return; // Shift+Insert juga menempel
  // Shift+PageUp/PageDown dan Shift+Home/End menggulir riwayat, seperti terminal lain.
  if (e.shiftKey && !e.ctrlKey && !e.altKey && (k === "PageUp" || k === "PageDown" || k === "Home" || k === "End")) {
    const page = Math.max(1, (termInfo.rows || 24) - 2);
    e.preventDefault();
    scrollTerm(k === "PageUp" ? page : k === "PageDown" ? -page : k === "Home" ? 5000 : -5000); return;
  }
  let data = null;
  if (k === "Tab" && e.shiftKey) data = "\x1b[Z";
  else if (KEYS[k]) data = (e.altKey ? "\x1b" : "") + KEYS[k];
  else if (e.ctrlKey && !e.altKey && k.length === 1) {
    const c = k.toUpperCase().charCodeAt(0);
    if (c >= 64 && c <= 95) data = String.fromCharCode(c - 64); else if (k === " ") data = "\x00";
  } else if (k.length === 1 && !e.metaKey) data = (e.altKey && !e.ctrlKey ? "\x1b" : "") + k;
  if (data !== null) { e.preventDefault(); if (termSel) clearSelection(); sendInput(data); }
});
// Gambar atau berkas yang diseret dari luar (Explorer, desktop, browser) atau ditempel (tangkapan layar) ke terminal:
// disimpan di folder terminal place ini, lalu jalurnya diketik di terminal, sehingga claude, codex atau gemini bisa
// membacanya (misalnya "jelaskan gambar ini" lalu jalurnya).
async function dropIntoTerminal(files) {
  if (!S.term) { toast("Buka terminal dulu (tombol Terminal baru), lalu seret gambarnya lagi.", true); return; }
  const project = S.project; const term = S.term;
  const paths = [];
  for (const f of Array.from(files || [])) {
    try {
      toast("Menyimpan " + (f.name || "gambar") + "…");
      const up = await uploadChunks(f, project);
      const r = await api("/api/terminal/drop", Object.assign({ project }, up));
      paths.push(/[\s&()'^]/.test(r.path) ? "\"" + r.path + "\"" : r.path);
    } catch (e) { toast(e.message, true); }
  }
  if (!paths.length || S.project !== project || S.term !== term) return;
  sendInput(paths.join(" ") + " ");
  $("term-wrap").focus();
  toast(paths.length === 1 ? "Jalur berkas diketik di terminal." : paths.length + " jalur berkas diketik di terminal.");
}
$("term-wrap").addEventListener("paste", (e) => {
  e.preventDefault();
  const files = Array.from((e.clipboardData && e.clipboardData.files) || []);
  if (files.length) { guard(dropIntoTerminal)(files); return; }
  sendInput((e.clipboardData.getData("text") || "").replace(/\r?\n/g, "\r"));
});
$("term-wrap").addEventListener("dragover", (e) => { if (e.dataTransfer && Array.from(e.dataTransfer.types || []).includes("Files")) { e.preventDefault(); e.dataTransfer.dropEffect = "copy"; $("term-wrap").classList.add("drop"); } });
$("term-wrap").addEventListener("dragleave", () => $("term-wrap").classList.remove("drop"));
$("term-wrap").addEventListener("drop", (e) => { $("term-wrap").classList.remove("drop"); if (e.dataTransfer && e.dataTransfer.files.length) { e.preventDefault(); guard(dropIntoTerminal)(e.dataTransfer.files); } });
// Berkas yang dilepas di luar area yang menerimanya tidak boleh membuat jendela membuka berkas itu.
window.addEventListener("dragover", (e) => { if (e.dataTransfer && Array.from(e.dataTransfer.types || []).includes("Files")) e.preventDefault(); });
window.addEventListener("drop", (e) => { if (e.dataTransfer && e.dataTransfer.files.length) e.preventDefault(); });
// Gulir riwayat. Touchpad mengirim delta kecil, jadi dikumpulkan dulu.
let wheelRest = 0;
function scrollTerm(lines) {
  if (!S.term || !lines) return;
  const max = termInfo.history === undefined ? 5000 : termInfo.history;
  const next = Math.max(0, Math.min(max, termScroll + lines));
  if (next === termScroll) return;
  termScroll = next; renderScreen();
}
// Program layar penuh (mis. sebagian CLI AI) tidak punya riwayat di terminal: gulir diteruskan ke programnya,
// sebagai gulir mouse kalau programnya meminta mouse, atau sebagai panah atas/bawah seperti terminal lain.
function wheelToApp(up, count, e) {
  let data = "";
  if (termInfo.mouse) {
    const box = $("term-screen").getBoundingClientRect();
    const cw = box.width / Math.max(1, termInfo.cols), ch = box.height / Math.max(1, termInfo.rows);
    const col = Math.max(1, Math.min(termInfo.cols, Math.floor((e.clientX - box.left) / cw) + 1));
    const row = Math.max(1, Math.min(termInfo.rows, Math.floor((e.clientY - box.top) / ch) + 1));
    const button = up ? 64 : 65;
    const one = termInfo.sgrMouse ? "\x1b[<" + button + ";" + col + ";" + row + "M"
      : "\x1b[M" + String.fromCharCode(32 + button, 32 + Math.min(col, 223), 32 + Math.min(row, 223));
    data = one.repeat(count);
  } else {
    data = (termInfo.appCursor ? (up ? "\x1bOA" : "\x1bOB") : (up ? "\x1b[A" : "\x1b[B")).repeat(count);
  }
  inputQueue += data; flushInput();
}
$("term-wrap").addEventListener("wheel", (e) => {
  if (!S.term) return; e.preventDefault();
  const px = e.deltaMode === 1 ? e.deltaY * 17 : e.deltaMode === 2 ? e.deltaY * 400 : e.deltaY;
  // Sekitar 3 baris per takik roda (100 piksel).
  wheelRest += px;
  const lines = Math.trunc(wheelRest / 33);
  if (!lines) return;
  wheelRest -= lines * 33;
  if (termInfo.altScreen && !termScroll) wheelToApp(lines < 0, Math.max(1, Math.round(Math.abs(lines) / 3)), e);
  else scrollTerm(-lines);
}, { passive: false });

// ---------- AI ----------
async function loadAi() {
  const cfg = await api("/api/ai/config");
  S.providers = cfg.providers; S.defaults = cfg.defaults || {};
  const sel = $("ai-provider"); const keep = sel.value || S.defaults.provider || "openai";
  sel.textContent = "";
  for (const p of S.providers) sel.append(el("option", { value: p.id }, p.name + (p.needsKey && !p.hasKey ? " (perlu kunci)" : "")));
  sel.value = keep;
  if (!$("ai-model").value && S.defaults.model) $("ai-model").value = S.defaults.model;
  if (S.defaults.mode) $("ai-mode").value = S.defaults.mode;
  if (S.defaults.effort !== undefined) $("ai-effort").value = S.defaults.effort || "";
  $("ai-autocompact").checked = S.defaults.autoCompact !== false;
  fillModels();
  await loadChats();
}
function provider() { return S.providers.find((p) => p.id === $("ai-provider").value) || {}; }
function fillModels() {
  const dl = $("ai-models"); dl.textContent = "";
  for (const m of provider().models || []) dl.append(el("option", { value: m }));
  updateKeyBox();
}
$("ai-provider").addEventListener("change", () => { $("ai-model").value = ""; fillModels(); });
$("ai-keys").addEventListener("click", () => { $("ai-keybox").classList.toggle("hidden"); updateKeyBox(); });
function updateKeyBox() {
  const p = provider();
  $("key-title").textContent = (p.name || "") + (p.hasKey ? ": kunci tersimpan" : p.needsKey ? ": belum ada kunci" : ": tanpa kunci (lokal)");
  $("key-link").classList.toggle("hidden", !p.keyUrl); if (p.keyUrl) $("key-link").href = p.keyUrl;
  $("key-url").value = p.baseUrl || ""; $("key-input").value = "";
}
$("key-save").addEventListener("click", guard(async () => {
  const body = { id: provider().id, baseUrl: $("key-url").value };
  if ($("key-input").value.trim()) body.apiKey = $("key-input").value.trim();
  const r = await api("/api/ai/provider", body); S.providers = r.providers; updateKeyBox(); toast("Pengaturan provider disimpan.");
}));
$("key-models").addEventListener("click", guard(async () => {
  $("key-status").textContent = "Memuat…";
  try { const r = await api("/api/ai/models", { provider: provider().id }); provider().models = r.models; fillModels(); $("key-status").textContent = r.models.length + " model"; }
  finally { if ($("key-status").textContent === "Memuat…") $("key-status").textContent = ""; }
}));

async function loadChats() {
  if ($("chat-search").value.trim().length >= 2) await searchChats(); else {
  const { chats } = await api("/api/ai/chats?" + P());
  const list = $("chat-list"); list.textContent = "";
  if (!S.chat && chats.length) S.chat = chats[0].id;
  for (const c of chats) {
    const item = el("div", { class: "item" + (c.id === S.chat ? " active" : ""), onclick: () => { S.chat = c.id; loadChats(); } },
      el("div", {}, c.title || "Chat"), el("div", { class: "meta" }, fmtTime(c.updatedAt)));
    item.append(el("div", { class: "row" },
      el("button", { class: "small", onclick: guard(async (e) => { e.stopPropagation(); const t = prompt("Nama chat", c.title); if (t) { await api("/api/ai/chat/rename", { project: S.project, id: c.id, title: t }); loadChats(); } }) }, "Ganti nama"),
      el("button", { class: "small danger", onclick: guard(async (e) => { e.stopPropagation(); if (!confirm("Hapus chat ini?")) return; await api("/api/ai/chat/delete", { project: S.project, id: c.id }); if (S.chat === c.id) S.chat = null; loadChats(); }) }, "Hapus")));
    list.append(item);
  }
  }
  await loadChat();
}
// Cari di judul dan isi semua chat place ini.
async function searchChats() {
  const r = await api("/api/ai/search?" + P({ q: $("chat-search").value.trim() }));
  const list = $("chat-list"); list.textContent = "";
  if (!r.chats.length) list.append(el("div", { class: "muted small" }, "Tidak ada chat yang cocok."));
  for (const c of r.chats) list.append(el("div", { class: "item" + (c.id === S.chat ? " active" : ""), onclick: () => { S.chat = c.id; loadChat().catch((e) => toast(e.message, true)); } },
    el("div", {}, c.title || "Chat"), el("div", { class: "hit" }, c.snippet || ""), el("div", { class: "meta" }, (c.hits || 0) + " temuan · " + fmtTime(c.updatedAt))));
}
let searchTimer;
$("chat-search").addEventListener("input", () => { clearTimeout(searchTimer); searchTimer = setTimeout(() => guard(loadChats)(), 300); });
$("chat-new").addEventListener("click", guard(async () => { const c = await api("/api/ai/chats", { project: S.project }); S.chat = c.id; await loadChats(); $("ai-input").focus(); }));

const TOOL_NAMES = { get_context: "Baca konteks", project_tree: "Lihat struktur", search_scripts: "Cari script", read_script: "Baca script", get_selection: "Lihat seleksi", project_map: "Peta proyek", audit_place: "Audit place", run_scenario: "Tes skenario", list_scenarios: "Daftar skenario",
  list_docs: "Daftar dokumen", read_doc: "Baca dokumen", read_skill: "Baca skill", read_skill_file: "Baca berkas skill", save_skill: "Simpan skill", propose_change: "Usulkan perubahan", edit_script: "Sunting script", check_luau: "Cek Luau",
  change_status: "Cek status perubahan", update_tasks: "Perbarui tugas", run_luau: "Jalankan Luau", inspect_build: "Cek model 3D", anim_rig: "Baca rig", anim_build: "Bangun animasi", anim_nesia: "Editor animasi", hosted_plugin_example: "Contoh plugin", list_hosted_plugins: "Daftar plugin", read_hosted_plugin: "Baca plugin", manage_hosted_plugin: "Kelola plugin", custom_plugin_reference: "Panduan plugin", check_custom_plugin: "Cek perintah kustom", list_custom_plugins: "Daftar perintah kustom", save_custom_plugin: "Simpan perintah kustom", run_custom_plugin: "Jalankan perintah kustom", studio_output: "Baca Output",
  save_checkpoint: "Simpan checkpoint", remember_work: "Catat pekerjaan", playtest: "Playtest", studio_screenshot: "Screenshot Studio", delegate: "Sub-agen",
  ui_install: "Pasang GUI", ui_check: "Cek GUI", ui_pull: "Baca GUI", ui_list: "Daftar GUI", ui_examples: "Contoh GUI", read_attachment: "Baca lampiran",
  search_roblox_docs: "Cari dokumentasi Roblox", read_roblox_doc: "Baca dokumentasi Roblox" };

async function loadChat() {
  const log = $("ai-log"); log.textContent = ""; $("ai-tasks").classList.add("hidden");
  S.run = null; S.runAfter = 0; setRunning(false);
  if (!S.chat) { showMeter(null); showQueue([]); log.append(el("div", { class: "empty" }, "Mulai chat baru. AI bisa membaca place, mengusulkan perubahan ke tab Perubahan, dan menjalankan Luau setelah kamu setujui.")); return; }
  const chat = await api("/api/ai/chat?" + P({ id: S.chat }));
  if (chat.provider) $("ai-provider").value = chat.provider, fillModels();
  if (chat.model) $("ai-model").value = chat.model;
  if (chat.mode) $("ai-mode").value = chat.mode;
  showMeter(chat.meter); showQueue(chat.queue);
  $("ai-statsbox").classList.add("hidden");
  if (chat.branchOf) log.append(el("div", { class: "msg notice" }, "Cabang dari chat lain."));
  const results = {};
  for (const m of chat.messages) if (m.role === "tool") results[m.toolCallId] = m;
  const answerEnds = new Set();
  chat.messages.forEach((m, i) => { if (m.role === "user" && i > 0) answerEnds.add(i - 1); });
  if (chat.messages.length) answerEnds.add(chat.messages.length - 1);
  chat.messages.forEach((m, i) => {
    if (m.compact) { if (m.role === "user") log.append(compactBlock(m.compact.count, m.display || m.content)); return; }
    if (m.role === "user") log.append(userMsg(m.attachments ? (m.display ?? m.content) : m.content, m.attachments));
    if (m.role === "assistant") {
      if (m.content) log.append(el("div", { class: "msg assistant" }, m.content));
      for (const call of m.toolCalls || []) {
        const r = results[call.id];
        // Langkah sub-agen tersimpan di pesan delegate; tampil sebelum laporannya.
        for (const st of (r && r.steps) || []) log.append(toolLine(st.name, st.summary, st.ok, "", st.images, st.agent));
        log.append(toolLine(call.name, r ? r.summary : "", r ? !String(r.content).startsWith("Error:") : null, r ? r.content : "", r ? r.images : null));
      }
      if (m.undo) log.append(undoRow(m.undo, m.undoSummary, m.undone === true));
    }
    if (answerEnds.has(i) && m.role !== "user") log.append(el("div", { class: "branch-row" }, el("button", { title: "Chat baru berisi semua pesan sampai jawaban ini", onclick: guard(() => branchAt(i)) }, "Cabang dari sini")));
  });
  if (chat.run && chat.run.status === "running") { S.run = chat.run.id; S.runAfter = 0; liveText = null; renderEvents(chat.run.events.filter((e) => !["text"].includes(e.kind) || true), true); setRunning(true); }
  log.scrollTop = log.scrollHeight;
}

function toolLine(name, summary, ok, result, images, agent) {
  const label = (agent ? "[" + agent + "] " : "") + (TOOL_NAMES[name] || (name.startsWith("roblox_") ? "Studio: " + name.slice(7) : name)) + (summary ? ": " + summary : "");
  const line = el("div", { class: "tool" + (ok === true ? " ok" : ok === false ? " fail" : "") });
  if (result) line.append(el("details", {}, el("summary", {}, label), el("div", {}, String(result).slice(0, 1500))));
  else line.append(label + (ok === null ? " …" : ""));
  for (const id of images || []) {
    const src = "/api/screen?" + P({ id });
    line.append(el("a", { href: src, target: "_blank", rel: "noopener" }, el("img", { class: "shot", src, alt: "Screenshot Studio" })));
  }
  return line;
}

let liveText = null;
function renderEvents(events, replay) {
  const log = $("ai-log"); const atBottom = log.scrollHeight - log.scrollTop - log.clientHeight < 80;
  for (const ev of events) {
    S.runAfter = Math.max(S.runAfter, ev.seq || 0);
    // Sudah tampil dari pesan tersimpan; langkah sub-agen yang masih berjalan belum tersimpan, jadi tetap ditampilkan.
    if (replay && (ev.kind === "text" || ev.kind === "compacted" || (ev.kind === "tool" && !ev.agent))) continue;
    switch (ev.kind) {
      case "status": break;
      case "text":
        if (!liveText) { liveText = el("div", { class: "msg assistant" }); log.append(liveText); }
        liveText.textContent += ev.text; break;
      case "tool":
        liveText = null;
        if (ev.phase === "start") log.append(Object.assign(toolLine(ev.name, ev.summary, null, "", null, ev.agent), { id: "tool-" + ev.id }));
        else { const old = document.getElementById("tool-" + ev.id); const n = Object.assign(toolLine(ev.name, ev.summary, ev.ok, ev.result, ev.images, ev.agent), { id: "tool-" + ev.id }); if (old) old.replaceWith(n); else log.append(n); }
        break;
      case "approval": liveText = null; log.append(approvalCard(ev)); break;
      case "approval_done": { const c = document.getElementById("ap-" + ev.id); if (c) { c.querySelectorAll("button").forEach((b) => b.remove()); c.append(el("div", { class: "muted" }, ev.decision === "deny" ? "Ditolak." : "Disetujui.")); } break; }
      case "tasks": showTasks(ev.tasks); break;
      case "notice": liveText = null; log.append(el("div", { class: "msg notice" }, ev.text)); break;
      case "error": liveText = null; log.append(el("div", { class: "msg error" }, ev.text)); break;
      case "undo": liveText = null; log.append(undoRow(ev.id, ev.summary, false)); break;
      case "queue": showQueue(ev.items); break;
      case "compacted": liveText = null; log.append(compactBlock(ev.count, ev.summary, ev.auto)); showMeter(ev.context); break;
      case "done":
        liveText = null;
        if (replay) break;
        if (ev.returned && ev.returned.length) {
          const back = ev.returned.map((q) => q.text).filter(Boolean).join("\n\n"); const box = $("ai-input");
          box.value = back + (box.value.trim() ? "\n\n" + box.value : "");
          for (const q of ev.returned) for (const a of q.attachments || []) if (!S.attached.some((x) => x.id === a.id)) S.attached.push(Object.assign({ project: S.project }, a));
          showAttached();
          toast(ev.returned.length + " pesan di antrean dikembalikan ke kotak ketik.");
        }
        showQueue(ev.queue || []);
        if (ev.next) {
          // Pesan berikutnya di antrean sudah dikirim: ikuti jawaban barunya.
          if (ev.sent) log.append(el("div", { class: "msg user" }, ev.sent));
          S.run = ev.next; S.runAfter = 0; setRunning(true); setTimeout(() => guard(pollRun)(), 0);
        } else { setRunning(false); S.run = null; S.refreshAfterRun = true; }
        break;
    }
  }
  if (atBottom || !replay) log.scrollTop = log.scrollHeight;
}

// "Batalkan jawaban ini": kembalikan hanya yang diubah jawaban itu (script dan instance baru), seperti v1.
function undoRow(id, summary, undone) {
  const row = el("div", { class: "undo-row" });
  if (undone) { row.append(el("span", { class: "muted small" }, "Jawaban ini sudah dibatalkan")); return row; }
  row.append(el("button", { class: "small", onclick: guard(async () => {
    const plan = await api("/api/ai/undo", { project: S.project, chat: S.chat, id, preview: true });
    if (plan.already) { row.textContent = ""; row.append(el("span", { class: "muted small" }, "Jawaban ini sudah dibatalkan")); return; }
    const kept = (plan.conflicts || []).length;
    if (!plan.steps) { toast(kept ? "Tidak ada yang dibatalkan: semua yang diubahnya sudah diedit lagi sesudahnya." : "Tidak ada yang perlu dibatalkan: perubahan itu sudah tidak ada.", true); return; }
    const note = kept ? "\n\nDibiarkan karena diedit lagi sesudahnya:\n" + plan.conflicts.slice(0, 8).join("\n") + (kept > 8 ? "\n…dan " + (kept - 8) + " lainnya" : "") : "";
    if (!confirm("Batalkan jawaban ini di Studio (" + (summary || plan.steps + " langkah") + ")? Ctrl+Z di Studio mengembalikannya." + note)) return;
    const r = await api("/api/ai/undo", { project: S.project, chat: S.chat, id });
    const c = r.counts || {}; const parts = [];
    if (c.update) parts.push(c.update + " script dipulihkan");
    if (c.create) parts.push(c.create + " script yang dihapus dikembalikan");
    if ((c.remove || 0) + (c.removeInstance || 0)) parts.push(((c.remove || 0) + (c.removeInstance || 0)) + " item baru dihapus");
    row.textContent = "";
    row.append(el("span", { class: "small" }, "Dibatalkan: " + (parts.join(", ") || "selesai") + ". Ctrl+Z di Studio mengembalikannya."));
    if ((r.conflicts || []).length) row.append(el("div", { class: "muted small" }, "Dibiarkan: " + r.conflicts.slice(0, 8).join("; ")));
  }) }, "Batalkan jawaban ini"));
  if (summary) row.append(el("span", { class: "muted small" }, summary));
  return row;
}

function approvalCard(ev) {
  const who = ev.agent ? "Sub-agen " + ev.agent : "AI";
  const what = ev.tool === "run_luau" ? who + " ingin menjalankan kode Luau di Studio:"
    : ev.tool === "ui_install" ? who + " ingin memasang GUI di Studio (bisa dibatalkan dengan Ctrl+Z):"
    : who + " ingin menjalankan " + (TOOL_NAMES[ev.tool] || ev.tool) + ":";
  const answer = (decision) => guard(async () => { await api("/api/ai/approve", { id: ev.id, decision }); });
  return el("div", { class: "approval", id: "ap-" + ev.id }, el("b", {}, what), el("pre", {}, ev.preview),
    el("div", { class: "row" }, el("button", { class: "primary", onclick: answer("once") }, "Izinkan sekali"),
      el("button", { onclick: answer("chat") }, "Izinkan di chat ini"), el("button", { class: "danger", onclick: answer("deny") }, "Tolak")));
}
function showTasks(tasks) {
  const box = $("ai-tasks"); box.textContent = "";
  if (!Array.isArray(tasks) || !tasks.length) { box.classList.add("hidden"); return; }
  box.append(el("b", {}, "Tugas AI"));
  for (const t of tasks) box.append(el("div", {}, (t.status === "done" ? "✓ " : t.status === "in_progress" ? "✱ " : "○ ") + (t.title || t.text || t.content || "")));
  box.classList.remove("hidden");
}
// Selama AI menjawab, Kirim menaruh pesan di antrean; pesan itu dikirim otomatis setelah jawaban selesai.
function setRunning(on) {
  $("ai-send").textContent = on ? "Antrekan" : "Kirim"; $("ai-stop").classList.toggle("hidden", !on);
  for (const id of ["ai-compact", "ai-branch"]) $(id).disabled = on;
}

let polling = false;
async function pollRun() {
  if (!S.run || polling) return;
  polling = true;
  try {
    const r = await api("/api/ai/events?" + qs({ run: S.run, after: S.runAfter })); renderEvents(r.events, false);
    // Event done memutuskan apa yang terjadi berikutnya (berhenti, atau ikuti pesan antrean yang baru dikirim).
  }
  catch (e) { setRunning(false); S.run = null; /* run lama sudah hilang */ } finally { polling = false; }
  if (S.refreshAfterRun && !S.run) { S.refreshAfterRun = false; await loadChats(); }
}

// ---------- Lampiran (gambar, PDF, berkas teks) ----------
S.attached = [];
const attachUrl = (id) => "/api/ai/attachment?" + P({ id });
function attachmentView(a) {
  if (a.kind === "image") return el("img", { src: attachUrl(a.id), alt: a.name, title: a.name + " (klik untuk membuka)", onclick: () => window.open(attachUrl(a.id), "_blank") });
  return el("a", { href: attachUrl(a.id), target: "_blank", rel: "noopener", title: a.sizeLabel || "" }, (a.kind === "pdf" ? "PDF: " : "Berkas: ") + a.name);
}
function userMsg(text, files) {
  const box = el("div", { class: "msg user" }, text || "");
  if (Array.isArray(files) && files.length) box.append(el("div", { class: "msg-files" }, files.map(attachmentView)));
  return box;
}
function showAttached() {
  const box = $("ai-attached"); box.textContent = "";
  S.attached = S.attached.filter((a) => a.project === S.project);
  for (const a of S.attached) {
    box.append(el("span", { class: "chip", title: a.sizeLabel || "" }, a.kind === "image" ? el("img", { src: attachUrl(a.id), alt: "" }) : null, a.name,
      el("button", { class: "small", title: "Lepas lampiran ini", onclick: () => { S.attached = S.attached.filter((x) => x !== a); showAttached(); } }, "×")));
  }
  box.classList.toggle("hidden", !S.attached.length);
}
// Diunggah per potongan 400 KB (base64), seperti v1; server menentukan jenisnya dari isi berkas.
// Kirim isi berkas ke aplikasi dalam potongan; hasilnya { upload, total, name } untuk langkah simpan.
async function uploadChunks(file, project) {
  if (file.size > 20 * 1024 * 1024) throw new Error("\"" + file.name + "\" terlalu besar (maks. 20 MB).");
  const b64 = await new Promise((ok, bad) => {
    const r = new FileReader(); r.onload = () => ok(String(r.result).split(",")[1] || ""); r.onerror = () => bad(new Error("Berkas tidak bisa dibaca: " + file.name)); r.readAsDataURL(file);
  });
  const upload = "up-" + Date.now().toString(36) + Math.random().toString(36).slice(2, 10);
  const size = 400000; const total = Math.max(1, Math.ceil(b64.length / size));
  for (let i = 0; i < total; i++) await api("/api/ai/attach/chunk", { project, upload, index: i, data: b64.slice(i * size, (i + 1) * size) });
  const ext = (file.type.split("/")[1] || "png").replace("jpeg", "jpg");
  return { upload, total, name: file.name || ("tempelan-" + Date.now().toString(36) + "." + ext) };
}
async function uploadFile(file) {
  if (S.attached.length >= 10) throw new Error("Paling banyak 10 lampiran per pesan.");
  const project = S.project;
  const up = await uploadChunks(file, project);
  const meta = await api("/api/ai/attach/commit", Object.assign({ project }, up));
  S.attached.push(Object.assign({ project }, meta)); showAttached();
}
async function attachFiles(files) {
  for (const f of Array.from(files || [])) { try { await uploadFile(f); } catch (e) { toast(e.message, true); } }
}
$("ai-attach").addEventListener("click", () => $("ai-file").click());
$("ai-file").addEventListener("change", guard(async () => { const files = Array.from($("ai-file").files || []); $("ai-file").value = ""; await attachFiles(files); }));
$("ai-input").addEventListener("paste", (e) => {
  const files = Array.from((e.clipboardData && e.clipboardData.files) || []);
  if (files.length) { e.preventDefault(); guard(attachFiles)(files); }
});
for (const target of [$("ai-log"), document.querySelector("#tab-ai .composer")]) {
  if (!target) continue;
  target.addEventListener("dragover", (e) => { if (e.dataTransfer && Array.from(e.dataTransfer.types || []).includes("Files")) { e.preventDefault(); document.querySelector("#tab-ai .composer").classList.add("drop"); } });
  target.addEventListener("dragleave", () => document.querySelector("#tab-ai .composer").classList.remove("drop"));
  target.addEventListener("drop", (e) => { document.querySelector("#tab-ai .composer").classList.remove("drop"); if (e.dataTransfer && e.dataTransfer.files.length) { e.preventDefault(); guard(attachFiles)(e.dataTransfer.files); } });
}

async function sendAi() {
  const text = $("ai-input").value.trim();
  showAttached();
  const files = S.attached.slice();
  if (!text && !files.length) return;
  if (!$("ai-model").value.trim()) { toast("Isi nama model dulu (atau muat daftar model di Kunci API).", true); return; }
  if (!S.chat) { const c = await api("/api/ai/chats", { project: S.project }); S.chat = c.id; }
  const r = await api("/api/ai/send", { project: S.project, chat: S.chat, text, provider: $("ai-provider").value, model: $("ai-model").value.trim(), mode: $("ai-mode").value, effort: $("ai-effort").value,
    attachments: files.map((a) => a.id) });
  $("ai-input").value = ""; S.attached = []; showAttached();
  if (r.queued) { toast("Pesan menunggu di antrean (urutan " + r.position + "). Dikirim setelah jawaban ini selesai."); return; }
  $("ai-log").append(userMsg(text, files));
  S.run = r.run; S.runAfter = 0; liveText = null; setRunning(true); await pollRun();
}
$("ai-send").addEventListener("click", guard(sendAi));
$("ai-input").addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); guard(sendAi)(); } });
$("ai-stop").addEventListener("click", guard(async () => { if (S.run) await api("/api/ai/stop", { run: S.run }); }));

// ---------- Konteks, ringkas, antrean, cabang, ekspor, statistik ----------
const kTok = (n) => n >= 1000000 ? (n / 1000000).toFixed(1).replace(/\.0$/, "") + "M" : n >= 1000 ? Math.round(n / 1000) + "k" : String(n || 0);
function showMeter(m) {
  const box = $("ai-meter");
  if (!m) { box.textContent = ""; box.className = "meter hidden"; return; }
  box.className = "meter " + (m.level || "ok");
  box.textContent = "Konteks " + m.percent + "% (" + (m.estimated ? "~" : "") + kTok(m.used) + " / " + kTok(m.window) + ")";
}
function compactBlock(count, summary, auto) {
  const text = String(summary || "").replace(/^Summary of \d+ earlier messages?\n\n/, "");
  return el("details", { class: "msg compact" }, el("summary", {}, (auto ? "Diringkas otomatis: " : "Ringkasan ") + (count || 0) + " pesan sebelumnya"), el("div", {}, text));
}
function showQueue(items) {
  const box = $("ai-queue"); box.textContent = "";
  if (!Array.isArray(items) || !items.length) { box.classList.add("hidden"); return; }
  box.append(el("b", { class: "small" }, "Menunggu dikirim (" + items.length + ")"));
  for (const q of items) box.append(el("div", { class: "queue-item" }, el("span", { title: q.text }, (q.text || "") + (q.attachments ? " (+" + q.attachments + " lampiran)" : "")),
    el("button", { class: "small", onclick: guard(async () => { const r = await api("/api/ai/queue/remove", { project: S.project, chat: S.chat, id: q.id }); showQueue(r.queue); }) }, "Hapus")));
  box.classList.remove("hidden");
}
$("ai-autocompact").addEventListener("change", guard(async () => { const r = await api("/api/ai/settings", { autoCompact: $("ai-autocompact").checked }); S.defaults.autoCompact = r.autoCompact; }));
$("ai-meter").addEventListener("click", guard(async () => {
  const model = $("ai-model").value.trim(); if (!model) return;
  const size = prompt("Ukuran konteks " + model + " dalam token (kosongkan atau 0 untuk perkiraan otomatis):", "");
  if (size === null) return;
  await api("/api/ai/context-window", { provider: $("ai-provider").value, model, size: Number(size.trim() || 0) });
  await loadChat();
}));
$("ai-compact").addEventListener("click", guard(async () => {
  if (!S.chat || S.run) return;
  const instructions = prompt("Ringkas pesan lama di chat ini. Ada yang perlu diingat khusus? (boleh kosong)", "");
  if (instructions === null) return;
  const r = await api("/api/ai/compact", { project: S.project, chat: S.chat, provider: $("ai-provider").value, model: $("ai-model").value.trim(), instructions });
  $("ai-log").append(el("div", { class: "msg notice" }, "Meringkas pesan lama…"));
  S.run = r.run; S.runAfter = 0; liveText = null; setRunning(true); await pollRun();
}));
async function branchAt(index) {
  const r = await api("/api/ai/chat/branch", { project: S.project, chat: S.chat, index });
  S.chat = r.chatId; $("chat-search").value = ""; await loadChats(); toast("Cabang dibuat: " + r.title);
}
$("ai-branch").addEventListener("click", guard(async () => { if (S.chat && !S.run) await branchAt(-1); }));
$("ai-export").addEventListener("click", guard(async () => {
  if (!S.chat) return;
  const name = prompt("Nama dokumen (kosongkan untuk nama otomatis)", ""); if (name === null) return;
  const r = await api("/api/ai/chat/export", { project: S.project, chat: S.chat, name });
  toast("Chat disimpan ke dokumen " + r.name + " (tab Dokumen).");
}));
$("ai-stats").addEventListener("click", guard(async () => {
  const box = $("ai-statsbox");
  if (!S.chat || !box.classList.contains("hidden")) { box.classList.add("hidden"); return; }
  const st = await api("/api/ai/chat/stats?" + P({ id: S.chat })); const u = st.usage || {};
  box.textContent = "";
  box.append(el("b", {}, "Statistik chat"),
    el("div", { class: "small" }, st.messages + " pesan (" + st.userMessages + " dari kamu), " + st.answers + " langkah jawaban, " + st.toolCalls + " panggilan tool"),
    el("div", { class: "small" }, "Token: " + kTok(u.input) + " masuk" + (u.cached ? " (" + kTok(u.cached) + " dari cache)" : "") + ", " + kTok(u.output) + " keluar"),
    el("div", { class: "small" }, st.compactions ? "Diringkas " + st.compactions + " kali, " + st.archived + " pesan lama tersimpan di arsip" : "Belum pernah diringkas"));
  if (st.context) box.append(el("div", { class: "small" }, "Konteks sekarang: " + st.context.percent + "% dari " + kTok(st.context.window) + (st.context.estimated ? " (perkiraan)" : "")));
  box.classList.remove("hidden");
}));

// ---------- Perubahan ----------
function diffLines(a, b) {
  const x = a.split("\n"), y = b.split("\n");
  let s = 0; while (s < x.length && s < y.length && x[s] === y[s]) s++;
  let e = 0; while (e < x.length - s && e < y.length - s && x[x.length - 1 - e] === y[y.length - 1 - e]) e++;
  const xm = x.slice(s, x.length - e), ym = y.slice(s, y.length - e), out = [];
  for (let i = Math.max(0, s - 3); i < s; i++) out.push([" ", x[i]]);
  if (xm.length * ym.length <= 4000000) {
    const n = xm.length, m = ym.length, L = Array.from({ length: n + 1 }, () => new Uint16Array(m + 1));
    for (let i = n - 1; i >= 0; i--) for (let j = m - 1; j >= 0; j--) L[i][j] = xm[i] === ym[j] ? L[i + 1][j + 1] + 1 : Math.max(L[i + 1][j], L[i][j + 1]);
    let i = 0, j = 0;
    while (i < n || j < m) {
      if (i < n && j < m && xm[i] === ym[j]) { out.push([" ", xm[i]]); i++; j++; }
      else if (j < m && (i >= n || L[i][j + 1] >= L[i + 1][j])) out.push(["+", ym[j++]]);
      else out.push(["-", xm[i++]]);
    }
  } else { xm.forEach((l) => out.push(["-", l])); ym.forEach((l) => out.push(["+", l])); }
  for (let i = y.length - e; i < Math.min(y.length, y.length - e + 3); i++) out.push([" ", y[i]]);
  return out;
}
function diffView(oldText, newText) {
  const pre = el("pre", { class: "diff" });
  for (const [t, line] of diffLines(oldText, newText)) pre.append(el("div", { class: t === "+" ? "add" : t === "-" ? "del" : "" }, t + " " + line));
  return pre;
}
const STATUS = { pending: "menunggu", applying: "sedang diterapkan", applied: "diterapkan", failed: "gagal", rejected: "ditolak", unknown: "tidak pasti" };
async function loadChanges() {
  const { proposals } = await api("/api/changes?" + P());
  const all = $("changes-all").checked;
  const rows = proposals.filter((p) => all || p.status === "pending" || p.status === "applying");
  const box = $("changes"); box.textContent = "";
  if (!rows.length) box.append(el("div", { class: "empty" }, "Tidak ada usulan yang menunggu."));
  for (const p of rows) {
    const target = p.kind === "update_script" ? pathText(p.path) : p.kind === "create_instance" ? pathText(p.parent) + "/" + p.name + " (" + p.className + ")" : "dokumen " + (p.docName || "");
    const card = el("div", { class: "card" },
      el("div", { class: "row" }, el("b", {}, p.reason || "Perubahan"), el("span", { class: "spacer" }), el("span", { class: "status-" + p.status }, STATUS[p.status] || p.status)),
      el("div", { class: "muted mono small" }, target + " · " + fmtTime(p.at)));
    if (p.source !== undefined) card.append(p.expectedSource !== undefined ? diffView(p.expectedSource || "", p.source || "") : diffView("", p.source || ""));
    if (p.error) card.append(el("div", { class: "status-failed" }, p.error));
    if (p.status === "pending") card.append(el("div", { class: "row" },
      el("button", { class: "primary", onclick: guard(async () => { await api("/api/changes/decide", { project: S.project, id: p.id, decision: "apply" }); toast("Diterapkan ke Studio…"); setTimeout(loadChanges, 800); }) }, "Terapkan"),
      el("button", { class: "danger", onclick: guard(async () => { await api("/api/changes/decide", { project: S.project, id: p.id, decision: "reject" }); loadChanges(); }) }, "Tolak")));
    box.append(card);
  }
  const { history } = await api("/api/history?" + P());
  const h = $("history"); h.textContent = "";
  for (const e of history.slice(0, 80)) h.append(el("div", { class: "muted" }, fmtTime(e.at) + " · " + (e.kind || "") + (e.status ? " (" + (STATUS[e.status] || e.status) + ")" : "") + " · " + (e.summary || "")));
  await loadSnapshots();
}
$("changes-all").addEventListener("change", guard(loadChanges));

// ---------- Snapshot (format sama dengan v1, jadi snapshot dari v1 juga tampil di sini) ----------
async function loadSnapshots() {
  const { snapshots } = await api("/api/snapshots?" + P());
  const box = $("snapshots"); box.textContent = "";
  if (!snapshots.length) box.append(el("div", { class: "empty" }, "Belum ada snapshot."));
  for (const snap of snapshots.slice(0, S.snapAll ? 70 : 6)) {
    box.append(el("div", { class: "card" },
      el("div", { class: "row" }, el("b", {}, snap.label), el("span", { class: "spacer" }),
        el("button", { class: "small", onclick: guard(() => restoreSnapshot(snap)) }, "Pulihkan"),
        el("button", { class: "small", onclick: guard(async () => { const t = prompt("Nama snapshot", snap.label); if (t) { await api("/api/snapshot/rename", { project: S.project, id: snap.id, label: t }); loadSnapshots(); } }) }, "Ganti nama"),
        el("button", { class: "small danger", onclick: guard(async () => { if (!confirm("Hapus snapshot " + snap.label + "?")) return; await api("/api/snapshot/delete", { project: S.project, id: snap.id }); loadSnapshots(); }) }, "Hapus")),
      el("div", { class: "muted small" }, fmtTime(snap.at) + " · " + snap.count + " script" + (snap.auto ? " · otomatis" : ""))));
  }
  if (snapshots.length > 6 && !S.snapAll) box.append(el("button", { class: "small", onclick: () => { S.snapAll = true; loadSnapshots(); } }, "Tampilkan semua " + snapshots.length));
}
async function restoreSnapshot(snap) {
  toast("Membandingkan dengan Studio…");
  const plan = await api("/api/snapshot/restore", { project: S.project, id: snap.id, preview: true });
  if (!plan.update && !plan.create) { toast("Semua script sudah sama dengan snapshot ini."); return; }
  const names = (plan.items || []).slice(0, 12).map((i) => (i.kind === "update" ? "↺ " : "+ ") + i.path).join("\n");
  const newer = plan.newerCount ? "\n\n" + plan.newerCount + " script yang dibuat sesudah snapshot ini dibiarkan." : "";
  if (!confirm("Pulihkan " + snap.label + "?\n\n" + plan.update + " script dikembalikan, " + plan.create + " script dibuat lagi:\n" + names + newer + "\n\nCtrl+Z di Studio mengembalikannya.")) return;
  const r = await api("/api/snapshot/restore", { project: S.project, id: snap.id });
  toast("Dipulihkan: " + r.update + " script dikembalikan, " + r.create + " dibuat lagi. Ctrl+Z di Studio mengembalikannya.");
  loadChanges();
}
$("snap-save").addEventListener("click", guard(async () => {
  toast("Menyimpan semua script dari Studio…");
  const r = await api("/api/snapshot/save", { project: S.project, label: $("snap-label").value.trim() });
  $("snap-label").value = "";
  toast("Snapshot disimpan: " + r.snapshot.count + " script.");
  loadSnapshots();
}));

// ---------- Dokumen ----------
async function loadDocs() {
  const { docs } = await api("/api/docs?" + P());
  const list = $("doc-list"); list.textContent = "";
  if (!S.doc || !docs.some((d) => d.name === S.doc)) S.doc = docs[0] && docs[0].name;
  for (const d of docs) list.append(el("div", { class: "item" + (d.name === S.doc ? " active" : ""), onclick: () => { S.doc = d.name; loadDocs(); } },
    el("div", {}, (d.pinned ? "📌 " : "") + d.name + (d.main ? " (utama)" : "")), el("div", { class: "meta" }, fmtTime(d.modified))));
  if (S.doc) {
    const r = await api("/api/doc?" + P({ name: S.doc }));
    $("doc-name").textContent = S.doc; $("doc-text").value = r.content;
    const d = docs.find((x) => x.name === S.doc);
    $("doc-pin").textContent = d && d.pinned ? "Lepas sematan" : "Sematkan";
    $("doc-delete").disabled = !!(d && d.main);
  }
}
$("doc-save").addEventListener("click", guard(async () => { await api("/api/doc/save", { project: S.project, name: S.doc, content: $("doc-text").value }); toast("Dokumen disimpan."); }));
$("doc-new").addEventListener("click", guard(async () => {
  let name = $("doc-new-name").value.trim(); if (!name) return; if (!name.endsWith(".md")) name += ".md";
  await api("/api/doc/save", { project: S.project, name, content: "# " + name.replace(/\.md$/, "") + "\n" }); S.doc = name; $("doc-new-name").value = ""; loadDocs();
}));
$("doc-delete").addEventListener("click", guard(async () => { if (!confirm("Hapus " + S.doc + "? Salinannya disimpan di folder backups.")) return; await api("/api/doc/delete", { project: S.project, name: S.doc }); S.doc = null; loadDocs(); }));
$("doc-pin").addEventListener("click", guard(async () => { await api("/api/doc/pin", { project: S.project, name: S.doc, pinned: $("doc-pin").textContent === "Sematkan" }); loadDocs(); }));

// ---------- Explorer ----------
const studio = (name, args) => api("/api/studio/command", { project: S.project, name, args: args || {} });
async function loadExplorer() {
  const tree = $("ex-tree"); tree.textContent = "";
  if (!S.status.connected) { tree.append(el("div", { class: "empty" }, "Buka place di Roblox Studio dengan plugin penghubung terpasang.")); return; }
  S.exLoaded = true;
  const r = await studio("explorer_children", { path: [] });
  for (const c of r.children) tree.append(treeNode(c));
}
function treeNode(c) {
  const wrap = el("div"); const kids = el("div", { class: "kids hidden" });
  let loaded = false;
  const node = el("div", { class: "node" }, el("span", { class: "tw" }, c.childCount ? "▸" : ""), c.name, el("span", { class: "cls" }, c.className));
  node.addEventListener("click", guard(async () => {
    document.querySelectorAll(".node.active").forEach((n) => n.classList.remove("active")); node.classList.add("active");
    S.exPath = c.path; $("ex-path").textContent = c.path.join("/");
    if (c.isScript) { const s = await studio("read_script", { path: c.path }); $("ex-view").textContent = s.source !== undefined ? s.source : JSON.stringify(s, null, 2); }
    else $("ex-view").textContent = c.className + " · " + c.childCount + " anak";
    if (!c.childCount) return;
    if (!loaded) { loaded = true; const r = await studio("explorer_children", { path: c.path }); for (const k of r.children) kids.append(treeNode(k)); if (r.truncated) kids.append(el("div", { class: "muted small" }, "(lebih dari 500, sisanya tidak ditampilkan)")); }
    kids.classList.toggle("hidden"); node.firstChild.textContent = kids.classList.contains("hidden") ? "▸" : "▾";
  }));
  wrap.append(node, kids); return wrap;
}
$("ex-refresh").addEventListener("click", guard(() => { S.exLoaded = false; return loadExplorer(); }));
$("ex-select").addEventListener("click", guard(async () => { if (S.exPath) await studio("select_path", { path: S.exPath }); }));
$("ex-open").addEventListener("click", guard(async () => { if (S.exPath) await studio("open_script", { path: S.exPath, line: 1 }); }));
$("ex-selection").addEventListener("click", guard(async () => { const r = await studio("get_selection"); $("ex-path").textContent = "Seleksi Studio"; $("ex-view").textContent = JSON.stringify(r, null, 2); }));
const exSearch = guard(async () => { const q = $("ex-search").value.trim(); if (!q) return; const r = await studio("search_scripts", { query: q }); $("ex-path").textContent = "Hasil cari: " + q; $("ex-view").textContent = JSON.stringify(r, null, 2); });
$("ex-search-go").addEventListener("click", exSearch);
$("ex-search").addEventListener("keydown", (e) => { if (e.key === "Enter") exSearch(); });

// ---------- Output ----------
async function loadLogs() {
  const { entries } = await api("/api/logs?" + P({ after: S.logsAfter }));
  const box = $("logs");
  for (const e of entries) {
    S.logsAfter = Math.max(S.logsAfter, e.seq || 0);
    const type = String(e.type || e.messageType || "").toLowerCase();
    const cls = type.includes("error") ? "log-error" : type.includes("warn") ? "log-warn" : type.includes("info") ? "log-info" : "";
    const line = el("span", { class: cls }, (e.source ? "[" + e.source + "] " : "") + (e.message || e.text || ""));
    if (e.location) {
      // Script dan baris yang disebut galat: buka di Studio, atau minta AI memperbaikinya.
      line.append(" ", el("a", { class: "log-link", href: "#", title: "Buka " + pathText(e.location.script) + " baris " + e.location.line + " di Studio",
        onclick: guard(async (ev) => { ev.preventDefault(); await studio("open_script", { path: e.location.script, line: e.location.line }); }) }, "buka " + e.location.script[e.location.script.length - 1] + ":" + e.location.line));
      if (cls === "log-error") line.append(" ", el("a", { class: "log-link", href: "#", onclick: guard(async (ev) => { ev.preventDefault(); await fixWithAi([e]); }) }, "perbaiki dengan AI"));
    }
    box.append(line, "\n");
  }
  while (box.childNodes.length > 3000) box.firstChild.remove();
  if ($("logs-follow").checked) box.scrollTop = box.scrollHeight;
}
$("logs-clear").addEventListener("click", guard(async () => { await api("/api/logs/clear", { project: S.project }); $("logs").textContent = ""; }));
// Chat baru berisi galat (dan script serta barisnya), dikirim ke AI untuk dicari akar masalahnya dan diperbaiki.
async function fixWithAi(errors, intro) {
  const lines = errors.map((e) => "- " + (e.message || "") + (e.location ? " (script " + pathText(e.location.script) + ", baris " + e.location.line + ")" : (e.script ? " (script " + pathText(e.script) + ", baris " + e.line + ")" : "")) + (e.count > 1 ? " ×" + e.count : ""));
  showTab("ai");
  const c = await api("/api/ai/chats", { project: S.project }); S.chat = c.id; await loadChats();
  $("ai-input").value = (intro || "Perbaiki galat dari Output Studio ini:") + "\n" + lines.join("\n") + "\nBaca script yang disebut di barisnya, cari akar masalahnya, lalu perbaiki dengan edit_script. Setelah itu uji dengan playtest kalau tersedia.";
  await sendAi();
}
const AUDIT_INTRO = "Periksa temuan audit ini (pola yang perlu dicek, bukan vonis). Baca tiap script di barisnya; perbaiki yang memang masalah dari akarnya, dan sebutkan yang bukan masalah:";
// Audit: temuan ditulis di Output dengan tautan buka dan perbaiki, plus satu tautan untuk memperbaiki semuanya.
$("logs-audit").addEventListener("click", guard(async () => {
  toast("Audit berjalan di Studio…");
  const r = await api("/api/audit", { project: S.project });
  const box = $("logs");
  const label = { high: "TINGGI", medium: "SEDANG", low: "RENDAH" };
  box.append(el("span", { class: "log-info" }, "[audit] " + r.scanned + " script: " + r.counts.high + " tinggi, " + r.counts.medium + " sedang, " + r.counts.low + " rendah"), "\n");
  const items = (r.findings || []).map((f) => ({ message: "[" + f.rule + "] " + f.message, location: { script: f.path, line: f.line }, severity: f.severity }));
  for (const f of items) {
    const line = el("span", { class: f.severity === "high" ? "log-error" : f.severity === "medium" ? "log-warn" : "" }, "[audit " + label[f.severity] + "] " + pathText(f.location.script) + ":" + f.location.line + " " + f.message);
    line.append(" ", el("a", { class: "log-link", href: "#", onclick: guard(async (ev) => { ev.preventDefault(); await studio("open_script", { path: f.location.script, line: f.location.line }); }) }, "buka"),
      " ", el("a", { class: "log-link", href: "#", onclick: guard(async (ev) => { ev.preventDefault(); await fixWithAi([f], AUDIT_INTRO); }) }, "perbaiki dengan AI"));
    box.append(line, "\n");
  }
  if (items.length) box.append(el("a", { class: "log-link", href: "#", onclick: guard(async (ev) => { ev.preventDefault(); await fixWithAi(items, AUDIT_INTRO); }) }, "perbaiki semua temuan audit dengan AI"), "\n");
  box.scrollTop = box.scrollHeight;
}));
// Tes skenario tersimpan: daftar dengan tautan jalankan dan hapus; hasil tiap langkah ditulis di Output.
const SCENARIO_INTRO = "Tes skenario ini gagal. Cari penyebabnya di script yang terlibat (bukan di tesnya, kecuali tesnya yang keliru), perbaiki, lalu jalankan skenario ini lagi dengan run_scenario:";
async function runScenario(name) {
  toast("Skenario \"" + name + "\" berjalan di Studio…");
  const r = await api("/api/scenarios/run", { project: S.project, name });
  const box = $("logs");
  const bad = (r.steps || []).some((s) => s.status === "fail" || s.status === "error");
  box.append(el("span", { class: bad ? "log-error" : "log-info" }, "[skenario] " + r.result), "\n");
  const mark = { pass: "lulus", fail: "GAGAL", error: "GALAT", skipped: "dilewati" };
  for (const s of r.steps || []) {
    box.append(el("span", { class: s.status === "pass" ? "" : s.status === "skipped" ? "muted" : "log-error" }, "  " + s.step + ". " + (s.label || s.do) + ": " + (mark[s.status] || s.status) + " (" + s.detail + ")"), "\n");
  }
  for (const src of r.images || []) box.append(el("img", { class: "log-image", src }), "\n");
  const problems = (r.output && r.output.problems) || [];
  if (bad) {
    const items = (r.steps || []).filter((s) => s.status === "fail" || s.status === "error").map((s) => ({ message: "skenario \"" + name + "\" langkah " + s.step + " (" + (s.label || s.do) + "): " + s.detail }))
      .concat(problems.filter((p) => p.kind === "error"));
    box.append(el("a", { class: "log-link", href: "#", onclick: guard(async (ev) => { ev.preventDefault(); await fixWithAi(items, SCENARIO_INTRO + " " + name); }) }, "perbaiki dengan AI"), "\n");
  }
  box.scrollTop = box.scrollHeight;
}
$("logs-scenarios").addEventListener("click", guard(async () => {
  const r = await api("/api/scenarios?" + P());
  const box = $("logs");
  if (!(r.scenarios || []).length) { box.append(el("span", { class: "log-info" }, "[skenario] Belum ada skenario tersimpan. Minta AI: \"buat tes skenario bernama … yang …\"."), "\n"); box.scrollTop = box.scrollHeight; return; }
  box.append(el("span", { class: "log-info" }, "[skenario] " + r.scenarios.length + " tersimpan:"), "\n");
  for (const s of r.scenarios) {
    const last = s.lastRun ? (s.lastRun.failed ? " · terakhir GAGAL" : " · terakhir lulus") : "";
    const line = el("span", {}, "  " + s.name + (s.description ? " (" + s.description + ")" : "") + " · " + s.steps + " langkah" + last);
    line.append(" ", el("a", { class: "log-link", href: "#", onclick: guard(async (ev) => { ev.preventDefault(); await runScenario(s.name); }) }, "jalankan"),
      " ", el("a", { class: "log-link", href: "#", onclick: guard(async (ev) => { ev.preventDefault(); if (!confirm("Hapus skenario \"" + s.name + "\"?")) return; await api("/api/scenarios/delete", { project: S.project, name: s.name }); line.remove(); }) }, "hapus"));
    box.append(line, "\n");
  }
  box.scrollTop = box.scrollHeight;
}));
$("logs-fix").addEventListener("click", guard(async () => {
  const r = await api("/api/logs/problems?" + P());
  const errors = (r.problems || []).filter((p) => p.kind === "error");
  if (!errors.length) { toast("Tidak ada galat di Output."); return; }
  await fixWithAi(errors);
}));

// ---------- Skill ----------
async function loadSkills() {
  const { skills } = await api("/api/skills?" + P());
  const list = $("skill-list"); list.textContent = "";
  for (const s of skills) {
    const toggle = el("input", { type: "checkbox" }); toggle.checked = !!s.enabled;
    toggle.addEventListener("click", (e) => e.stopPropagation());
    toggle.addEventListener("change", guard(async () => { await api("/api/skill/toggle", { project: S.project, id: s.id, enabled: toggle.checked }); }));
    const item = el("div", { class: "item", onclick: guard(async () => { const r = await api("/api/skill?" + P({ id: s.id })); $("skill-view").textContent = r.content; $("skill-form").classList.add("hidden"); }) },
      el("div", { class: "row" }, toggle, el("b", {}, s.name || s.id), el("span", { class: "spacer" }), el("span", { class: "meta" }, s.bundled ? "bawaan" : s.local ? (s.source === "ai" ? "buatan AI" : "lokal") : "GitHub")),
      el("div", { class: "meta" }, s.description || ""));
    const github = !s.bundled && !s.local;
    if (github) item.append(el("div", { class: "meta" }, s.source + " @ " + String(s.commit || "").slice(0, 10)));
    if (!s.bundled) item.append(el("div", { class: "row" },
      github ? el("button", { class: "small", onclick: guard(async (e) => { e.stopPropagation(); openSkillGithub(s.source); await previewSkill(s.source, s.id); }) }, "Cek pembaruan") : null,
      s.local ? el("button", { class: "small", onclick: guard(async (e) => { e.stopPropagation(); const src = await api("/api/skill/source?" + P({ id: s.id })); S.skillEditing = s.id; $("sk-name").value = src.name || s.name || ""; $("sk-desc").value = src.description || ""; $("sk-body").value = src.instructions || ""; $("skill-form").classList.remove("hidden"); }) }, "Ubah") : null,
      el("button", { class: "small danger", onclick: guard(async (e) => { e.stopPropagation(); if (!confirm("Hapus skill " + (s.name || s.id) + "?")) return; await api("/api/skill/remove", { project: S.project, id: s.id }); loadSkills(); }) }, "Hapus")));
    list.append(item);
  }
}
$("skill-new").addEventListener("click", () => { $("skill-github-form").classList.add("hidden"); S.skillEditing = null; $("sk-name").value = ""; $("sk-desc").value = ""; $("sk-body").value = ""; $("skill-form").classList.remove("hidden"); });
$("sk-cancel").addEventListener("click", () => $("skill-form").classList.add("hidden"));
$("sk-save").addEventListener("click", guard(async () => {
  const body = { project: S.project, name: $("sk-name").value, description: $("sk-desc").value, instructions: $("sk-body").value };
  if (S.skillEditing) body.id = S.skillEditing;
  await api("/api/skill/save", body); $("skill-form").classList.add("hidden"); toast("Skill disimpan."); loadSkills();
}));
function openSkillGithub(url) {
  $("skill-form").classList.add("hidden"); $("skill-github-form").classList.remove("hidden");
  if (url !== undefined) $("sk-url").value = url;
  S.skillPreview = null; $("sk-install").disabled = true; $("sk-install").textContent = "Pasang";
  $("sk-preview-box").textContent = "Pratinjau muncul di sini.";
}
async function previewSkill(source, existingId) {
  $("sk-preview-box").textContent = "Mengambil pratinjau dari GitHub…";
  try {
    const r = await api("/api/skill/preview", { project: S.project, source, existingId: existingId || null });
    S.skillPreview = r.id;
    $("sk-preview-box").textContent = r.name + "\nCommit " + r.commit + "\n" + r.source + "\n\n" + r.content;
    $("sk-install").disabled = false; $("sk-install").textContent = existingId ? "Pasang pembaruan" : "Pasang";
  } catch (e) { $("sk-preview-box").textContent = ""; throw e; }
}
$("skill-github").addEventListener("click", () => openSkillGithub());
$("sk-github-cancel").addEventListener("click", () => $("skill-github-form").classList.add("hidden"));
$("sk-preview").addEventListener("click", guard(async () => { await previewSkill($("sk-url").value.trim()); }));
$("sk-install").addEventListener("click", guard(async () => {
  if (!S.skillPreview) throw new Error("Pratinjau skill GitHub dulu.");
  await api("/api/skill/install", { project: S.project, previewId: S.skillPreview });
  S.skillPreview = null; $("sk-install").disabled = true; $("skill-github-form").classList.add("hidden");
  toast("Skill dipasang (mati). Nyalakan di daftar setelah dibaca."); loadSkills();
}));
$("skill-all-on").addEventListener("click", guard(async () => { await api("/api/skill/toggle", { project: S.project, all: true, enabled: true }); loadSkills(); }));
$("skill-all-off").addEventListener("click", guard(async () => { await api("/api/skill/toggle", { project: S.project, all: true, enabled: false }); loadSkills(); }));

// ---------- Sub-agen (berlaku untuk semua place, sama dengan v1) ----------
let agentTemplate = "";
async function loadAgents() {
  const { agents, template } = await api("/api/agents");
  agentTemplate = template;
  const list = $("agent-list"); list.textContent = "";
  for (const a of agents) {
    const toggle = el("input", { type: "checkbox" }); toggle.checked = !!a.enabled; toggle.disabled = !!a.broken;
    toggle.addEventListener("click", (e) => e.stopPropagation());
    toggle.addEventListener("change", guard(async () => { await api("/api/agent/toggle", { id: a.id, enabled: toggle.checked }); }));
    const access = a.access === "write" ? "boleh mengubah place" : "hanya membaca";
    const item = el("div", { class: "item", onclick: guard(async () => { const r = await api("/api/agent?" + qs({ id: a.id })); openAgent(r.editable ? a.id : null, r.content, !r.editable); }) },
      el("div", { class: "row" }, toggle, el("b", {}, a.name), el("span", { class: "spacer" }), el("span", { class: "meta" }, (a.source === "built-in" ? "bawaan" : "buatan sendiri") + " · " + access)),
      el("div", { class: "meta" }, a.description));
    if (a.source !== "built-in") item.append(el("div", { class: "row" },
      el("button", { class: "small danger", onclick: guard(async (e) => { e.stopPropagation(); if (!confirm("Hapus sub-agen " + a.name + "?")) return; await api("/api/agent/remove", { id: a.id }); $("agent-form").classList.add("hidden"); loadAgents(); }) }, "Hapus")));
    list.append(item);
  }
}
// Sub-agen bawaan tidak bisa diubah: teksnya dibuka sebagai bahan sub-agen baru.
function openAgent(id, content, builtIn) {
  S.agentEditing = builtIn ? null : id; $("agent-body").value = content;
  $("agent-save").textContent = S.agentEditing ? "Simpan" : "Buat sub-agen";
  $("agent-note").textContent = builtIn ? "Sub-agen bawaan tidak bisa diubah. Ubah teksnya (terutama name:) lalu simpan untuk membuat sub-agen baru." : "";
  $("agent-form").classList.remove("hidden");
}
$("agent-new").addEventListener("click", () => openAgent(null, agentTemplate, false));
$("agent-cancel").addEventListener("click", () => $("agent-form").classList.add("hidden"));
$("agent-save").addEventListener("click", guard(async () => {
  const body = { content: $("agent-body").value }; if (S.agentEditing) body.id = S.agentEditing;
  const saved = await api("/api/agent/save", body); S.agentEditing = saved.id; $("agent-form").classList.add("hidden"); toast("Sub-agen " + saved.name + " disimpan."); loadAgents();
}));

// ---------- Hook per place (file hooks.json sama dengan v1) ----------
const HOOK_EVENTS = { before_tool: "Sebelum tool", after_change: "Setelah perubahan", answer_done: "Jawaban selesai" };
async function loadHooks() {
  const r = await api("/api/hooks?" + P());
  S.hooks = r.hooks; S.hooksMax = r.max;
  $("hook-cwd").textContent = "Folder kerja perintah PC: " + r.cwd;
  $("hook-new").disabled = r.hooks.length >= r.max;
  const list = $("hook-list"); list.textContent = "";
  if (!r.hooks.length) list.append(el("p", { class: "muted" }, "Belum ada hook untuk place ini."));
  r.hooks.forEach((h, i) => {
    const toggle = el("input", { type: "checkbox" }); toggle.checked = h.enabled;
    toggle.addEventListener("change", guard(async () => { await saveHooks(S.hooks.map((x) => x.id === h.id ? Object.assign({}, x, { enabled: toggle.checked }) : x)); }));
    const last = r.last[h.id];
    const lastText = last ? (last.ok ? "terakhir berhasil" : "terakhir gagal") + " · " + fmtTime(last.at) + (last.text ? " · " + last.text.split("\n")[0].slice(0, 80) : "") : "";
    const what = h.action === "luau" ? "Luau di Studio" : "PC: " + h.command;
    const which = h.event === "answer_done" ? "" : " · tool: " + (h.tools || "yang mengubah place");
    list.append(el("div", { class: "item" },
      el("div", { class: "row" }, toggle, el("b", {}, h.name), el("span", { class: "spacer" }), el("span", { class: "meta" }, HOOK_EVENTS[h.event] + which)),
      el("div", { class: "meta" }, what),
      last ? el("div", { class: "meta" + (last.ok ? "" : " bad") }, lastText) : null,
      el("div", { class: "row" },
        el("button", { class: "small", onclick: () => openHook(h) }, "Ubah"),
        i > 0 ? el("button", { class: "small", onclick: guard(async () => { const rows = S.hooks.slice(); rows.splice(i - 1, 0, rows.splice(i, 1)[0]); await saveHooks(rows); }) }, "Naikkan") : null,
        el("button", { class: "small danger", onclick: guard(async () => { if (!confirm("Hapus hook " + h.name + "?")) return; await saveHooks(S.hooks.filter((x) => x.id !== h.id)); }) }, "Hapus"))));
  });
}
async function saveHooks(rows) { await api("/api/hooks/save", { project: S.project, hooks: rows }); await loadHooks(); }
function hookAction() {
  const luau = $("hk-action").value === "luau";
  $("hk-code").classList.toggle("hidden", !luau); $("hk-command").classList.toggle("hidden", luau);
  $("hk-tools-row").classList.toggle("hidden", $("hk-event").value === "answer_done");
}
function openHook(h) {
  S.hookEditing = h ? h.id : null;
  h = h || { name: "", event: "after_change", action: "command", tools: "", code: "", command: "", timeout: 30, enabled: true };
  $("hk-name").value = h.name; $("hk-event").value = h.event; $("hk-action").value = h.action; $("hk-tools").value = h.tools || "";
  $("hk-code").value = h.code || ""; $("hk-command").value = h.command || ""; $("hk-timeout").value = h.timeout || 30; $("hk-enabled").checked = h.enabled !== false;
  $("hk-result").classList.add("hidden"); hookAction(); $("hook-form").classList.remove("hidden"); $("hk-name").focus();
}
function hookFromForm() {
  const h = { name: $("hk-name").value, event: $("hk-event").value, action: $("hk-action").value, tools: $("hk-tools").value, timeout: Number($("hk-timeout").value) || 30, enabled: $("hk-enabled").checked };
  if (h.action === "luau") h.code = $("hk-code").value; else h.command = $("hk-command").value;
  if (S.hookEditing) h.id = S.hookEditing;
  return h;
}
$("hook-new").addEventListener("click", () => openHook(null));
$("hk-event").addEventListener("change", hookAction);
$("hk-action").addEventListener("change", hookAction);
$("hk-cancel").addEventListener("click", () => $("hook-form").classList.add("hidden"));
$("hk-save").addEventListener("click", guard(async () => {
  const h = hookFromForm();
  const rows = S.hookEditing ? S.hooks.map((x) => x.id === S.hookEditing ? h : x) : S.hooks.concat([h]);
  await saveHooks(rows); $("hook-form").classList.add("hidden"); toast("Hook " + (h.name || "baru") + " disimpan.");
}));
$("hk-test").addEventListener("click", guard(async () => {
  const out = $("hk-result"); out.classList.remove("hidden"); out.textContent = "Menjalankan…";
  const r = await api("/api/hooks/test", { project: S.project, hook: hookFromForm() });
  out.textContent = (r.ok ? "Berhasil" : "Gagal") + " dalam " + r.ms + " md (contoh tool: " + r.tool + ")" + (r.blocks ? "\nAkan memblokir: " + r.reason : "") + (r.output ? "\n\n" + r.output : "\n\n(tanpa keluaran)");
}));

// ---------- Plugin (pustaka hosted di Studio dan perintah Luau kustom) ----------
const say = (id, text) => { const out = $(id); out.classList.remove("hidden"); out.textContent = text; };
const hosted = (body) => api("/api/plugins/hosted", Object.assign({ project: S.project }, body));
async function loadHosted() {
  const list = $("hp-list"); list.textContent = "";
  let r;
  try { r = await hosted({ operation: "list" }); }
  catch (e) { list.append(el("p", { class: "muted" }, "Pustaka dibaca dari Studio: " + e.message)); return; }
  if (r.storageError) list.append(el("p", { class: "muted" }, r.storageError));
  if (!r.plugins || !r.plugins.length) list.append(el("p", { class: "muted" }, "Belum ada plugin. Minta AI membuat plugin, atau impor paket JSON."));
  for (const p of r.plugins || []) {
    const act = (label, body, extra) => el("button", Object.assign({ class: "small", onclick: guard(async () => {
      if (body.operation === "remove" && !confirm("Hapus plugin " + p.name + " beserta pengaturannya? Ekspor dulu kalau perlu cadangan.")) return;
      const res = await hosted(Object.assign({ id: p.id }, body));
      if (body.operation === "export") { $("hp-json").value = JSON.stringify(res, null, 2); S.hpEdit = { id: p.id, version: p.version }; say("hp-result", "JSON " + p.name + " ada di kotak di bawah. Ubah, naikkan version, lalu Pasang paket untuk memperbarui, atau simpan sebagai .json untuk dibagikan. Pengaturan pribadi tidak ikut."); }
      else say("hp-result", JSON.stringify(res, null, 2));
      loadHosted();
    }) }, extra || {}), label);
    const state = p.running ? "Berjalan" : p.enabled ? "Siap (offline)" : "Nonaktif";
    const buttons = el("div", { class: "row" });
    if (p.enabled) buttons.append(act("Buka", { operation: "open" }));
    if (p.running) buttons.append(act("Hentikan", { operation: "stop" }));
    buttons.append(act(p.enabled ? "Nonaktifkan" : "Aktifkan", { operation: "toggle", enabled: !p.enabled }), act("Ekspor / ubah", { operation: "export" }));
    if (p.canRollback) buttons.append(act("Pulihkan versi sebelumnya", { operation: "rollback" }));
    buttons.append(act("Hapus", { operation: "remove" }, { class: "small danger" }));
    const item = el("div", { class: "item" }, el("div", { class: "row" }, el("b", {}, p.name + "  v" + p.version), el("span", { class: "spacer" }), el("span", { class: "meta" }, state)),
      el("div", { class: "meta" }, p.description || ""), buttons);
    if (p.logs && p.logs.length) item.append(el("pre", { class: "code small" }, p.logs.join("\n")));
    list.append(item);
  }
}
$("hp-refresh").addEventListener("click", guard(async () => { await hosted({ operation: "refresh" }); say("hp-result", "Pustaka dimuat ulang. Ekspor paket yang ada sebelum mengubahnya."); loadHosted(); }));
$("hp-example").addEventListener("click", guard(async () => { $("hp-json").value = JSON.stringify(await api("/api/plugins/hosted/example"), null, 2); S.hpEdit = null; say("hp-result", "Contoh dimuat. Pasang paket, lalu Buka."); }));
$("hp-clear").addEventListener("click", () => { $("hp-json").value = ""; S.hpEdit = null; });
$("hp-install").addEventListener("click", guard(async () => {
  let pkg; try { pkg = JSON.parse($("hp-json").value); } catch { throw new Error("JSON paket tidak valid."); }
  const body = { operation: "install", package: pkg };
  if (S.hpEdit && S.hpEdit.id === pkg.id) body.expectedVersion = S.hpEdit.version;
  const r = await hosted(body);
  S.hpEdit = { id: pkg.id, version: r.version };
  say("hp-result", "Terpasang v" + r.version + " (dikompilasi, belum dijalankan). Buka dari daftar untuk menjalankan.");
  loadHosted();
}));
$("hp-file").addEventListener("click", () => $("hp-file-input").click());
$("hp-file-input").addEventListener("change", guard(async () => {
  const file = $("hp-file-input").files[0]; $("hp-file-input").value = "";
  if (!file) return;
  if (file.size > 1_000_000) throw new Error("File terlalu besar (maksimal 1 MB).");
  $("hp-json").value = await file.text(); S.hpEdit = null; say("hp-result", "File dimuat. Periksa kodenya, lalu Pasang paket.");
}));
$("hp-download").addEventListener("click", guard(async () => {
  let pkg; try { pkg = JSON.parse($("hp-json").value); } catch { throw new Error("JSON paket tidak valid."); }
  const url = URL.createObjectURL(new Blob([JSON.stringify(pkg, null, 2)], { type: "application/json" }));
  const a = el("a", { href: url, download: (pkg.id || "plugin") + ".json" }); document.body.append(a); a.click(); a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 5000);
}));

async function loadCustom() {
  const { plugins } = await api("/api/plugins/custom?" + P());
  const list = $("cp-list"); list.textContent = "";
  if (!plugins.length) list.append(el("p", { class: "muted" }, "Belum ada perintah kustom untuk place ini."));
  for (const p of plugins) {
    const toggle = el("input", { type: "checkbox" }); toggle.checked = !!p.enabled;
    toggle.addEventListener("change", guard(async () => { await api("/api/plugins/custom/toggle", { project: S.project, id: p.id, enabled: toggle.checked }); loadCustom(); }));
    const run = (path, label) => el("button", { class: "small", onclick: guard(async () => {
      say("cp-result", label + "…");
      try { say("cp-result", JSON.stringify(await api(path, { project: S.project, id: p.id }), null, 2)); }
      catch (e) { say("cp-result", "Gagal: " + e.message); throw e; }
      finally { loadCustom(); }
    }) }, label === "Menjalankan" ? "Jalankan" : "Cek");
    const last = p.lastRun ? "Terakhir: " + (p.lastRun.status === "completed" ? "berhasil" : p.lastRun.status === "unknown" ? "tidak diketahui (waktu habis)" : "gagal") + (p.lastRun.version !== p.version ? " (versi lama)" : "") : "";
    const item = el("div", { class: "item" },
      el("div", { class: "row" }, toggle, el("b", {}, p.name), el("span", { class: "spacer" }), el("span", { class: "meta" }, "v" + p.version)),
      el("div", { class: "meta" }, [p.description, last].filter(Boolean).join(" · ")),
      el("div", { class: "row" }, p.enabled ? run("/api/plugins/custom/run", "Menjalankan") : null, run("/api/plugins/custom/check", "Mengecek"),
        el("button", { class: "small", onclick: () => { S.cpEdit = { id: p.id, version: p.version }; $("cp-name").value = p.name; $("cp-desc").value = p.description || ""; $("cp-code").value = p.code; $("cp-form").classList.remove("hidden"); } }, "Ubah"),
        el("button", { class: "small danger", onclick: guard(async () => { if (!confirm("Hapus perintah " + p.name + "?")) return; await api("/api/plugins/custom/remove", { project: S.project, id: p.id }); loadCustom(); }) }, "Hapus")));
    list.append(item);
  }
}
$("cp-new").addEventListener("click", () => { S.cpEdit = null; $("cp-name").value = ""; $("cp-desc").value = ""; $("cp-code").value = ""; $("cp-form").classList.remove("hidden"); });
$("cp-cancel").addEventListener("click", () => $("cp-form").classList.add("hidden"));
$("cp-save").addEventListener("click", guard(async () => {
  const body = { project: S.project, name: $("cp-name").value, description: $("cp-desc").value, code: $("cp-code").value };
  if (S.cpEdit) { body.id = S.cpEdit.id; body.expectedVersion = S.cpEdit.version; }
  await api("/api/plugins/custom/save", body); $("cp-form").classList.add("hidden"); toast("Perintah disimpan."); loadCustom();
}));

// ---------- Pengaturan ----------
async function loadSettings() {
  const s = await api("/api/settings");
  $("set-plugin").textContent = s.pluginsDir ? (s.pluginInstalled ? "Terpasang di " : "Belum terpasang. Folder plugin: ") + s.pluginsDir : "Folder plugin Roblox Studio tidak ditemukan di PC ini.";
  $("set-reload").textContent = s.studioReloadsPlugins === true
    ? "Pembaruan tanpa menutup Studio: aktif. Setiap kali pronesia2.exe yang lebih baru dibuka, plugin baru ditulis dan Studio memuatnya sendiri."
    : s.studioReloadsPlugins === false
      ? "Pembaruan tanpa menutup Studio: belum aktif. Di Studio buka File > Studio Settings, tab Studio, lalu nyalakan \"Reload plugin on file changes\". Setelah itu plugin baru langsung dipakai tanpa membuka ulang place."
      : "Supaya plugin baru langsung dipakai tanpa menutup Studio, nyalakan \"Reload plugin on file changes\" di File > Studio Settings, tab Studio.";
  for (const n of ["claude", "codex", "gemini", "opencode", "devin"]) $("cli-" + n).value = (s.cliPaths && s.cliPaths[n]) || "";
  $("anim-plugin").textContent = !s.pluginsDir ? "" : s.animatorInstalled ? "Terpasang di " + s.pluginsDir : "Belum terpasang.";
  const lsp = s.luauLsp || {};
  $("lsp-status").textContent = lsp.installed ? "Terpasang (luau-lsp " + lsp.version + ")" + (lsp.definitionsAgeDays != null ? ", definisi Roblox " + lsp.definitionsAgeDays + " hari" : "") + "." : "Belum terpasang.";
  $("lsp-enabled").checked = !!lsp.installed && lsp.enabled !== false; $("lsp-enabled").disabled = !lsp.installed; $("lsp-remove").disabled = !lsp.installed;
  $("anim-remove").disabled = !s.animatorInstalled;
  $("set-about").textContent = `Versi: ${s.version}\nPort: ${s.port}\nFolder data: ${s.dataRoot}\nAplikasi: ${s.exe}`;
}
// ---------- Aturan AI: aturan global (semua place) dan folder Rojo place ini (sama dengan v1) ----------
function renderRules(r) {
  $("rules-global").value = r.global || "";
  $("rules-rojo").value = r.rojoFolder || "";
  const lines = [`Aturan global: ${(r.global || "").length} dari ${r.limit || 20000} karakter, disimpan di ${r.file || "global-rules.md"}`];
  if (!r.agents) lines.push("Belum ada folder Rojo: isi kalau place ini dibangun dari proyek Rojo, supaya AGENTS.md-nya ikut dibaca.");
  else if (r.agents.found) lines.push(`${r.agents.file} ditemukan di folder Rojo (${r.agents.size} karakter): diberikan ke AI bersama aturan.`);
  else lines.push("Belum ada AGENTS.md (atau CLAUDE.md) di folder Rojo.");
  $("rules-status").textContent = lines.join("\n");
}
async function loadRules() {
  const ready = !!S.project;
  for (const id of ["rules-global", "rules-rojo", "rules-save", "rules-reload"]) $(id).disabled = !ready;
  if (!ready) { $("rules-status").textContent = "Pilih place dulu."; return; }
  renderRules(await api("/api/rules?" + P()));
}
$("rules-save").addEventListener("click", guard(async () => {
  renderRules(await api("/api/rules", { project: S.project, global: $("rules-global").value, rojoFolder: $("rules-rojo").value }));
  toast("Aturan disimpan. AI memakainya mulai pesan berikutnya; terminal yang terbuka mendapatkannya di berkas konteksnya.");
}));
$("rules-reload").addEventListener("click", guard(loadRules));
function animatorSay(text) { const out = $("anim-result"); out.classList.remove("hidden"); out.textContent = text; }
$("lsp-install").addEventListener("click", guard(async () => { $("lsp-status").textContent = "Mengunduh…"; const r = await api("/api/luau-lsp/install", {}); toast(r.message); loadSettings(); }));
$("lsp-remove").addEventListener("click", guard(async () => { if (!confirm("Hapus luau-lsp?")) return; await api("/api/luau-lsp/remove", {}); loadSettings(); }));
$("lsp-enabled").addEventListener("change", guard(async () => { await api("/api/luau-lsp/enable", { enabled: $("lsp-enabled").checked }); loadSettings(); }));
$("anim-install").addEventListener("click", guard(async () => { animatorSay("Memasang…"); const r = await api("/api/plugin/animator", {}); animatorSay(r.message); loadSettings(); }));
$("anim-remove").addEventListener("click", guard(async () => {
  if (!confirm("Lepas plugin ProNesia Animator dari Roblox Studio?")) return;
  const r = await api("/api/plugin/animator/remove", {}); animatorSay(r.message); loadSettings();
}));
function animatorText(r) {
  if (!r || typeof r !== "object") return String(r);
  const lines = [r.loaded ? "Editor dimuat" + (r.version ? " (versi " + r.version + ")" : "") : r.loading ? "Editor sedang dimuat" : "Editor belum dimuat"];
  if (r.failure) lines.push("Gagal: " + r.failure);
  if (r.project) lines.push("Proyek: " + r.project + (r.fps ? ", " + r.fps + " fps" : "") + (r.frames ? ", " + r.frames + " frame" : ""));
  if (r.modal) lines.push("Dialog terbuka: " + r.modal);
  const open = Object.entries(r.windows || {}).filter(([, v]) => v).map(([k]) => k);
  if (open.length) lines.push("Jendela terbuka: " + open.join(", "));
  if (Array.isArray(r.actions)) lines.push(r.actions.filter((a) => a.enabled).length + " dari " + r.actions.length + " aksi editor bisa dipakai sekarang");
  return lines.join("\n");
}
const animatorCommand = (operation, window) => guard(async () => {
  animatorSay(operation === "open" ? "Membuka di Studio…" : "Membaca status…");
  try {
    const r = await api("/api/studio/command", { project: S.project, name: "anim_nesia", args: { operation, data: window ? { window } : undefined } });
    animatorSay(animatorText(r));
  } catch (e) { animatorSay("Gagal: " + e.message); throw e; }
});
$("anim-open").addEventListener("click", animatorCommand("open", "NesiaAnimator"));
$("anim-character").addEventListener("click", animatorCommand("open", "CharacterInserter"));
$("anim-weld").addEventListener("click", animatorCommand("open", "Welder"));
$("anim-status").addEventListener("click", animatorCommand("status"));
$("set-install").addEventListener("click", guard(async () => { const r = await api("/api/plugin/install", {}); $("set-install-status").textContent = r.message; loadSettings(); }));
$("set-save").addEventListener("click", guard(async () => {
  const cliPaths = {}; for (const n of ["claude", "codex", "gemini", "opencode", "devin"]) cliPaths[n] = $("cli-" + n).value;
  await api("/api/settings", { cliPaths }); $("set-status").textContent = "Disimpan. Berlaku untuk terminal baru.";
}));

// ---------- Telegram ----------
let tgEnabled = false;
function showTelegram(t) {
  tgEnabled = !!t.enabled;
  const lines = [
    "Bot: " + (t.enabled ? (t.running ? "menyala" + (t.bot ? " (" + t.bot + ")" : "") : "menyala, belum tersambung ke Telegram") : "mati"),
    "Token: " + (t.hasToken ? "sudah diisi" : "belum diisi"),
    "HP: " + (t.paired ? "terpasang" + (t.userName ? " (" + t.userName + ")" : "") : "belum dipasangkan"),
  ];
  if (t.lastError) lines.push("Galat terakhir: " + t.lastError);
  if (t.v1Enabled && t.enabled) lines.push("Bot Telegram di ProNesiaCLI v1 juga menyala. Satu bot hanya bisa dipakai satu program: matikan di v1 dengan pronesia telegram off.");
  $("tg-status").textContent = lines.join("\n");
  $("tg-enable").textContent = t.enabled ? "Matikan" : "Nyalakan";
  $("tg-enable").disabled = !t.hasToken && !t.enabled;
  $("tg-pair").disabled = !t.enabled || !t.hasToken;
  $("tg-unpair").disabled = !t.paired;
  $("tg-notify").checked = !!t.notify;
  if (t.paired) $("tg-code").textContent = "";
}
async function loadTelegram() { showTelegram(await api("/api/telegram")); }
$("tg-token-save").addEventListener("click", guard(async () => {
  const token = $("tg-token").value.trim();
  if (!token) return toast("Tempel token bot dari BotFather dulu.", true);
  showTelegram(await api("/api/telegram/token", { token })); $("tg-token").value = ""; toast("Token disimpan.");
}));
$("tg-enable").addEventListener("click", guard(async () => {
  showTelegram(await api("/api/telegram/enable", { enabled: !tgEnabled }));
  setTimeout(() => loadTelegram().catch(() => {}), 2500);
}));
$("tg-pair").addEventListener("click", guard(async () => {
  const r = await api("/api/telegram/pair", {});
  $("tg-code").textContent = "Kirim angka ini ke bot dari HP dalam 10 menit: " + r.code + " (hanya berlaku sekali, jangan dibagikan).";
}));
$("tg-unpair").addEventListener("click", guard(async () => {
  if (!confirm("Lepas HP yang terpasang? Bot tidak menerima perintah sampai dipasangkan lagi.")) return;
  showTelegram(await api("/api/telegram/unpair", {}));
}));
$("tg-notify").addEventListener("change", guard(async () => { showTelegram(await api("/api/telegram/notify", { enabled: $("tg-notify").checked })); }));

$("notice-close").addEventListener("click", () => { localStorage.setItem("pn2.notice", $("notice-text").textContent); $("notice").classList.add("hidden"); });
$("quit").addEventListener("click", guard(async () => {
  if (!confirm("Hentikan ProNesia CLI 2? Terminal yang terbuka ditutup dan Studio terputus sampai pronesia2.exe dibuka lagi.")) return;
  await api("/api/quit", {});
  document.body.textContent = "ProNesia CLI 2 sudah berhenti. Jendela ini boleh ditutup.";
}));

// ---------- mulai ----------
(async () => {
  try { await loadState(); await refreshTab(); } catch (e) { toast(e.message, true); }
  syncLoop();
})();
