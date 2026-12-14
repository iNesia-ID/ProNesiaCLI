// Tahap 2 roadmap: perintah garis miring dan prompt sebagai perintah, ukuran konteks + compact, sesi (rename, cari,
// cabang, ekspor, statistik), antrean pesan, @-mention, dan kotak chat Terminal.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { App } from '../bridge/server.mjs';
import { findProvider } from '../bridge/providers.mjs';
import { commandName, normalizePrompts, mergeCommands, parseSlash, expandPrompt, expandCommand, BUILTIN_COMMANDS } from '../bridge/commands.mjs';
import { contextWindow, contextStatus, estimateTokens, measureContext, turnCut, transcript, applySummary, shortenCurrent, chatStats,
  branchMessages, chatMarkdown, searchChat, composeMentions, COMPACT_SYSTEM, OVERHEAD_GUESS } from '../bridge/context.mjs';
import { detectCli, pasteSequence, pushHistory, cleanCliCommands, cliCommands, MAX_PROMPT_HISTORY } from '../bridge/cli-commands.mjs';
import { syncMemory, exportMemory } from '../bridge/memory.mjs';

const project = 'place_1';
function tempRoot(t, name) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), `pronesia-${name}-`));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  return root;
}
const sse = (...events) => new Response(events.map(e => `data: ${JSON.stringify(e)}\n\n`).join('') + 'data: [DONE]\n\n');
const textTurn = (content, usage) => [{ choices: [{ delta: { content }, finish_reason: 'stop' }] }, ...(usage ? [{ choices: [], usage }] : [])];
const studio = { listTools: async () => [], studioId: async () => 'studio-id', callRich: async () => ({ text: 'ok', images: [] }), available: () => false };
// Fake provider: each request takes the next planned reply (a function may wait on a promise first).
function bridgeWith(root, replies, seen = []) {
  return new App(root, { ai: { studio, fetch: async (_, request) => {
    const body = JSON.parse(request.body); seen.push(body);
    const next = replies.shift(); assert.ok(next, 'model asked for more turns than the test planned');
    return typeof next === 'function' ? next(body) : sse(...next);
  } } });
}
async function waitFor(check, label) {
  for (let i = 0; i < 400; i++) { const value = check(); if (value) return value; await new Promise(resolve => setTimeout(resolve, 5)); }
  throw new Error(`Timed out waiting for ${label}`);
}
const runOf = (bridge, runId) => bridge.ai.runs.get(runId);
const done = (bridge, runId) => waitFor(() => { const run = runOf(bridge, runId); return run && run.status !== 'running' && run; }, `run ${runId}`);
const send = (bridge, body) => bridge.ai.send(project, 'studio', { provider: '9router', model: 'test-model', ...body });

test('prompt names become /commands; built-in names are never taken and duplicates get a number', () => {
  assert.equal(commandName('Cari & perbaiki bug'), 'cari-perbaiki-bug');
  assert.equal(commandName('  UI ramah HP! '), 'ui-ramah-hp');
  assert.equal(commandName('Ñandú café'), 'nandu-cafe');
  const list = normalizePrompts([{ label: 'Help', text: 'x' }, { label: 'Fix', text: 'a' }, { label: 'Fix', text: 'b' }, { label: '', text: 'no label' }, { label: 'Custom', command: '/My Cmd', text: 'c' }]);
  assert.deepEqual(list.map(p => p.command), ['help-prompt', 'fix', 'fix-2', 'my-cmd']);
  assert.ok(BUILTIN_COMMANDS.some(c => c.name === 'compact') && BUILTIN_COMMANDS.some(c => c.name === 'resume'));
  const merged = mergeCommands([{ label: 'Fix', text: 'global' }, { label: 'Tidy', text: 't' }], [{ label: 'Fix', text: 'project' }]);
  assert.equal(merged.find(c => c.command === 'fix').text, 'project');
  assert.equal(merged.find(c => c.command === 'fix').scope, 'project');
  assert.equal(merged.find(c => c.command === 'tidy').scope, 'global');
});

