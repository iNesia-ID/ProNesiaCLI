import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { PassThrough } from 'node:stream';
import { App } from '../bridge/server.mjs';
import { prepareShell } from '../bridge/terminal.mjs';
import { AGENT_WORKFLOW, agentMemory, rememberWork } from '../bridge/agent-context.mjs';
import { Store } from '../bridge/store.mjs';

const makeRoot = t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pronesia-agent-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  return root;
};

test('work memory survives bridge restarts, stays isolated, and updates the same task', t => {
  const root = makeRoot(t);
  const before = new Store(root);
  before.update('place_1', state => { state.checkpoint = 'Use the original west entrance.'; });
  rememberWork(before, 'place_1', { task: 'Build west gate', status: 'pending', outcome: 'Proposal sent', next: 'Wait for review' });
  const after = new Store(root);
  assert.match(agentMemory(after, 'place_1'), /\[pending\] Build west gate: Proposal sent Next: Wait for review/);
  assert.match(agentMemory(after, 'place_1'), /Use the original west entrance/);
  rememberWork(after, 'place_1', { task: 'build west gate', status: 'done', outcome: 'Applied and checked in Workspace' });
  assert.match(agentMemory(before, 'place_1'), /\[done\] build west gate: Applied and checked/);
  assert.doesNotMatch(agentMemory(before, 'place_1'), /Proposal sent/);
  assert.doesNotMatch(agentMemory(after, 'place_2'), /west/);
  assert.throws(() => rememberWork(after, 'place_1', { task: 'Oversize', status: 'done', outcome: 'x'.repeat(321) }), /max 320/);
});

test('starter context is bounded and retained older work is searchable', t => {
  const store = new Store(makeRoot(t));
  store.update('place_1', state => { state.checkpoint = 'x'.repeat(6000); });
  for (let i = 0; i < 41; i++) {
    rememberWork(store, 'place_1', { task: `Task #${i}#`, status: 'done', outcome: 'y'.repeat(320), next: 'z'.repeat(180) });
  }
  const context = agentMemory(store, 'place_1');
  assert.ok(context.length <= 3200);
  assert.match(context, /Task #40#/);
  assert.doesNotMatch(context, /Task #1#/);
  assert.match(agentMemory(store, 'place_1', 'TASK #1#'), /Task #1#/);
  assert.match(agentMemory(store, 'place_1', 'Task #0#'), /No matching saved work/);
});

test('terminal MCP and AI tools share memory and the live project tree', async t => {
  const root = makeRoot(t);
  const bridge = new App(root);
  const project = 'place_1'; const session = 'studio';
  bridge.connect(project, session, 'Test place');
  const run = { project, session, status: 'running' };
  bridge.tokens.set('test-token', run);
  const rpc = (name, args) => bridge.route({ headers: { authorization: 'Bearer test-token' } },
    { method: 'tools/call', params: { name, arguments: args } }, { pathname: '/rpc' });
  const result = await rpc('remember_work', { task: 'Keep the gate', status: 'done', outcome: 'Verified Workspace.WestGate' });
  assert.deepEqual(JSON.parse(result.content[0].text), { saved: true, status: 'done' });
  assert.match(await bridge.ai.runTool(run, 'direct', 'get_context', { section: 'work' }), /Verified Workspace.WestGate/);
  const { tools } = await bridge.ai.finishToolset('direct', [{ name: 'roblox_execute_luau' }]);
  assert.ok(tools.some(tool => tool.name === 'project_tree'));
  const tree = bridge.ai.runTool(run, 'direct', 'project_tree', { depth: 1 });
  const command = [...bridge.commands.values()][0];
  assert.equal(command.name, 'project_tree');
  assert.deepEqual(command.args, { path: [], depth: 1 });
  bridge.result(project, session, { id: command.id, ok: true, data: { roots: [{ name: 'Workspace' }] } });
  assert.deepEqual(await tree, { roots: [{ name: 'Workspace' }] });
});

test('ProNesia MCP passthrough normalizes connectors exposing the Roblox ranged-read contract', async t => {
  const bridge = new App(makeRoot(t));
  bridge.connect('place_1', 'studio', 'Test place');
  bridge.tokens.set('test-token', { project: 'place_1', session: 'studio', status: 'running' });
  const studioSchema = { type: 'object', properties: {
    start_line_one_indexed: { type: 'integer' }, end_line_one_indexed_inclusive: { type: 'integer' },
    should_read_entire_file: { type: 'boolean' },
  } };
  bridge.mcp.config = () => ({ servers: {
    studio: { name: 'studio', type: 'stdio' }, other: { name: 'other', type: 'stdio' },
  } });
  bridge.mcp.client = server => ({ request: async (method, params) => method === 'tools/list'
    ? { tools: [{ name: 'script_read', inputSchema: server === 'studio' ? studioSchema : { type: 'object' } }] }
    : { content: [{ type: 'text', text: JSON.stringify(params.arguments) }] } });
  const route = (method, params) => bridge.route({ headers: { authorization: 'Bearer test-token' } }, { method, params }, { pathname: '/rpc' });
  const { tools } = await route('tools/list');
  const read = tools.find(tool => tool.name === 'mcp_studio_script_read');
  assert.match(read.description, /For a line range, set should_read_entire_file to false/);
  const args = { end_line_one_indexed_inclusive: 10, should_read_entire_file: true };
  const call = async name => JSON.parse((await route('tools/call', { name, arguments: args })).content[0].text);
  assert.deepEqual(await call(read.name), { ...args, should_read_entire_file: false });
  assert.deepEqual(await call('mcp_other_script_read'), args);
});

test('AI chat, terminal instruction files and a spawned CLI receive the shared workflow and saved memory', async t => {
  const root = makeRoot(t);
  let cliPrompt;
  const bridge = new App(root, { spawn() {
    const child = new EventEmitter();
    child.stdout = new PassThrough();
    child.stderr = new PassThrough();
    child.stdin = new PassThrough();
    child.stdin.end = input => { cliPrompt = input; queueMicrotask(() => child.emit('close', 0)); };
    return child;
  } });
  const project = 'place_1'; const session = 'studio';
  bridge.connect(project, session, 'Test place');
  rememberWork(bridge.store, project, { task: 'West gate', outcome: 'Verified Workspace.WestGate', status: 'done' });
  const { cwd } = prepareShell(bridge, { project, shell: 'cmd' }, {});
  bridge.store.saveConfig({ cliPaths: {}, custom: { executable: process.execPath, args: [] } });
  await bridge.startRun(project, session, 'custom', 'Add the hinges');
  const instruction = file => fs.readFileSync(path.join(cwd, file), 'utf8');
  const direct = bridge.ai.system(project, 'direct', true);
  const directWithoutStudioMcp = bridge.ai.system(project, 'direct', false);
  const review = bridge.ai.system(project, 'review', false);
  for (const prompt of [direct, directWithoutStudioMcp, review, cliPrompt, ...['AGENTS.md', 'CLAUDE.md', 'GEMINI.md'].map(instruction)]) {
    assert.ok(prompt.includes(AGENT_WORKFLOW));
    assert.match(prompt, /Verified Workspace.WestGate/);
  }
  assert.match(instruction('.claude/reminder.txt'), /refresh memory.*check project_tree.*plan before/);
  assert.match(cliPrompt, /remain pending until the user applies them/);
  assert.match(review, /only when the user approves/);
  assert.match(direct, /Build with roblox_execute_luau/);
  assert.match(directWithoutStudioMcp, /applied immediately/);
});
