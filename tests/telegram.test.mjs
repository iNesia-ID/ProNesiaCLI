// Bot Telegram: mati sampai dinyalakan, hanya chat yang dipasangkan, tool yang mengubah place selalu minta izin.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { Readable } from 'node:stream';
import { App } from '../bridge/server.mjs';
import { EventEmitter } from 'node:events';
import { captureStudio, CAPTURE_SCRIPT } from '../bridge/screenshot.mjs';
import { splitMessage, validToken, screenHtml, PAIR_MAX_TRIES, TELEGRAM_FILE, MESSAGE_LIMIT } from '../bridge/telegram.mjs';
import { runTelegram } from '../bin/telegram.mjs';

const project = 'place_1';
const BOT_TOKEN = '123456789:FAKE_token_for_tests_only_not_real'; // bukan token asli
const ME = 4242; const STRANGER = 777;
function tempRoot(t, name) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), `pronesia-${name}-`));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  return root;
}
const sse = turn => new Response(`data: ${JSON.stringify(turn)}\n\ndata: [DONE]\n\n`);
const toolTurn = (id, name, args) => ({ choices: [{ delta: { tool_calls: [{ index: 0, id, function: { name, arguments: JSON.stringify(args) } }] }, finish_reason: 'tool_calls' }] });
const textTurn = content => ({ choices: [{ delta: { content }, finish_reason: 'stop' }] });
function fakeStudio(calls) {
  return {
    listTools: async () => [{ name: 'execute_luau' }, { name: 'script_read' }],
    studioId: async () => 'studio-id',
    callRich: async (name, args) => { calls.push({ name, args }); return { text: `ran ${name}`, images: [] }; },
    available: () => true, stop: () => {},
  };
}
// Telegram palsu: mencatat setiap panggilan API dan menyajikan getUpdates dari antrean.
function fakeTelegram({ fail } = {}) {
  const sent = []; const updates = []; let waiting = null;
  const fetch = async (url, request) => {
    const method = url.split('/').pop();
    // Foto Studio dikirim sebagai FormData; field selain file berupa teks.
    const body = request.body instanceof FormData ? Object.fromEntries(request.body) : JSON.parse(request.body || '{}');
    assert.ok(url.startsWith(`https://api.telegram.org/bot${BOT_TOKEN}/`), 'only the Telegram API is called');
    if (fail) return new Response(JSON.stringify({ ok: false, error_code: fail, description: `Unauthorized for bot${BOT_TOKEN}` }), { status: fail });
    if (method === 'getMe') return Response.json({ ok: true, result: { id: 1, username: 'pronesia_test_bot' } });
    if (method === 'getUpdates') {
      if (!updates.length) await new Promise(resolve => { waiting = resolve; request.signal?.addEventListener('abort', resolve, { once: true }); setTimeout(resolve, 200).unref(); });
      return Response.json({ ok: true, result: updates.splice(0) });
    }
    sent.push({ method, body });
    return Response.json({ ok: true, result: { message_id: sent.length } });
  };
  let id = 0;
  const push = update => { updates.push({ update_id: ++id, ...update }); waiting?.(); };
  return { fetch, sent, push, texts: () => sent.filter(s => s.method === 'sendMessage').map(s => s.body.text) };
}
const msg = (text, { chat = ME, from = chat, type = 'private', date = Math.floor(Date.now() / 1000) } = {}) =>
  ({ message: { message_id: 1, date, text, chat: { id: chat, type }, from: { id: from, first_name: 'A', username: 'a_dev' } } });
async function until(check, label, ms = 3000) {
  const end = Date.now() + ms;
  while (Date.now() < end) { const value = check(); if (value) return value; await new Promise(r => setTimeout(r, 10)); }
  assert.fail(`timed out waiting for ${label}`);
}
function bridge(t, root, { turns = [], calls = [], telegram } = {}) {
  const app = new App(root, { telegram: { fetch: telegram.fetch, retryMs: 10 }, ai: { studio: fakeStudio(calls), fetch: async () => {
    const next = turns.shift(); assert.ok(next, 'model asked for more turns than the test planned'); return sse(next);
  } } });
  t.after(() => app.close());
  return app;
}

test('the bot is off by default, keeps its token private and needs the PC to pair', async t => {
  const root = tempRoot(t, 'tg-off');
  const tg = fakeTelegram();
  const app = bridge(t, root, { telegram: tg });
  await app.listen(0);
  assert.equal(app.telegram.loop, null);
  assert.deepEqual({ ...app.telegram.status(), lastError: null }, { enabled: false, hasToken: false, paired: false, userName: null, running: false, bot: null, pairing: null, lastError: null });
  assert.throws(() => app.telegram.setEnabled(true), /Isi token bot dulu/);
  assert.throws(() => app.telegram.setToken('not-a-token'), /Token bot tidak valid/);
  assert.throws(() => app.telegram.pair(), /Isi token bot dulu/);
  const status = app.telegram.setToken(BOT_TOKEN);
  assert.equal(status.hasToken, true); assert.equal(status.enabled, false);
  assert.ok(!JSON.stringify(status).includes(BOT_TOKEN));
  assert.throws(() => app.telegram.pair(), /Nyalakan bot dulu/);
  // Saved only in the bridge data folder.
  assert.equal(JSON.parse(fs.readFileSync(path.join(root, TELEGRAM_FILE), 'utf8')).token, BOT_TOKEN);
  assert.equal(tg.sent.length, 0);
  assert.ok(validToken(BOT_TOKEN)); assert.ok(!validToken(`${BOT_TOKEN} x`));
});

