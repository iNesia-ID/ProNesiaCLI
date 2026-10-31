import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = process.env.PRONESIA_DATA || path.resolve(here, '..', '.pronesia');
fs.mkdirSync(root, { recursive: true });
const log = message => { try { fs.appendFileSync(path.join(root, 'supervisor.log'), `${new Date().toISOString()} ${message}\n`); } catch { /* ignore */ } };

let child = null; let stopping = false; let crashes = []; let reloadTimer = null; let reloading = false;

function start() {
  const out = fs.openSync(path.join(root, 'bridge.log'), 'a'); const err = fs.openSync(path.join(root, 'bridge-error.log'), 'a');
  child = spawn(process.execPath, [path.join(here, 'server.mjs')], { cwd: path.resolve(here, '..'), windowsHide: true,
    stdio: ['ignore', out, err], env: { ...process.env, PRONESIA_DATA: root, PRONESIA_SUPERVISED: '1' } });
  fs.closeSync(out); fs.closeSync(err);
  log(`bridge started pid ${child.pid}`);
  child.on('exit', code => {
    child = null;
    log(`bridge exited with code ${code}`);
    if (stopping || (code === 0 && !reloading)) { log('supervisor stopping'); process.exit(0); }
    const planned = reloading || code === 75; reloading = false;
    if (!planned) {
      const now = Date.now(); crashes = crashes.filter(at => now - at < 60000); crashes.push(now);
      // Back off when the bridge keeps crashing (e.g. broken edit); file changes still trigger a retry.
      if (crashes.length >= 5) { log('crashing repeatedly; waiting 30 s'); setTimeout(start, 30000); return; }
    }
    setTimeout(start, 300);
  });
}

function reload(reason) {
  clearTimeout(reloadTimer);
  reloadTimer = setTimeout(() => {
    log(`reloading: ${reason}`);
    if (!child) { start(); return; }
    reloading = true; crashes = [];
    // Graceful restart closes terminals cleanly; force-kill only if the bridge does not answer.
    const current = child;
    const force = setTimeout(() => { if (child === current && current) current.kill(); }, 4000);
    let token = '';
    try { token = fs.readFileSync(path.join(root, 'connection-token.txt'), 'utf8').trim(); } catch { /* use kill */ }
    const port = Number(process.env.PRONESIA_PORT || 38471);
    fetch(`http://127.0.0.1:${port}/restart`, { method: 'POST', headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' },
      body: '{}', signal: AbortSignal.timeout(2000) }).catch(() => { clearTimeout(force); if (child === current && current) current.kill(); });
  }, 800);
}

try {
  fs.watch(here, (event, file) => { if (file && file.endsWith('.mjs') && file !== 'supervisor.mjs') reload(`${file} changed`); });
} catch (error) { log(`file watch unavailable: ${error.message}`); }

const shutdown = () => { stopping = true; if (child) child.kill(); else process.exit(0); };
process.on('SIGINT', shutdown); process.on('SIGTERM', shutdown);
fs.writeFileSync(path.join(root, 'supervisor.pid'), String(process.pid));
start();
