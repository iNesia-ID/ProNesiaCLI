import test from 'node:test';
import assert from 'node:assert/strict';
import { AI, reviewAllows } from '../bridge/ai.mjs';
import { cmdArg, windowsSpawnSpec } from '../bridge/mcphub.mjs';

test('review mode withholds tools that run Luau or edit Studio directly', async () => {
 assert.equal(reviewAllows('run_luau'), false);
 assert.equal(reviewAllows('manage_hosted_plugin'), false);
 assert.equal(reviewAllows('roblox_execute_luau', 'execute_luau'), false);
 assert.equal(reviewAllows('propose_change'), true);
 assert.equal(reviewAllows('roblox_screen_capture', 'screen_capture'), true);
 const studio = [{ name: 'roblox_execute_luau', original: 'execute_luau' }, { name: 'roblox_screen_capture', original: 'screen_capture' }];
 const fake = { app: {} };
 const review = (await AI.prototype.finishToolset.call(fake, 'review', studio)).tools.map(t => t.name);
 for (const name of ['run_luau', 'run_custom_plugin', 'manage_hosted_plugin', 'ui_install', 'anim_build', 'roblox_execute_luau']) assert.ok(!review.includes(name), name);
 assert.ok(review.includes('propose_change') && review.includes('roblox_screen_capture'));
 const direct = (await AI.prototype.finishToolset.call(fake, 'direct', studio)).tools.map(t => t.name);
 assert.ok(direct.includes('roblox_execute_luau') && direct.includes('manage_hosted_plugin'));
 await assert.rejects(AI.prototype.runTool.call(fake, { project: 'p' }, 'review', 'run_luau', { code: 'print(1)' }), /review mode/);
});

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