test('only a private chat with the right one-time code pairs, then other chats get no answer', async t => {
  const root = tempRoot(t, 'tg-pair');
  const tg = fakeTelegram();
  const app = bridge(t, root, { telegram: tg });
  const bot = app.telegram;
  bot.setToken(BOT_TOKEN); bot.setEnabled(true);
  // Before a code exists: a hint, nothing else.
  await bot.handle(msg('/start', { chat: STRANGER }));
  assert.match(tg.texts().at(-1), /belum dipasangkan/);
  const { code } = bot.pair();
  assert.match(code, /^\d{6}$/);
  // Groups and old messages are ignored.
  const before = tg.sent.length;
  await bot.handle(msg(`/pair ${code}`, { chat: -100, from: ME, type: 'group' }));
  await bot.handle(msg(`/pair ${code}`, { date: Math.floor(Date.now() / 1000) - 600 }));
  assert.equal(tg.sent.length, before);
  assert.equal(bot.config().chatId, null);
  // Wrong codes are counted; the right one binds this chat.
  const wrong = code === '000000' ? '111111' : '000000';
  await bot.handle(msg(`/pair ${wrong}`, { chat: STRANGER }));
  assert.match(tg.texts().at(-1), /Kode salah/);
  await bot.handle(msg(`/pair ${code}`));
  assert.equal(bot.config().chatId, ME);
  assert.equal(bot.status().userName, '@a_dev');
  assert.match(tg.texts().at(-1), /Terpasang/);
  // A stranger, also with the old code, gets nothing back.
  const count = tg.sent.length;
  await bot.handle(msg(`/pair ${code}`, { chat: STRANGER }));
  await bot.handle(msg('/places', { chat: STRANGER }));
  await bot.handle(msg('hapus semua script', { chat: STRANGER }));
  assert.equal(tg.sent.length, count);
  // Unpair from the PC: the chat no longer counts.
  bot.unpair();
  await bot.handle(msg('/places'));
  assert.equal(tg.sent.length, count);
});

test('too many wrong codes cancel the pairing code', async t => {
  const root = tempRoot(t, 'tg-tries');
  const tg = fakeTelegram();
  const app = bridge(t, root, { telegram: tg });
  app.telegram.setToken(BOT_TOKEN); app.telegram.setEnabled(true);
  const { code } = app.telegram.pair();
  const wrong = code === '000000' ? '111111' : '000000';
  for (let i = 0; i < PAIR_MAX_TRIES; i++) await app.telegram.handle(msg(`/pair ${wrong}`));
  assert.match(tg.texts().at(-1), /terlalu sering/);
  await app.telegram.handle(msg(`/pair ${code}`));
  assert.equal(app.telegram.config().chatId, null);
});