test('slash parsing and placeholders: {args}, {selection}, {script}; extra words are kept', () => {
  assert.deepEqual(parseSlash('/Fix-Bug  di loop utama'), { name: 'fix-bug', args: 'di loop utama' });
  assert.deepEqual(parseSlash('/compact'), { name: 'compact', args: '' });
  assert.equal(parseSlash('// komentar'), null);
  assert.equal(parseSlash('tolong /fix'), null);
  assert.equal(expandPrompt('Perbaiki {script} lalu {args}', { script: 'ServerScriptService.Main', args: 'tambah komentar' }), 'Perbaiki ServerScriptService.Main lalu tambah komentar');
  assert.equal(expandPrompt('Rapikan {script}.', { script: 'A.B', args: 'jangan ubah nama fungsi' }), 'Rapikan A.B.\n\njangan ubah nama fungsi');
  assert.match(expandPrompt('Warnai {selection}'), /nothing is selected — ask which ones/);
  assert.match(expandPrompt('Cek {script}'), /none is open — ask which one/);
  const commands = mergeCommands([{ label: 'Fix bug', text: 'Fix {script}' }], []);
  assert.equal(expandCommand(commands, '/fix-bug cepat', { script: 'X' }).message, 'Fix X\n\ncepat');
  assert.throws(() => expandCommand(commands, '/fixx'), /Unknown command \/fixx — did you mean \/fix-bug\?/);
});

test('project prompts are saved per place, override global ones and travel with the map', t => {
  const bridge = new App(tempRoot(t, 'prompts'), { ai: { studio } });
  bridge.ai.savePrompts([{ label: 'Fix bug', text: 'global {script}' }]);
  const saved = bridge.ai.saveProjectPrompts(project, [{ label: 'Fix bug', text: 'project {script}' }, { label: 'Spawn kit', text: 'Buat spawn {args}' }]);
  assert.deepEqual(saved.map(p => p.command), ['fix-bug', 'spawn-kit']);
  assert.equal(bridge.ai.expand(project, { text: '/fix-bug', script: 'A.B' }).message, 'project A.B');
  assert.equal(bridge.ai.expand(project, { text: '/spawn-kit 4 tim' }).message, 'Buat spawn 4 tim');
  assert.equal(bridge.ai.commands(project).prompts.find(p => p.command === 'fix-bug').scope, 'project');
  // Copy kept in the map: the export carries the list; a newer copy from the map wins, an older one is ignored.
  const exported = exportMemory(bridge, project);
  assert.equal(JSON.parse(exported.prompts).length, 2);
  const newer = new Date(Date.now() + 60000).toISOString();
  const result = syncMemory(bridge, project, { prompts: JSON.stringify([{ label: 'From map', text: 'm' }]), promptsAt: newer });
  assert.ok(result.changed.includes('prompts'));
  assert.deepEqual(bridge.ai.projectPrompts(project).map(p => p.command), ['from-map']);
  syncMemory(bridge, project, { prompts: JSON.stringify([{ label: 'Old', text: 'o' }]), promptsAt: '2000-01-01T00:00:00.000Z' });
  assert.deepEqual(bridge.ai.projectPrompts(project).map(p => p.command), ['from-map']);
  syncMemory(bridge, project, { prompts: '{broken', promptsAt: new Date(Date.now() + 120000).toISOString() });
  assert.deepEqual(bridge.ai.projectPrompts(project).map(p => p.command), ['from-map']);
});

