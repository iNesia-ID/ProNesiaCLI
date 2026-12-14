// context.mjs
// Ukuran konteks per model, perkiraan token riwayat chat, ringkasan (compact), statistik, cabang, ekspor dan
// konteks @-mention. Semua fungsi di sini murni (tanpa jaringan) supaya mudah dites.
import { sanitizeDocName } from './store.mjs';

// Context windows (tokens) by model name. Gateways (9Router "cc/claude-…", OpenRouter "anthropic/…") contain the
// family name, so the same rules apply. The panel shows these as estimates ("~") unless the user set a size.
const WINDOWS = [
  [/(\[1m\]|-1m\b|1m-context)/, 1000000],
  [/claude/, 200000],
  [/gemini/, 1048576],
  [/gpt-4\.1/, 1047576],
  [/gpt-5/, 400000],
  [/(^|[/:-])o[134](-|$|\b)/, 200000],
  [/gpt-4o|gpt-4-turbo|chatgpt-4o/, 128000],
  [/gpt-4\b/, 8192],
  [/gpt-3\.5/, 16385],
  [/grok-4/, 256000],
  [/grok/, 131072],
  [/deepseek/, 128000],
  [/codestral/, 256000],
  [/llama|qwen|mistral|mixtral|ministral|kimi|glm|gemma|phi/, 128000],
];
const LOCAL_DEFAULT = 32768; const DEFAULT_WINDOW = 128000;
export const AUTO_COMPACT_AT = 0.8; // share of the window where an answer starts by compacting older messages
export const WARN_AT = 0.6;
export function contextWindow(providerId, model, overrides = {}) {
  const key = `${providerId}|${model}`;
  const set = Number(overrides[key]);
  if (Number.isSafeInteger(set) && set >= 1000) return { window: set, estimated: false };
  const name = String(model || '').toLowerCase();
  for (const [pattern, size] of WINDOWS) if (pattern.test(name)) return { window: size, estimated: true };
  return { window: ['ollama', 'lmstudio'].includes(providerId) ? LOCAL_DEFAULT : DEFAULT_WINDOW, estimated: true };
}

// Rough count: ~3.6 characters per token for mixed code/prose, plus a fixed cost per image or PDF.
export const IMAGE_TOKENS = 1600; export const PDF_TOKENS = 3000;
export function estimateTokens(messages) {
  let chars = 0; let extra = 0;
  for (const m of messages || []) {
    chars += String(m.content || '').length + 12;
    for (const c of m.toolCalls || []) chars += String(c.name || '').length + JSON.stringify(c.args ?? {}).length;
    extra += (m.images?.length || 0) * IMAGE_TOKENS + (m.docs?.length || 0) * PDF_TOKENS;
  }
  return Math.ceil(chars / 3.6) + extra;
}
// The system prompt and tool list are sent with every request but are not in the history; before the first answer
// they are only guessed.
export const OVERHEAD_GUESS = 12000;
// Context in use: the prompt size the provider reported for the latest request, plus an estimate for what was added
// since. Without a reported size the whole history is estimated.
// After the history was shortened or summarised the reported size no longer fits (stale), so the estimate is used with
// the measured overhead of system prompt + tools.
export function contextStatus(chat, info) {
  const messages = chat.messages || [];
  const ctx = chat.context || {};
  const counted = Math.min(ctx.messages || 0, messages.length);
  const reported = ctx.input > 0 && !ctx.stale;
  const overhead = Number.isFinite(ctx.overhead) ? ctx.overhead : OVERHEAD_GUESS;
  const used = reported ? ctx.input + estimateTokens(messages.slice(counted)) : (messages.length ? estimateTokens(messages) + overhead : 0);
  const window = info.window;
  const percent = window ? Math.min(100, Math.round(used / window * 100)) : 0;
  return { used, window, percent, estimated: info.estimated || !reported, level: percent >= AUTO_COMPACT_AT * 100 ? 'full' : percent >= WARN_AT * 100 ? 'high' : 'ok' };
}

