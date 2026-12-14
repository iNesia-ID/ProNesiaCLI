// Tahap 1 roadmap: izin per tool, mode Plan, diff baris, undo per jawaban dan usulan yang tahan bridge restart.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { App } from '../bridge/server.mjs';
import { findProvider } from '../bridge/providers.mjs';
import { callTool } from '../bridge/tools.mjs';
import { classify, gated, planAllowed, defaultLevel, Permissions, preview } from '../bridge/permissions.mjs';
import { diffLines, hunks, stats, changeDiff, unified, splitLines } from '../bridge/diff.mjs';
import { closeToolCalls } from '../bridge/ai.mjs';

const project = 'place_1';
function tempRoot(t, name) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), `pronesia-${name}-`));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  return root;
}
const sse = turn => new Response(`data: ${JSON.stringify(turn)}\n\ndata: [DONE]\n\n`);
const toolTurn = (id, name, args) => ({ choices: [{ delta: { tool_calls: [{ index: 0, id, function: { name, arguments: JSON.stringify(args) } }] }, finish_reason: 'tool_calls' }] });
const textTurn = content => ({ choices: [{ delta: { content }, finish_reason: 'stop' }] });
// Fake Studio MCP: execute_luau changes the place, script_read only reads.
function fakeStudio(calls) {
  return {
    listTools: async () => [{ name: 'execute_luau' }, { name: 'script_read' }, { name: 'start_stop_play' }],
    studioId: async () => 'studio-id',
    callRich: async (name, args) => { calls.push({ name, args }); return { text: `ran ${name}`, images: [] }; },
  };
}
function bridgeWith(root, turns, calls, seen = []) {
  return new App(root, { ai: { studio: fakeStudio(calls), fetch: async (_, request) => {
    seen.push(JSON.parse(request.body));
    const next = turns.shift(); assert.ok(next, 'model asked for more turns than the test planned');
    return sse(next);
  } } });
}
function newRun(id = 'run') { return { id, chatId: 'chat', project, session: 'studio', status: 'running', abort: new AbortController(), seq: 0, events: [] }; }
async function waitFor(check, label) {
  for (let i = 0; i < 200; i++) { const value = check(); if (value) return value; await new Promise(resolve => setTimeout(resolve, 5)); }
  throw new Error(`Timed out waiting for ${label}`);
}

test('tools are classified: Studio writes and third-party MCP tools are gated, reads are not', () => {
  assert.equal(classify('run_luau'), 'write');
  assert.equal(classify('propose_change'), 'write');
  assert.equal(classify('read_script'), 'read');
  assert.equal(classify('draw_flow'), 'note');
  assert.equal(classify('roblox_execute_luau', { original: 'execute_luau' }), 'write');
  assert.equal(classify('roblox_multi_edit', { original: 'multi_edit' }), 'write');
  assert.equal(classify('roblox_script_read', { original: 'script_read' }), 'read');
  assert.equal(classify('roblox_new_tool', { original: 'new_tool', annotations: { readOnlyHint: true } }), 'read');
  assert.equal(classify('roblox_start_stop_play', { original: 'start_stop_play' }), 'action');
  assert.equal(gated('mcp_figma_get_frame', { original: 'get_frame' }), false);
  assert.equal(gated('mcp_github_create_issue', { original: 'create_issue' }), true);
  assert.equal(planAllowed('mcp_figma_get_frame', { original: 'get_frame' }), true);
  assert.equal(planAllowed('roblox_start_stop_play', { original: 'start_stop_play' }), false);
  assert.equal(planAllowed('save_checkpoint'), false);
  assert.equal(defaultLevel('direct', 'run_luau'), 'allow');
  assert.equal(defaultLevel('review', 'run_luau'), 'ask');
  assert.equal(defaultLevel('review', 'propose_change'), 'allow');
  assert.equal(defaultLevel('plan', 'run_luau'), 'deny');
  assert.equal(preview('run_luau', { code: 'print(1)' }).kind, 'luau');
  assert.match(preview('run_luau', { code: 'x'.repeat(7000) }).text, /1000 karakter lagi/);
});

