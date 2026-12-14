import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const cli = fileURLToPath(new URL('../bin/pronesia.mjs', import.meta.url));
const run = (...args) => spawnSync(process.execPath, [cli, ...args], { encoding: 'utf8' });

test('CLI help and version do not launch installation', () => {
  const help = run('--help');
  assert.equal(help.status, 0);
  assert.match(help.stdout, /pronesia install/);
  const version = run('--version');
  assert.equal(version.status, 0);
  assert.match(version.stdout, /^0\.5\.12 \(build [0-9a-f]{12}\)\s*$/);
});

test('CLI rejects unknown commands and unsafe arguments before dispatch', () => {
  for (const args of [['unknown'], ['install', '--ai', '1;exit'], ['install', '--ai'], ['stop', '--no-autostart'], ['install', '-Command']]) {
    const result = run(...args);
    assert.equal(result.status, 1);
    assert.match(result.stderr, /Unknown command|Invalid option/);
  }
});

test('CLI uninstall invokes the packaged script even when the installed copy is missing', t => {
  const local = fs.mkdtempSync(path.join(os.tmpdir(), 'pronesia uninstall '));
  t.after(() => fs.rmSync(local, { recursive: true, force: true }));
  const preload = Buffer.from([
    "import { createRequire, syncBuiltinESMExports } from 'node:module';",
    "Object.defineProperty(process, 'platform', { value: 'win32' });",
    "createRequire(process.argv[1])('node:child_process').spawnSync = (command, args) => {",
    '  console.log(JSON.stringify({ command, args }));',
    '  return { status: Number(process.env.UNINSTALL_STATUS) };',
    '};',
    'syncBuiltinESMExports();',
  ].join('\n')).toString('base64');
  for (const status of [0, 1]) {
    const result = spawnSync(process.execPath, ['--import', 'data:text/javascript;base64,' + preload, cli, 'uninstall'], {
      encoding: 'utf8', env: { ...process.env, LOCALAPPDATA: local, UNINSTALL_STATUS: String(status) },
    });
    assert.equal(result.status, status, result.stderr);
    assert.deepEqual(JSON.parse(result.stdout), {
      command: 'powershell.exe',
      args: ['-NoLogo', '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File',
        fileURLToPath(new URL('../scripts/Uninstall-ProNesiaCLI.ps1', import.meta.url)),
        '-InstallRoot', path.join(local, 'ProNesiaCLI')],
    });
  }
});
