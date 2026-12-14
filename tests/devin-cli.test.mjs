import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { PassThrough } from 'node:stream';
import { detect } from '../bridge/adapters.mjs';
import { App } from '../bridge/server.mjs';
import { prepareShell, refreshContext } from '../bridge/terminal.mjs';

function project(t, options) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pronesia-devin-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const app = new App(root, options);
  app.store.saveConfig({ cliPaths: { devin: process.execPath } });
  app.connect('place_1', 'studio', 'Test map');
  app.url = 'http://127.0.0.1:38471';
  return app;
}

const read = (cwd, file) => fs.readFileSync(path.join(cwd, file), 'utf8');
const mcpServers = cwd => JSON.parse(read(cwd, '.devin/mcp_config.local.json')).mcpServers;

test('terminal detects Devin, sets up scoped MCP, and syncs rules and enabled skills', t => {
  const app = project(t);
  assert.deepEqual(detect(app.store.config()).find(cli => cli.id === 'devin'),
    { id: 'devin', available: true, path: process.execPath });
  const terminal = { project: 'place_1', shell: 'cmd' };
  const env = { PRONESIA_BRIDGE_URL: app.url, PRONESIA_RUN_TOKEN: 'fixture-token',
    PRONESIA_ROBLOX_MCP_COMMAND: 'studio-test', PRONESIA_ROBLOX_MCP_ARGS: '["--stdio"]' };
  const { cwd } = prepareShell(app, terminal, env);
  const { pronesia, Roblox_Studio } = mcpServers(cwd);
  assert.equal(pronesia.command, process.execPath);
  assert.equal(path.basename(pronesia.args[0]), 'mcp.mjs');
  assert.equal(pronesia.env.PRONESIA_RUN_TOKEN, 'fixture-token');
  assert.equal(Roblox_Studio.command, process.execPath);
  assert.equal(path.basename(Roblox_Studio.args[0]), 'robloxmcp-stdio.mjs');
  assert.deepEqual(Roblox_Studio.args.slice(1), ['studio-test', '--stdio']);
  assert.deepEqual(JSON.parse(read(cwd, 'pronesia.mcp.json')).mcpServers.Roblox_Studio, Roblox_Studio);
  assert.match(read(cwd, 'start-session.ps1'), /function global:devin/);
  assert.match(read(cwd, 'start-session.cmd'), /doskey devin=/);
  assert.match(read(cwd, 'AGENTS.md'), /check the current place map/);
  assert.match(read(cwd, 'AGENTS.md'), /For a line range, set should_read_entire_file to false/);
  const skill = '.devin/skills/roblox-luau';
  assert.equal(read(cwd, `${skill}/SKILL.md`), app.skills.content(terminal.project, 'roblox-luau'));
  assert.ok(fs.existsSync(path.join(cwd, skill, 'references/type-system.md')));
  app.skills.toggle(terminal.project, 'roblox-luau', false);
  refreshContext(app, terminal.project);
  assert.equal(fs.existsSync(path.join(cwd, skill)), false);
});

test('scripted Devin task gets a prompt file, local MCP and plain-text response', async t => {
  let launched; let child;
  const app = project(t, { spawn(command, args, spec) {
    launched = { command, args, cwd: spec.cwd, token: spec.env.PRONESIA_RUN_TOKEN };
    child = new EventEmitter();
    child.stdout = new PassThrough();
    child.stderr = new PassThrough();
    child.stdin = new PassThrough();
    return child;
  } });
  const run = await app.startRun('place_1', 'studio', 'devin', 'Add hinges to the gate', 'opus');
  assert.equal(launched.command, process.execPath);
  assert.ok(launched.args.includes('--print'));
  assert.deepEqual(launched.args.slice(-2), ['--model', 'opus']);
  const promptFile = launched.args[launched.args.indexOf('--prompt-file') + 1];
  assert.equal(path.dirname(promptFile), launched.cwd);
  assert.match(fs.readFileSync(promptFile, 'utf8'), /USER TASK:\nAdd hinges to the gate/);
  assert.equal(mcpServers(launched.cwd).pronesia.env.PRONESIA_RUN_TOKEN, launched.token);
  assert.match(read(launched.cwd, '.devin/skills/roblox-luau/SKILL.md'), /Luau/);
  child.stdout.end('{"file":"Workspace.Gate"}\n');
  child.emit('close', 0);
  const finished = app.runs.get(run.id);
  assert.equal(finished.status, 'completed');
  assert.equal(finished.answer.trim(), '{"file":"Workspace.Gate"}');
  assert.equal(app.tokens.has(launched.token), false);
});