// Called after each model request: `input` = prompt + reply tokens the provider counted for the whole history.
export function measureContext(messages, input) {
  return { input, messages: messages.length, overhead: Math.max(0, input - estimateTokens(messages)) };
}
// Index of the first message to keep when the last `keepTurns` user turns stay word for word (0 = nothing older).
// The cut is always at a user message, so no tool result loses its call.
export function turnCut(messages, keepTurns = 1) {
  let seen = 0;
  for (let index = messages.length - 1; index >= 0; index--) {
    if (messages[index].role === 'user' && !messages[index].compact) { seen++; if (seen === keepTurns) return index; }
  }
  return 0;
}
// Plain-text transcript for the summariser. Tool results are cut short; a very long history keeps its newest part.
export function transcript(messages, limit = 300000) {
  const lines = [];
  for (const m of messages) {
    if (m.role === 'user') lines.push(`${m.compact ? 'Earlier summary' : 'User'}: ${m.content}`);
    else if (m.role === 'assistant') {
      if (m.compact) continue;
      if (m.content) lines.push(`Assistant: ${m.content}`);
      for (const c of m.toolCalls || []) lines.push(`Assistant called ${c.name}(${JSON.stringify(c.args ?? {}).slice(0, 600)})`);
    } else if (m.role === 'tool') lines.push(`Result of ${m.name}: ${String(m.content || '').slice(0, 1500)}`);
  }
  let out = lines.join('\n\n');
  if (out.length > limit) out = `(the oldest part of the conversation is left out)\n…${out.slice(out.length - limit)}`;
  return out;
}
export const COMPACT_SYSTEM = [
  'You write a hand-off summary of the earlier part of a conversation between a Roblox Studio user and an AI agent that works inside their place.',
  'The agent will continue the conversation from your summary alone, so keep every fact it needs and drop everything else.',
  'Write in the language the user writes in. Use these Markdown headings: Goals, Done so far, Decisions and preferences, Problems, Open items.',
  'Keep exact names: instance and script paths, model names, document names, settings, numbers and error messages. Say what was built or changed and where, what failed and why, and what is still to do.',
  'Leave out greetings, repeated attempts that led nowhere and long code (name the script instead). At most about 800 words. Reply with the summary only.',
].join(' ');
export function compactRequest(messages, instructions = '') {
  const focus = String(instructions || '').trim();
  return [{ role: 'user', content: `Summarise this conversation for the agent that continues it.${focus ? `\nThe user asks you to keep in particular: ${focus.slice(0, 1000)}` : ''}\n\n<conversation>\n${transcript(messages)}\n</conversation>` }];
}
// Replaces messages[0..cut) with the summary (a user message plus a short acknowledgement, so roles keep alternating).
export function applySummary(messages, cut, summary, at = new Date().toISOString()) {
  const removed = messages.slice(0, cut);
  const count = removed.filter(m => !m.compact).length;
  const head = [
    { role: 'user', compact: { count, at }, content: `<summary_of_earlier_conversation>\n${summary.trim()}\n</summary_of_earlier_conversation>\nContinue from this summary. Older tool results are gone: read scripts or the place again when you need exact contents.`,
      display: `Summary of ${count} earlier message${count === 1 ? '' : 's'}\n\n${summary.trim()}` },
    { role: 'assistant', compact: { count, at }, content: 'Understood. I will continue from this summary.', toolCalls: [] },
  ];
  messages.splice(0, cut, ...head);
  return { removed, count };
}
// Long tool results of the answer in progress (all but the newest few) are shortened when the window is nearly full.
export function shortenCurrent(messages, keep = 4) {
  const start = turnCut(messages, 1);
  const tools = messages.slice(start).filter(m => m.role === 'tool');
  let changed = 0;
  for (const m of tools.slice(0, Math.max(0, tools.length - keep))) {
    if (m.compacted || String(m.content).length <= 1500) continue;
    m.content = `${m.content.slice(0, 600)}\n…(tool output shortened because the context was nearly full — call the tool again if you need it)`;
    m.compacted = true; changed++;
  }
  return changed;
}

// Token totals for /stats. Usage is stored once per answer, on its last assistant message.
export function chatStats(chat, archived = []) {
  const all = [...archived, ...(chat.messages || [])];
  const usage = { input: 0, cached: 0, written: 0, output: 0, steps: 0 };
  let answers = 0; let tools = 0; let users = 0;
  for (const m of all) {
    if (m.compact) continue;
    if (m.role === 'user') users++;
    if (m.role === 'tool') tools++;
    if (m.role === 'assistant' && m.usage) { answers++; for (const key of Object.keys(usage)) usage[key] += Number(m.usage[key]) || 0; }
  }
  // Summaries (/compact and auto-compact) cost tokens too; they are kept apart from the answers.
  const compactUsage = chat.compactUsage || null;
  if (compactUsage) for (const key of Object.keys(usage)) usage[key] += Number(compactUsage[key]) || 0;
  return { messages: all.filter(m => !m.compact).length, userMessages: users, answers, toolCalls: tools, usage,
    compactions: Number(chat.compactions) || 0, compactUsage, archived: archived.length };
}

