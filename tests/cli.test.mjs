import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const cli = fileURLToPath(new URL('../bin/pronesia.mjs', import.meta.url));
const run = (...args) => spawnSync(process.execPath, [cli, ...args], { encoding: 'utf8' });

test('CLI help and version do not launch installation', () => {
  const help = run('--help');
  assert.equal(help.status, 0);
  assert.match(help.stdout, /pronesia install/);
  const version = run('--version');
  assert.equal(version.status, 0);
  assert.match(version.stdout, /^0\.5\.12\s*$/);
});

test('CLI rejects unknown commands and unsafe arguments before dispatch', () => {
  for (const args of [['unknown'], ['install', '--ai', '1;exit'], ['install', '--ai'], ['stop', '--no-autostart'], ['install', '-Command']]) {
    const result = run(...args);
    assert.equal(result.status, 1);
    assert.match(result.stderr, /Unknown command|Invalid option/);
  }
});
