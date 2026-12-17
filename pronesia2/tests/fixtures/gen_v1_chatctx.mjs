// node pronesia2/tests/fixtures/gen_v1_chatctx.mjs pronesia2/tests/fixtures/v1_chatctx.json (dari akar repo)
// Menjalankan bridge/context.mjs v1 asli pada contoh chat, supaya tests/chatctx.rs bisa membandingkan hasil v2 persis.
import fs from 'node:fs';
import { contextWindow, contextStatus, estimateTokens, measureContext, turnCut, transcript, compactRequest, applySummary, shortenCurrent,
  chatStats, branchMessages, chatMarkdown, exportName, searchChat } from '../../../bridge/context.mjs';
import { freezeHistory } from '../../../bridge/ai.mjs';

const long = n => 'Baris kode lokal x = 1 -- ünïcödé 🎮\n'.repeat(n);
const messages = [
  { role: 'user', content: 'Buat jembatan kayu di dekat spawn' },
  { role: 'assistant', content: '', toolCalls: [{ id: 'a', name: 'project_tree', args: { depth: 2 } }, { id: 'b', name: 'read_script', args: { path: 'ServerScriptService/Main' } }], usage: { input: 1200, output: 80 }, run: 'r1', undo: 'u1', thinking: [{ type: 'thinking' }] },
  { role: 'tool', toolCallId: 'a', name: 'project_tree', content: long(80), summary: 'Workspace, 12 items' },
  { role: 'tool', toolCallId: 'b', name: 'read_script', content: long(60), summary: 'Main (60 lines)' },
  { role: 'assistant', content: 'Selesai: Model "Jembatan" di Workspace, 40 stud.', toolCalls: [], usage: { input: 9000, cached: 100, output: 300, steps: 2 }, run: 'r1' },
  { role: 'user', content: 'Tambahkan pagar\n\n  dan   lampu', display: 'Tambahkan pagar dan lampu' },
  { role: 'assistant', content: '', toolCalls: [{ id: 'c', name: 'run_luau', args: { code: long(10), reason: 'pagar' } }], usage: { input: 15000, output: 900 } },
  { role: 'tool', toolCallId: 'c', name: 'run_luau', content: long(70), summary: 'ok', images: ['shot1'] },
  { role: 'tool', toolCallId: 'c2', name: 'studio_output', content: long(5), summary: 'Output' },
  { role: 'assistant', content: 'Pagar dan LAMPU sudah dipasang.', toolCalls: [] },
  { role: 'user', content: 'Cek lagi jembatannya', images: ['ref.png'], docs: ['a.pdf'] },
  { role: 'assistant', content: 'Jembatan aman.', toolCalls: [] },
];
const chat = { id: 'c1', title: 'Jembatan kayu', provider: 'anthropic', model: 'claude-sonnet-4', messages, compactions: 1, compactUsage: { input: 500, output: 40 } };
const clone = v => JSON.parse(JSON.stringify(v));

const models = [
  ['anthropic', 'claude-sonnet-4-5'], ['anthropic', 'claude-sonnet-4[1m]'], ['openrouter', 'anthropic/claude-opus-4-1m'], ['openrouter', 'x/model-1m-context'],
  ['gemini', 'gemini-2.5-pro'], ['openai', 'gpt-4.1-mini'], ['openai', 'gpt-5-codex'], ['openai', 'o3'], ['openai', 'o4-mini'], ['openrouter', 'openai/o1'],
  ['openai', 'o1x'], ['openai', 'gpt-4o-mini'], ['openai', 'gpt-4-turbo'], ['openai', 'gpt-4'], ['openai', 'gpt-4-0613'], ['openai', 'gpt-4x'], ['openai', 'gpt-3.5-turbo'],
  ['xai', 'grok-4'], ['xai', 'grok-3'], ['deepseek', 'deepseek-chat'], ['mistral', 'codestral-latest'], ['groq', 'llama-3.3-70b'], ['ollama', 'Qwen2.5-coder'],
  ['ollama', 'starcoder'], ['lmstudio', 'foo'], ['custom', 'my-model'], ['custom', 'pro-1m'], ['openai', 'GPT-4O'],
];
const overrides = { 'custom|my-model': 64000, 'custom|bad': 500, 'openai|gpt-4': 12345.5 };
const windows = models.map(([p, m]) => ({ provider: p, model: m, result: contextWindow(p, m, overrides) }));
windows.push({ provider: 'custom', model: 'bad', result: contextWindow('custom', 'bad', overrides) });

const statusCases = [
  { chat: { messages: [] }, info: { window: 200000, estimated: true } },
  { chat: { messages }, info: { window: 200000, estimated: true } },
  { chat: { messages, context: measureContext(messages.slice(0, 5), 30000) }, info: { window: 200000, estimated: false } },
  { chat: { messages, context: { ...measureContext(messages.slice(0, 5), 30000), stale: true } }, info: { window: 40000, estimated: false } },
  { chat: { messages, context: { input: 170000, messages: 99 } }, info: { window: 200000, estimated: false } },
  { chat: { messages, context: { input: 130000, messages: 12 } }, info: { window: 200000, estimated: false } },
].map(c => ({ ...c, result: contextStatus(c.chat, c.info) }));

const summarised = clone(messages);
const cut = turnCut(summarised, 1);
const applied = applySummary(summarised, cut, '  ## Goals\nJembatan.  ', '2026-12-17T00:00:00.000Z');
const shortened = clone(messages.slice(0, 5));
const shortenCount = shortenCurrent(shortened, 1);
const frozen = clone(messages).concat([{ role: 'user', content: 'lagi' }, { role: 'assistant', content: 'ok', toolCalls: [] }]);
const frozeLow = freezeHistory(clone(frozen), 2, 999999999);
const frozenResult = freezeHistory(frozen, 2, 1000);

fs.writeFileSync(process.argv[2], JSON.stringify({
  messages, chat, windows, statusCases,
  estimate: estimateTokens(messages),
  measure: measureContext(messages, 42000),
  measureSmall: measureContext(messages, 10),
  turnCuts: [1, 2, 3, 9].map(k => turnCut(messages, k)).concat([turnCut(summarised, 1)]),
  transcript: transcript(messages),
  transcriptShort: transcript(messages, 500),
  compactRequest: compactRequest(messages.slice(0, cut), '  keep the bridge names  '),
  compactRequestPlain: compactRequest(messages.slice(0, 3)),
  summarised, applied: { count: applied.count, removed: applied.removed.length },
  shortened, shortenCount,
  frozen, frozenResult, frozeLow,
  stats: chatStats(chat, messages.slice(0, 3)),
  statsSummarised: chatStats({ ...chat, messages: summarised, compactUsage: null }, []),
  branches: [-1, 0, 1, 3, 5, 11, 12].map(i => branchMessages(messages, i)),
  markdown: chatMarkdown(chat, messages.slice(0, 2), '2026-12-17T10:00:00.000Z'),
  markdownSummarised: chatMarkdown({ ...chat, title: '', provider: '', messages: summarised }, [], '2026-12-17T10:00:00.000Z'),
  exportNames: [['Jembatan kayu', ''], ['Bangun /\\ tower: "besar"!!', ''], ['', ''], ['x', '  Catatan.. saya  '], ['x', '../rahasia.txt'], ['x', '***'], ['T'.repeat(90), '']].map(([t, w]) => exportName(t, w)),
  searches: ['jembatan', 'PAGAR dan', 'lampu', 'tidak ada', '', 'spawn', 'kode lokal'].map(q => searchChat(chat, q)),
}, null, 1));
