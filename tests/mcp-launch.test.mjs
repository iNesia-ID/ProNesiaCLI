import test from 'node:test';
import assert from 'node:assert/strict';
import { cmdArg, windowsSpawnSpec } from '../bridge/mcphub.mjs';

test('Windows MCP launchers escape cmd.exe metacharacters', () => {
 const npx = windowsSpawnSpec('npx', ['-y', 'pkg', 'a & calc.exe', '"x"|y'], { ComSpec: 'cmd.exe' }, () => 'C:\\Program Files\\nodejs\\npx\r\nC:\\Program Files\\nodejs\\npx.cmd\r\n');
 assert.equal(npx.command, 'cmd.exe');
 assert.deepEqual(npx.args.slice(0, 3), ['/d', '/s', '/c']);
 assert.equal(npx.options.windowsVerbatimArguments, true);
 const line = npx.args[3];
 assert.ok(line.startsWith('"C:\\Program^ Files\\nodejs\\npx.cmd '));
 assert.ok(!/[^^]&/.test(line) && !/[^^]\|/.test(line), line);
 assert.equal(cmdArg('a&b', false), '^"a^&b^"');
 assert.equal(cmdArg('a&b', true), '^^^"a^^^&b^^^"');
 const exe = windowsSpawnSpec('uvx', ['tool'], {}, () => 'C:\\bin\\uvx.exe\r\n');
 assert.deepEqual(exe, { command: 'C:\\bin\\uvx.exe', args: ['tool'], options: {} });
 assert.throws(() => windowsSpawnSpec('missing', [], {}, () => ''), /not found/);
});