test('a phone message runs the AI agent with the same permission rules as the panel; Ask waits for the Izinkan button', async t => {
  const root = tempRoot(t, 'tg-ask');
  const tg = fakeTelegram(); const calls = [];
  const turns = [toolTurn('c1', 'roblox_execute_luau', { code: 'Instance.new("Part").Parent = workspace' }), textTurn('Part dibuat.'),
    toolTurn('c2', 'roblox_execute_luau', { code: 'workspace:ClearAllChildren()' }), textTurn('Tidak jadi, kamu menolak.')];
  const app = bridge(t, root, { turns, calls, telegram: tg });
  // Same as the panel: this place asks before running Luau.
  app.permissions.save(project, { roblox_execute_luau: 'ask' });
  const bot = app.telegram;
  bot.setToken(BOT_TOKEN); bot.setEnabled(true);
  await bot.handle(msg(`/pair ${bot.pair().code}`));
  // No place yet.
  await bot.handle(msg('buat part'));
  assert.match(tg.texts().at(-1), /No place is connected/);
  app.connect(project, 'studio', 'Kampung Nelayan');
  app.ai.setProvider('9router', { apiKey: 'k' });
  app.ai.setDefaults('9router', 'model');
  await bot.handle(msg('/places'));
  assert.match(tg.texts().at(-1), /Kampung Nelayan/);
  await bot.handle(msg('buat part merah'));
  const ask = await until(() => tg.sent.find(s => s.body.reply_markup?.inline_keyboard?.length), 'approval buttons');
  assert.match(ask.body.text, /Izinkan roblox_execute_luau\?[\s\S]*Instance\.new/);
  assert.equal(calls.length, 0);
  // A second message while waiting is refused.
  await bot.handle(msg('yang lain'));
  assert.match(tg.texts().at(-1), /Masih menjawab/);
  // A button press from someone else does nothing.
  const [allow, always] = ask.body.reply_markup.inline_keyboard[0];
  assert.equal(always.text, 'Selalu di chat ini');
  assert.equal(ask.body.reply_markup.inline_keyboard[1][0].text, 'Tolak');
  await bot.handle({ callback_query: { id: 'q0', data: allow.callback_data, from: { id: STRANGER }, message: { message_id: 9, chat: { id: STRANGER } } } });
  assert.equal(calls.length, 0);
  await bot.handle({ callback_query: { id: 'q1', data: allow.callback_data, from: { id: ME }, message: { message_id: 9, chat: { id: ME } } } });
  await until(() => tg.texts().some(text => /Part dibuat\./.test(text)), 'final answer');
  assert.equal(calls.length, 1);
  assert.match(tg.texts().find(text => /Part dibuat\./.test(text)), /✓ roblox_execute_luau/);
  assert.ok(tg.sent.some(s => s.method === 'editMessageReplyMarkup'));
  const chat = app.ai.load(project, bot.current.chatId);
  assert.match(chat.title, /^\[telegram\] buat part merah/);
  // Follow-up in the same conversation; Tolak keeps the tool from running.
  const sentBefore = tg.sent.length;
  await bot.handle(msg('hapus semuanya'));
  const second = await until(() => tg.sent.slice(sentBefore).find(s => s.body.reply_markup?.inline_keyboard?.length), 'second approval');
  await bot.handle({ callback_query: { id: 'q2', data: second.body.reply_markup.inline_keyboard[1][0].callback_data, from: { id: ME }, message: { message_id: 10, chat: { id: ME } } } });
  await until(() => tg.texts().some(text => /Tidak jadi/.test(text)), 'answer after deny');
  assert.equal(calls.length, 1);
  assert.equal(app.ai.load(project, bot.current.chatId).messages.filter(m => m.role === 'user').length, 2);
  // Allow (the default of Direct mode on the PC) runs without a button, as in the panel.
  app.permissions.save(project, { roblox_execute_luau: 'allow' });
  turns.push(toolTurn('c3', 'roblox_execute_luau', { code: 'print(3)' }), textTurn('Langsung jalan.'));
  const third = tg.sent.length;
  await bot.handle(msg('jalankan print'));
  await until(() => tg.texts().some(text => /Langsung jalan\./.test(text)), 'answer with allow rule');
  assert.equal(calls.length, 2);
  assert.ok(!tg.sent.slice(third).some(s => s.body.reply_markup));
  // An old button no longer works.
  await bot.handle({ callback_query: { id: 'q3', data: allow.callback_data, from: { id: ME }, message: { message_id: 9, chat: { id: ME } } } });
  assert.equal(tg.sent.filter(s => s.method === 'answerCallbackQuery').at(-1).body.text, 'Permintaan ini sudah tidak berlaku.');
});

test('/batal stops a running answer and Plan mode still blocks writes', async t => {
  const root = tempRoot(t, 'tg-cancel');
  const tg = fakeTelegram(); const calls = [];
  const turns = [toolTurn('c1', 'roblox_execute_luau', { code: 'print(1)' })];
  const app = bridge(t, root, { turns, calls, telegram: tg });
  const bot = app.telegram;
  bot.setToken(BOT_TOKEN); bot.setEnabled(true);
  await bot.handle(msg(`/pair ${bot.pair().code}`));
  app.connect(project, 'studio', 'Kampung Nelayan');
  app.ai.setProvider('9router', { apiKey: 'k' }); app.ai.setDefaults('9router', 'model');
  app.permissions.save(project, { roblox_execute_luau: 'ask' });
  await bot.handle(msg('jalankan print'));
  await until(() => tg.sent.find(s => s.body.reply_markup), 'approval buttons');
  await bot.handle(msg('/status'));
  assert.match(tg.texts().at(-1), /Menunggu izin untuk roblox_execute_luau/);
  await bot.handle(msg('/batal'));
  await until(() => tg.texts().includes('Dihentikan.') && tg.texts().filter(x => /Dihentikan\./.test(x)).length >= 2, 'cancelled answer');
  assert.equal(calls.length, 0);
  await bot.handle(msg('/batal'));
  assert.match(tg.texts().at(-1), /Tidak ada jawaban yang berjalan/);
  // Plan mode: the write is refused without asking.
  app.ai.setMode('plan');
  turns.push(toolTurn('c2', 'roblox_execute_luau', { code: 'print(2)' }), textTurn('Rencana saja.'));
  const count = tg.sent.length;
  await bot.handle(msg('/baru'));
  await bot.handle(msg('buat rencana'));
  await until(() => tg.texts().some(text => /Rencana saja\./.test(text)), 'plan answer');
  assert.ok(!tg.sent.slice(count).some(s => s.body.reply_markup));
  assert.equal(calls.length, 0);
});

