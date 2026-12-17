// telegram.mjs
// `pronesia telegram ...`: mengatur bot Telegram bridge dari PC ini. Token bot dibaca dari prompt atau stdin,
// bukan dari argumen, supaya tidak tersimpan di riwayat terminal.
import readline from 'node:readline';
import { bridgeUrl, connectionToken, post } from './ask.mjs';

export const TELEGRAM_USAGE = `Pemakaian:
  pronesia telegram            status bot
  pronesia telegram token      isi token bot dari BotFather (ditanya, atau lewat stdin)
  pronesia telegram on | off   nyalakan atau matikan bot
  pronesia telegram pair       buat kode 6 angka, lalu kirim /pair <kode> ke bot dari HP
  pronesia telegram unpair     lepaskan HP yang terpasang`;

async function readToken(stdin, out) {
  if (stdin && !stdin.isTTY) {
    let data = ''; for await (const chunk of stdin) { data += chunk; if (data.length > 500) break; }
    return data.trim();
  }
  const rl = readline.createInterface({ input: stdin || process.stdin, output: out });
  try { return (await new Promise(resolve => rl.question('Tempel token bot dari BotFather: ', resolve))).trim(); } finally { rl.close(); }
}

export function describe(status) {
  const lines = [
    `Bot: ${status.enabled ? (status.running ? 'menyala' : 'menyala, belum tersambung ke Telegram') : 'mati'}${status.bot ? ` (${status.bot})` : ''}`,
    `Token: ${status.hasToken ? 'sudah diisi' : 'belum diisi'}`,
    `HP: ${status.paired ? `terpasang${status.userName ? ` (${status.userName})` : ''}` : 'belum dipasangkan'}`,
  ];
  if (status.pairing) lines.push(`Kode pasangan aktif sampai ${new Date(status.pairing.expiresAt).toLocaleTimeString()}`);
  if (status.lastError) lines.push(`Galat terakhir: ${status.lastError}`);
  return lines.join('\n');
}

// io: { stdout, stderr, stdin, env, fetch } supaya tes bisa menjalankannya di dalam proses.
export async function runTelegram(args, io = {}) {
  const out = io.stdout || process.stdout; const err = io.stderr || process.stderr; const env = io.env || process.env; const fetchImpl = io.fetch || fetch;
  const [sub = 'status', ...rest] = args;
  const known = ['status', 'token', 'on', 'off', 'pair', 'unpair'];
  if (!known.includes(sub) || rest.length) { err.write(`${TELEGRAM_USAGE}\n`); return 1; }
  try {
    const url = bridgeUrl(env); const token = await connectionToken(url, env, fetchImpl);
    const call = (route, body = {}) => post(url, token, route, body, fetchImpl);
    if (sub === 'status') { out.write(`${describe(await call('/telegram'))}\n`); return 0; }
    if (sub === 'token') {
      const value = await readToken(io.stdin === undefined ? process.stdin : io.stdin, out);
      if (!value) { err.write('Token kosong, tidak ada yang diubah.\n'); return 1; }
      const status = await call('/telegram/token', { token: value });
      out.write(`Token disimpan di PC ini.\n${describe(status)}\n${status.enabled ? '' : 'Nyalakan dengan: pronesia telegram on\n'}`);
      return 0;
    }
    if (sub === 'on' || sub === 'off') {
      const status = await call('/telegram/enable', { enabled: sub === 'on' });
      out.write(`${describe(status)}\n${sub === 'on' && !status.paired ? 'Pasangkan HP dengan: pronesia telegram pair\n' : ''}`);
      return 0;
    }
    if (sub === 'pair') {
      const { code, expiresAt } = await call('/telegram/pair');
      out.write(`Kirim pesan ini ke bot dari HP dalam 10 menit (sampai ${new Date(expiresAt).toLocaleTimeString()}):\n\n  /pair ${code}\n\nKode hanya berlaku sekali. Jangan bagikan ke orang lain.\n`);
      return 0;
    }
    const status = await call('/telegram/unpair');
    out.write(`HP dilepas. Bot tidak menerima perintah sampai dipasangkan lagi.\n${describe(status)}\n`);
    return 0;
  } catch (error) { err.write(`${error.message}\n`); return 1; }
}