// Branch: everything up to the end of the answer that contains message `index` (cut at the next user message).
export function branchMessages(messages, index) {
  const at = Number(index);
  if (!Number.isSafeInteger(at) || at < 0 || at >= messages.length) return null;
  let end = at + 1;
  while (end < messages.length && messages[end].role !== 'user') end++;
  return JSON.parse(JSON.stringify(messages.slice(0, end))).map(m => {
    delete m.undo; delete m.undone; delete m.run; delete m.thinking; return m;
  });
}

// Markdown copy of a chat for the Docs tab. Tool results show their one-line summary, never full output.
export function chatMarkdown(chat, archived = [], when = new Date().toISOString()) {
  const parts = [`# ${chat.title || 'AI chat'}`, '', `_Exported from the ProNesia AI tab on ${when.slice(0, 10)} · ${chat.provider || '?'} / ${chat.model || '?'}_`];
  let tools = [];
  const flush = () => { if (tools.length) { parts.push('', ...tools.map(t => `- \`${t.name}\` ${t.summary || ''}`.trimEnd())); tools = []; } };
  for (const m of [...archived, ...(chat.messages || [])]) {
    if (m.role === 'tool') { tools.push(m); continue; }
    flush();
    if (m.role === 'user') parts.push('', m.compact ? '## Summary of earlier messages' : '## You', '', String(m.compact ? m.display || m.content : m.display ?? m.content).trim());
    else if (m.role === 'assistant' && !m.compact && String(m.content || '').trim()) parts.push('', '## AI', '', String(m.content).trim());
  }
  flush();
  return parts.join('\n').replace(/\n{3,}/g, '\n\n') + '\n';
}
export function exportName(title, wanted) {
  return sanitizeDocName(String(wanted || '').trim() || `Chat - ${String(title || 'AI chat').slice(0, 60)}`);
}

// Search: title and message text, case-insensitive; returns a short snippet around the first hit.
export function searchChat(chat, query) {
  const q = String(query || '').trim().toLowerCase(); if (!q) return null;
  let hits = 0; let snippet = '';
  if (String(chat.title || '').toLowerCase().includes(q)) { hits++; snippet = chat.title; }
  for (const m of chat.messages || []) {
    if (m.role === 'tool' || m.compact) continue;
    const body = String(m.role === 'user' ? m.display ?? m.content : m.content || '');
    const at = body.toLowerCase().indexOf(q);
    if (at < 0) continue;
    hits++;
    if (!snippet || snippet === chat.title) snippet = (at > 40 ? '…' : '') + body.slice(Math.max(0, at - 40), at + q.length + 60).replace(/\s+/g, ' ').trim();
  }
  return hits ? { hits, snippet } : null;
}

// @-mentions: the panel sends what it picked (scripts with their source, instances with a short description, docs and
// skills by name); docs and skills are read here. Each block is capped and the total too.
export const MAX_MENTIONS = 20; const MENTION_EACH = 30000; const MENTION_TOTAL = 80000;
const attr = value => String(value).replace(/["<>\n\r]/g, ' ').slice(0, 300);
export function composeMentions(mentions, { readDoc, readSkill } = {}) {
  if (!Array.isArray(mentions) || !mentions.length) return { block: '', names: [] };
  const blocks = []; const names = []; let budget = MENTION_TOTAL;
  for (const raw of mentions.slice(0, MAX_MENTIONS)) {
    const kind = String(raw?.kind || '');
    let tag = ''; let label = ''; let body = '';
    try {
      if (kind === 'script') { label = String(raw.path || '').trim(); tag = `mentioned_script path="${attr(label)}"`; body = String(raw.source ?? '(source not available — call read_script)'); }
      else if (kind === 'instance') { label = String(raw.path || '').trim(); tag = `mentioned_instance path="${attr(label)}"`; body = String(raw.info || ''); }
      else if (kind === 'doc') { label = String(raw.name || '').trim(); tag = `mentioned_doc name="${attr(label)}"`; body = readDoc(label); }
      else if (kind === 'skill') { label = String(raw.name || '').trim(); tag = `mentioned_skill id="${attr(label)}"`; body = readSkill(label); }
      else continue;
    } catch (error) { body = `(could not be read: ${error.message})`; }
    if (!label) continue;
    const room = Math.min(MENTION_EACH, budget); if (room < 200) { names.push(`${kind}:${label} (left out: too much context)`); continue; }
    const shown = body.length > room ? `${body.slice(0, room)}\n…(cut off — read it with the tools for the rest)` : body;
    budget -= shown.length;
    blocks.push(`<${tag}>\n${shown}\n</${tag.split(' ')[0]}>`);
    names.push(`${kind}:${label}`);
  }
  if (!blocks.length) return { block: '', names };
  return { block: `\n\nContext the user attached with @ (current contents, no need to read these again):\n${blocks.join('\n')}`, names };
}
