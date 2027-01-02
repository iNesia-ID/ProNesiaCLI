// CLI AI tiruan untuk tes bot Telegram: layar penuh gerak (spinner, penghitung waktu, kotak ketik) seperti Claude
// Code, dengan hook dari berkas --settings. Kata di pesan menentukan kelakuannya:
//   LAMA   menjawab setelah 8 detik     IZIN   minta izin menjalankan perintah
//   TANYA  pertanyaan berpilihan        /model daftar pilihan di layar      /exit  keluar
// --tanpa-kabar: hook tidak dipakai (CLI yang tidak bisa mengabari). Seperti Codex, Enter yang datang menempel pada teks dianggap baris baru, bukan kirim.
import { readFileSync } from 'node:fs';

const at = process.argv.indexOf('--settings');
const hooks = at > 0 && !process.argv.includes('--tanpa-kabar') ? JSON.parse(readFileSync(process.argv[at + 1], 'utf8')).hooks : {};
const log = ['CLI Tiruan v1'];
let draft = '';
let typed = 0;
let busy = null;
let dialog = null;
let queue = [];
let held = null;
let frame = 0;
const out = (s) => process.stdout.write(s);

async function hook(name, body, signal) {
  const spec = hooks[name]?.[0]?.hooks?.[0];
  if (!spec) return {};
  const headers = { 'content-type': 'application/json' };
  for (const [k, v] of Object.entries(spec.headers ?? {})) headers[k] = v.replace(/\$(\w+)/g, (_, n) => process.env[n] ?? '');
  try {
    const r = await fetch(spec.url, { method: 'POST', headers, body: JSON.stringify({ hook_event_name: name, ...body }), signal });
    return await r.json();
  } catch {
    return {};
  }
}

function draw() {
  const line = '─'.repeat(60);
  const rows = [...log.slice(-14), ''];
  if (busy) rows.push(`${'·✢✳✶✻✽'[frame++ % 6]} Memikirkan… (${((Date.now() - busy.start) / 1000).toFixed(1)}s · ↓ ${frame * 3} tokens)`, '  ⎿  Tip: Tekan Esc untuk berhenti', '');
  if (dialog) {
    rows.push(line, `  ${dialog.title}`, '');
    dialog.options.forEach((o, i) => rows.push(`  ${i === dialog.at ? '❯' : ' '} ${i + 1}. ${o}`));
    rows.push('', '  ↑/↓ to navigate · enter to select · esc to cancel');
    out(`\x1b[H\x1b[2J${rows.join('\r\n')}`);
  } else {
    rows.push(line, `❯ ${draft.replace(/\n/g, ' ')}`);
    out(`\x1b[H\x1b[2J${rows.join('\r\n')}\r\n${line}\r\n  ? for shortcuts${busy ? ' · esc to interrupt' : ''}\x1b[2A\x1b[${3 + draft.length}G`);
  }
}

function choose(title, options) {
  return new Promise((done) => {
    dialog = { title, options, at: 0, done: (v) => { dialog = null; draw(); done(v); } };
    draw();
  });
}

/// Izin: hook (HP) dan dialog di layar berlomba, yang duluan berlaku.
async function permission(tool_name, tool_input, title, options) {
  const gone = new AbortController();
  const screen = choose(title, options);
  const mine = dialog;
  const phone = hook('PermissionRequest', { tool_name, tool_input, permission_suggestions: [] }, gone.signal).then((r) => r.hookSpecificOutput?.decision ?? new Promise(() => {}));
  const result = await Promise.race([phone, screen]);
  gone.abort();
  if (dialog === mine) dialog = null;
  draw();
  return result;
}

