// telegram.mjs
// Bot Telegram untuk memerintah agen AI ProNesiaCLI dari HP, tanpa membuka port: bridge yang menelepon Telegram
// (long poll getUpdates), bukan sebaliknya. Mati sampai dinyalakan. Hanya satu chat pribadi yang dipasangkan lewat
// kode sekali pakai dari PC yang bisa memberi perintah; chat lain diabaikan tanpa balasan.
// Dari HP tersedia fitur yang sama dengan panel di PC: agen AI (dengan aturan mode dan izin tool yang sama), terminal
// Studio (PowerShell/cmd beserta CLI AI di dalamnya), tab Perubahan, mode/model/izin tool, dokumen, dan restart bridge.
// Kunci API provider sengaja tidak bisa diisi lewat Telegram supaya rahasia itu tidak lewat server Telegram.
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { atomic, check } from './store.mjs';
import { changeDiff } from './diff.mjs';
import { captureStudio } from './screenshot.mjs';

export const TELEGRAM_FILE = 'telegram.json';
export const PAIR_TTL_MS = 10 * 60000;
export const PAIR_MAX_TRIES = 5;
// Pesan yang menunggu selama bridge mati tidak dijalankan saat bridge hidup lagi.
export const STALE_SECONDS = 120;
export const MESSAGE_LIMIT = 4000; // Telegram menolak pesan di atas 4096 karakter.
const POLL_SECONDS = 25;
const TOKEN_PATTERN = /^\d{5,15}:[A-Za-z0-9_-]{30,60}$/;

export const HELP = [
  'ProNesiaCLI di HP',
  '',
  'Tulis perintah biasa untuk agen AI. Aturan mode dan izin tool sama dengan di PC.',
  '',
  'Place',
  '/places  daftar place yang terhubung',
  '/place <nama>  pilih place',
  '',
  'Agen AI',
  '/baru  percakapan baru',
  '/batal  hentikan jawaban',
  '/mode [direct|review|plan]  lihat atau ganti mode',
  '/model [provider model]  lihat atau ganti model',
  '/izin [tool allow|ask|deny|hapus]  izin tool place ini',
  '/perubahan  perubahan yang menunggu (mode Review)',
  '',
  'Terminal',
  '/terminal [powershell|cmd]  buka terminal; pesan biasa lalu masuk ke terminal',
  '   output terminal (PowerShell, cmd, CLI AI) dikirim langsung ke sini selama terminal terbuka',
  '/layar  lihat layar terminal',
  '/ai  kembali mengirim pesan ke agen AI',
  '/tutup  tutup terminal',
  '',
  'Layar Studio',
  '/foto  gambar jendela Roblox Studio',
  '/foto auto [detik]  perbarui gambar otomatis (tiap 5 detik, berhenti sendiri setelah 10 menit)',
  '/foto stop  hentikan pembaruan otomatis',
  '',
  'Lainnya',
  '/docs  daftar dokumen, /doc <nama> baca dokumen',
  '/status  ringkasan keadaan',
  '/restart  mulai ulang bridge',
].join('\n');

// Tombol tombol keyboard terminal (sama dengan baris tombol di tab Terminal).
export const TERMINAL_KEYS = { enter: '\r', ctrlc: '\x03', esc: '\x1b', tab: '\t', up: '\x1b[A', down: '\x1b[B', left: '\x1b[D', right: '\x1b[C', y: 'y', n: 'n' };
const KEYBOARD = { inline_keyboard: [
  [{ text: 'Enter', callback_data: 'tk:enter' }, { text: 'Ctrl+C', callback_data: 'tk:ctrlc' }, { text: 'Esc', callback_data: 'tk:esc' }, { text: 'Tab', callback_data: 'tk:tab' }],
  [{ text: '↑', callback_data: 'tk:up' }, { text: '↓', callback_data: 'tk:down' }, { text: '←', callback_data: 'tk:left' }, { text: '→', callback_data: 'tk:right' }],
  [{ text: 'y', callback_data: 'tk:y' }, { text: 'n', callback_data: 'tk:n' }, { text: 'Muat ulang layar', callback_data: 'tk:screen' }],
] };
export const SCREEN_LINES = 45;
// Layar langsung: pesan yang sama diedit paling cepat tiap 1,5 detik (batas Telegram sekitar 1 pesan per detik per chat).
// Output baru setelah layar diam 15 detik dikirim sebagai pesan baru supaya HP berbunyi.
export const LIVE_TICK_MS = 500;
export const LIVE_EDIT_MS = 1500;
export const LIVE_NEW_MESSAGE_MS = 15000;
// Gambar Studio: pembaruan otomatis mengedit foto yang sama, hanya kalau gambarnya berubah, dan berhenti sendiri.
export const SHOT_INTERVAL_S = 5;
export const SHOT_MIN_S = 3;
export const SHOT_MAX_S = 60;
export const SHOT_AUTO_MS = 10 * 60000;
const shotButtons = auto => ({ inline_keyboard: [[{ text: 'Perbarui', callback_data: 'fs:now' },
  auto ? { text: 'Berhenti', callback_data: 'fs:stop' } : { text: 'Otomatis', callback_data: 'fs:auto' }]] });