test('the bot polls Telegram only while enabled and stops on a revoked token without leaking it', async t => {
  const root = tempRoot(t, 'tg-loop');
  const tg = fakeTelegram();
  const app = bridge(t, root, { telegram: tg });
  await app.listen(0);
  app.telegram.setToken(BOT_TOKEN);
  app.telegram.setEnabled(true);
  await until(() => app.telegram.status().bot === '@pronesia_test_bot', 'getMe');
  const { code } = app.telegram.pair();
  tg.push(msg(`/pair ${code}`));
  await until(() => app.telegram.config().chatId === ME, 'pairing through getUpdates');
  app.telegram.setEnabled(false);
  await until(() => !app.telegram.loop, 'loop stopped');
  // Revoked token: the loop ends and the error does not contain the token.
  const root2 = tempRoot(t, 'tg-401');
  const bad = fakeTelegram({ fail: 401 });
  const app2 = bridge(t, root2, { telegram: bad });
  await app2.listen(0);
  app2.telegram.setToken(BOT_TOKEN); app2.telegram.setEnabled(true);
  await until(() => app2.telegram.status().lastError && !app2.telegram.loop, 'stop on 401');
  assert.match(app2.telegram.status().lastError, /Unauthorized/);
  assert.ok(!app2.telegram.status().lastError.includes(BOT_TOKEN));
});

test('long answers are split under the Telegram limit', () => {
  const long = Array.from({ length: 300 }, (_, i) => `baris ${i} ${'x'.repeat(30)}`).join('\n');
  const parts = splitMessage(long, 1000);
  assert.ok(parts.length > 1);
  assert.ok(parts.every(p => p.length <= 1000));
  assert.equal(parts.join('\n'), long);
  assert.deepEqual(splitMessage(''), []);
});

test('pronesia telegram sets the token from stdin and prints a pairing code, over HTTP', async t => {
  const root = tempRoot(t, 'tg-cli');
  const tg = fakeTelegram();
  const app = bridge(t, root, { telegram: tg });
  const url = await app.listen(0);
  const env = { PRONESIA_BRIDGE_URL: url, PRONESIA_TOKEN: app.store.token };
  const io = stdin => { const out = []; const err = []; return { out, err, stdout: { write: s => out.push(s) }, stderr: { write: s => err.push(s) }, stdin, env }; };
  let s = io(null);
  assert.equal(await runTelegram(['status'], s), 0);
  assert.match(s.out.join(''), /Bot: mati[\s\S]*Token: belum diisi[\s\S]*HP: belum dipasangkan/);
  s = io(Readable.from([`${BOT_TOKEN}\n`]));
  assert.equal(await runTelegram(['token'], s), 0);
  assert.match(s.out.join(''), /Token disimpan/);
  assert.ok(!s.out.join('').includes(BOT_TOKEN));
  s = io(null);
  assert.equal(await runTelegram(['pair'], s), 1);
  assert.match(s.err.join(''), /Nyalakan bot dulu/);
  s = io(null);
  assert.equal(await runTelegram(['on'], s), 0);
  assert.match(s.out.join(''), /pronesia telegram pair/);
  s = io(null);
  assert.equal(await runTelegram(['pair'], s), 0);
  assert.match(s.out.join(''), /\/pair \d{6}/);
  s = io(null);
  assert.equal(await runTelegram(['token', 'extra'], s), 1);
  assert.match(s.err.join(''), /Pemakaian/);
  // The token is never accepted on the command line.
  s = io(null);
  assert.equal(await runTelegram([BOT_TOKEN], s), 1);
});

// Terminal palsu dengan bentuk yang sama dengan Terminals (Windows ConPTY tidak ada di Linux CI).
function fakeTerminals(app) {
  const screen = { revision: 0, text: 'PS C:\\Kampung> ', snapshot() { return { text: this.text, revision: this.revision }; } };
  const sent = [];
  const terminal = { id: 'term1', project, session: 'studio', shell: 'powershell', status: 'running', screen };
  const write = value => { sent.push(value); screen.text += value === '\r' ? '\n' : value; screen.revision++; };
  app.terminals = {
    items: new Map(),
    open(p, session, shell) { app.session(p, session); terminal.shell = shell; terminal.status = 'running'; this.items.set(terminal.id, terminal); return { id: terminal.id, shell, status: 'running' }; },
    async submit(p, session, id, value) { assert.equal(id, terminal.id); write(value); write('\r'); setTimeout(() => { screen.text += 'hasil perintah\nPS C:\\Kampung> '; screen.revision++; }, 30); return { sent: true }; },
    async input(p, session, id, value) { assert.equal(id, terminal.id); write(value); return { sent: true }; },
    close(t) { t.status = 'closed'; },
    closeSession() {},
  };
  return { sent, terminal };
}