test('place rules: deny beats the chat permission, ask/allow fall back to the mode default', t => {
  const root = tempRoot(t, 'rules');
  const bridge = new App(root);
  const rules = bridge.permissions;
  assert.ok(rules instanceof Permissions);
  rules.save(project, { run_luau: 'deny', ui_install: 'ask', anim_build: 'default' });
  assert.deepEqual(rules.rules(project), { run_luau: 'deny', ui_install: 'ask' });
  assert.equal(rules.level(project, 'direct', 'run_luau', {}, { permissions: { run_luau: 'allow' } }), 'deny');
  assert.equal(rules.level(project, 'direct', 'ui_install', {}, null), 'ask');
  assert.equal(rules.level(project, 'direct', 'ui_install', {}, { permissions: { ui_install: 'allow' } }), 'allow');
  assert.equal(rules.level(project, 'review', 'anim_build', {}, null), 'ask');
  assert.equal(rules.level(project, 'plan', 'read_script', {}, null), 'allow');
  assert.equal(rules.level(project, 'plan', 'draw_flow', {}, null), 'deny');
  assert.throws(() => rules.save(project, { run_luau: 'sometimes' }), /allow, ask or deny/);
  assert.throws(() => rules.save(project, { '../x': 'deny' }), /Invalid tool name/);
});

test('review mode asks before Studio code runs; "once" runs it, "deny" keeps it from running', async t => {
  const root = tempRoot(t, 'approve');
  const calls = [];
  for (const [decision, ran] of [['once', true], ['deny', false]]) {
    calls.length = 0;
    const turns = [toolTurn('c1', 'roblox_execute_luau', { code: 'Instance.new("Part").Parent = workspace' }), textTurn('Done')];
    const bridge = bridgeWith(root, turns, calls);
    bridge.ai.setMode('review');
    const run = newRun(); const chat = { id: 'chat', messages: [{ role: 'user', content: 'Build a part' }] };
    bridge.ai.runs.set(run.id, run);
    const looping = bridge.ai.loop(run, chat, findProvider('9router'), 'model');
    const card = await waitFor(() => run.events.find(e => e.kind === 'approval' && e.state === 'pending'), 'approval card');
    assert.equal(card.name, 'roblox_execute_luau');
    assert.equal(card.preview.kind, 'luau');
    assert.match(card.preview.text, /Instance\.new/);
    assert.ok(run.events.some(e => e.kind === 'tool' && e.status === 'waiting'));
    assert.equal(calls.length, 0, 'nothing runs before the user answers');
    assert.throws(() => bridge.ai.approve(project, { chatId: 'chat', approvalId: 'wrong', decision }), /no longer waiting/);
    bridge.ai.approve(project, { chatId: 'chat', approvalId: card.id, decision });
    await looping;
    assert.equal(run.status, 'completed');
    assert.equal(calls.length, ran ? 1 : 0);
    const result = chat.messages.find(m => m.role === 'tool');
    assert.equal(result.approval, decision);
    if (!ran) assert.match(result.content, /declined/);
    assert.equal(run.events.find(e => e.kind === 'approval' && e.state !== 'pending').state, ran ? 'approved' : 'denied');
  }
});

test('"always in this chat" is remembered on the chat and later calls are not asked again', async t => {
  const root = tempRoot(t, 'chat-allow');
  const calls = [];
  const turns = [toolTurn('c1', 'roblox_execute_luau', { code: 'print(1)' }), toolTurn('c2', 'roblox_execute_luau', { code: 'print(2)' }), textTurn('Done')];
  const bridge = bridgeWith(root, turns, calls);
  bridge.ai.setMode('review');
  const run = newRun(); const chat = { id: 'chat', messages: [{ role: 'user', content: 'Go' }] };
  bridge.ai.runs.set(run.id, run);
  const looping = bridge.ai.loop(run, chat, findProvider('9router'), 'model');
  const card = await waitFor(() => run.events.find(e => e.kind === 'approval' && e.state === 'pending'), 'approval card');
  bridge.ai.approve(project, { chatId: 'chat', approvalId: card.id, decision: 'chat' });
  await looping;
  assert.equal(calls.length, 2);
  assert.equal(run.events.filter(e => e.kind === 'approval' && e.state === 'pending').length, 1);
  assert.deepEqual(chat.permissions, { roblox_execute_luau: 'allow' });
});