async function turn(prompts) {
  const text = prompts.join('\n');
  const me = (busy = { start: Date.now(), stop: null });
  const stopped = new Promise((r) => (me.stop = () => r('stop')));
  const wait = (ms) => Promise.race([new Promise((r) => setTimeout(r, ms)), stopped]);
  await hook('PreToolUse', { tool_name: 'Read', tool_input: { file_path: 'src/Toko.lua' } });
  let answer = `Selesai: **${text.replace(/\n/g, ' ')}**`;
  let end = await wait(text.includes('LAMA') ? 8000 : 400);
  if (end !== 'stop' && text.includes('IZIN')) {
    const r = await permission('Bash', { command: 'npm test' }, 'Jalankan npm test?', ['Yes', 'No']);
    if (r === null) end = 'stop';
    else answer = (r.behavior ?? (r === 0 ? 'allow' : 'deny')) === 'allow' ? 'Tes lulus.' : 'Oke, tidak jadi.';
  }
  if (end !== 'stop' && text.includes('TANYA')) {
    const question = { question: 'Warna tombolnya apa?', options: [{ label: 'Merah', description: 'Mencolok' }, { label: 'Biru' }] };
    const r = await permission('AskUserQuestion', { questions: [question] }, question.question, ['Merah', 'Biru']);
    if (r === null) end = 'stop';
    else answer = `Warnanya ${r.updatedInput?.answers?.[question.question] ?? ['Merah', 'Biru'][r]}.`;
  }
  busy = null;
  if (end === 'stop') {
    draft = text; // seperti Claude Code: pesan yang dihentikan kembali ke kotak ketik
    log.push('  ⎿  Interrupted');
    await hook('Interrupt', {});
  } else {
    log.push(`● ${answer}`, `✻ Cooked for 1s · done 9:41 AM`);
    await hook('Stop', { last_assistant_message: answer, background_tasks: [] });
  }
  draw();
  if (queue.length) turn(queue.splice(0));
}

async function submit() {
  const text = draft.trim();
  draft = '';
  if (!text) return draw();
  log.push(`❯ ${text.replace(/\n/g, ' ')}`);
  if (text === '/exit') {
    await hook('SessionEnd', { reason: 'prompt_input_exit' });
    out('\x1b[2J\x1b[H\x1b[?2004l');
    process.exit(0);
  }
  if (text === '/model') {
    const model = await choose('Pilih model', ['Cepat', 'Cerdas', 'Hemat']);
    if (model === 1) await choose('Seberapa teliti?', ['Biasa', 'Tinggi']);
    log.push(model === null ? '  ⎿  Model tidak diganti' : `  ⎿  Model: ${['Cepat', 'Cerdas', 'Hemat'][model]}`);
    return draw();
  }
  await hook('UserPromptSubmit', { prompt: text });
  if (busy) queue.push(text);
  else turn([text]);
}

const keys = { '\x1b[A': 'up', '\x1b[B': 'down', '\x1b': 'esc', '\r': 'enter', '\x15': 'clear', '\x7f': 'back', '\b': 'back' };
let paste = false;
function key(k) {
  if (k === '\x1b[200~' || k === '\x1b[201~') return void (paste = k === '\x1b[200~');
  const name = paste ? null : keys[k];
  if (dialog) {
    if (name === 'up') dialog.at = Math.max(0, dialog.at - 1);
    if (name === 'down') dialog.at = Math.min(dialog.options.length - 1, dialog.at + 1);
    if (name === 'enter') return dialog.done(dialog.at);
    if (name === 'esc') return dialog.done(null);
    return draw();
  }
  if (name === 'esc') return busy?.stop?.();
  if (name === 'clear') draft = '';
  else if (name === 'back') draft = draft.slice(0, -1);
  else if (name === 'enter' && Date.now() - typed > 120) return submit();
  else if (k === '\r' || k === '\n') draft += '\n';
  else if (k >= ' ') {
    draft += k;
    typed = Date.now();
  }
}

process.stdin.setRawMode(true);
process.stdin.setEncoding('utf8');
process.stdin.on('data', (data) => {
  held = (held ?? '') + data;
  for (const k of held.match(/\x1b\[200~|\x1b\[201~|\x1b\[[A-D]|[\s\S]/gu) ?? []) key(k);
  held = null;
  if (!dialog) draw();
});
out('\x1b[?2004h');
draw();
setInterval(() => busy && draw(), 120);