test('the terminal works from the phone: shared shell, keys, CLI slash commands pass through', async t => {
  const root = tempRoot(t, 'tg-term');
  const tg = fakeTelegram();
  const app = bridge(t, root, { telegram: tg });
  const bot = app.telegram; bot.settleQuietMs = 80; bot.settleMaxMs = 1000;
  bot.setToken(BOT_TOKEN); bot.setEnabled(true);
  await bot.handle(msg(`/pair ${bot.pair().code}`));
  await bot.handle(msg('/layar'));
  assert.match(tg.texts().at(-1), /No place is connected/);
  app.connect(project, 'studio', 'Kampung Nelayan');
  const term = fakeTerminals(app);
  await bot.handle(msg('/layar'));
  assert.match(tg.texts().at(-1), /Terminal belum dibuka/);
  await bot.handle(msg('/terminal cmd'));
  assert.match(tg.texts().at(-2), /Terminal cmd terbuka di Kampung Nelayan/);
  const screen = tg.sent.at(-1);
  assert.equal(screen.body.parse_mode, 'HTML');
  assert.match(screen.body.text, /^<pre>PS C:\\Kampung&gt;<\/pre>$/);
  assert.equal(screen.body.reply_markup.inline_keyboard[0][1].text, 'Ctrl+C');
  // Plain text and a CLI's own slash command go to the terminal; the screen comes back after it settles.
  await bot.handle(msg('dir'));
  assert.match(tg.texts().at(-1), /dir[\s\S]*hasil perintah/);
  await bot.handle(msg('/compact'));
  assert.ok(term.sent.includes('/compact'));
  // Bot commands still work in terminal mode.
  await bot.handle(msg('/status'));
  assert.match(tg.texts().at(-1), /Pesan biasa ke: terminal/);
  // Keys from the button row, from the paired chat only.
  await bot.handle({ callback_query: { id: 'k0', data: 'tk:ctrlc', from: { id: STRANGER }, message: { message_id: 3, chat: { id: STRANGER } } } });
  assert.ok(!term.sent.includes('\x03'));
  await bot.handle({ callback_query: { id: 'k1', data: 'tk:ctrlc', from: { id: ME }, message: { message_id: 3, chat: { id: ME } } } });
  assert.ok(term.sent.includes('\x03'));
  await bot.handle({ callback_query: { id: 'k2', data: 'tk:rm', from: { id: ME }, message: { message_id: 3, chat: { id: ME } } } });
  assert.equal(tg.sent.filter(s => s.method === 'answerCallbackQuery').at(-1).body.text, 'Tombol tidak dikenal');
  // HTML in the screen is escaped.
  term.terminal.screen.text += '<b>x</b> & y'; term.terminal.screen.revision++;
  await bot.handle(msg('/layar'));
  assert.match(tg.sent.at(-1).body.text, /&lt;b&gt;x&lt;\/b&gt; &amp; y/);
  await bot.handle(msg('/ai'));
  assert.match(tg.texts().at(-1), /agen AI/);
  await bot.handle(msg('/tutup'));
  assert.equal(term.terminal.status, 'closed');
});