test('context window by model name, user override, and the meter from reported or estimated use', t => {
  assert.equal(contextWindow('anthropic', 'claude-sonnet-4-5').window, 200000);
  assert.equal(contextWindow('9router', 'cc/claude-opus-4').window, 200000);
  assert.equal(contextWindow('gemini', 'gemini-2.5-pro').window, 1048576);
  assert.equal(contextWindow('openai', 'gpt-4o-mini').window, 128000);
  assert.equal(contextWindow('openai', 'gpt-4.1').window, 1047576);
  assert.equal(contextWindow('openai', 'o3-mini').window, 200000);
  assert.equal(contextWindow('ollama', 'my-model').window, 32768);
  assert.equal(contextWindow('custom', 'whatever').window, 128000);
  assert.deepEqual(contextWindow('ollama', 'my-model', { 'ollama|my-model': 8192 }), { window: 8192, estimated: false });
  const bridge = new App(tempRoot(t, 'window'), { ai: { studio } });
  assert.equal(bridge.ai.setContextWindow('ollama', 'llama3', 64000).window, 64000);
  assert.equal(bridge.ai.windowInfo('ollama', 'llama3').estimated, false);
  assert.equal(bridge.ai.setContextWindow('ollama', 'llama3', 0).window, 128000);
  assert.throws(() => bridge.ai.setContextWindow('ollama', 'llama3', 12), /1000 to 10000000/);

  const messages = [{ role: 'user', content: 'a'.repeat(3600) }, { role: 'assistant', content: 'b'.repeat(360), toolCalls: [] }];
  assert.equal(estimateTokens([{ role: 'user', content: '', images: [{}] }]), Math.ceil(12 / 3.6) + 1600);
  const estimated = contextStatus({ messages }, { window: 10000, estimated: true });
  assert.equal(estimated.used, estimateTokens(messages) + OVERHEAD_GUESS);
  assert.equal(estimated.estimated, true);
  const chat = { messages, context: measureContext(messages, 9000) };
  assert.equal(chat.context.overhead, 9000 - estimateTokens(messages));
  chat.messages = [...messages, { role: 'user', content: 'c'.repeat(36) }];
  const reported = contextStatus(chat, { window: 10000, estimated: false });
  assert.equal(reported.used, 9000 + estimateTokens([{ role: 'user', content: 'c'.repeat(36) }]));
  assert.equal(reported.level, 'full');
  chat.context.stale = true;
  assert.equal(contextStatus(chat, { window: 10000 }).used, estimateTokens(chat.messages) + chat.context.overhead);
});

test('an answer records the context the provider reported and sends it with the done event', async t => {
  const bridge = bridgeWith(tempRoot(t, 'ctx'), [textTurn('Halo', { prompt_tokens: 5000, completion_tokens: 20 })]);
  const started = send(bridge, { message: 'hai' });
  const run = await done(bridge, started.runId);
  const finished = run.events.find(e => e.kind === 'done');
  assert.equal(finished.context.used, 5020);
  assert.equal(finished.context.estimated, true); // the window of "test-model" is a guess
  const view = bridge.ai.view(bridge.ai.load(project, started.chatId), project);
  assert.equal(view.context.used, 5020);
  assert.deepEqual(view.queue, []);
});