const escapeHtml = value => String(value).replace(/[&<>]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;' })[c]);
// Layar dalam <pre>, tetap di bawah batas panjang Telegram setelah karakter HTML di-escape.
export function screenHtml(screenText) {
  let body = escapeHtml(screenTail(screenText));
  while (body.length > MESSAGE_LIMIT - 20) { const cut = body.indexOf('\n'); body = cut === -1 ? body.slice(-(MESSAGE_LIMIT - 20)) : body.slice(cut + 1); }
  return `<pre>${body}</pre>`;
}
// Akhir layar terminal: baris kosong di ujung dibuang, lalu baris terakhir sebanyak muat di satu pesan.
export function screenTail(screenText, lines = SCREEN_LINES, limit = MESSAGE_LIMIT - 100) {
  const rows = String(screenText || '').split('\n').map(line => line.trimEnd());
  while (rows.length && !rows.at(-1)) rows.pop();
  let out = rows.slice(-lines).join('\n');
  if (out.length > limit) out = out.slice(-limit);
  return out || '(layar kosong)';
}

export function validToken(token) { return typeof token === 'string' && TOKEN_PATTERN.test(token.trim()); }

// Potong teks panjang jadi beberapa pesan, sebisa mungkin di batas baris.
export function splitMessage(value, limit = MESSAGE_LIMIT) {
  const parts = []; let rest = String(value || '').trim();
  while (rest.length > limit) {
    let cut = rest.lastIndexOf('\n', limit);
    if (cut < limit / 2) cut = limit;
    parts.push(rest.slice(0, cut)); rest = rest.slice(cut).replace(/^\n/, '');
  }
  if (rest) parts.push(rest);
  return parts;
}

export class TelegramBot {
  constructor(app, options = {}) {
    this.app = app;
    this.fetch = options.fetch || ((...args) => fetch(...args));
    this.now = options.now || (() => Date.now());
    this.retryMs = options.retryMs ?? 5000;
    this.file = path.join(app.store.root, TELEGRAM_FILE);
    this.offset = 0; this.loop = null; this.abort = null; this.lastError = null; this.botName = null;
    this.pairing = null; // { code, expires, tries } hanya di memori
    this.current = null; // { place, chatId } untuk chat yang dipasangkan
    this.active = null; // { runId, project, chatId } jawaban yang sedang berjalan
    this.live = null; // { terminal, chatId, messageId, html, revision, changedAt, editedAt, pausedUntil } layar terminal langsung
    this.liveTickMs = options.liveTickMs ?? LIVE_TICK_MS;
    this.liveEditMs = options.liveEditMs ?? LIVE_EDIT_MS;
    this.liveNewMessageMs = options.liveNewMessageMs ?? LIVE_NEW_MESSAGE_MS;
    // Gambar jendela Studio; bisa diganti di tes (Windows saja di PC sungguhan).
    this.capture = options.capture || (title => captureStudio({ root: app.store.root, title }));
    this.shot = null; // { chatId, messageId, hash, auto: { interval, until } | null, pausedUntil }
    this.shotAutoMs = options.shotAutoMs ?? SHOT_AUTO_MS;
    this.shotUnitMs = options.shotUnitMs ?? 1000; // satu "detik" dari /foto auto <detik>; diperkecil di tes
  }

  config() {
    try {
      const data = JSON.parse(fs.readFileSync(this.file, 'utf8'));
      return { enabled: data.enabled === true, token: typeof data.token === 'string' ? data.token : '', chatId: Number.isSafeInteger(data.chatId) ? data.chatId : null,
        userName: typeof data.userName === 'string' ? data.userName : '' };
    } catch { return { enabled: false, token: '', chatId: null, userName: '' }; }
  }
  save(config) { atomic(this.file, JSON.stringify(config, null, 2)); }

  // Yang ditampilkan ke PC; token bot tidak pernah dikirim balik, hanya apakah sudah diisi.
  status() {
    const c = this.config();
    return { enabled: c.enabled, hasToken: Boolean(c.token), paired: c.chatId !== null, userName: c.userName || null, running: Boolean(this.loop),
      bot: this.botName, pairing: this.pairing && this.pairing.expires > this.now() ? { expiresAt: new Date(this.pairing.expires).toISOString() } : null,
      lastError: this.lastError };
  }
  setToken(token) {
    const value = String(token || '').trim();
    check(validToken(value), 'Token bot tidak valid. Salin token dari pesan BotFather, bentuknya 123456789:ABC...');
    const c = this.config();
    // Bot baru: pasangan lama tidak berlaku lagi.
    this.save({ ...c, token: value, chatId: c.token === value ? c.chatId : null, userName: c.token === value ? c.userName : '' });
    this.botName = null; this.offset = 0;
    this.restart(); return this.status();
  }
  setEnabled(enabled) {
    const c = this.config();
    check(!enabled || c.token, 'Isi token bot dulu: pronesia telegram token');
    this.save({ ...c, enabled: enabled === true }); this.restart(); return this.status();
  }
  // Kode 6 angka, berlaku 10 menit dan 5 kali salah. Kirim "/pair <kode>" ke bot dari HP.
  pair() {
    const c = this.config();
    check(c.token, 'Isi token bot dulu: pronesia telegram token');
    check(c.enabled, 'Nyalakan bot dulu: pronesia telegram on');
    this.pairing = { code: String(crypto.randomInt(0, 1000000)).padStart(6, '0'), expires: this.now() + PAIR_TTL_MS, tries: 0 };
    return { code: this.pairing.code, expiresAt: new Date(this.pairing.expires).toISOString() };
  }
  unpair() { const c = this.config(); this.save({ ...c, chatId: null, userName: '' }); this.pairing = null; this.current = null; this.stopLive(); this.stopShot(); return this.status(); }

  // start/stop ikut bridge (listen/close); perubahan pengaturan hanya memulai ulang bot bila bridge sedang berjalan.
  start() { this.wanted = true; this.launch(); }
  async stop() { this.wanted = false; await this.halt(); }
  restart() { if (this.wanted) void this.halt().then(() => { if (this.wanted) this.launch(); }); }
  launch() {
    const c = this.config();
    if (!c.enabled || !c.token || this.loop) return;
    this.abort = new AbortController();
    const signal = this.abort.signal;
    this.loop = this.run(signal).catch(() => {}).finally(() => { if (this.abort?.signal === signal) this.loop = null; });
  }
  async halt() {
    this.stopLive(); this.stopShot();
    const loop = this.loop; this.abort?.abort(); this.loop = null;
    if (loop) await loop;
  }

  // Pesan galat tanpa token bot (URL API memuat token).
  clean(message) { const { token } = this.config(); return token ? String(message).split(token).join('<token>') : String(message); }

  async api(method, body = {}, signal) {
    const { token } = this.config();
    // FormData untuk mengirim file (foto Studio); selain itu JSON.
    const form = body instanceof FormData;
    const response = await this.fetch(`https://api.telegram.org/bot${token}/${method}`, {
      method: 'POST', ...(form ? {} : { headers: { 'Content-Type': 'application/json' } }), body: form ? body : JSON.stringify(body), signal });
    const data = await response.json().catch(() => ({}));
    if (!data.ok) {
      const error = new Error(data.description || `Telegram menjawab ${response.status}`); error.code = data.error_code || response.status;
      error.retryAfter = Number(data.parameters?.retry_after) || 0; throw error;
    }
    return data.result;
  }
  async send(chatId, value, extra = {}) {
    for (const part of splitMessage(value)) await this.api('sendMessage', { chat_id: chatId, text: part, ...extra });
  }

  async run(signal) {
    try { const me = await this.api('getMe', {}, signal); this.botName = me.username ? `@${me.username}` : me.first_name || null; }
    catch (error) { if (signal.aborted) return; this.lastError = this.clean(error.message); if (error.code === 401 || error.code === 404) return; }
    while (!signal.aborted) {
      try {
        const updates = await this.api('getUpdates', { offset: this.offset, timeout: POLL_SECONDS, allowed_updates: ['message', 'callback_query'] }, signal);
        this.lastError = null;
        for (const update of updates) {
          this.offset = Math.max(this.offset, update.update_id + 1);
          try { await this.handle(update); } catch (error) { this.lastError = this.clean(error.message); }
        }
      } catch (error) {
        if (signal.aborted) return;
        this.lastError = this.clean(error.message);
        // Token salah atau dicabut di BotFather: berhenti sampai token diganti.
        if (error.code === 401 || error.code === 404) return;
        await new Promise(resolve => { const timer = setTimeout(resolve, this.retryMs); timer.unref?.(); signal.addEventListener('abort', resolve, { once: true }); });
      }
    }
  }

  async handle(update) {
    if (update.callback_query) return this.handleCallback(update.callback_query);
    const message = update.message;
    if (!message || typeof message.text !== 'string' || message.chat?.type !== 'private') return;
    if (message.date && this.now() / 1000 - message.date > STALE_SECONDS) return;
    const c = this.config();
    const text = message.text.trim();
    if (c.chatId === null) return this.handlePairing(message, text);
    // Hanya chat yang dipasangkan; yang lain tidak dibalas sama sekali.
    if (message.chat.id !== c.chatId || message.from?.id !== c.chatId) return;
    const [command, ...rest] = text.split(/\s+/); const arg = rest.join(' ').trim();
    const name = command.toLowerCase().replace(/@\S+$/, '');
    const chatId = c.chatId;
    try {
      if (name === '/start' || name === '/help' || name === '/bantuan') return await this.send(chatId, HELP);
      if (name === '/pair') return await this.send(chatId, 'Chat ini sudah terpasang dengan bridge di PC.');
      if (name === '/places') return await this.send(chatId, this.placesText());
      if (name === '/place') return await this.choosePlace(chatId, arg);
      if (name === '/baru') { if (this.current) this.current.chatId = null; return await this.send(chatId, 'Percakapan baru dimulai. Perintah berikutnya tidak membawa riwayat sebelumnya.'); }
      if (name === '/batal' || name === '/stop') return await this.cancel(chatId);
      if (name === '/status') return await this.send(chatId, this.statusText());
      if (name === '/mode') return await this.modeCommand(chatId, arg);
      if (name === '/model') return await this.modelCommand(chatId, rest);
      if (name === '/izin') return await this.permissionCommand(chatId, rest);
      if (name === '/perubahan') return await this.changesCommand(chatId);
      if (name === '/terminal') return await this.openTerminal(chatId, arg || 'powershell');
      if (name === '/layar') return await this.sendScreen(chatId);
      if (name === '/ai') { if (this.current) this.current.input = 'ai'; this.stopLive(); return await this.send(chatId, 'Pesan biasa sekarang dikirim ke agen AI. Kembali ke terminal dengan /terminal.'); }
      if (name === '/tutup') return await this.closeTerminal(chatId);
      if (name === '/foto' || name === '/screenshot' || name === '/ss') return await this.shotCommand(chatId, rest);
      if (name === '/docs') return await this.docsCommand(chatId);
      if (name === '/doc') return await this.docCommand(chatId, arg);
      if (name === '/restart') return await this.restartBridge(chatId);
      // Di mode terminal, perintah garis miring yang bukan milik bot (misalnya /compact milik CLI) diteruskan ke terminal.
      if (this.current?.input === 'terminal') return await this.terminalSubmit(chatId, text);
      if (name.startsWith('/')) return await this.send(chatId, `Perintah tidak dikenal.\n\n${HELP}`);
      return await this.ask(chatId, text);
    } catch (error) { return this.send(chatId, error.message); }
  }

  async handlePairing(message, text) {
    const match = /^\/pair(?:@\S+)?\s+(\d{6})$/i.exec(text);
    const pairing = this.pairing;
    if (!pairing || pairing.expires <= this.now()) {
      if (/^\/(start|pair)/i.test(text)) await this.send(message.chat.id, 'Bot ini belum dipasangkan. Di PC jalankan: pronesia telegram pair, lalu kirim /pair <kode> ke sini.');
      return;
    }
    if (!match) { if (/^\/(start|pair)/i.test(text)) await this.send(message.chat.id, 'Kirim /pair diikuti 6 angka kode dari PC.'); return; }
    const ok = match[1].length === pairing.code.length && crypto.timingSafeEqual(Buffer.from(match[1]), Buffer.from(pairing.code));
    if (!ok) {
      pairing.tries++;
      if (pairing.tries >= PAIR_MAX_TRIES) { this.pairing = null; await this.send(message.chat.id, 'Kode salah terlalu sering. Buat kode baru di PC.'); }
      else await this.send(message.chat.id, 'Kode salah.');
      return;
    }
    this.pairing = null;
    const c = this.config();
    this.save({ ...c, chatId: message.chat.id, userName: message.from?.username ? `@${message.from.username}` : message.from?.first_name || '' });
    await this.send(message.chat.id, `Terpasang. Mulai sekarang bot hanya menerima perintah dari chat ini.\n\n${HELP}`);
  }

  placesText() {
    const places = this.app.places();
    if (!places.length) return 'Belum ada place terhubung. Buka place di Roblox Studio dengan plugin ProNesiaCLI tersambung.';
    const chosen = this.current?.place;
    return ['Place terhubung:', ...places.map(p => `${p.project === chosen ? '• ' : '  '}${p.name}`), '', 'Pilih dengan /place <nama>.'].join('\n');
  }
  async choosePlace(chatId, wanted) {
    if (!wanted) return this.send(chatId, 'Tulis nama place-nya, misalnya /place Kampung Nelayan');
    let place;
    try { place = this.app.findPlace(wanted); } catch (error) { return this.send(chatId, error.message); }
    this.current = { place: place.project, chatId: null, input: 'ai' };
    return this.send(chatId, `Place dipilih: ${place.name}. Percakapan baru dimulai, pesan biasa dikirim ke agen AI.`);
  }
  statusText() {
    const places = this.app.places();
    const chosen = places.find(p => p.project === this.current?.place);
    const defaults = this.app.ai.config().defaults || {};
    const lines = [`Place: ${chosen ? chosen.name : places.length === 1 ? `${places[0].name} (satu-satunya yang terhubung)` : 'belum dipilih'}`, `Mode: ${this.app.ai.mode()}`,
      `Model: ${defaults.provider && defaults.model ? `${defaults.provider} ${defaults.model}` : 'belum dipilih'}`,
      `Pesan biasa ke: ${this.current?.input === 'terminal' ? 'terminal' : 'agen AI'}`];
    const run = this.active && this.app.ai.runs.get(this.active.runId);
    lines.push(run?.status === 'running' ? (run.approval ? `Menunggu izin untuk ${run.approval.name}.` : 'Sedang menjawab.') : 'Tidak ada jawaban yang berjalan.');
    return lines.join('\n');
  }
  async cancel(chatId) {
    const run = this.active && this.app.ai.runs.get(this.active.runId);
    if (run?.status !== 'running') return this.send(chatId, 'Tidak ada jawaban yang berjalan.');
    run.abort.abort();
    return this.send(chatId, 'Dihentikan.');
  }

  async ask(chatId, message) {
    const busy = this.active && this.app.ai.runs.get(this.active.runId);
    if (busy?.status === 'running') return this.send(chatId, 'Masih menjawab perintah sebelumnya. Tunggu, atau kirim /batal.');
    let place;
    try { place = this.place(); }
    catch (error) { return this.send(chatId, `${error.message.replace(/--place <name>/, '/place <nama>')}`); }
    const defaults = this.app.ai.config().defaults || {};
    if (!defaults.provider || !defaults.model) return this.send(chatId, 'Belum ada provider/model AI. Pilih dulu di tab AI plugin di Studio.');
    let started;
    try {
      const session = this.app.sessions.get(place.project).id;
      started = this.app.ai.send(place.project, session, { chatId: this.current.chatId || undefined, message, provider: defaults.provider, model: defaults.model },
        { headless: { allow: new Set(), allowWrites: false, approve: true }, titlePrefix: '[telegram] ' });
    } catch (error) { return this.send(chatId, error.message); }
    this.current.chatId = started.chatId;
    this.active = { runId: started.runId, project: place.project, chatId: started.chatId };
    await this.send(chatId, `[${place.name} · ${defaults.model}] Mengerjakan...`);
    void this.follow(chatId, started.runId).catch(error => { this.lastError = this.clean(error.message); });
    return started;
  }

  // Ikuti event jawaban: teks dikumpulkan, permintaan izin dikirim sebagai tombol, ringkasan tool di akhir.
  async follow(chatId, runId) {
    const run = this.app.ai.runs.get(runId);
    let after = 0; let answer = ''; let lastText = ''; const tools = new Map();
    for (;;) {
      const events = run.events.filter(e => e.seq > after);
      for (const event of events) {
        after = Math.max(after, event.seq);
        if (event.kind === 'text') { answer += event.text; lastText += event.text; }
        else if (event.kind === 'tool') {
          if (event.status === 'running' && lastText) lastText = '';
          const row = tools.get(event.id) || { name: event.name, status: event.status, summary: '' };
          row.status = event.status; if (event.summary) row.summary = event.summary; tools.set(event.id, row);
        } else if (event.kind === 'approval' && event.state === 'pending') {
          const previewText = event.preview?.text ? `\n\n${event.preview.text.slice(0, 2500)}` : '';
          await this.send(chatId, `Izinkan ${event.name}${event.agent ? ` (sub-agen ${event.agent})` : ''}?${previewText}`, { reply_markup: { inline_keyboard: [[
            { text: 'Izinkan sekali', callback_data: `ap:${event.id}:once` }, { text: 'Selalu di chat ini', callback_data: `ap:${event.id}:chat` }],
            [{ text: 'Tolak', callback_data: `ap:${event.id}:deny` }]] } });
        } else if (event.kind === 'done' || event.kind === 'error') {
          const finalText = (lastText || answer).trim();
          const toolLines = [...tools.values()].filter(t => ['done', 'error'].includes(t.status))
            .map(t => `${t.status === 'error' ? '✗' : '✓'} ${t.name}${t.summary ? `: ${t.summary}` : ''}`.slice(0, 300));
          const head = event.kind === 'error' ? `Gagal: ${event.text}` : event.cancelled ? 'Dihentikan.' : '';
          const body = [head, finalText, toolLines.length ? toolLines.join('\n') : ''].filter(Boolean).join('\n\n');
          await this.send(chatId, body || 'Selesai tanpa jawaban teks.');
          if (this.active?.runId === runId) this.active = null;
          return;
        }
      }
      if (run.status !== 'running' && run.seq <= after) { if (this.active?.runId === runId) this.active = null; return; }
      await new Promise(resolve => {
        const done = () => { clearTimeout(timer); this.app.changes.off('change', done); resolve(); };
        const timer = setTimeout(done, 20000); timer.unref?.();
        this.app.changes.on('change', done);
      });
    }
  }

  async handleCallback(query) {
    const c = this.config();
    const answer = text => this.api('answerCallbackQuery', { callback_query_id: query.id, ...(text ? { text } : {}) }).catch(() => {});
    if (c.chatId === null || query.from?.id !== c.chatId || query.message?.chat?.id !== c.chatId) return answer();
    const data = String(query.data || '');
    const clearButtons = () => query.message?.message_id ? this.api('editMessageReplyMarkup', { chat_id: c.chatId, message_id: query.message.message_id, reply_markup: { inline_keyboard: [] } }).catch(() => {}) : null;
    const key = /^tk:(\w{1,10})$/.exec(data);
    if (key) {
      try {
        if (key[1] === 'screen') { await answer(); return await this.sendScreen(c.chatId); }
        check(Object.hasOwn(TERMINAL_KEYS, key[1]), 'Tombol tidak dikenal');
        const { place, session, terminal } = this.terminal();
        await this.app.terminals.input(place.project, session, terminal.id, TERMINAL_KEYS[key[1]]);
        await answer();
        return await this.sendScreen(c.chatId, { settle: true });
      } catch (error) { return answer(error.message.slice(0, 190)); }
    }
    const shot = /^fs:(now|auto|stop)$/.exec(data);
    if (shot) {
      await answer(shot[1] === 'stop' ? 'Dihentikan' : 'Mengambil gambar...');
      const messageId = query.message?.message_id;
      try {
        if (shot[1] === 'stop') return await this.stopShotAuto(c.chatId, messageId);
        if (shot[1] === 'auto') return await this.startShotAuto(c.chatId, null, messageId);
        return await this.refreshShot(c.chatId, messageId);
      } catch (error) { return this.send(c.chatId, error.message); }
    }
    const change = /^ch:([\w-]{1,64}):(apply|reject)$/.exec(data);
    if (change) {
      try {
        const place = this.place(); const session = this.app.sessions.get(place.project).id;
        const result = this.app.decide(place.project, session, change[1], change[2]);
        await answer(change[2] === 'apply' ? 'Diterapkan' : 'Ditolak'); await clearButtons();
        return await this.send(c.chatId, change[2] === 'apply' ? `Perubahan dikirim ke Studio (${result.status}).` : 'Perubahan ditolak.');
      } catch { return answer('Perubahan ini sudah tidak menunggu.'); }
    }
    const match = /^ap:([\w-]{1,64}):(once|chat|deny)$/.exec(data);
    if (!match || !this.active) return answer('Permintaan ini sudah tidak berlaku.');
    try {
      this.app.ai.approve(this.active.project, { chatId: this.active.chatId, approvalId: match[1], decision: match[2] });
    } catch { return answer('Permintaan ini sudah tidak berlaku.'); }
    await answer(match[2] === 'deny' ? 'Ditolak' : 'Diizinkan');
    // Tombol dihapus supaya tidak ditekan dua kali.
    await clearButtons();
    return this.send(c.chatId, match[2] === 'deny' ? 'Ditolak.' : match[2] === 'chat' ? 'Diizinkan untuk chat ini, lanjut...' : 'Diizinkan, lanjut...');
  }

  // Place yang dipakai: pilihan /place, atau satu-satunya place yang terhubung.
  place() {
    const place = this.current?.place ? this.app.findPlace(this.current.place) : this.app.findPlace('');
    if (this.current?.place !== place.project) this.current = { place: place.project, chatId: null, input: 'ai' };
    return place;
  }

  // Mode, model dan izin tool: sama dengan pengaturan di tab AI.
  async modeCommand(chatId, wanted) {
    if (!wanted) return this.send(chatId, `Mode sekarang: ${this.app.ai.mode()}. Ganti dengan /mode direct, /mode review, atau /mode plan.`);
    this.app.ai.setMode(wanted.toLowerCase());
    return this.send(chatId, `Mode diganti ke ${this.app.ai.mode()}.`);
  }
  async modelCommand(chatId, args) {
    if (!args.length) {
      const defaults = this.app.ai.config().defaults || {};
      const ready = (this.app.ai.providers().providers || []).filter(p => p.ready).map(p => p.id);
      return this.send(chatId, [`Model sekarang: ${defaults.provider && defaults.model ? `${defaults.provider} ${defaults.model}` : 'belum dipilih'}`,
        `Provider yang sudah punya kunci: ${ready.length ? ready.join(', ') : 'belum ada'}`, 'Ganti dengan /model <provider> <nama-model>.',
        'Kunci API diisi di tab AI plugin di PC, tidak lewat Telegram.'].join('\n'));
    }
    check(args.length === 2, 'Tulis /model <provider> <nama-model>, misalnya /model openrouter anthropic/claude-sonnet');
    this.app.ai.setDefaults(args[0], args[1]);
    return this.send(chatId, `Model diganti ke ${args[0]} ${args[1]}.`);
  }
  async permissionCommand(chatId, args) {
    const place = this.place();
    const rules = this.app.permissions.rules(place.project);
    if (!args.length) {
      const rows = Object.entries(rules).map(([tool, level]) => `${tool}: ${level}`);
      return this.send(chatId, [`Izin tool di ${place.name} (mode ${this.app.ai.mode()}):`, ...(rows.length ? rows : ['belum ada aturan, semua ikut mode']),
        '', 'Ubah dengan /izin <tool> allow|ask|deny, hapus dengan /izin <tool> hapus.'].join('\n'));
    }
    check(args.length === 2, 'Tulis /izin <tool> allow|ask|deny|hapus');
    const [tool, level] = args; const next = { ...rules };
    if (level === 'hapus') delete next[tool]; else { check(['allow', 'ask', 'deny'].includes(level), 'Pilih allow, ask, deny, atau hapus'); next[tool] = level; }
    this.app.permissions.save(place.project, next);
    return this.send(chatId, level === 'hapus' ? `Aturan ${tool} dihapus.` : `${tool} sekarang ${level} di ${place.name}.`);
  }

  // Tab Perubahan: usulan mode Review yang menunggu, dengan tombol Terapkan / Tolak.
  async changesCommand(chatId) {
    const place = this.place(); const session = this.app.sessions.get(place.project).id;
    const pending = [...this.app.proposals.entries()].filter(([, p]) => p.project === place.project && p.session === session && p.status === 'pending');
    if (!pending.length) return this.send(chatId, `Tidak ada perubahan yang menunggu di ${place.name}.`);
    for (const [key, p] of pending.slice(0, 10)) {
      const target = Array.isArray(p.path) ? p.path.join('/') : Array.isArray(p.parent) ? [...p.parent, p.name].join('/') : p.docName || '';
      let detail = '';
      try { const d = changeDiff(p); detail = d ? `\n\n${d}`.slice(0, 2500) : ''; } catch { /* ringkasan saja */ }
      await this.send(chatId, `${p.kind || 'change'}: ${target}\n${p.reason || ''}${detail}`, { reply_markup: { inline_keyboard: [[
        { text: 'Terapkan', callback_data: `ch:${key}:apply` }, { text: 'Tolak', callback_data: `ch:${key}:reject` }]] } });
    }
    if (pending.length > 10) await this.send(chatId, `Masih ada ${pending.length - 10} perubahan lagi. Selesaikan ini dulu, lalu kirim /perubahan lagi.`);
  }

  // Terminal: berbagi terminal yang sama dengan tab Terminal di Studio (satu per place).
  terminal() {
    const place = this.place(); const session = this.app.sessions.get(place.project).id;
    const id = this.current?.terminal;
    const terminal = id && this.app.terminals.items.get(id);
    check(terminal && terminal.project === place.project && terminal.status !== 'closed', 'Terminal belum dibuka. Kirim /terminal dulu.');
    return { place, session, terminal };
  }
  async openTerminal(chatId, shell) {
    const place = this.place(); const session = this.app.sessions.get(place.project).id;
    const snapshot = this.app.terminals.open(place.project, session, shell.toLowerCase(), 100, 30);
    this.current.terminal = snapshot.id; this.current.input = 'terminal';
    await this.send(chatId, `Terminal ${snapshot.shell} terbuka di ${place.name}. Pesan biasa sekarang masuk ke terminal (lalu Enter). Kirim /ai untuk kembali ke agen AI.`);
    return this.sendScreen(chatId, { settle: true });
  }
  async terminalSubmit(chatId, value) {
    const { place, session, terminal } = this.terminal();
    await this.app.terminals.submit(place.project, session, terminal.id, value);
    return this.sendScreen(chatId, { settle: true });
  }
  // Tunggu layar tenang (tidak berubah 700 ms, paling lama 4 detik) supaya hasil perintah ikut terkirim.
  async settle(terminal, quiet = this.settleQuietMs ?? 700, max = this.settleMaxMs ?? 4000) {
    const end = Date.now() + max; let revision = terminal.screen.revision; let since = Date.now();
    while (Date.now() < end && terminal.status === 'running') {
      await new Promise(resolve => setTimeout(resolve, 50));
      if (terminal.screen.revision !== revision) { revision = terminal.screen.revision; since = Date.now(); }
      else if (Date.now() - since >= quiet) break;
    }
  }
  async sendScreen(chatId, { settle = false } = {}) {
    const { terminal } = this.terminal();
    if (settle) await this.settle(terminal);
    const revision = terminal.screen.revision; const html = screenHtml(terminal.screen.snapshot().text);
    const sent = await this.api('sendMessage', { chat_id: chatId, text: html, parse_mode: 'HTML', reply_markup: KEYBOARD });
    // Pesan layar terakhir menjadi layar langsung: output berikutnya mengedit pesan ini.
    this.watch(terminal, chatId, sent?.message_id, html, revision);
    return sent;
  }

  // Layar langsung: selama terminal terbuka, output yang datang (dari HP maupun dari Studio) diteruskan ke chat.
  // Output beruntun mengedit pesan layar yang sama; output baru setelah layar lama diam dikirim sebagai pesan baru.
  watch(terminal, chatId, messageId, html, revision) {
    const now = this.now();
    const same = this.live?.terminal === terminal;
    // changedAt: kapan layar terakhir berubah; editedAt: kapan pesan terakhir dikirim atau diedit.
    this.live = { terminal, chatId, messageId: messageId ?? null, html, revision, changedAt: now, editedAt: now, pausedUntil: same ? this.live.pausedUntil : 0 };
    if (!this.liveTimer) this.scheduleLive();
  }
  stopLive() { clearTimeout(this.liveTimer); this.liveTimer = null; this.live = null; }
  scheduleLive() {
    // Satu putaran saja: putaran lama yang selesai setelah stopLive/watch baru tidak menjadwalkan dirinya lagi.
    const timer = setTimeout(() => { void this.liveTick().catch(error => { this.lastError = this.clean(error.message); }).finally(() => { if (this.liveTimer === timer) this.scheduleLive(); }); }, this.liveTickMs);
    timer.unref?.(); this.liveTimer = timer;
  }
  async liveTick() {
    const live = this.live; if (!live || this.liveBusy) return;
    const { terminal } = live; const now = this.now();
    if (terminal.status === 'closed') {
      this.stopLive();
      if (this.current?.terminal === terminal.id) { this.current.terminal = null; this.current.input = 'ai'; }
      await this.flushLive(live, screenHtml(terminal.screen.snapshot().text), false).catch(() => {});
      return this.send(live.chatId, 'Terminal ditutup. Pesan biasa kembali ke agen AI.');
    }
    if (now < live.pausedUntil) return;
    if (terminal.screen.revision !== live.revision) {
      // Layar diam lama lalu berubah lagi (jawaban CLI AI, perintah yang lama selesai): pesan baru supaya ada notifikasi.
      if (now - live.changedAt >= this.liveNewMessageMs) live.fresh = true;
      live.revision = terminal.screen.revision; live.changedAt = now; live.pending = true;
    }
    if (!live.pending || now - live.editedAt < this.liveEditMs) return;
    const html = screenHtml(terminal.screen.snapshot().text);
    live.pending = false;
    if (html === live.html) return;
    await this.flushLive(live, html, live.fresh === true);
  }
  async flushLive(live, html, fresh) {
    this.liveBusy = true;
    try {
      if (!fresh && live.messageId) {
        try { await this.api('editMessageText', { chat_id: live.chatId, message_id: live.messageId, text: html, parse_mode: 'HTML', reply_markup: KEYBOARD }); }
        catch (error) {
          if (/not modified/i.test(error.message)) { /* sama persis, tidak apa-apa */ }
          else if (error.code === 429) { live.pausedUntil = this.now() + Math.max(1, error.retryAfter) * 1000; live.pending = true; return; }
          else fresh = true; // pesan dihapus di HP atau terlalu lama: kirim layar baru
        }
      }
      if (fresh || !live.messageId) {
        try { const sent = await this.api('sendMessage', { chat_id: live.chatId, text: html, parse_mode: 'HTML', reply_markup: KEYBOARD }); live.messageId = sent?.message_id ?? null; }
        catch (error) { if (error.code === 429) { live.pausedUntil = this.now() + Math.max(1, error.retryAfter) * 1000; live.pending = true; return; } throw error; }
      }
      live.html = html; live.editedAt = this.now(); live.fresh = false;
    } finally { this.liveBusy = false; }
  }
  async closeTerminal(chatId) {
    const { terminal } = this.terminal();
    this.stopLive();
    this.app.terminals.close(terminal);
    this.current.terminal = null; this.current.input = 'ai';
    return this.send(chatId, 'Terminal ditutup. Pesan biasa kembali ke agen AI.');
  }

  // Gambar jendela Studio (bukan seluruh layar). Satu foto; pembaruan otomatis mengedit foto itu.
  placeTitle() { try { return this.place().name || ''; } catch { return ''; } }
  shotCaption(title, auto) {
    const time = new Date(this.now()).toLocaleTimeString('id-ID', { hour12: false });
    const head = `${title || 'Roblox Studio'} · ${time}`;
    if (!auto) return head;
    const minutes = Math.max(1, Math.round((auto.until - this.now()) / 60000));
    return `${head}\nDiperbarui otomatis tiap ${Math.round(auto.interval / this.shotUnitMs)} detik, berhenti sendiri dalam ${minutes} menit.`;
  }
  async takeShot() {
    const result = await this.capture(this.placeTitle());
    return { ...result, hash: crypto.createHash('sha256').update(result.image).digest('hex') };
  }
  // sendPhoto menerima file di field "photo"; editMessageMedia lewat "attach://shot".
  photoForm(fields, image, field = 'shot') {
    const form = new FormData();
    for (const [key, value] of Object.entries(fields)) form.append(key, typeof value === 'string' ? value : JSON.stringify(value));
    form.append(field, new Blob([image], { type: 'image/jpeg' }), 'studio.jpg');
    return form;
  }
  async sendShot(chatId, auto = null) {
    const shot = await this.takeShot();
    const form = this.photoForm({ chat_id: String(chatId), caption: this.shotCaption(shot.title, auto), reply_markup: shotButtons(Boolean(auto)) }, shot.image, 'photo');
    const sent = await this.api('sendPhoto', form);
    this.shot = { chatId, messageId: sent?.message_id ?? null, hash: shot.hash, auto, pausedUntil: 0 };
    return sent;
  }
  // Ganti foto yang sudah ada. false bila pesannya sudah tidak ada (dihapus di HP).
  async editShot(chatId, messageId, shot, auto) {
    try {
      await this.api('editMessageMedia', this.photoForm({ chat_id: String(chatId), message_id: String(messageId),
        media: { type: 'photo', media: 'attach://shot', caption: this.shotCaption(shot.title, auto) }, reply_markup: shotButtons(Boolean(auto)) }, shot.image));
      return true;
    } catch (error) {
      if (/not modified/i.test(error.message)) return true;
      if (error.code === 429) throw error;
      if (/not found|can't be edited/i.test(error.message)) return false;
      throw error;
    }
  }
  async shotCommand(chatId, args = []) {
    const word = String(args[0] || '').toLowerCase();
    if (['stop', 'berhenti', 'off'].includes(word)) {
      const running = Boolean(this.shot?.auto);
      await this.stopShotAuto(chatId, this.shot?.messageId);
      return this.send(chatId, running ? 'Pembaruan otomatis dihentikan.' : 'Tidak ada pembaruan otomatis yang berjalan.');
    }
    if (['auto', 'otomatis', 'live'].includes(word)) return this.startShotAuto(chatId, args[1]);
    return this.sendShot(chatId);
  }
  async refreshShot(chatId, messageId) {
    const auto = this.shot?.messageId === messageId ? this.shot.auto : null;
    const shot = await this.takeShot();
    if (messageId && await this.editShot(chatId, messageId, shot, auto)) {
      this.shot = { ...(this.shot?.messageId === messageId ? this.shot : { chatId, messageId, auto: null, pausedUntil: 0 }), hash: shot.hash };
      return;
    }
    return this.sendShot(chatId, auto);
  }
  async startShotAuto(chatId, seconds, messageId = null) {
    const wanted = seconds === undefined || seconds === null || seconds === '' ? SHOT_INTERVAL_S : Number(seconds);
    check(Number.isFinite(wanted), `Tulis jedanya dalam detik, misalnya /foto auto ${SHOT_INTERVAL_S}`);
    const interval = Math.min(SHOT_MAX_S, Math.max(SHOT_MIN_S, Math.round(wanted))) * this.shotUnitMs;
    this.stopShotTimer();
    const auto = { interval, until: this.now() + this.shotAutoMs };
    const shot = await this.takeShot();
    if (!(messageId && await this.editShot(chatId, messageId, shot, auto))) return this.sendShot(chatId, auto).then(sent => { this.scheduleShot(); return sent; });
    this.shot = { chatId, messageId, hash: shot.hash, auto, pausedUntil: 0 };
    this.scheduleShot();
  }
  async stopShotAuto(chatId, messageId) {
    const shot = this.shot; this.stopShotTimer();
    if (shot) shot.auto = null;
    if (messageId) await this.api('editMessageReplyMarkup', { chat_id: chatId, message_id: messageId, reply_markup: shotButtons(false) }).catch(() => {});
  }
  stopShotTimer() { clearTimeout(this.shotTimer); this.shotTimer = null; }
  stopShot() { this.stopShotTimer(); this.shot = null; }
  scheduleShot() {
    this.stopShotTimer();
    const timer = setTimeout(() => {
      void this.shotTick().catch(error => { this.lastError = this.clean(error.message); })
        .finally(() => { if (this.shotTimer === timer && this.shot?.auto) this.scheduleShot(); });
    }, this.shot?.auto?.interval ?? SHOT_INTERVAL_S * 1000);
    timer.unref?.(); this.shotTimer = timer;
  }
  async shotTick() {
    const state = this.shot; const auto = state?.auto; if (!auto) return;
    const now = this.now();
    if (now >= auto.until) {
      state.auto = null; this.stopShotTimer();
      await this.api('editMessageCaption', { chat_id: state.chatId, message_id: state.messageId,
        caption: 'Pembaruan otomatis berhenti setelah 10 menit. Tekan Otomatis untuk lanjut.', reply_markup: shotButtons(false) }).catch(() => {});
      return;
    }
    if (now < state.pausedUntil) return;
    let shot;
    try { shot = await this.takeShot(); }
    catch (error) { state.auto = null; this.stopShotTimer(); return this.send(state.chatId, `Pembaruan otomatis berhenti: ${error.message}`); }
    if (this.shot !== state || !state.auto) return;
    if (shot.hash === state.hash) return; // gambar sama: tidak perlu mengirim ulang
    try {
      if (await this.editShot(state.chatId, state.messageId, shot, state.auto)) state.hash = shot.hash;
      else { state.auto = null; this.stopShotTimer(); } // fotonya dihapus di HP: berhenti
    } catch (error) {
      if (error.code === 429) { state.pausedUntil = this.now() + Math.max(1, error.retryAfter) * 1000; return; }
      throw error;
    }
  }

  // Dokumen place (sama dengan tab Docs).
  async docsCommand(chatId) {
    const place = this.place(); const docs = this.app.store.listDocs(place.project);
    if (!docs.length) return this.send(chatId, `Belum ada dokumen di ${place.name}.`);
    return this.send(chatId, [`Dokumen di ${place.name}:`, ...docs.map(d => `${d.pinned ? '📌 ' : ''}${d.name}`), '', 'Baca dengan /doc <nama>.'].join('\n'));
  }
  async docCommand(chatId, name) {
    check(name, 'Tulis nama dokumennya, misalnya /doc Kampung Nelayan');
    const place = this.place();
    const docs = this.app.store.listDocs(place.project);
    const found = docs.find(d => d.name.toLowerCase() === name.toLowerCase()) || docs.find(d => d.name.toLowerCase().includes(name.toLowerCase()));
    check(found, `Dokumen "${name}" tidak ada. Lihat daftarnya dengan /docs.`);
    return this.send(chatId, `${found.name}\n\n${this.app.store.readDoc(place.project, found.name) || '(kosong)'}`);
  }
  async restartBridge(chatId) {
    check(this.app.onRestart, 'Restart tidak tersedia di bridge ini.');
    await this.send(chatId, 'Bridge dimulai ulang. Bot tersambung lagi dalam beberapa detik.');
    setTimeout(this.app.onRestart, 100);
  }
}