test('settings, review changes and documents are available from the phone', async t => {
  const root = tempRoot(t, 'tg-settings');
  const tg = fakeTelegram();
  const app = bridge(t, root, { telegram: tg });
  const bot = app.telegram;
  bot.setToken(BOT_TOKEN); bot.setEnabled(true);
  await bot.handle(msg(`/pair ${bot.pair().code}`));
  app.connect(project, 'studio', 'Kampung Nelayan');
  // Mode and model.
  await bot.handle(msg('/mode review'));
  assert.equal(app.ai.mode(), 'review');
  await bot.handle(msg('/mode cepat'));
  assert.match(tg.texts().at(-1), /Mode must be/);
  await bot.handle(msg('/model 9router gpt-x'));
  assert.equal(app.ai.config().defaults.model, 'gpt-x');
  await bot.handle(msg('/model'));
  assert.match(tg.texts().at(-1), /Model sekarang: 9router gpt-x[\s\S]*tidak lewat Telegram/);
  // Tool permission rules of the place.
  await bot.handle(msg('/izin run_luau deny'));
  assert.deepEqual(app.permissions.rules(project), { run_luau: 'deny' });
  await bot.handle(msg('/izin'));
  assert.match(tg.texts().at(-1), /run_luau: deny/);
  await bot.handle(msg('/izin run_luau hapus'));
  assert.deepEqual(app.permissions.rules(project), {});
  // A pending Review change, applied with its button (document changes are saved by the bridge itself).
  app.proposals.set('p1', { project, session: 'studio', status: 'pending', kind: 'update_document', docName: 'Catatan', reason: 'Tambah catatan', expectedSource: '', source: '# Catatan\nhalo' });
  await bot.handle(msg('/perubahan'));
  const card = tg.sent.at(-1);
  assert.match(card.body.text, /update_document: Catatan\nTambah catatan/);
  await bot.handle({ callback_query: { id: 'c1', data: card.body.reply_markup.inline_keyboard[0][0].callback_data, from: { id: ME }, message: { message_id: 4, chat: { id: ME } } } });
  assert.equal(app.proposals.get('p1').status, 'applied');
  await bot.handle({ callback_query: { id: 'c2', data: card.body.reply_markup.inline_keyboard[0][0].callback_data, from: { id: ME }, message: { message_id: 4, chat: { id: ME } } } });
  assert.equal(tg.sent.filter(s => s.method === 'answerCallbackQuery').at(-1).body.text, 'Perubahan ini sudah tidak menunggu.');
  await bot.handle(msg('/perubahan'));
  assert.match(tg.texts().at(-1), /Tidak ada perubahan yang menunggu/);
  // Documents.
  await bot.handle(msg('/docs'));
  assert.match(tg.texts().at(-1), /Catatan/);
  await bot.handle(msg('/doc catat'));
  assert.match(tg.texts().at(-1), /^Catatan\.md\n\n# Catatan\nhalo/);
  await bot.handle(msg('/doc tidak ada'));
  assert.match(tg.texts().at(-1), /tidak ada/);
  // Restart goes through the bridge's own restart.
  let restarted = false; app.onRestart = () => { restarted = true; };
  await bot.handle(msg('/restart'));
  await until(() => restarted, 'restart');
});

test('terminal output reaches the phone live: one message is edited, a new one after a quiet spell, and it stops on close', async t => {
  const root = tempRoot(t, 'tg-live');
  const tg = fakeTelegram();
  // Telegram's flood limit once on an edit: the bot waits for retry_after instead of hammering.
  let limited = 0;
  const fetch = tg.fetch;
  tg.fetch = async (url, request) => {
    if (url.endsWith('/editMessageText') && limited === 1) { limited++; return new Response(JSON.stringify({ ok: false, error_code: 429, description: 'Too Many Requests: retry after 1', parameters: { retry_after: 1 } }), { status: 429 }); }
    return fetch(url, request);
  };
  const app = bridge(t, root, { telegram: tg });
  const bot = app.telegram; bot.settleQuietMs = 30; bot.settleMaxMs = 300;
  bot.liveTickMs = 20; bot.liveEditMs = 60; bot.liveNewMessageMs = 400;
  bot.setToken(BOT_TOKEN); bot.setEnabled(true);
  await bot.handle(msg(`/pair ${bot.pair().code}`));
  app.connect(project, 'studio', 'Kampung Nelayan');
  const term = fakeTerminals(app);
  const screen = term.terminal.screen;
  const out = text => { screen.text += text; screen.revision++; };
  const edits = () => tg.sent.filter(s => s.method === 'editMessageText');
  await bot.handle(msg('/terminal'));
  const first = tg.sent.filter(s => s.method === 'sendMessage').length;
  const screenId = tg.sent.length; // message_id the fake gave the screen message
  // Output that arrives later (an AI CLI answering, or someone typing in Studio) edits the screen message.
  out('claude\nMenjawab baris 1');
  const edit = await until(() => edits().find(e => /Menjawab baris 1/.test(e.body.text)), 'live edit');
  assert.equal(edit.body.message_id, screenId);
  assert.equal(edit.body.parse_mode, 'HTML');
  assert.equal(edit.body.reply_markup.inline_keyboard[0][1].text, 'Ctrl+C');
  // A burst of output is batched: far fewer edits than screen changes.
  const before = edits().length;
  for (let i = 2; i <= 30; i++) { out(`\nbaris ${i}`); await new Promise(r => setTimeout(r, 5)); }
  await until(() => edits().some(e => /baris 30/.test(e.body.text)), 'batched edit');
  assert.ok(edits().length - before < 10, `burst was batched (${edits().length - before} edits)`);
  // Flood limit: the next edit is refused once, then retried after retry_after.
  limited = 1;
  out('\nsetelah batas');
  await until(() => limited === 2, '429 returned');
  await new Promise(r => setTimeout(r, 300));
  assert.ok(!edits().some(e => /setelah batas/.test(e.body.text)), 'waits for retry_after');
  await until(() => edits().some(e => /setelah batas/.test(e.body.text)), 'edit after retry_after', 3000);
  // After a quiet spell, new output comes as a new message so the phone notifies.
  await new Promise(r => setTimeout(r, 450));
  out('\nJawaban akhir AI');
  await until(() => tg.sent.filter(s => s.method === 'sendMessage').length > first && /Jawaban akhir AI/.test(tg.sent.filter(s => s.method === 'sendMessage').at(-1).body.text), 'new message after quiet');
  // /ai stops the live screen.
  await bot.handle(msg('/ai'));
  const count = tg.sent.length;
  out('\ntidak dikirim');
  await new Promise(r => setTimeout(r, 150));
  assert.equal(tg.sent.slice(count).filter(s => /tidak dikirim/.test(s.body.text || '')).length, 0);
  // Back to the terminal; the terminal is closed from Studio: the phone hears it once and the bot stops watching.
  await bot.handle(msg('/terminal'));
  term.terminal.status = 'closed';
  await until(() => tg.texts().some(text => /Terminal ditutup/.test(text)), 'closed notice');
  assert.equal(bot.live, null);
  assert.equal(bot.current.input, 'ai');
  await new Promise(r => setTimeout(r, 100));
  assert.equal(tg.texts().filter(text => /Terminal ditutup/.test(text)).length, 1);
});

test('the screen message stays under Telegram\'s length limit after HTML escaping', () => {
  const html = screenHtml(Array.from({ length: 45 }, () => '&'.repeat(150)).join('\n'));
  assert.ok(html.length <= MESSAGE_LIMIT, `length ${html.length}`);
  assert.match(html, /^<pre>(&amp;)+/);
  assert.equal(screenHtml('a < b'), '<pre>a &lt; b</pre>');
});

// Gambar palsu: isi berganti hanya saat tes memanggil change().
function fakeCapture() {
  let n = 1; const titles = [];
  const capture = async title => { titles.push(title); if (capture.fail) throw new Error(capture.fail); return { image: Buffer.from(`jpeg-${n}`), title: `${title} - Roblox Studio` }; };
  capture.change = () => { n++; }; capture.titles = titles;
  return capture;
}

test('/foto sends a picture of the Studio window to the paired chat only', async t => {
  const root = tempRoot(t, 'tg-shot');
  const tg = fakeTelegram();
  const app = bridge(t, root, { telegram: tg });
  const bot = app.telegram; const capture = fakeCapture(); bot.capture = capture;
  bot.setToken(BOT_TOKEN); bot.setEnabled(true);
  await bot.handle(msg(`/pair ${bot.pair().code}`));
  app.connect(project, 'studio', 'Kampung Nelayan');
  // Someone else's chat gets nothing and no picture is taken.
  await bot.handle(msg('/foto', { chat: STRANGER }));
  assert.equal(capture.titles.length, 0);
  await bot.handle(msg('/foto'));
  const photo = tg.sent.at(-1);
  assert.equal(photo.method, 'sendPhoto');
  assert.equal(capture.titles.at(-1), 'Kampung Nelayan', 'the window of the chosen place is asked for');
  assert.equal(photo.body.chat_id, String(ME));
  assert.ok(photo.body.photo instanceof Blob);
  assert.equal(Buffer.from(await photo.body.photo.arrayBuffer()).toString(), 'jpeg-1');
  assert.match(photo.body.caption, /^Kampung Nelayan - Roblox Studio · /);
  assert.deepEqual(JSON.parse(photo.body.reply_markup).inline_keyboard[0].map(b => b.callback_data), ['fs:now', 'fs:auto']);
  // "Perbarui" replaces the same photo instead of sending a new one.
  capture.change();
  await bot.handle({ callback_query: { id: 's1', data: 'fs:now', from: { id: ME }, message: { message_id: 50, chat: { id: ME } } } });
  const edit = tg.sent.at(-1);
  assert.equal(edit.method, 'editMessageMedia');
  assert.equal(edit.body.message_id, '50');
  assert.equal(JSON.parse(edit.body.media).media, 'attach://shot');
  assert.equal(Buffer.from(await edit.body.shot.arrayBuffer()).toString(), 'jpeg-2');
  // A stranger's button press takes no picture.
  const taken = capture.titles.length;
  await bot.handle({ callback_query: { id: 's2', data: 'fs:now', from: { id: STRANGER }, message: { message_id: 50, chat: { id: STRANGER } } } });
  assert.equal(capture.titles.length, taken);
  // A capture problem is told in the chat.
  capture.fail = 'Roblox Studio tidak terbuka di PC.';
  await bot.handle(msg('/foto'));
  assert.equal(tg.texts().at(-1), 'Roblox Studio tidak terbuka di PC.');
});

test('/foto auto edits one photo only when the picture changes, waits on flood limits, and stops by itself', async t => {
  const root = tempRoot(t, 'tg-shot-auto');
  const tg = fakeTelegram();
  let limited = 0; const fetch = tg.fetch;
  tg.fetch = async (url, request) => {
    if (url.endsWith('/editMessageMedia') && limited === 1) { limited++; return new Response(JSON.stringify({ ok: false, error_code: 429, description: 'Too Many Requests: retry after 1', parameters: { retry_after: 1 } }), { status: 429 }); }
    return fetch(url, request);
  };
  const app = bridge(t, root, { telegram: tg });
  const bot = app.telegram; const capture = fakeCapture(); bot.capture = capture;
  bot.shotUnitMs = 20; // 3 "detik" = 60 ms
  bot.setToken(BOT_TOKEN); bot.setEnabled(true);
  await bot.handle(msg(`/pair ${bot.pair().code}`));
  app.connect(project, 'studio', 'Kampung Nelayan');
  const media = () => tg.sent.filter(s => s.method === 'editMessageMedia');
  await bot.handle(msg('/foto auto 1'));
  const photo = tg.sent.filter(s => s.method === 'sendPhoto').at(-1);
  assert.match(photo.body.caption, /Diperbarui otomatis tiap 3 detik, berhenti sendiri dalam 10 menit/, 'the interval is kept at 3 seconds or more');
  assert.deepEqual(JSON.parse(photo.body.reply_markup).inline_keyboard[0].map(b => b.callback_data), ['fs:now', 'fs:stop']);
  // Same picture: nothing is sent again.
  await until(() => capture.titles.length >= 4, 'auto captures');
  assert.equal(media().length, 0);
  capture.change();
  const edit = await until(() => media().at(-1), 'auto edit');
  assert.equal(edit.body.message_id, String(tg.sent.indexOf(photo) + 1));
  // Flood limit: the next edit waits retry_after.
  limited = 1; capture.change();
  await until(() => limited === 2, '429');
  const afterLimit = media().length;
  await new Promise(r => setTimeout(r, 400));
  assert.equal(media().length, afterLimit, 'waits for retry_after');
  await until(() => media().length > afterLimit, 'edit after retry_after', 3000);
  // The Berhenti button stops it.
  await bot.handle({ callback_query: { id: 'a1', data: 'fs:stop', from: { id: ME }, message: { message_id: 1, chat: { id: ME } } } });
  assert.equal(bot.shot.auto, null);
  const stopped = capture.titles.length;
  await new Promise(r => setTimeout(r, 200));
  assert.equal(capture.titles.length, stopped);
  // It also stops by itself after the time limit.
  bot.shotAutoMs = 150;
  await bot.handle(msg('/foto auto'));
  await until(() => tg.sent.some(s => s.method === 'editMessageCaption' && /berhenti setelah 10 menit/.test(s.body.caption)), 'auto stops by itself');
  assert.equal(bot.shot.auto, null);
  // A capture problem stops it with a message.
  bot.shotAutoMs = 60000;
  await bot.handle(msg('/foto auto 3'));
  capture.fail = 'Jendela Studio sedang di-minimize. Buka lagi jendelanya di PC.';
  await until(() => tg.texts().some(text => /Pembaruan otomatis berhenti: Jendela Studio sedang di-minimize/.test(text)), 'stops on capture error');
  assert.equal(bot.shot.auto, null);
  capture.fail = null;
  await bot.handle(msg('/foto stop'));
  assert.equal(tg.texts().at(-1), 'Tidak ada pembaruan otomatis yang berjalan.');
});

// Proses PowerShell palsu: menulis JPEG ke -Out lalu mencetak baris hasil.
function fakeSpawn(result, seen) {
  return (command, args) => {
    seen.push({ command, args });
    const child = new EventEmitter(); child.stdout = new EventEmitter(); child.kill = () => {};
    setImmediate(() => {
      const out = args[args.indexOf('-Out') + 1];
      if (result.startsWith('OK:')) fs.writeFileSync(out, 'jpeg-bytes');
      child.stdout.emit('data', Buffer.from(`noise\r\n${result}\r\n`));
      child.emit('close', 0);
    });
    return child;
  };
}

test('captureStudio runs the window-only capture script and cleans up its file', async t => {
  const root = tempRoot(t, 'shot-script');
  await assert.rejects(captureStudio({ root, platform: 'linux' }), /hanya bisa di Windows/);
  const seen = [];
  const shot = await captureStudio({ root, title: 'Kampung "Nelayan"', platform: 'win32', spawnFn: fakeSpawn('OK:Kampung Nelayan - Roblox Studio', seen) });
  assert.equal(shot.image.toString(), 'jpeg-bytes');
  assert.equal(shot.title, 'Kampung Nelayan - Roblox Studio');
  const { args } = seen[0];
  assert.equal(args[args.indexOf('-File') + 1], CAPTURE_SCRIPT);
  assert.equal(Buffer.from(args[args.indexOf('-TitleBase64') + 1], 'base64').toString(), 'Kampung "Nelayan"', 'the title travels as base64, not as shell text');
  assert.deepEqual(fs.readdirSync(path.join(root, 'tmp')), [], 'the picture file is removed after reading');
  await assert.rejects(captureStudio({ root, platform: 'win32', spawnFn: fakeSpawn('ERROR:Roblox Studio tidak terbuka di PC.', []) }), /^Error: Roblox Studio tidak terbuka di PC\.$/);
  // The script captures only the Studio window, never the whole screen.
  const script = fs.readFileSync(CAPTURE_SCRIPT, 'utf8');
  assert.match(script, /\r\n/);
  assert.match(script, /Get-Process -Name 'RobloxStudioBeta'/);
  assert.match(script, /PrintWindow\(\$handle, \$hdc, 2\)/);
  assert.doesNotMatch(script, /CopyFromScreen|PrimaryScreen|VirtualScreen/);
});