test('/compact summarises older turns, keeps the latest turn, archives the rest and counts the tokens', async t => {
  const root = tempRoot(t, 'compact'); const seen = [];
  const bridge = bridgeWith(root, [
    textTurn('Jawaban satu', { prompt_tokens: 100, completion_tokens: 10 }),
    textTurn('Jawaban dua', { prompt_tokens: 200, completion_tokens: 10 }),
    textTurn('## Goals\nBuat jembatan di Workspace/Jembatan', { prompt_tokens: 300, completion_tokens: 50 }),
  ], seen);
  const first = send(bridge, { message: 'Buat jembatan' }); await done(bridge, first.runId);
  assert.throws(() => bridge.ai.compact(project, 'studio', { chatId: first.chatId }), /only one turn/);
  const second = send(bridge, { chatId: first.chatId, message: 'Tambah lampu' }); await done(bridge, second.runId);
  const compacting = bridge.ai.compact(project, 'studio', { chatId: first.chatId, instructions: 'nama model' });
  const run = await done(bridge, compacting.runId);
  assert.equal(run.status, 'completed', JSON.stringify(run.events.at(-1)));
  const request = seen.at(-1);
  assert.equal(request.messages[0].role, 'system');
  assert.equal(request.messages[0].content, COMPACT_SYSTEM);
  assert.ok(!request.tools, 'the summary request sends no tools');
  assert.match(request.messages[1].content, /User: Buat jembatan/);
  assert.match(request.messages[1].content, /keep in particular: nama model/);
  assert.doesNotMatch(request.messages[1].content, /Tambah lampu/);
  assert.deepEqual(run.events.filter(e => e.kind !== 'status').map(e => e.kind), ['compacted', 'done']);
  assert.equal(run.events.find(e => e.kind === 'compacted').count, 2);
  const chat = bridge.ai.load(project, first.chatId);
  assert.deepEqual(chat.messages.map(m => [m.role, !!m.compact]), [['user', true], ['assistant', true], ['user', false], ['assistant', false]]);
  assert.match(chat.messages[0].content, /<summary_of_earlier_conversation>\n## Goals/);
  assert.equal(chat.context.stale, true);
  assert.equal(bridge.ai.archived(project, first.chatId).length, 2);
  const stats = bridge.ai.stats(project, first.chatId);
  assert.equal(stats.answers, 2);
  assert.equal(stats.compactions, 1);
  assert.deepEqual(stats.compactUsage, { input: 300, cached: 0, written: 0, output: 50, steps: 1 });
  assert.equal(stats.usage.input, 100 + 200 + 300);
  const view = bridge.ai.view(chat, project);
  assert.equal(view.messages[0].compact, true);
  assert.match(view.messages[0].content, /^Summary of 2 earlier messages/);
  // Deleting the chat removes the archive too.
  bridge.ai.remove(project, first.chatId);
  assert.equal(fs.existsSync(bridge.ai.archiveFile(project, first.chatId)), false);
});

test('auto-compact: an answer that would overflow the window starts by summarising older messages', async t => {
  const seen = [];
  const bridge = bridgeWith(tempRoot(t, 'auto'), [
    textTurn('a'.repeat(3000), { prompt_tokens: 900, completion_tokens: 800 }),
    textTurn('Ringkasan: user membuat jembatan.', { prompt_tokens: 400, completion_tokens: 20 }),
    textTurn('Selesai', { prompt_tokens: 300, completion_tokens: 5 }),
  ], seen);
  bridge.ai.setContextWindow('9router', 'test-model', 2000);
  const first = send(bridge, { message: 'Buat jembatan panjang' }); await done(bridge, first.runId);
  const second = send(bridge, { chatId: first.chatId, message: 'Lanjut' });
  const run = await done(bridge, second.runId);
  assert.equal(run.status, 'completed', JSON.stringify(run.events.at(-1)));
  assert.equal(seen[1].messages[0].content, COMPACT_SYSTEM);
  assert.ok(run.events.some(e => e.kind === 'notice' && /% full — summarising older messages/.test(e.text)));
  assert.ok(run.events.some(e => e.kind === 'compacted' && e.auto === true));
  const answerRequest = seen[2];
  assert.match(answerRequest.messages[1].content, /<summary_of_earlier_conversation>/);
  assert.equal(answerRequest.messages.at(-1).content, 'Lanjut');
  // Turned off: no summary request.
  bridge.ai.setAutoCompact(false);
  assert.equal(bridge.ai.providers().defaults.autoCompact, false);
});

test('auto-compact that fails keeps answering and shortens old tool output instead', async t => {
  const bridge = bridgeWith(tempRoot(t, 'autofail'), [
    () => new Response('{"error":{"message":"boom"}}', { status: 500 }),
    textTurn('Selesai'),
  ]);
  bridge.ai.setContextWindow('9router', 'test-model', 1000);
  const chatId = 'c1';
  bridge.ai.store(project, { id: chatId, title: 't', provider: '9router', model: 'test-model', messages: [
    { role: 'user', content: 'lama' }, { role: 'assistant', content: '', toolCalls: [{ id: 't1', name: 'read_script', args: {} }] },
    { role: 'tool', toolCallId: 't1', name: 'read_script', content: 'x'.repeat(5000) }, { role: 'assistant', content: 'ok', toolCalls: [] },
  ] });
  const started = send(bridge, { chatId, message: 'baru' });
  const run = await done(bridge, started.runId);
  assert.equal(run.status, 'completed', JSON.stringify(run.events.at(-1)));
  assert.ok(run.events.some(e => e.kind === 'notice' && /Could not summarise older messages \(500 boom\)/.test(e.text)));
  const tool = bridge.ai.load(project, chatId).messages.find(m => m.role === 'tool');
  assert.equal(tool.compacted, true);
});

test('pure helpers: turn cut, transcript, summary splice, shortening the current answer', () => {
  const messages = [
    { role: 'user', content: 'u1' }, { role: 'assistant', content: '', toolCalls: [{ id: 'a', name: 'read_script', args: { path: ['X'] } }] },
    { role: 'tool', name: 'read_script', content: 'src'.repeat(1000) }, { role: 'assistant', content: 'done1', toolCalls: [] },
    { role: 'user', content: 'u2' }, { role: 'assistant', content: 'done2', toolCalls: [] },
  ];
  assert.equal(turnCut(messages, 1), 4);
  assert.equal(turnCut(messages, 2), 0);
  const plain = transcript(messages.slice(0, 4));
  assert.match(plain, /Assistant called read_script\(\{"path":\["X"\]\}\)/);
  assert.ok(plain.length < 2200, 'tool output is cut to 1500 characters');
  assert.match(transcript(messages, 20), /^\(the oldest part of the conversation is left out\)/);
  const copy = structuredClone(messages);
  const { count } = applySummary(copy, 4, 'ringkas');
  assert.equal(count, 4);
  assert.equal(copy.length, 4);
  assert.equal(turnCut(copy, 1), 2, 'the summary message is not a turn of its own');
  const current = [{ role: 'user', content: 'go' }, ...Array.from({ length: 6 }, (_, i) => ({ role: 'tool', content: String(i).repeat(2000) }))];
  assert.equal(shortenCurrent(current, 4), 2);
  assert.ok(current[1].compacted && current[2].compacted && !current[3].compacted);
});

test('sessions: rename, search with snippet, branch at an answer boundary, export to a doc, stats', async t => {
  const bridge = bridgeWith(tempRoot(t, 'sessions'), [
    textTurn('Jembatan kayu selesai', { prompt_tokens: 50, completion_tokens: 5 }),
    textTurn('Lampu jalan ditambah', { prompt_tokens: 80, completion_tokens: 6 }),
  ]);
  const a = send(bridge, { message: 'Buat jembatan kayu' }); await done(bridge, a.runId);
  const b = send(bridge, { chatId: a.chatId, message: 'Tambah lampu jalan' }); await done(bridge, b.runId);
  assert.deepEqual(bridge.ai.rename(project, a.chatId, '  Proyek   Jembatan '), { id: a.chatId, title: 'Proyek Jembatan' });
  assert.throws(() => bridge.ai.rename(project, a.chatId, '   '), /Type a title/);
  const found = bridge.ai.search(project, 'LAMPU');
  assert.equal(found.chats.length, 1);
  assert.match(found.chats[0].snippet, /lampu jalan/i);
  assert.equal(bridge.ai.search(project, 'tidak ada').chats.length, 0);
  assert.throws(() => bridge.ai.search(project, 'x'), /at least 2/);
  // Branch from the first user message: keeps the whole first answer, not the second turn.
  const branched = bridge.ai.branch(project, { chatId: a.chatId, index: 0 });
  const copy = bridge.ai.load(project, branched.chatId);
  assert.deepEqual(copy.messages.map(m => m.content), ['Buat jembatan kayu', 'Jembatan kayu selesai']);
  assert.equal(copy.title, 'Proyek Jembatan (branch)');
  assert.deepEqual(copy.branchOf, { chatId: a.chatId, index: 0 });
  assert.ok(copy.messages.every(m => m.run === undefined));
  assert.throws(() => bridge.ai.branch(project, { chatId: a.chatId, index: 99 }), /Pick a message/);
  const exported = bridge.ai.exportChat(project, { chatId: a.chatId });
  assert.equal(exported.name, 'Chat - Proyek Jembatan.md');
  const markdown = bridge.store.readDoc(project, exported.name);
  assert.match(markdown, /^# Proyek Jembatan/);
  assert.match(markdown, /## You\n\nTambah lampu jalan\n\n## AI\n\nLampu jalan ditambah/);
  assert.equal(bridge.ai.exportChat(project, { chatId: a.chatId }).name, 'Chat - Proyek Jembatan-2.md');
  const stats = bridge.ai.stats(project, a.chatId);
  assert.deepEqual([stats.userMessages, stats.answers, stats.usage.input, stats.usage.output], [2, 2, 130, 11]);
});

test('chat markdown and search skip tool output and summaries', () => {
  const chat = { title: 'T', provider: 'p', model: 'm', messages: [
    { role: 'user', content: 'x', compact: { count: 3 }, display: 'Summary of 3 earlier messages\n\nringkas' }, { role: 'assistant', compact: { count: 3 }, content: 'Understood.' },
    { role: 'user', content: 'Halo dunia', display: 'Halo dunia' }, { role: 'assistant', content: '', toolCalls: [{ name: 'run_luau' }] },
    { role: 'tool', name: 'run_luau', content: 'rahasia', summary: 'Built a bridge' }, { role: 'assistant', content: 'Selesai', toolCalls: [] },
  ] };
  const markdown = chatMarkdown(chat, [{ role: 'user', content: 'arsip lama' }], '2026-12-14T00:00:00Z');
  assert.match(markdown, /## You\n\narsip lama/);
  assert.match(markdown, /## Summary of earlier messages/);
  assert.match(markdown, /- `run_luau` Built a bridge/);
  assert.doesNotMatch(markdown, /rahasia|Understood/);
  assert.equal(searchChat(chat, 'rahasia'), null);
  assert.equal(searchChat(chat, 'dunia').hits, 1);
  assert.deepEqual(chatStats(chat).userMessages, 1);
  assert.deepEqual(branchMessages(chat.messages, 2).length, 6);
});

test('messages typed while the AI answers wait in a queue; the panel sends the next one after the answer', async t => {
  let release; const gate = new Promise(resolve => { release = resolve; });
  const seen = [];
  const bridge = bridgeWith(tempRoot(t, 'queue'), [
    async () => { await gate; return sse(...textTurn('Jawaban pertama')); },
    textTurn('Jawaban kedua'),
  ], seen);
  const first = send(bridge, { message: 'Satu' });
  const queued = send(bridge, { chatId: first.chatId, message: 'Dua' });
  assert.equal(queued.queued, true);
  assert.equal(queued.position, 1);
  assert.deepEqual(bridge.ai.queueView(project, first.chatId).map(q => q.message), ['Dua']);
  assert.ok(runOf(bridge, first.runId).events.some(e => e.kind === 'queue' && e.items.length === 1));
  release();
  await done(bridge, first.runId);
  const finished = runOf(bridge, first.runId).events.find(e => e.kind === 'done');
  assert.equal(finished.next.message, 'Dua');
  assert.equal(finished.next.queueId, queued.queueId);
  assert.equal(finished.next.runId, undefined, 'nothing starts before the panel asks');
  assert.deepEqual(bridge.ai.queueView(project, first.chatId).map(q => q.message), ['Dua']);
  assert.deepEqual(bridge.ai.view(bridge.ai.load(project, first.chatId), project).queue.map(q => q.message), ['Dua']);
  assert.throws(() => bridge.ai.sendQueued(project, 'studio', { chatId: first.chatId, queueId: 'tidak-ada' }), /no longer in the queue/);
  const started = bridge.ai.sendQueued(project, 'studio', { chatId: first.chatId, queueId: finished.next.queueId });
  assert.equal(started.message, 'Dua');
  assert.deepEqual(started.queue, []);
  // The panel following the first run still receives its events before switching to the next run.
  const tail = bridge.ai.events(project, { chatId: first.chatId, runId: first.runId, after: 0 });
  assert.equal(tail.runId, first.runId);
  assert.ok(tail.events.some(e => e.kind === 'done' && e.next));
  const switched = bridge.ai.events(project, { chatId: first.chatId, runId: first.runId, after: tail.seq });
  assert.equal(switched.runId, started.runId);
  await done(bridge, started.runId);
  assert.equal(seen[1].messages.filter(m => m.role === 'user').at(-1).content, 'Dua');
  assert.deepEqual(bridge.ai.queueView(project, first.chatId), []);
});

test('Stop hands waiting messages back instead of sending them; the queue has a limit and can be edited', async t => {
  const bridge = bridgeWith(tempRoot(t, 'queue-stop'), [
    (body) => new Promise((resolve, reject) => { setTimeout(() => reject(Object.assign(new Error('aborted'), { name: 'AbortError' })), 30); }),
  ]);
  const first = send(bridge, { message: 'Satu' });
  const a = send(bridge, { chatId: first.chatId, message: 'Dua' });
  send(bridge, { chatId: first.chatId, message: 'Tiga' });
  assert.deepEqual(bridge.ai.unqueue(project, first.chatId, a.queueId).queue.map(q => q.message), ['Tiga']);
  for (let i = 0; i < 9; i++) send(bridge, { chatId: first.chatId, message: `m${i}` });
  assert.throws(() => send(bridge, { chatId: first.chatId, message: 'kebanyakan' }), /Up to 10 messages can wait/);
  bridge.ai.cancel(project, first.chatId);
  const run = await done(bridge, first.runId);
  assert.equal(run.status, 'cancelled');
  const stopped = run.events.find(e => e.kind === 'done');
  assert.equal(stopped.cancelled, true);
  assert.equal(stopped.dropped.length, 10);
  assert.equal(stopped.dropped[0].message, 'Tiga');
  assert.deepEqual(bridge.ai.queueView(project, first.chatId), []);
});

test('@-mentions add scripts, instances, docs and skills as context; the chat shows only what was typed', async t => {
  const seen = [];
  const bridge = bridgeWith(tempRoot(t, 'mentions'), [textTurn('Oke')], seen);
  bridge.store.saveDoc(project, 'combat.md', '# Combat\nDamage 10');
  const skill = bridge.skills.list(project).find(s => s.enabled);
  assert.ok(skill, 'a bundled skill is enabled by default');
  const started = send(bridge, { message: 'Perbaiki @ServerScriptService/Main', mentions: [
    { kind: 'script', path: 'ServerScriptService/Main', source: 'print("hi")' },
    { kind: 'instance', path: 'Workspace/Jembatan', info: 'Model, 40 children' },
    { kind: 'doc', name: 'combat.md' }, { kind: 'skill', name: skill.id }, { kind: 'doc', name: 'missing.md' }, { kind: 'bogus', name: 'x' },
  ] });
  await done(bridge, started.runId);
  const sent = seen[0].messages.at(-1).content;
  assert.match(sent, /^Perbaiki @ServerScriptService\/Main\n\nContext the user attached with @/);
  assert.match(sent, /<mentioned_script path="ServerScriptService\/Main">\nprint\("hi"\)\n<\/mentioned_script>/);
  assert.match(sent, /<mentioned_instance path="Workspace\/Jembatan">\nModel, 40 children/);
  assert.match(sent, /<mentioned_doc name="combat.md">\n# Combat\nDamage 10/);
  assert.match(sent, new RegExp(`<mentioned_skill id="${skill.id}">`));
  assert.match(sent, /<mentioned_doc name="missing.md">\n\(could not be read: Document not found\)/);
  const view = bridge.ai.view(bridge.ai.load(project, started.chatId), project);
  assert.equal(view.messages[0].content, 'Perbaiki @ServerScriptService/Main');
  assert.deepEqual(view.messages[0].mentions.slice(0, 2), ['script:ServerScriptService/Main', 'instance:Workspace/Jembatan']);
  assert.throws(() => send(bridge, { message: 'x', mentions: Array.from({ length: 21 }, () => ({ kind: 'doc', name: 'a.md' })) }), /Up to 20 @ mentions/);
  const big = composeMentions([{ kind: 'script', path: 'A', source: 'x'.repeat(40000) }, { kind: 'script', path: 'B', source: 'y'.repeat(40000) },
    { kind: 'script', path: 'C', source: 'z'.repeat(40000) }, { kind: 'script', path: 'D', source: 'w' }]);
  assert.match(big.names.at(-1), /left out: too much context/);
  assert.ok(big.block.length < 82000);
  // A message with only mentions still gets a title.
  const onlyMention = composeMentions([{ kind: 'instance', path: 'Workspace/X', info: 'Part' }]);
  assert.deepEqual(onlyMention.names, ['instance:Workspace/X']);
});

test('terminal chat box: paste markers, Enter after the paste, history per place, CLI detection and command lists', async t => {
  assert.equal(pasteSequence('baris 1\r\nbaris 2', true), '\x1b[200~baris 1\nbaris 2\x1b[201~');
  assert.equal(pasteSequence('a\nb\x1b[31m', false), 'a\rb[31m');
  assert.equal(detectCli('PS C:\\Users\\a> claude\n╭ Welcome to Claude Code\n> \n? for shortcuts'), 'claude');
  assert.equal(detectCli('>_ OpenAI Codex (v0.40)\n▌ Ask Codex to do anything', true), 'codex');
  assert.equal(detectCli('Gemini CLI\nTips for getting started:\n> '), 'gemini');
  assert.equal(detectCli('Welcome to Claude Code\n…\nPS C:\\Users\\a\\proj> '), 'shell');
  assert.equal(detectCli('C:\\proj>'), 'shell');
  let history = [];
  for (const item of ['a', 'b', 'a', '  ', 'c']) history = pushHistory(history, item);
  assert.deepEqual(history, ['b', 'a', 'c']);
  for (let i = 0; i < MAX_PROMPT_HISTORY + 5; i++) history = pushHistory(history, `p${i}`);
  assert.equal(history.length, MAX_PROMPT_HISTORY);
  assert.deepEqual(cleanCliCommands([{ command: '/help', description: 'x' }, { command: 'nope' }, { command: '/help' }, { command: '/chat save', description: '  y  ' }]),
    [{ command: '/help', description: 'x' }, { command: '/chat save', description: 'y' }]);
  assert.ok(cliCommands({}).claude.some(c => c.command === '/compact'));

  const bridge = new App(tempRoot(t, 'terminal'), { ai: { studio } });
  assert.equal(bridge.terminals.commands(project, 'studio', null).cli, 'shell');
  bridge.terminals.saveCommands('codex', [{ command: '/model', description: 'pilih' }]);
  assert.deepEqual(bridge.terminals.commands(project, 'studio', null).commands.codex, [{ command: '/model', description: 'pilih' }]);
  bridge.terminals.saveCommands('codex', []);
  assert.ok(bridge.terminals.commands(project, 'studio', null).commands.codex.length > 5, 'an empty list resets the defaults');
  assert.throws(() => bridge.terminals.saveCommands('vim', []), /Unknown CLI/);
  // A running terminal (fake child): one submit = paste, then Enter, then saved in history.
  const writes = [];
  const terminal = { id: 'term1', project, session: 'studio', status: 'running', screen: { bracketedPaste: true, snapshot: () => ({ text: 'Gemini CLI\n> ' }), alternate: null },
    child: { stdin: { destroyed: false, write: line => writes.push(Buffer.from(JSON.parse(line).input, 'base64').toString()) } } };
  bridge.terminals.items.set('term1', terminal);
  const result = await bridge.terminals.submit(project, 'studio', 'term1', 'Buat\nlampu');
  assert.deepEqual(writes, ['\x1b[200~Buat\nlampu\x1b[201~', '\r']);
  assert.equal(result.bracketed, true);
  assert.deepEqual(bridge.terminals.history(project), ['Buat\nlampu']);
  assert.equal(bridge.terminals.commands(project, 'studio', 'term1').cli, 'gemini');
  await bridge.terminals.submit(project, 'studio', 'term1', 'tanpa enter', { enter: false, remember: false });
  assert.equal(writes.at(-1), '\x1b[200~tanpa enter\x1b[201~');
  assert.deepEqual(bridge.terminals.history(project), ['Buat\nlampu']);
  await assert.rejects(bridge.terminals.submit(project, 'studio', 'term1', '   '), /Type a message first/);
  assert.deepEqual(bridge.terminals.clearHistory(project), { history: [] });
});
