// screenshot.mjs
// Gambar jendela Roblox Studio untuk bot Telegram, lewat scripts/Capture-Studio.ps1 (Windows saja).
// Hanya jendela Studio yang diambil, bukan seluruh layar, supaya jendela lain di PC tidak ikut terkirim.
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';

export const CAPTURE_SCRIPT = fileURLToPath(new URL('../scripts/Capture-Studio.ps1', import.meta.url));
export const CAPTURE_TIMEOUT_MS = 20000;

// Hasil: { image: Buffer JPEG, title }. Galat berisi alasan yang bisa dibaca pengguna.
export async function captureStudio({ root, title = '', spawnFn = spawn, platform = process.platform, timeoutMs = CAPTURE_TIMEOUT_MS } = {}) {
  if (platform !== 'win32') throw new Error('Screenshot Studio hanya bisa di Windows.');
  const dir = path.join(root, 'tmp'); fs.mkdirSync(dir, { recursive: true });
  const out = path.join(dir, `studio-${crypto.randomBytes(6).toString('hex')}.jpg`);
  const windows = process.env.SystemRoot || 'C:\\Windows';
  const shell = path.join(windows, 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe');
  const args = ['-NoLogo', '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', CAPTURE_SCRIPT, '-Out', out,
    '-TitleBase64', Buffer.from(String(title || ''), 'utf8').toString('base64')];
  try {
    const stdout = await new Promise((resolve, reject) => {
      const child = spawnFn(shell, args, { windowsHide: true, shell: false });
      let text = '';
      const timer = setTimeout(() => { child.kill?.(); reject(new Error('Mengambil gambar Studio terlalu lama.')); }, timeoutMs); timer.unref?.();
      child.stdout?.on('data', bytes => { text += bytes.toString('utf8'); });
      child.on('error', error => { clearTimeout(timer); reject(error); });
      child.on('close', () => { clearTimeout(timer); resolve(text); });
    });
    const last = stdout.split(/\r?\n/).map(line => line.trim()).filter(Boolean).at(-1) || '';
    if (last.startsWith('ERROR:')) throw new Error(last.slice(6).trim() || 'Gagal mengambil gambar Studio.');
    if (!last.startsWith('OK:') || !fs.existsSync(out)) throw new Error('Gagal mengambil gambar Studio.');
    return { image: fs.readFileSync(out), title: last.slice(3).trim() };
  } finally { fs.rmSync(out, { force: true }); }
}