test('a place rule set to Deny blocks the tool even in direct mode, and also for external CLIs over /rpc', async t => {
  const root = tempRoot(t, 'deny');
  const calls = [];
  const turns = [toolTurn('c1', 'roblox_execute_luau', { code: 'print(1)' }), textTurn('Blocked')];
  const bridge = bridgeWith(root, turns, calls);
  bridge.permissions.save(project, { roblox_execute_luau: 'deny', run_luau: 'deny' });
  const run = newRun(); const chat = { id: 'chat', messages: [{ role: 'user', content: 'Go' }] };
  await bridge.ai.loop(run, chat, findProvider('9router'), 'model');
  assert.equal(calls.length, 0);
  assert.match(chat.messages.find(m => m.role === 'tool').content, /blocked by this place's tool permissions/);
  bridge.tokens.set('tok', { status: 'running', project, session: 's' });
  bridge.session = () => {};
  const rpc = await bridge.route({ headers: { authorization: 'Bearer tok' } }, { method: 'tools/call', params: { name: 'run_luau', arguments: { code: 'x' } } }, { pathname: '/rpc' });
  assert.equal(rpc.isError, true);
  assert.match(rpc.content[0].text, /blocked/);
});

test('plan mode offers only read-only tools and refuses a write the model calls anyway', async t => {
  const root = tempRoot(t, 'plan');
  const calls = []; const seen = [];
  const turns = [toolTurn('c1', 'roblox_execute_luau', { code: 'print(1)' }), textTurn('## Rencana\n1. ...')];
  const bridge = bridgeWith(root, turns, calls, seen);
  bridge.ai.setMode('plan');
  assert.equal(bridge.ai.mode(), 'plan');
  const run = newRun(); const chat = { id: 'chat', messages: [{ role: 'user', content: 'Plan a shop' }] };
  await bridge.ai.loop(run, chat, findProvider('9router'), 'model');
  const offered = seen[0].tools.map(tool => tool.function.name);
  assert.ok(offered.includes('roblox_script_read'));
  assert.ok(offered.includes('project_tree'));
  for (const name of ['roblox_execute_luau', 'run_luau', 'propose_change', 'ui_install', 'roblox_start_stop_play', 'draw_flow', 'save_checkpoint'])
    assert.ok(!offered.includes(name), `${name} must not be offered in plan mode`);
  assert.match(seen[0].messages[0].content, /Plan mode is ON/);
  assert.equal(calls.length, 0);
  assert.match(chat.messages.find(m => m.role === 'tool').content, /Plan mode is read-only/);
  assert.equal(chat.messages.at(-1).mode, 'plan');
  assert.throws(() => bridge.ai.setMode('yolo'), /direct, review or plan/);
});

test('stopping while an approval waits cancels the answer and the next send closes the open tool call', async t => {
  const root = tempRoot(t, 'stop');
  const calls = [];
  const bridge = bridgeWith(root, [toolTurn('c1', 'roblox_execute_luau', { code: 'print(1)' })], calls);
  bridge.ai.setMode('review');
  const run = newRun(); const chat = { id: 'chat', messages: [{ role: 'user', content: 'Go' }] };
  bridge.ai.runs.set(run.id, run);
  const looping = bridge.ai.loop(run, chat, findProvider('9router'), 'model');
  await waitFor(() => run.events.find(e => e.kind === 'approval' && e.state === 'pending'), 'approval card');
  run.abort.abort();
  await looping;
  assert.equal(run.status, 'cancelled');
  assert.equal(calls.length, 0);
  assert.equal(run.events.find(e => e.kind === 'approval' && e.state === 'cancelled')?.name, 'roblox_execute_luau');
  assert.equal(chat.messages.filter(m => m.role === 'tool').length, 0);
  assert.equal(closeToolCalls(chat.messages), 1);
  assert.equal(chat.messages.at(-1).toolCallId, 'c1');
  assert.match(chat.messages.at(-1).content, /Stopped by the user/);
  assert.equal(closeToolCalls(chat.messages), 0, 'running it twice adds nothing');
});

test('line diff: hunks with 3 context lines, merged when close, and stats', () => {
  const before = Array.from({ length: 20 }, (_, i) => `line ${i + 1}`).join('\n');
  const lines = before.split('\n'); lines[2] = 'changed 3'; lines[15] = 'changed 16'; lines.push('added 21');
  const diff = changeDiff({ kind: 'update_script', expectedSource: before, source: lines.join('\n') });
  assert.equal(diff.added, 3); assert.equal(diff.removed, 2);
  assert.equal(diff.hunks.length, 2);
  assert.deepEqual([diff.hunks[0].oldStart, diff.hunks[0].oldLines, diff.hunks[0].newLines], [1, 6, 6]);
  assert.match(unified(diff), /@@ -13,8 \+13,9 @@/);
  const close = hunks(diffLines('a\nb\nc\nd\ne\nf\ng\nh', 'a\nB\nc\nd\ne\nf\nG\nh'));
  assert.equal(close.length, 1, 'changes 4 lines apart share one hunk');
  assert.deepEqual(stats(diffLines('', 'x\ny')), { added: 2, removed: 0 });
  assert.deepEqual(changeDiff({ kind: 'create_instance', source: 'print(1)\n' }).added, 1);
  assert.deepEqual(splitLines('a\r\nb\r\n'), ['a', 'b']);
  // Every operation list rebuilds both texts exactly.
  for (let round = 0; round < 300; round++) {
    const random = () => Array.from({ length: Math.floor(Math.random() * 25) }, () => 'abcd'[Math.floor(Math.random() * 4)]).join('\n');
    const a = random(); const b = random(); const ops = diffLines(a, b);
    assert.equal(ops.filter(o => o.t !== '+').map(o => o.s).join('\n'), splitLines(a).join('\n'));
    assert.equal(ops.filter(o => o.t !== '-').map(o => o.s).join('\n'), splitLines(b).join('\n'));
  }
});

test('changes list and detail carry the diff; the tool card shows +/- and the real outcome per mode', async t => {
  const root = tempRoot(t, 'changes');
  const bridge = new App(root);
  bridge.connect(project, 'studio', 'Place');
  const run = { id: 'r', project, session: 'studio' };
  const proposal = await callTool(bridge, run, 'propose_change', { kind: 'update_script', path: ['ServerScriptService', 'Main'], expectedSource: 'a\nb\n', source: 'a\nB\nc\n', reason: 'fix' });
  const list = await bridge.route({ headers: { authorization: `Bearer ${bridge.store.token}` } }, { project, session: 'studio' }, { pathname: '/changes' });
  assert.deepEqual(list.proposals[0].stats, { added: 2, removed: 1 });
  assert.equal(list.proposals[0].source, undefined);
  const detail = await bridge.route({ headers: { authorization: `Bearer ${bridge.store.token}` } }, { project, session: 'studio', id: proposal.id }, { pathname: '/changes/detail' });
  assert.equal(detail.diff.hunks.length, 1);
  // Review mode: the summary says it waits; direct mode would say applied.
  const turns = [toolTurn('c1', 'propose_change', { kind: 'update_script', path: ['ServerScriptService', 'Main'], expectedSource: 'a\n', source: 'a\nb\n', reason: 'x' }), textTurn('ok')];
  const ai = bridgeWith(root, turns, []);
  ai.connect(project, 'studio', 'Place');
  ai.ai.setMode('review');
  const loopRun = newRun(); const chat = { id: 'chat', messages: [{ role: 'user', content: 'Go' }] };
  await ai.ai.loop(loopRun, chat, findProvider('9router'), 'model');
  const tool = chat.messages.find(m => m.role === 'tool');
  assert.match(tool.summary, /waiting for review in Changes \(\+1 -0\)/);
  assert.deepEqual(tool.diff, { added: 1, removed: 0 });
});

test('proposals survive a bridge restart for the same Studio session and expire for another one', async t => {
  const root = tempRoot(t, 'persist');
  const first = new App(root);
  first.connect(project, 'studio-a', 'Place');
  const proposal = await callTool(first, { id: 'r', project, session: 'studio-a' }, 'propose_change', { kind: 'update_script', path: ['ServerScriptService', 'Main'], expectedSource: '', source: 'print(1)', reason: 'add' });
  const decided = await callTool(first, { id: 'r', project, session: 'studio-a' }, 'propose_change', { kind: 'update_document', docName: 'notes.md', expectedSource: '', source: '# Notes', reason: 'doc' });
  first.decide(project, 'studio-a', decided.id, 'apply');
  // Same plugin session reconnects after the restart: the pending change is back.
  const second = new App(root);
  second.connect(project, 'studio-a', 'Place');
  assert.equal(second.proposals.get(proposal.id).status, 'pending');
  assert.equal(second.proposals.get(decided.id).status, 'applied');
  // A different Studio window: the old session's pending change expires.
  const third = new App(root);
  third.connect(project, 'studio-b', 'Place');
  assert.equal(third.proposals.get(proposal.id).status, 'expired');
  const saved = JSON.parse(fs.readFileSync(path.join(third.store.project(project), 'proposals.json'), 'utf8'));
  assert.equal(saved.proposals.find(p => p.id === proposal.id).status, 'expired');
});

test('undo per answer: the record is stored, attached to the answer, served in chunks and marked undone', async t => {
  const root = tempRoot(t, 'undo');
  const bridge = new App(root);
  bridge.connect(project, 'studio', 'Place');
  const auth = { headers: { authorization: `Bearer ${bridge.store.token}` } };
  const call = (route, body) => bridge.route(auth, { project, session: 'studio', ...body }, { pathname: route });
  const chat = { id: 'chat1', title: 't', messages: [{ role: 'user', content: 'Go' }, { role: 'assistant', content: 'Done', toolCalls: [] }] };
  bridge.ai.store(project, chat);
  const record = JSON.stringify({ scripts: [
    { path: ['ServerScriptService', 'Main'], className: 'Script', nth: 1, before: 'print("old")', after: 'print("new")' },
    { path: ['ServerScriptService', 'New'], className: 'ModuleScript', nth: 1, before: null, after: 'return {}' },
  ], created: [{ path: ['Workspace', 'Bridge'], className: 'Model', nth: 1 }] });
  await call('/ai/undo/chunk', { upload: 'upload12345', index: 0, data: record.slice(0, 50) });
  await call('/ai/undo/chunk', { upload: 'upload12345', index: 1, data: record.slice(50) });
  const { answer } = await call('/ai/undo/commit', { upload: 'upload12345', total: 2, chatId: 'chat1' });
  assert.deepEqual([answer.scripts, answer.created], [2, 1]);
  const view = bridge.ai.view(bridge.ai.load(project, 'chat1'));
  assert.equal(view.messages[1].undo, answer.id);
  const served = await call('/ai/undo/get', { id: answer.id });
  const full = JSON.parse(served.data);
  assert.equal(full.scripts[0].before, 'print("old")');
  assert.equal(full.scripts[1].before, null);
  assert.equal(full.created[0].className, 'Model');
  // Snapshot garbage collection keeps the sources the answer record uses.
  bridge.snapshots.collect(project);
  assert.equal(JSON.parse((await call('/ai/undo/get', { id: answer.id })).data).scripts[0].after, 'print("new")');
  await call('/ai/undo/done', { chatId: 'chat1', answerId: answer.id });
  assert.equal(bridge.ai.view(bridge.ai.load(project, 'chat1')).messages[1].undone, true);
  assert.equal(bridge.snapshots.answer(project, answer.id).undone, true);
  assert.equal(bridge.snapshots.list(project).snapshots.length, 0, 'answer records are not listed as snapshots');
  await assert.rejects(call('/ai/undo/commit', { upload: 'missing123', total: 1, chatId: 'chat1' }), /Upload not found/);
});

test('undo record attaches only to the answer of its own run; a run without an answer keeps the record unattached', async t => {
  const root = tempRoot(t, 'undo-run');
  const bridge = new App(root);
  bridge.connect(project, 'studio', 'Place');
  const auth = { headers: { authorization: `Bearer ${bridge.store.token}` } };
  const call = (route, body) => bridge.route(auth, { project, session: 'studio', ...body }, { pathname: route });
  const chat = { id: 'chat2', title: 't', messages: [
    { role: 'user', content: 'First' }, { role: 'assistant', content: 'Earlier answer', toolCalls: [], run: 'run-old' },
    { role: 'user', content: 'Second' }] };
  bridge.ai.store(project, chat);
  const record = JSON.stringify({ scripts: [{ path: ['ServerScriptService', 'Main'], className: 'Script', nth: 1, before: 'a', after: 'b' }], created: [] });
  await call('/ai/undo/chunk', { upload: 'uploadrun01', index: 0, data: record });
  const first = await call('/ai/undo/commit', { upload: 'uploadrun01', total: 1, chatId: 'chat2', runId: 'run-new' });
  assert.equal(first.attached, false, 'the earlier answer must not get the new run\'s undo button');
  assert.equal(bridge.ai.view(bridge.ai.load(project, 'chat2')).messages[1].undo, null);
  const saved = bridge.ai.load(project, 'chat2');
  saved.messages.push({ role: 'assistant', content: 'New answer', toolCalls: [], run: 'run-new' });
  bridge.ai.store(project, saved);
  await call('/ai/undo/chunk', { upload: 'uploadrun02', index: 0, data: record });
  const second = await call('/ai/undo/commit', { upload: 'uploadrun02', total: 1, chatId: 'chat2', runId: 'run-new' });
  assert.equal(second.attached, true);
  const view = bridge.ai.view(bridge.ai.load(project, 'chat2'));
  assert.equal(view.messages[1].undo, null);
  assert.equal(view.messages[3].undo, second.answer.id);
});

test('the done event carries the mode and assistant messages remember their run', async t => {
  const root = tempRoot(t, 'done-mode');
  const calls = [];
  const bridge = bridgeWith(root, [textTurn('## Plan\n1. Step')], calls);
  bridge.ai.setMode('plan');
  const run = newRun('run-plan'); const chat = { id: 'chat', messages: [{ role: 'user', content: 'Plan it' }] };
  await bridge.ai.loop(run, chat, findProvider('9router'), 'model');
  assert.deepEqual(run.events.filter(e => e.kind === 'done').map(e => e.mode), ['plan']);
  assert.equal(chat.messages.at(-1).run, 'run-plan');
  assert.equal(bridge.ai.view(chat).messages.at(-1).mode, 'plan');
});

test('permission rules sent as an empty Luau table ([]) reset everything', t => {
  const root = tempRoot(t, 'perm-empty');
  const bridge = new App(root);
  bridge.permissions.save(project, { run_luau: 'deny' });
  assert.deepEqual(bridge.permissions.save(project, []), { rules: {} });
  assert.deepEqual(bridge.permissions.rules(project), {});
  assert.throws(() => bridge.permissions.save(project, ['x']), /Rules must be an object/);
});
